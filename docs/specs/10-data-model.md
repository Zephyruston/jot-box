# 10-data-model: 领域数据模型与不变量

Status: stable · Owner: jot-box · Depends on: [00-prd.md](./00-prd.md)

## 1. Purpose

定义 jot-box 内部唯一的灵感数据形状，以及它与飞书多维表格字段的映射、排序、搜索、校验规则。下游的飞书客户端、应用状态机和 UI 都只使用这里的类型，不各自解释飞书 JSON。

## 2. 类型定义

```rust
/// 飞书多维表格记录 ID（record_id）
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct IdeaId(String);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Todo,       // "只记录"
    InProgress, // "开工中"
    Done,       // "已完结"
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Idea {
    pub id: IdeaId,
    pub content: String,
    pub created_at_ms: i64, // UTC 毫秒时间戳；0 表示未知
    pub status: Status,
    pub pinned: bool,
}

/// 新建或编辑时的已校验正文
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdeaDraft {
    content: String, // 已 trim，非空且 ≤ MAX_CONTENT_CHARS
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum DraftError {
    #[error("正文不能为空")]
    Empty,
    #[error("正文过长：最多 {max} 个字符，当前 {actual} 个")]
    TooLong { max: usize, actual: usize },
}
```

常量（唯一定义处）：

```rust
pub const MAX_CONTENT_CHARS: usize = 100_000; // 飞书单元格上限

pub const FIELD_CONTENT: &str = "正文";
pub const FIELD_TIME: &str = "时间";
pub const FIELD_STATUS: &str = "状态";
pub const FIELD_PINNED: &str = "置顶";

pub const STATUS_TODO: &str = "只记录";
pub const STATUS_IN_PROGRESS: &str = "开工中";
pub const STATUS_DONE: &str = "已完结";
```

`Status` 方法：

- `label(self) -> &'static str`：返回上面的中文规范值。
- `next(self) -> Status`：`Todo → InProgress → Done → Todo`。
- `parse(raw: Option<&str>) -> Status`：`Some("开工中") → InProgress`、`Some("已完结") → Done`，其余（含 `None`、空串、未知值）→ `Todo`。解析层对未知值记录一条不含正文内容的 warn 日志。

## 3. 校验与不变量

1. **正文**：`IdeaDraft::new(raw: String) -> Result<Self, DraftError>` 对输入执行 `trim()`（保留内部换行与空白）；trim 后为空返回 `Empty`；按 Unicode 字符数 `chars().count() > MAX_CONTENT_CHARS` 返回 `TooLong`。写入飞书和展示均使用已 trim 的内容。
2. **ID**：`IdeaId` 内部字符串非空；解析时 `record_id` 缺失或为空是 `FeishuError::Decode`，不构造非法 `IdeaId`。
3. **时间**：`created_at_ms` 为 UTC 毫秒时间戳。来源优先级：`fields["时间"]`（number）→ 记录级 `created_time`（number）→ `0`（未知）。展示时转换为本地时区 `YYYY-MM-DD HH:mm`；分钟精度展示即可。
4. **状态**：非规范值或缺失在读取时归一为 `Todo`；写入时只发送三个规范值之一。
5. **置顶**：`fields["置顶"]` 为 `true` 时 `pinned = true`；缺失、`false` 或其他类型一律 `false`（其他类型记 warn）。
6. **不可变身份**：一条 `Idea` 的 `id` 在本地快照中唯一；同一 `id` 在刷新后代表飞书里的同一条记录。

## 4. 飞书字段映射

| 飞书字段 | 类型 | 写入形态 | 读取形态与归一 |
| --- | --- | --- | --- |
| `正文` | 多行文本 `1` | `string`（已 trim） | 正常为 `[{"type":"text","text":"…"}]`，按顺序拼接所有 `text`；若返回 `string` 也直接使用；缺失视为空串 |
| `时间` | 创建时间 `1001` | **不写**，由飞书自动生成 | `number` 毫秒时间戳；否则回退记录级 `created_time`，再否则 `0` |
| `状态` | 单选 `3` | 规范值字符串 | `string`；经 `Status::parse` 归一 |
| `置顶` | 复选框 `7` | `bool` | `bool`；其余归为 `false` |

新增记录的写入字段固定为：

```json
{
  "正文": "<trim 后的内容>",
  "状态": "只记录",
  "置顶": false
}
```

更新记录只发送被修改的字段（例如 `{"状态":"开工中"}` 或 `{"置顶":true}`），不发送 `正文` 以外的字段；`时间` 永远不写。

飞书记录响应的示意（解析器必须容忍缺失字段）：

```json
{
  "record_id": "recXXXXXXXX",
  "created_time": 1766400000000,
  "fields": {
    "正文": [{ "type": "text", "text": "灵感正文" }],
    "时间": 1766400000000,
    "状态": "开工中",
    "置顶": true
  }
}
```

## 5. 排序、搜索与选择不变量

<a id="ordering"></a>

### 5.1 规范顺序（canonical order）

对内存中的 `Vec<Idea>` 排序：

1. `pinned == true` 在前；
2. 其次 `created_at_ms` 降序（新的在前，未知时间 `0` 自然排在最后）；
3. 时间相同按 `IdeaId` 字符串升序作为确定性 tie-break。

该顺序在每次列表加载/刷新后应用一次；UI 只按此顺序展示可见子集。

### 5.2 搜索

- 输入查询串 `query`；空串或纯空白视为「无搜索」。
- 匹配规则：`query.trim().to_lowercase()` 是 `idea.content.to_lowercase()` 的子串（Unicode 大小写折叠；正文多行也按完整字符串匹配）。
- 搜索在内存快照上执行，不调用飞书接口，不改变规范顺序。
- 每次刷新后若 `query` 仍存在则重新应用；若匹配结果为空，列表显示空搜索提示。

### 5.3 选择保持

- `AppState.selected` 保存选中的 `IdeaId` 而不是索引。
- 列表或搜索结果变化后：若原选中 ID 仍在可见集合中则保持选中；否则选中新可见集合中与原索引最接近的合法位置（索引 clamp 到 `len - 1`，空集合为 `None`）。
- 新建/刷新后不强制跳回顶部；删除选中项后按上述规则落到相邻项。

## 6. 状态转换

```text
             s / next()               s / next()
 ┌────────┐ ───────────▶ ┌──────────┐ ───────────▶ ┌─────────┐
 │ 只记录 │              │  开工中  │              │ 已完结  │
 └────────┘ ◀─────────── └──────────┘ ◀─────────── └─────────┘
              s / next()               s / next()
```

- 状态切换只在飞书写请求成功后生效；失败保持原状态并显示错误。
- 删除是飞书记录的删除，不是状态值；删除成功后该记录从本地快照移除。

## 7. 交叉引用

- ← Depends on: [00-prd.md](./00-prd.md)
- → Consumed by: [11-feishu-integration.md](./11-feishu-integration.md)、[12-app-core.md](./12-app-core.md)、[30-tui.md](./30-tui.md)
- ↔ Related research: [survey-feishu-bitable-api.md](../research/survey-feishu-bitable-api.md)