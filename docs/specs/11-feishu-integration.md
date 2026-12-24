# 11-feishu-integration: 飞书多维表格集成

Status: stable · Owner: jot-box · Depends on: [00-prd.md](./00-prd.md)、[10-data-model.md](./10-data-model.md)

## 1. Purpose

封装所有与飞书开放平台的交互：访问凭证获取与缓存、HTTP 请求、字段 schema 校验、记录 CRUD、飞书 JSON → 领域模型归一化、超时/重试与错误分类。不拥有 UI 状态，不读取环境变量（配置由 [12-app-core.md](./12-app-core.md) 传入）。

## 2. 公共接口

```rust
use std::sync::Arc;

#[derive(Clone)]
pub struct FeishuConfig {
    pub app_id: String,
    pub app_secret: SecretString, // Debug 输出为 "***"，不实现 Display
    pub app_token: String,        // 多维表格 app_token
    pub table_id: String,
    pub api_base: String,         // 默认 "https://open.feishu.cn/open-apis"
    pub auth_url: String,         // 默认 "https://accounts.feishu.cn/oauth/v3/token"
}

#[derive(Clone)]
pub struct FeishuClient {
    http: reqwest::Client,
    config: Arc<FeishuConfig>,
    auth: Arc<TokenManager>,
}

impl FeishuClient {
    pub fn new(config: FeishuConfig) -> Result<Self, FeishuError>;

    /// 启动时校验字段存在且类型正确；失败返回 FeishuError::Schema
    pub async fn validate_schema(&self) -> Result<(), FeishuError>;

    /// 分页拉取全表记录，归一化后返回（未排序，排序由 App 层做）
    pub async fn list_ideas(&self) -> Result<Vec<Idea>, FeishuError>;

    pub async fn create_idea(&self, draft: &IdeaDraft) -> Result<IdeaId, FeishuError>;
    pub async fn update_content(&self, id: &IdeaId, draft: &IdeaDraft) -> Result<(), FeishuError>;
    pub async fn update_status(&self, id: &IdeaId, status: Status) -> Result<(), FeishuError>;
    pub async fn update_pinned(&self, id: &IdeaId, pinned: bool) -> Result<(), FeishuError>;
    pub async fn delete_idea(&self, id: &IdeaId) -> Result<(), FeishuError>;
}
```

错误类型（保持可匹配、可测试）：

```rust
#[derive(Debug, thiserror::Error)]
pub enum FeishuError {
    #[error("飞书鉴权失败：{message}")]
    Auth { code: Option<i64>, message: String },
    #[error("飞书接口错误（code={code}）：{message}")]
    Api { code: i64, message: String },
    #[error("网络错误：{message}")]
    Transport { message: String }, // 保留底层错误文本，不含请求头/body
    #[error("请求超时")]
    Timeout,
    #[error("飞书响应无法解析：{message}")]
    Decode { message: String },
    #[error("表格结构不符合要求：{problems:?}")]
    Schema { problems: Vec<String> },
}
```

`api_base` 与 `auth_url` 仅用于测试注入本地 mock 服务；生产配置使用默认官方地址，不通过环境变量覆盖。

## 3. 架构与请求生命周期

```text
┌─────────────── App task (tokio::spawn) ───────────────┐
│ FeishuClient                                           │
│   │                                                    │
│   ├─▶ TokenManager ── 缓存 access_token + Instant 截止 ──┐
│   │        │ 过期/首次                                      │
│   │        ▼                                               │
│   │   POST accounts.feishu.cn/oauth/v3/token              │
│   │   (form: grant_type=client_credentials,                │
│   │    client_id, client_secret)                           │
│   │                                                        │
│   └─▶ Bitable API ── Authorization: Bearer <access_token> ─┼──▶ open.feishu.cn
│          │                                                 │
│          ├─ 成功: 校验 code==0 → 类型化 data → 领域模型     │
│          └─ 失败: 分类为 Auth/Api/Timeout/Transport/Decode  │
└────────────────────────────────────────────────────────────┘
```

### 3.1 凭证获取与缓存

- 端点：`POST https://accounts.feishu.cn/oauth/v3/token`。
- 请求头：`Content-Type: application/x-www-form-urlencoded`。
- 请求体：`grant_type=client_credentials&client_id=<app_id>&client_secret=<app_secret>`。
- 成功响应（HTTP 2xx 且 `code == 0`）：

```json
{ "code": 0, "access_token": "<token>", "expires_in": 7200, "token_type": "Bearer" }
```

- 失败响应：`code` 非 0 或含 `error` / `error_description` 字段；映射为 `FeishuError::Auth { code, message }`。
- `expires_in` 是秒（Phase 0 实测为 `7200`，且 `scope` 含 `bitable:app`）；截止时间使用单调时钟 `Instant::now() + max(expires_in - 300, 60) 秒`（提前 5 分钟刷新）。不硬编码 7200。
- 并发保护：`TokenManager` 内部用 `tokio::sync::Mutex<TokenState>`；获取有效 token 时加锁并二次检查，防止多个任务同时刷新。
- token 失效重试：业务接口返回业务码 `99991663` / `99991661`（token 无效/过期）时，作废缓存、刷新 token 并重试当前请求 **一次**。这类失败发生在鉴权阶段，可安全重试写请求。
- token 与 App Secret 永不写入日志、错误消息、tracing 字段。

### 3.2 通用请求约定

- 业务接口基础地址：`https://open.feishu.cn/open-apis`。
- 业务请求头：`Authorization: Bearer <access_token>`；带 JSON body 时设置 `Content-Type: application/json; charset=utf-8`。
- HTTP 客户端：`reqwest::Client`，`connect_timeout = 5s`，请求 `timeout = 15s`，不跟随超过 5 次重定向；TLS 使用 rustls（不依赖系统 OpenSSL）。`User-Agent: jot-box/<CARGO_PKG_VERSION>`。
- 响应判定：HTTP 状态码 2xx 后再解析 JSON；JSON 必须含整数 `code`，`code == 0` 为成功，否则取 `msg` 构造 `FeishuError::Api`。HTTP 非 2xx 且可解析出飞书 `code` 时同样按 `Api` 分类，否则按 `Transport`（含状态码，不含 body 原文）。
- 超时错误（`reqwest::Error::is_timeout()`）映射为 `FeishuError::Timeout`。

### 3.3 重试规则

| 情况 | 读请求（validate/list） | 写请求（create/update/delete） |
| --- | --- | --- |
| 业务码 token 无效 `99991663` / `99991661` | 刷新 token 后重试 1 次 | 刷新 token 后重试 1 次 |
| 超时 / 传输错误 / HTTP 429 / HTTP 5xx | 等待 300ms 后重试 1 次 | **不重试** |
| 业务码 `1254290`（限流）、`1254291`（写冲突）、`1255040`（超时）、`1254607`（数据未就绪） | 等待 300ms 后重试 1 次 | **不重试**（写请求统一不自动重试） |
| 其他业务码 / 解码错误 / 4xx | 不重试 | 不重试 |

写请求不自动重试的原因：新增记录不幂等，超时后服务端可能已经写入；重复重试会产生重复灵感。此时由 UI 提示用户按 `r` 刷新确认。

### 3.4 启动时表结构校验

调用 `GET /bitable/v1/apps/{app_token}/tables/{table_id}/fields?page_size=100`，按 `page_token` 分页收集全部字段，检查：

| 字段名 | 期望 type | 说明 |
| --- | --- | --- |
| `正文` | `1` | 文本（ui_type Text） |
| `时间` | `1001` | 创建时间 |
| `状态` | `3` | 单选 |
| `置顶` | `7` | 复选框 |

- 只校验字段存在且 type 正确，不改写表结构、不自动创建字段/选项。
- 每个缺失或类型不符的字段生成一条人类可读问题，例如：`缺少字段「置顶」（期望复选框 type=7）`、`字段「状态」类型不符：期望单选 type=3，实际 type=1`。
- 所有问题收集完后一次性返回 `FeishuError::Schema { problems }`。
- 字段名按精确字符串比较（与飞书字段名完全一致）。

## 4. 记录接口

| 操作 | 方法与路径 | 请求要点 | 成功返回 |
| --- | --- | --- | --- |
| 列字段 | `GET {api_base}/bitable/v1/apps/{app_token}/tables/{table_id}/fields?page_size=100[&page_token=…]` | 校验 schema | `data.items[{field_name,type}]`、`has_more`、`page_token` |
| 列记录 | `POST {api_base}/bitable/v1/apps/{app_token}/tables/{table_id}/records/search?page_size=500[&page_token=…]` | body `{"automatic_fields": true}`；不使用服务端 filter/sort | `data.items[{record_id, created_time?, fields}]`、`has_more`、`page_token` |
| 新增记录 | `POST {api_base}/bitable/v1/apps/{app_token}/tables/{table_id}/records` | body `{"fields":{"正文":…,"状态":"只记录","置顶":false}}` | `data.record.record_id` |
| 更新记录 | `PUT {api_base}/bitable/v1/apps/{app_token}/tables/{table_id}/records/{record_id}` | body `{"fields":{…只含变更字段}}` | `code == 0` |
| 删除记录 | `DELETE {api_base}/bitable/v1/apps/{app_token}/tables/{table_id}/records/{record_id}` | 无 body | `code == 0`（`data.deleted == true` 若存在） |

### 4.1 分页

- **列记录**：首请求不带 `page_token`，`page_size=500`；循环直到 `has_more == false`。每次 `has_more == true` 时必须拿到非空 `page_token`，否则返回 `FeishuError::Decode`。最多 100 页（500 × 100 = 50,000 条，超过飞书单表上限 20,000），超过同样返回 `Decode`。
- **列字段**：`page_size=100`，同样按 `has_more` / `page_token` 循环；最多 20 页。
- 同一页内 `items` 顺序不保证任何语义，最终顺序由 [10-data-model.md § 5.1](./10-data-model.md#ordering) 决定。

### 4.2 记录解析规则

- 每个 item 必须有非空字符串 `record_id`，否则 `FeishuError::Decode`。
- `fields` 缺失/null 视为空 map，记录按默认值构造（正文为空串、状态 `Todo`、置顶 `false`、时间回退记录级 `created_time` 或 0）。
- 字段值解析严格按 [10-data-model.md § 4](./10-data-model.md) 的映射表；类型不符的字段采用默认值并 warn，不让单条坏数据导致整表加载失败。注意：`records/search` 中文本为 `list[{type,text}]`，新增/更新响应中文本为 `string`，两处都要兼容。
- 新增接口成功后从 `data.record.record_id` 取 ID；若响应缺少该字段，返回 `Decode`（此时记录可能已创建，UI 提示刷新确认）。

### 4.3 更新语义

- `update_content`：发送 `{"正文": draft.content}`。
- `update_status`：发送 `{"状态": status.label()}`。
- `update_pinned`：发送 `{"置顶": pinned}`。
- TUI 不做乐观更新；全部写操作成功后由应用层触发一次 `list_ideas` 刷新，保证手机端编辑也能反映。

## 5. 边界行为

- 所有公共方法 `&self`，可被 `Arc<FeishuClient>` 共享；内部不启动后台任务。
- 不捕获 panic；所有错误通过 `Result` 返回。严格按 `AGENTS.md` 不使用 `unwrap`/`expect` 处理可恢复错误。
- 取消：调用方 `tokio::spawn` 的 future 被 drop 时，进行中的 `reqwest` 请求随之取消；已发出的写请求可能仍被服务端处理，因此应用层在写请求进行中禁止退出。
- 请求/响应 body 不写日志；tracing span 只记录 `endpoint`（如 `records.search`）、`method`、`attempt`、`status_code`、`code`、`duration_ms`。

## 6. 交叉引用

- ← Depends on: [00-prd.md](./00-prd.md)、[10-data-model.md](./10-data-model.md)
- → Consumed by: [12-app-core.md](./12-app-core.md)
- ↔ Related research: [survey-feishu-bitable-api.md](../research/survey-feishu-bitable-api.md)、[spike-feishu-bitable-live.md](../research/spike-feishu-bitable-live.md)
- ↔ Security: [70-security.md](./70-security.md)