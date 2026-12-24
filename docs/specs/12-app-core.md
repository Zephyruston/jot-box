# 12-app-core: 配置、状态机与运行编排

Status: stable · Owner: jot-box · Depends on: [00-prd.md](./00-prd.md)、[10-data-model.md](./10-data-model.md)、[11-feishu-integration.md](./11-feishu-integration.md)

## 1. Purpose

拥有进程级配置、应用状态（`AppState`）、键盘动作到业务效果的状态转换（reducer）、异步任务编排以及用户可读错误映射。它不直接读写终端，也不直接发 HTTP 请求：终端细节属于 [30-tui.md](./30-tui.md)，HTTP 细节属于 [11-feishu-integration.md](./11-feishu-integration.md)。

## 2. 模块布局与依赖方向

```text
src/main.rs          进程入口：解析配置、初始化日志、启动 TUI 与事件循环
src/lib.rs           导出 app / config / editor / feishu / model / setup / terminal / ui
src/config.rs        Config 与 ConfigError；SecretString 脱敏包装；配置读取与写入
src/setup.rs         首次配置向导的纯状态机（四字段编辑、校验、保存）
src/model.rs         Idea / IdeaId / IdeaDraft / Status / 排序 / 搜索 / 校验
src/editor.rs        EditBuffer（多行编辑缓冲，包装 tui_textarea::TextArea）
src/feishu/mod.rs    FeishuClient（见 11-feishu-integration）
src/app.rs           AppState / Mode / Action / Effect / AppEvent / update()
src/ui.rs            ratatui 渲染（见 30-tui）
src/terminal.rs      终端 raw mode 守卫、crossterm 事件线程、键位翻译
```

依赖方向（箭头指向被依赖方）：

```text
main ──▶ terminal ──▶ app ──▶ model
  │          │         │
  │          └────▶ ui ┤
  └──────────────▶ feishu ──▶ model
             config ◀── {main, feishu, setup}
              setup ──▶ config
```

- `app` 只依赖 `model`、`config`、`editor`；不依赖 `ratatui`、`crossterm`、`reqwest`。
- `feishu` 依赖 `model`、`config`（校验所需参数）与 `reqwest`，不依赖 `app`/`ui`。
- `ui` 依赖 `app` 的只读状态与 `model`；不修改状态，不做网络 I/O。

## 3. 配置

<a id="config"></a>

### 3.1 配置文件与环境变量

配置与日志目录由 `directories` crate 的 `ProjectDirs::from("", "", "jot-box")` 统一解析（ADR-0002），与当前工作目录无关；应用不手写 `XDG_*` / `HOME` 路径拼接。无法获取用户目录时报 `NoConfigDir`。

| 平台 | 配置路径 | 日志路径 |
| --- | --- | --- |
| Linux | `$XDG_CONFIG_HOME/jot-box/config.toml`（未设置、为空或非绝对路径时 `~/.config/jot-box/config.toml`） | `$XDG_STATE_HOME/jot-box/jot-box.log`（缺省 `~/.local/state/jot-box/jot-box.log`） |
| macOS | `~/Library/Application Support/jot-box/config.toml` | `~/Library/Application Support/jot-box/jot-box.log`（`state_dir` 不可用时回退 `data_local_dir`） |
| Windows | `%APPDATA%\jot-box\config\config.toml` | `%LOCALAPPDATA%\jot-box\data\jot-box.log`（同上回退） |

| TOML 字段 | 对应环境变量（可选覆盖） | 必填 | 说明 |
| --- | --- | --- | --- |
| `app_id` | `FEISHU_APP_ID` | 是 | 飞书自建应用 App ID |
| `app_secret` | `FEISHU_APP_SECRET` | 是 | 飞书自建应用 App Secret（敏感） |
| `bitable_app_token` | `FEISHU_BITABLE_APP_TOKEN` | 是 | 多维表格 `app_token`（URL `/base/<app_token>`；若为 `/wiki/` 链接需先解析出 bitable 的 `app_token`） |
| `bitable_table_id` | `FEISHU_BITABLE_TABLE_ID` | 是 | 数据表 `table_id`（`tbl...`） |
| `log_filter` | `RUST_LOG` | 否 | tracing 过滤表达式，默认 `info` |

```rust
pub struct Config {
    pub feishu: FeishuConfig,
    pub log_filter: String,
}

pub enum ConfigError {
    NoConfigDir,
    Read { path: PathBuf, message: String },
    Parse { path: PathBuf, message: String },
    Missing { path: PathBuf, missing: Vec<&'static str> }, // 列出全部缺失/空的项名，不打印值
    Write { path: PathBuf, message: String },              // 向导写入 config.toml 失败
}
```

- 启动时读取平台配置文件（TOML，`deny_unknown_fields`）；文件不存在视为空配置（允许纯环境变量提供必填项）。
- 进程环境变量优先于配置文件中的对应值（空/纯空白的环境变量不覆盖文件值）；不再读取当前目录或父目录的 `.env`（v0.1 中的 breaking change）。
- 读取上述值并 `trim()`；缺失或为空的值全部收集到 `ConfigError::Missing`，一次性报告并带上配置文件路径。
- 解析错误只输出 TOML 错误的 `message()`（不回显含值的源码片段）；读取错误不回显文件内容。
- `SecretString` 是本地 newtype：内部 `String`，实现 `Debug` 输出 `SecretString("***")`，不实现 `Display`/`Serialize`，不暴露 `as_str()` 给日志。
- `NoConfigDir` / `Read` / `Parse` 等非 `Missing` 配置错误在恢复终端后打印到 stderr，退出码 `2`。
- 首次启动（`ConfigError::Missing`）进入 TUI 配置向导（30-tui § 3.4），由用户填写 4 个必填项：
  - 向导预填配置文件中已有的值（`config::load_setup_values`，缺失或无法解析的文件视为全空）；
  - `config::save_setup_values` 校验四项 `trim` 后非空，否则返回 `ConfigError::Missing`；写入时保留文件中已有的 `log_filter` 字段，目录不存在则递归创建；
  - Unix 下新目录权限 `0700`、配置文件以 `0600` 创建；使用 `tempfile::NamedTempFile` 在同目录创建临时文件，写入并 `sync_all` 后 `persist` 原子替换目标（覆盖已有文件在 Windows 下同样成立，失败自动清理临时文件）；写入失败映射为 `ConfigError::Write`（错误信息不含字段值）；
  - 保存成功后重新 `Config::load()` 并继续正常启动流程；用户在向导中退出返回退出码 `0`，不创建配置文件。

`config.example.toml`（占位符，不含真实凭据；复制到上表对应平台的配置路径并 `chmod 600`（Unix））：

```toml
app_id = "cli_xxxxxxxxxxxxxxxx"
app_secret = "replace-with-your-app-secret"
bitable_app_token = "bascnxxxxxxxxxxxxxxxxxxxx"
bitable_table_id = "tblxxxxxxxxxxxxxx"
# log_filter = "info"
```

### 3.2 日志

- 日志只写入文件：路径由 `config::log_dir()` 给出（`ProjectDirs::state_dir()`，不可用时回退 `data_local_dir()`），见 § 3.1 表格；目录不存在则创建。
- 使用 `tracing_subscriber` + `tracing_appender::rolling::never`；`WorkerGuard` 持有到 `main` 结束。初始化失败时降级为无文件日志，不阻塞 TUI 启动。
- 默认过滤器 `info`，可通过 `RUST_LOG` 调整。
- 严禁写入：`FEISHU_APP_SECRET`、`access_token`、`Authorization` 头、请求/响应 body、灵感正文。
- 日志字段示例：`span!(Level::INFO, "feishu.request", endpoint = "records.search")`；错误记录 `code`、`kind`、`endpoint`、`duration_ms`。

### 3.3 启动流程

```text
main
 1. 检查 stdout 是 TTY；否则 stderr 错误 + exit(1)
 2. TerminalGuard::enter()（raw mode + alternate screen + 隐藏光标）
 3. Config::load()
      ├─ Ok(config) ──▶ 继续
      ├─ Missing { path, .. } ──▶ 同步运行 TUI 首次配置向导（不启动 tokio / 事件线程）
      │                           ├─ Saved ──▶ 清屏、Config::load() 重新加载 ──▶ 继续
      │                           └─ Quit  ──▶ 恢复终端，exit(0)
      └─ 其他 ConfigError ──▶ 恢复终端，stderr 错误 + exit(2)
 4. 初始化文件日志（best effort，使用配置的 log_filter）
 5. 创建 mpsc 通道，启动 crossterm 事件线程
 6. 构造 FeishuClient；AppState::new() 处于 Phase::Starting
 7. 发送初始 Effect::Bootstrap，进入事件循环
 8. 循环结束：drop TerminalGuard 恢复终端；返回退出码 0
```

向导保存后、创建应用 `Terminal` 之前清空屏幕，避免 ratatui 新 `Terminal` 假设屏幕为空而把首帧叠加在向导残留上；向导自身 IO 失败时恢复终端并返回退出码 `1`。

## 4. 状态模型

```rust
pub struct AppState {
    pub phase: Phase,
    pub records: Vec<Idea>,          // 始终按 10-data-model § 5.1 规范顺序
    pub query: String,               // 搜索过滤串（空串=不过滤）
    pub selected: Option<IdeaId>,
    pub mode: Mode,
    pub busy: Option<Busy>,
    pub error: Option<UserError>,    // 最近一次错误横幅
    pub notice: Option<String>,      // 最近一次成功提示（如“已保存”）
    pub last_synced_at: Option<SystemTime>,
    pub pending_select: Option<IdeaId>, // 新建成功后刷新时尝试选中
    pub should_quit: bool,
    pub terminal_size: (u16, u16),
    pub seq: u64,                    // 最近派发 Effect 的单调递增序号（初始 0；结果事件不匹配则丢弃）
}

pub enum Phase {
    Starting,                 // 启动 bootstrap 进行中
    Ready,
    StartupError(UserError),  // 首次 bootstrap 失败，显示整屏错误
}

pub enum Mode {
    Normal,
    Search,                   // 正在编辑搜索栏；query 存在 AppState.query
    Editing(Box<EditState>),   // Box 避免枚举因 TextArea 过大触发 large_enum_variant
    ConfirmDelete { id: IdeaId },
    Help,
}

pub struct EditState {
    pub target: Option<IdeaId>, // None=新建，Some=编辑
    pub original: String,       // 打开编辑器时的正文（新建为空串）
    pub buffer: EditBuffer,     // 多行文本 + 光标 + 滚动，包装 tui_textarea::TextArea<'static>
    pub saving: bool,           // 保存请求进行中，编辑器只读
    pub error: Option<UserError>, // 校验错误或保存失败，显示在弹窗内
    pub confirm_discard: bool,  // true 时在编辑器内显示“放弃未保存修改？”确认
}

pub enum Busy {
    Bootstrap,
    Refresh,
    Create,
    Update,
    Delete,
}

#[derive(Clone, Debug)]
pub struct UserError {
    pub summary: String, // 一句话原因
    pub hint: Option<String>, // 下一步操作提示
}
```

`AppState` 只读辅助方法：

- `visible_ideas(&self) -> Vec<&Idea>`：对 `records` 应用 [10-data-model.md § 5.2](./10-data-model.md#ordering) 的搜索规则（records 已排序，过滤保持顺序）。
- `selected_idea(&self) -> Option<&Idea>`：按 `selected` 在 `records` 中查找（即使搜索隐藏也返回，用于详情；若需求仅展示可见项，UI 使用 `visible_ideas` 对应项——见 30-tui）。
- `is_writing(&self) -> bool`：`matches!(busy, Some(Busy::Create | Busy::Update | Busy::Delete))`。

## 5. Action、Effect 与 Event

```rust
pub enum Action {
    Quit,
    Move(MoveDir),             // Up / Down / PageUp / PageDown / First / Last（Left/Right 仅编辑器使用，列表忽略）
    NewIdea,
    EditSelected,
    CycleStatus,
    TogglePin,
    RequestDelete,
    ConfirmDelete,
    CancelDelete,
    OpenSearch,
    SearchChar(char),
    SearchBackspace,
    SearchSubmit,              // Enter：保留过滤并回到 Normal
    SearchCancel,              // Esc：清空过滤并回到 Normal
    Refresh,
    DismissError,
    OpenHelp,
    CloseHelp,
    EditorInsert(char),
    EditorNewline,
    EditorBackspace,
    EditorDelete,
    EditorMove(MoveDir),       // 支持 Up / Down / Left / Right / PageUp / PageDown / First / Last
    EditorHome,
    EditorEnd,
    EditorSave,                // Ctrl+S
    EditorCancel,              // Esc
    EditorDiscardConfirm(bool),// 在 confirm_discard 状态下：true=放弃，false=继续编辑
}

pub enum Effect {
    Bootstrap,                 // validate_schema + list_ideas
    Refresh,                   // list_ideas
    Create { draft: IdeaDraft },
    UpdateContent { id: IdeaId, draft: IdeaDraft },
    UpdateStatus { id: IdeaId, status: Status },
    UpdatePinned { id: IdeaId, pinned: bool },
    Delete { id: IdeaId },
}

pub enum MutationKind { Create, Update, Delete }

pub enum AppEvent {
    Action(Action),
    InputClosed,               // 事件线程读到 EOF/IO 错误
    Resize { width: u16, height: u16 },
    BootstrapFinished { seq: u64, result: Result<Vec<Idea>, FeishuError> },
    RecordsLoaded { seq: u64, result: Result<Vec<Idea>, FeishuError> },
    MutationFinished { seq: u64, kind: MutationKind, result: Result<MutationOutcome, FeishuError> },
}

pub struct MutationOutcome { pub created_id: Option<IdeaId> }

pub fn update(state: &mut AppState, event: AppEvent) -> Vec<Effect>;
```

`seq` 是单调递增的请求序号：每个 Effect 派发时由编排器取新 `seq` 并在结果事件中带回；与当前 `state.seq` 不匹配的过期结果直接忽略。

## 6. Reducer 行为

### 6.1 通用输入规则

- `AppEvent::Resize` 只更新 `terminal_size`，不产生 Effect。
- `AppEvent::InputClosed` 等价于 `Action::Quit`；若输入线程已关闭且当前没有写请求，reducer 直接设置 `should_quit = true`（避免脏编辑器停在无人可应答的丢弃确认）。
- 当 `mode == Editing` 且 `saving == true`，忽略所有输入。
- 当 `busy` 为 `Some(Create | Update | Delete)`：忽略所有 Action（包括 Quit），不产生 Effect；UI 显示进行中状态。
- 当 `busy` 为 `Some(Bootstrap | Refresh)`：允许 `Quit`（读请求可安全取消）、移动/搜索编辑/帮助等本地操作；**忽略**所有会产生网络写或再次加载的 Action（`NewIdea`、`EditSelected`、`CycleStatus`、`TogglePin`、`RequestDelete`、`Refresh`、`EditorSave`、`ConfirmDelete`）。
- `should_quit == true` 后事件循环立即结束。

### 6.2 启动与刷新

| 事件 | 前置 | 状态变化 | Effect |
| --- | --- | --- | --- |
| 初始 | `Phase::Starting` | `busy = Some(Bootstrap)` | 编排器派发 `Effect::Bootstrap` |
| `BootstrapFinished { result: Ok(ideas) }` | `phase == Starting` | `records = sort(ideas)`；`phase = Ready`；`last_synced_at = now`；`busy = None`；`error = None`；按 10 § 5.3 重算 `selected`（优先第一条可见项） | 无 |
| `BootstrapFinished { result: Err(e) }` | `phase == Starting` | `phase = StartupError(map_error(e))`；`busy = None` | 无 |
| `Action::Refresh`（StartupError 状态） | `busy == None` | `phase = Starting`；`busy = Some(Bootstrap)`；`error = None` | `Bootstrap` |
| `Action::Refresh`（Ready 状态） | `busy == None` | `busy = Some(Refresh)`；`notice = None` | `Refresh` |
| `RecordsLoaded { result: Ok(ideas) }` | 匹配 seq | `records = sort(ideas)`；`last_synced_at = now`；`busy = None`；`error = None`；若 `pending_select` 可见则选中它并清空，否则按 10 § 5.3 保持选择 | 无 |
| `RecordsLoaded { result: Err(e) }` | 匹配 seq | `busy = None`；`error = Some(map_error(e))`；`records` 保持不变 | 无 |

- 刷新成功后，`query` 保留并重新应用过滤。
- 启动失败的错误屏显示 `phase` 里的 `UserError`；只响应 `r`（重新 Bootstrapping）与 `q`/Ctrl+C。

### 6.3 普通模式

| Action | 前置 | 状态变化 | Effect |
| --- | --- | --- | --- |
| `Move(dir)` | `mode == Normal`，可见列表非空 | 按 `MoveDir` 移动选中项；`selected` 更新为可见项 ID；空列表无操作 | 无 |
| `NewIdea` | Normal，`busy == None` | `mode = Editing(EditState { target: None, original: "", buffer: 空, ... })` | 无 |
| `EditSelected` | Normal，有选中项，`busy == None` | `mode = Editing { target: Some(id), original: content, buffer 预填 original }` | 无 |
| `CycleStatus` | Normal，有选中项，`busy == None` | `busy = Some(Update)`；`notice = None` | `UpdateStatus { id, status: status.next() }` |
| `TogglePin` | Normal，有选中项，`busy == None` | `busy = Some(Update)`；`notice = None` | `UpdatePinned { id, pinned: !pinned }` |
| `RequestDelete` | Normal，有选中项，`busy == None` | `mode = ConfirmDelete { id }` | 无 |
| `Refresh` | Normal，`busy == None` | 见 6.2 | `Refresh` |
| `OpenSearch` | Normal，`busy` 非写 | `mode = Search`（保留现有 `query` 供继续修改） | 无 |
| `OpenHelp` | Normal | `mode = Help` | 无 |
| `DismissError` | Normal，`error.is_some()` | `error = None`；否则若 `query` 非空则清空 `query` 并按 10 § 5.3 重算 `selected` | 无 |
| `Quit` | Normal，`!is_writing()` | `should_quit = true` | 无 |

### 6.4 搜索模式

| Action | 状态变化 | Effect |
| --- | --- | --- |
| `SearchChar(c)` | `query.push(c)`；按 10 § 5.3 重算 `selected`（保持在可见集合内） | 无 |
| `SearchBackspace` | `query.pop()`；重算 `selected` | 无 |
| `SearchSubmit` | `mode = Normal`，保留 `query` | 无 |
| `SearchCancel` | `query.clear()`；重算 `selected`；`mode = Normal` | 无 |
| `Quit` | `should_quit = true`（仅 `!is_writing()`） | 无 |
| 其他（`Move`/`NewIdea` 等） | 忽略 | 无 |

搜索实时更新可见列表；不触发网络请求。

### 6.5 编辑器模式

`EditBuffer` 提供 `text() -> String`、`is_dirty(original) -> bool`（比较 `text()` 与 `original`）。`EditorInsert`/`EditorNewline`/`EditorBackspace`/`EditorDelete`/`EditorMove`/`EditorHome`/`EditorEnd` 在 `saving == false && confirm_discard == false` 时委托给 `EditBuffer`。

| Action | 前置 | 状态变化 | Effect |
| --- | --- | --- | --- |
| `EditorSave` | `saving == false`，`confirm_discard == false` | 对 `buffer.text()` 调用 `IdeaDraft::new`：<br>• 失败：`edit.error = Some(UserError::from(DraftError))`，保持编辑；<br>• 成功且 `target == None`：`saving = true`、`busy = Some(Create)`、`edit.error = None`；<br>• 成功且 `target == Some(id)`：若内容与原 `original` 相同则直接视为取消（`mode = Normal`）；否则 `saving = true`、`busy = Some(Update)`、`edit.error = None` | `Create { draft }` 或 `UpdateContent { id, draft }` |
| `EditorCancel` | `saving == false` | 若 `buffer.is_dirty(original) && !buffer.text().trim().is_empty()` → `confirm_discard = true`；否则 `mode = Normal` | 无 |
| `EditorDiscardConfirm(true)` | `confirm_discard == true` | `mode = Normal` | 无 |
| `EditorDiscardConfirm(false)` | `confirm_discard == true` | `confirm_discard = false`（继续编辑） | 无 |
| `Quit`（Ctrl+C / q 不会在编辑器产生 Quit；若收到） | `saving == false` | 同 `EditorCancel`（需要确认丢弃，不直接退出） | 无 |

保存进行中 `saving == true`：所有输入忽略；`Quit` 也被忽略。

### 6.6 删除确认模式

| Action | 状态变化 | Effect |
| --- | --- | --- |
| `ConfirmDelete` | `mode = Normal`（先关闭弹窗）；`busy = Some(Delete)`；`notice = None` | `Delete { id }` |
| `CancelDelete` / `DismissError`(Esc) | `mode = Normal` | 无 |
| `Quit` | `should_quit = true`（仅 `!is_writing()`） | 无 |
| 其他 | 忽略 | 无 |

### 6.7 帮助模式

| Action | 状态变化 |
| --- | --- |
| `CloseHelp` / `DismissError`(Esc) / `OpenHelp`(?) | `mode = Normal` |
| `Quit` | `should_quit = true`（仅 `!is_writing()`） |
| 其他 | 忽略 |

### 6.8 写操作结果

`AppEvent::MutationFinished { kind, result, .. }`：

- `result = Ok(outcome)`：
  - `Delete`：`mode = Normal`（若尚未关闭）；`notice = Some("已删除")`；
  - `Create`：若仍在编辑器则 `mode = Normal`；`pending_select = outcome.created_id`；`notice = Some("已保存")`；
  - `Update`：若仍在编辑器则 `mode = Normal`；`notice = Some("已保存")`；
  - 统一：`busy = Some(Refresh)`；`error = None`；产出 `Effect::Refresh`。
- `result = Err(e)`：
  - `busy = None`；`error = Some(map_error(e))`；
  - 若 `mode == Editing(edit)` 且 `kind` 为 Create/Update：保持编辑器、`edit.saving = false`、`edit.error = Some(map_error(e))`，**正文/光标原样保留**；
  - 若 `mode == ConfirmDelete` 且 `kind == Delete`：`mode = Normal`（错误显示在横幅）；
  - `records` 不发生本地变更。
- 新建请求若因超时/传输错误失败，结果可能未知：`map_error` 的 hint 为「保存结果未知，请按 Esc 返回后刷新确认是否已保存」；不自动重试。

## 7. 异步编排器

`main` 中运行 `tokio::runtime::Builder::new_current_thread().enable_all()` 或 `#[tokio::main(flavor = "current_thread")]`：

```text
┌───────────────── main task（拥有 AppState） ─────────────────┐
│ loop:                                                         │
│   1. ui::render(&state, &mut terminal)                        │
│   2. event = rx.recv().await                                  │
│   3. effects = app::update(&mut state, event)                 │
│   4. for effect in effects:                                   │
│        seq += 1; state.seq = seq                              │
│        tokio::spawn(run_effect(client.clone(), effect, seq, tx.clone())) │
│   5. if state.should_quit { break }                           │
└───────────────────────────────────────────────────────────────┘
        ▲   ▲                                      │
        │   └──── AppEvent::MutationFinished/… ◀───┘ spawned task
        └──────── InputEvent（Key/Resize/Closed）◀── crossterm 事件线程
```

- crossterm 事件线程是一个普通 `std::thread`，循环调用 `crossterm::event::read()`，把原始输入作为 `InputEvent`（见 [30-tui.md § 2.1](./30-tui.md)）发给主任务；读取出错或 EOF 时发送 `InputEvent::Closed` 并结束线程。主任务把 `Key` 通过 `terminal::translate_key(&state, key)` 翻译为 `Action` 后构造 `AppEvent::Action`，把 `Resize`/`Closed` 转换为 `AppEvent::Resize`/`AppEvent::InputClosed`，再交给 `update`。
- `run_effect` 在 `tokio::spawn` 的任务里调用 `FeishuClient`，完成后发送对应的事件（`AppEvent::BootstrapFinished` / `RecordsLoaded` / `MutationFinished`）；任务不直接修改 `AppState`。
- 写请求进行中禁止退出：主循环只有收到 reducer 设置的 `should_quit` 才退出；reducer 在 `is_writing()` 时忽略 `Quit`。
- 读请求在途时退出：主循环 break 后 drop runtime 会取消任务；`reqwest` 请求 drop 即取消。
- 同一时间最多一个网络操作（由 `busy` 保证），避免飞书多维表格并发写冲突（`1254291`）。

## 8. 用户错误映射

`FeishuError → UserError` 规则（`summary` 不含任何凭据/token/正文）：

| 错误 | summary | hint |
| --- | --- | --- |
| `Auth` | `飞书鉴权失败（code=…）：…` | 检查 `FEISHU_APP_ID` / `FEISHU_APP_SECRET`，确认应用已发布并对当前租户启用 |
| `Api { code: 1254302 \| 1254305 \| 1254301, .. }` | `飞书应用缺少多维表格权限` | 确认 `bitable:app` 已生效且应用可访问该多维表格（所有者或协作者；手动配置时在开发者后台开通权限并添加应用为协作者） |
| `Api { code: 1254041 \| 1254004, .. }` | `找不到数据表` | 检查 `FEISHU_BITABLE_TABLE_ID` |
| `Api { code: 1254003, .. }` | `找不到多维表格` | 检查 `FEISHU_BITABLE_APP_TOKEN` |
| `Api { code: 1254045, .. }` | `表格缺少字段或字段名不匹配` | 按规格创建 `正文`/`时间`/`状态`/`置顶` 字段 |
| `Api { code: 1254290, .. }` | `飞书接口限流` | 稍候按 `r` 重试 |
| `Api { code: 1254291, .. }` | `飞书写入冲突` | 稍候按 `r` 刷新后重试，避免连续快速写入 |
| `Api { code: 1255040 \| 1254607, .. }` | `飞书服务暂时未就绪` | 稍候按 `r` 重试 |
| `Schema { problems }` | `表格结构不符合要求：<逐条问题>` | 按提示修复飞书表结构后按 `r` 重试 |
| `Timeout` | `请求飞书超时` | 按 `r` 重试；写操作先刷新确认结果 |
| `Transport` | `网络错误：…` | 检查网络后按 `r` 重试 |
| `Decode` | `飞书响应格式异常：…` | 按 `r` 重试；持续失败时查看日志 |
| 其他 `Api` | `飞书接口错误（code=…）：…` | 按 `r` 重试或查看日志 |

- 写操作（Create/Update/Delete）的错误 hint 统一补充「写操作不会自动重试」；新建超时额外提示结果未知。
- `DraftError` 映射：`Empty` → `正文不能为空`（无 hint）；`TooLong` → 错误文本自身（hint：精简后重试）。

## 9. 交叉引用

- ← Depends on: [00-prd.md](./00-prd.md)、[10-data-model.md](./10-data-model.md)、[11-feishu-integration.md](./11-feishu-integration.md)
- → Consumed by: [30-tui.md](./30-tui.md)
- ↔ Security: [70-security.md](./70-security.md) · Testing: [72-testing-strategy.md](./72-testing-strategy.md) · Decisions: [99-key-decisions.md](./99-key-decisions.md)