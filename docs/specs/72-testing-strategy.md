# 72-testing-strategy: 测试策略

Status: stable · Owner: jot-box · Depends on: [10-data-model.md](./10-data-model.md)、[11-feishu-integration.md](./11-feishu-integration.md)、[12-app-core.md](./12-app-core.md)、[30-tui.md](./30-tui.md)

## 1. 原则

- CI 与本地 `make verify` 不依赖真实飞书凭据，不访问公网；所有 HTTP 交互使用本地 mock server。
- 真实飞书验证只在 Phase 0 live spike 与模块 Demo 中人工执行，结果记录到 `docs/research/` 或 `docs/delivery/`。
- 行为测试优先于覆盖率数字；每个公共接口至少覆盖正常路径与一个错误路径。
- 测试中不得出现真实 App Secret、token 或真实灵感内容；fixture 使用假数据（`recTEST...`、`cli_test`）。

## 2. 测试分层

```text
┌────────────────────────────────────────────────────────────┐
│ 人工 Demo / Phase 0 live spike（真实飞书表，仅本地执行）     │
├────────────────────────────────────────────────────────────┤
│ UI 渲染测试（ratatui TestBackend，无真实终端）               │
├────────────────────────────────────────────────────────────┤
│ 组件/集成测试（FeishuClient + 本地 mock HTTP 服务）          │
├────────────────────────────────────────────────────────────┤
│ 单元测试（model / config / editor / app reducer / 键位映射） │
└────────────────────────────────────────────────────────────┘
```

## 3. 单元测试

### 3.1 `model`（10-data-model）

- `IdeaDraft::new`：普通文本 trim 保留内部换行；全空白 → `Empty`；恰好 100,000 字符通过；100,001 字符（含多字节 Unicode 按字符计数）→ `TooLong`。
- `Status`：`label`/`parse` 三个规范值、`None`/空串/未知值 → `Todo`；`next()` 循环顺序。
- 字段归一化（可由 `feishu::parse` 暴露纯函数或 `model` 提供）：文本数组拼接多项、文本返回 string、缺字段默认值、时间回退 `created_time`、置顶非 bool 降级 false。
- 排序：置顶优先、时间降序、同时间按 ID 升序、未知时间 0 排最后。
- 搜索：大小写不敏感子串、多行正文匹配、空/空白查询返回全部、无匹配为空、保持规范顺序。
- 选择保持：刷新后原选中仍在则保持；被过滤/删除后 clamp；空列表 `None`。

### 3.2 `config`

- 全部配置项缺失 → `Missing` 列出 4 个项名并带配置文件路径；部分缺失只列缺失项。
- 值带首尾空白被 trim；空字符串视为缺失；未知字段 / 非法 TOML → `Parse` 且不泄露值。
- 环境变量优先于配置文件（使用临时文件测试），空/纯空白环境变量不覆盖文件值；配置/日志路径从 `ProjectDirs` 派生（不手写 XDG/HOME 分支）；`SecretString` 的 `Debug` 不含明文。
- 首次配置写入：`save_setup_values` / `load_setup_values` 往返保留 `log_filter`、文件权限 `0600`、无临时文件残留；目录不存在自动创建；缺项或写入失败返回错误且不含字段值；缺失或损坏的配置文件预填为空。

### 3.2.1 `setup` 与向导键位

- `SetupState::apply`：字符插入（忽略控制字符、单字段 512 上限）、退格、清空、前后字段环绕、`Enter` 非末项进入下一项 / 末项保存、`Ctrl+S` 保存；缺项时显示缺失字段标签且编辑后清错；写失败错误不含 secret；`Quit` 不写入；`App Secret` 掩码为等长 `*`。
- `translate_setup_key(KeyEvent)` 覆盖 30 § 6.7：字符/空格、Backspace、Tab/↓/Enter、Shift+Tab/↑、Ctrl+S、Ctrl+U、Esc/Ctrl+C，以及 Alt/未知 Ctrl 忽略。

### 3.3 `app` reducer（12-app-core）

用纯函数直接构造 `AppState` / `AppEvent` 断言状态与返回的 `Effect`，不启动运行时：

- 初始 → `BootstrapFinished Ok` 进入 `Ready`、排序、选中第一条、`busy=None`；`Err` 进入 `StartupError`。
- `On StartupError` 的 `Refresh` 重新进入 `Starting` 并产生 `Bootstrap`。
- 刷新成功保留 `query` 和选中；刷新失败保留旧 `records` 并设置 `error`。
- 写操作守卫：`busy` 为 Create/Update/Delete 时所有 Action 被忽略；`busy` 为 Refresh 时写操作与再次 Refresh 被忽略，Quit 生效。
- 状态循环/置顶：产生正确 Effect 并设置 busy；无选中项时不产生 Effect。
- 编辑器：空正文/超长校验错误保留编辑器；`EditorCancel` 脏内容进入 `confirm_discard`，干净内容直接关闭；`EditorDiscardConfirm(false)` 返回编辑；保存成功关闭编辑器并产生 Refresh；保存失败回到可编辑且正文保留；内容未变保存视为取消。
- 新建成功：`pending_select` 设置为新 ID，Refresh 成功后选中该记录。
- 删除确认：`ConfirmDelete` 产生 Delete 并关闭弹窗；失败显示 error 并回 Normal。
- 过期 `seq` 的结果被忽略。
- `map_error` 对每个错误码分类返回预期 summary/hint，且不泄露 secret。

### 3.4 `editor` 与键位翻译

- `EditBuffer` 基础编辑操作与 `is_dirty`。
- `translate_key(&state, KeyEvent)` 覆盖 30 § 6 每个模式的键位表（包括 `q` 在编辑器中作为字符输入、Ctrl+C 行为、尺寸过小仅 Quit、启动错误屏仅 r/q）。
- 可通过把 crossterm `KeyEvent` 构造器封装在测试 helper 中直接测纯函数。

## 4. FeishuClient 集成测试（本地 mock HTTP）

测试 dev-dependencies 使用 `wiremock`（或等价本地 mock HTTP crate）；`FeishuConfig` 的 `api_base`/`auth_url` 指向 mock 服务。每个测试使用独立 mock server。

覆盖点：

1. **鉴权**：form body 包含 `grant_type=client_credentials&client_id=...&client_secret=...`；`access_token` 与 `expires_in` 正确解析；第二次业务请求复用缓存 token，不再调用 token 接口；临近过期（通过可注入时钟或短 `expires_in`）会刷新；并发调用只触发一次 token 请求。
2. **token 失效重试**：业务接口返回 `code=99991663` → 刷新 token 并重试一次；重试仍失败则返回错误（不发生第二次重试）。
3. **schema 校验**：读取分页字段；全部匹配通过；缺字段/类型不符返回 `Schema { problems }` 并包含字段名与期望/实际类型；分页超过一页正确拼接。
4. **列记录**：`POST .../records/search?page_size=500`，body 含 `automatic_fields: true`；两页分页由 `page_token` 串联；`has_more=true` 但缺 `page_token` 返回 `Decode`；解析文本数组/字符串、状态、置顶、时间回退 `created_time`；缺失字段默认值。
5. **写接口**：create 请求 `POST .../records` body 仅包含 `正文`、`状态:"只记录"`、`置顶:false`；update content/status/pinned 分别为 `PUT .../records/{id}` 且 body 只含对应字段；delete 为 `DELETE .../records/{id}`；返回 `record_id` 缺失时 `Decode`。
6. **重试策略**：读请求遇到超时/500/`1254290` 重试一次（只重试一次）；写请求遇到同样错误**只发送一次请求**；业务码 1254302/1254041 等映射为 `Api` 且不重试。
7. **错误映射**：HTTP 非 2xx、非法 JSON、非零 `code`、`reqwest` 超时分别映射到 `Api`/`Decode`/`Timeout`/`Transport`。
8. **凭据安全**：测试断言 `Debug` 输出与错误 `Display` 不包含 secret、token 或正文内容。

## 5. UI 渲染测试

使用 ratatui `TestBackend::new(width, height)` 渲染 `ui::render(&state, &mut terminal)` 后用 buffer 内容断言（`Buffer::content` / 行文本 helper）：

- Normal：顶栏条数与同步时间、列表置顶符号/状态标签/时间格式、选中高亮样式、详情正文换行与元信息、空列表提示、搜索过滤条与无结果提示。
- 错误横幅、`StartupError` 错误屏包含 summary/hint/环境变量名；`Starting` 加载屏。
- 首次配置向导（`ui::render_setup`）：标题、四个字段标签、保存路径、`App Secret` 掩码且不出现明文、当前字段光标位置、错误行、键位提示；64x16 下完整可用且超长值尾部窗口加 `…`；`NO_COLOR` 无颜色只保留修饰符；小于最小尺寸显示尺寸提示。
- 弹窗：新建/编辑编辑器标题与提示、字符计数、`saving` 状态提示、`confirm_discard` 提示、删除确认、帮助。
- 终端过小（如 40x10）渲染尺寸提示且不 panic。
- `NO_COLOR` 设置时输出样式不含颜色 patch（或只含修饰符）。
- 长正文/超长单行截断带 `…`。

## 6. 真实环境验证（人工 / Phase 0 / Demo）

前置：完成飞书自建应用与 `bitable:app` 权限（Phase 0 优先一键注册预填，失败则手动配置）、Base 表结构就绪且应用可访问，并把凭据写入平台配置路径（Linux：`$XDG_CONFIG_HOME/jot-box/config.toml`，缺省 `~/.config/jot-box/config.toml`；Unix 权限 600；其余平台见 12 §3.1）。

### 6.1 Phase 0 live spike（不写生产代码）

按 [survey-feishu-bitable-api.md](../research/survey-feishu-bitable-api.md) 用 curl 验证 token、列字段、查询记录、新增、更新、删除，并把实际请求/响应（脱敏）追加到研究备忘或新建 `docs/research/spike-feishu-bitable-live.md`。

### 6.2 M0 / MOD-001 Demo 清单

1. 启动 `jot-box`，主界面出现并显示飞书表中已有记录（或空状态）。
2. 按 `n` 输入多行正文，`Ctrl+S` 保存；终端提示已保存，飞书多维表格出现新记录，时间自动填充、状态为 `只记录`、置顶未勾选。
3. 在飞书/手机端新增一条记录；回到 TUI 按 `r`，列表出现该记录。
4. 停掉网络或填错凭据重启：出现可读错误屏，不崩溃、不残留 raw mode（终端提示符正常）。
5. 保存时制造失败（如 mock/断网）：编辑器保留已输入正文并显示错误。

### 6.3 M1 / MOD-002 Demo 清单

1. 编辑正文保存后飞书同步更新。
2. 按 `s` 循环状态：只记录 → 开工中 → 已完结 → 只记录，飞书同步变化。
3. 按 `p` 切换置顶，列表置顶项排到最前，飞书复选框同步。
4. 按 `d` 取消不删除；确认删除后 TUI 与飞书都消失。
5. `/` 输入关键字实时过滤，Enter 保留，Esc 清空；刷新后过滤保留。
6. `?` 帮助弹窗；Esc 关闭；退出后终端恢复正常。

## 7. 质量门禁

- 代码改动运行 `make verify`（check + fmt-check + lint + test + build）。
- 依赖/锁文件改动运行 `make security`（若本地已安装 cargo-audit/cargo-deny；否则在 PR/CI 说明）。
- 只改文档：检查 Markdown 链接与索引，不运行构建。

## 8. 交叉引用

- ← Depends on: [10-data-model.md](./10-data-model.md)、[11-feishu-integration.md](./11-feishu-integration.md)、[12-app-core.md](./12-app-core.md)、[30-tui.md](./30-tui.md)
- ↔ Roadmap: [90-roadmap.md](./90-roadmap.md) · Impl plan: [91-impl-plan.md](./91-impl-plan.md)