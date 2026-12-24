# Key Decisions

每个决策都是永久的；用新的 D-id 取代，而不是就地修改。

## D1 — 飞书多维表格是唯一数据源，不做本地持久化或同步引擎

- **Context**: TUI 在电脑端、飞书 App 在手机端都需要读写灵感。
- **Alternatives considered**: 本地 SQLite + 与飞书双向同步（冲突合并、后台进程复杂）；飞书文档（编辑自由但结构化检索/改字段难）；飞书机器人私聊消息（输入快但难整理与检索）。
- **Decision**: 所有读写直接走飞书多维表格 API，TUI 只在内存保存当前快照，每次启动/刷新从飞书全量拉取。
- **Why**: 用户明确接受全走飞书；单数据源消除冲突合并和同步状态，手机上可直接用飞书原生表格/表单。
- **Pinned by**: [00-prd.md](./00-prd.md) § 2–4、[12-app-core.md](./12-app-core.md) § 6–7、[90-roadmap.md](./90-roadmap.md) M0
- **Date**: 2026-12-22

## D2 — 使用个人自建应用 + tenant_access_token（应用身份），并采用新版 OAuth token 接口

- **Context**: 本地 CLI/TUI 需要无交互地访问用户的多维表格。
- **Alternatives considered**: user_access_token OAuth 登录（需要浏览器/回调与刷新，体验重）；调用 lark-cli 子进程（依赖外部 CLI 安装与登录态）；旧 `/auth/v3/tenant_access_token/internal`（旧文档接口，2026-10 官方已给出新 OAuth 接口）。
- **Decision**: 自建应用获取 `tenant_access_token`，请求 `POST https://accounts.feishu.cn/oauth/v3/token`（`grant_type=client_credentials`），按 `expires_in` 缓存并提前刷新；应用被加为目标 Base 的协作者。
- **Why**: 无交互、无浏览器依赖，最符合个人终端工具；新接口是当前官方文档推荐。风险由 Phase 0 live spike 兜底。
- **Pinned by**: [11-feishu-integration.md](./11-feishu-integration.md) § 3.1、[survey-feishu-bitable-api.md](../research/survey-feishu-bitable-api.md)
- **Date**: 2026-12-22

## D3 — 表结构契约：`正文`(1) / `时间`(1001) / `状态`(3) / `置顶`(7)

- **Context**: 用户要求正文、时间、状态（只记录/开工中/已完结）、置顶；手机端需要在普通表格里也能轻松填。
- **Alternatives considered**: 用日期字段 `5` 手工填时间（手机表单需要额外输入）；用文本模拟状态/置顶（丢失选项与复选框语义）；用额外标签/多选字段（超出 V1 需求）。
- **Decision**: 固定四个中文段名与类型；时间用创建时间字段自动生成；状态用三选项单选；置顶用复选框；TUI 启动时校验字段存在与类型，不自动改表。
- **Why**: 手机端零配置录入，自动时间无时区/漏填问题；校验可以提前给出可操作错误而不是写坏数据。
- **Pinned by**: [10-data-model.md](./10-data-model.md) § 3–4、[11-feishu-integration.md](./11-feishu-integration.md) § 3.4
- **Date**: 2026-12-22

## D4 — 全量分页拉取，客户端内存中排序与搜索

- **Context**: 个人灵感表规模通常在几十到几百条，最多接近飞书单表 2 万条上限。
- **Alternatives considered**: 使用 `records/search` 的服务端 `filter`/`sort`（筛选语法与中文子串匹配受限、会忽略视图、排序组合复杂）；分页增量缓存（引入本地状态与一致性维护）。
- **Decision**: 每次加载用 `records/search` 按 `page_size=500` 拉完所有页，内存排序（置顶优先、时间降序、ID tie-break）与搜索（大小写不敏感子串）。
- **Why**: 行为确定、易测试、与手机端修改保持一致；个人数据量下延迟可接受。
- **Pinned by**: [10-data-model.md](./10-data-model.md) § 5、[11-feishu-integration.md](./11-feishu-integration.md) § 4.1
- **Date**: 2026-12-22

## D5 — 写操作成功后全量刷新，不做乐观本地更新

- **Context**: 写入后列表需要反映飞书最新状态（包括手机端可能同时做的修改）。
- **Alternatives considered**: 用接口返回值直接改本地快照（需要处理手机端并发变化与创建时间/排序字段）；写后立即本地插入（可能与服务端规范化不一致）。
- **Decision**: 每次写成功 → 设置本地 notice → 自动发起一次 `list_ideas` 刷新；写失败不改本地 `records`；编辑器保存失败保留正文。
- **Why**: 飞书是唯一事实来源，刷新保证画面与服务端一致；个人规模下多一次请求可接受，且移除了复杂的本地合并逻辑。
- **Pinned by**: [12-app-core.md](./12-app-core.md) § 6.8、[11-feishu-integration.md](./11-feishu-integration.md) § 4.3
- **Date**: 2026-12-22

## D6 — TUI 技术栈：ratatui + crossterm + tokio + reqwest(rustls) + tui-textarea

- **Context**: 用户在澄清阶段确认接受 `ratatui + crossterm + reqwest`。
- **Alternatives considered**: 同步阻塞 HTTP（ureq/reqwest blocking，需要额外线程且与事件循环协作麻烦）； cursive 等其他 TUI 框架；依赖 OpenSSL 的 reqwest 默认 TLS（部署环境依赖更重）。
- **Decision**: `ratatui` 渲染、`crossterm` 终端与事件、`tokio` 单线程运行时 + spawn 网络任务、`reqwest` 开启 rustls、`tui-textarea` 提供多行编辑缓冲、`jiff` 做本地时间格式化（2026-12-23 由 `chrono` 替换，见 [ADR-0001](../adr/0001-replace-chrono-with-jiff.md)）。
- **Why**: 生态成熟、测试友好（ratatui TestBackend）；rustls 避免系统 OpenSSL 依赖。
- **Pinned by**: [12-app-core.md](./12-app-core.md) § 2、[30-tui.md](./30-tui.md) § 1–4
- **Date**: 2026-12-22

## D7 — 单在途网络操作 + 纯 reducer/effect 分层

- **Context**: 飞书多维表格并发读写会返回 `1254291 Write conflict`；TUI 状态繁多（Normal/Search/Editing/ConfirmDelete/Help）。
- **Alternatives considered**: 允许多个并发请求并各自更新状态（需要请求版本/乱序处理、容易并发写冲突）；在 UI 回调里直接 await 网络（阻塞输入渲染）。
- **Decision**: `AppState.busy` 保证同一时刻只有一个网络操作；写成功后由 reducer 产出 Refresh 作为下一个操作；`update(state, event) -> Vec<Effect>` 是纯函数，`main` 中的编排器负责 spawn Effect。
- **Why**: 避免写冲突；状态机可脱离终端做单元测试；UI 在等待网络时仍能响应移动/搜索。
- **Pinned by**: [12-app-core.md](./12-app-core.md) § 5–7、[72-testing-strategy.md](./72-testing-strategy.md) § 3.3
- **Date**: 2026-12-22

## D8 — 读请求最多重试一次，写请求不因网络/限流错误重试

- **Context**: 外部 HTTP 调用需要超时与重试边界（AGENTS.md），但新增记录不幂等。
- **Alternatives considered**: 所有请求统一自动重试（超时后重试新增会产生重复灵感）；完全不重试（读请求遇到瞬时抖动体验差）。
- **Decision**: 读请求对传输错误/超时/429/5xx/`1254290`/`1254291`/`1255040`/`1254607` 等待 300ms 重试一次；写请求不重试。两者都在 token 失效（`99991663`/`99991661`）时刷新 token 重试一次（发生在鉴权阶段，可安全重试）。
- **Why**: 兼顾读的可用性与写的不重复；超时写失败由 UI 提示刷新确认结果。
- **Pinned by**: [11-feishu-integration.md](./11-feishu-integration.md) § 3.3、[12-app-core.md](./12-app-core.md) § 8
- **Date**: 2026-12-22

## D9 — tracing 日志只写文件，不写 stdout/stderr

- **Context**: TUI 占用 alternate screen 与 raw mode，标准输出的日志会破坏画面。
- **Alternatives considered**: 不记录日志（排障困难）；写 stderr 并暂停 TUI（破坏交互）；写系统日志（额外平台依赖）。
- **Decision**: `tracing` + `tracing_appender` 写入 `ProjectDirs::state_dir()` 下的 `jot-box.log`（Linux 为 `$XDG_STATE_HOME/jot-box`，缺省 `~/.local/state/...`；macOS/Windows 回退 `data_local_dir()`，见 ADR-0002），初始化失败则无文件日志继续运行；日志字段仅元数据，不含凭据与正文。
- **Why**: 可排障且不干扰 TUI；路径符合各平台习惯。
- **Pinned by**: [12-app-core.md](./12-app-core.md) § 3.2、[70-security.md](./70-security.md) § 1–4
- **Date**: 2026-12-22

## D10 — 状态/置顶读取宽容归一，写入始终写规范值

- **Context**: 手机端表单可能不填状态，或用户手输未知选项；TUI 不应因此崩溃。
- **Alternatives considered**: 严格拒绝未知值并报错（一条坏数据阻塞整表）；原样显示未知状态（状态循环逻辑复杂）。
- **Decision**: 读取时未知/空状态归一为 `只记录`，非 bool 置顶归为 `false` 并 warn；写入只发三个规范状态与 bool。
- **Why**: 保证手机端随手录入可用，同时下一次编辑会写回规范值。
- **Pinned by**: [10-data-model.md](./10-data-model.md) § 3–4、[11-feishu-integration.md](./11-feishu-integration.md) § 4.2
- **Date**: 2026-12-22

## D11 — 文本编辑使用独立 EditBuffer，取消脏编辑需要确认

- **Context**: 灵感正文可能多行；误按 Esc 或 Ctrl+C 不应丢失输入。
- **Alternatives considered**: 单行输入（允许，但无法记录多行想法）；Esc 直接丢弃（容易误触丢失）；外部 $EDITOR 编辑（体验割裂、需离开 TUI）。
- **Decision**: 使用 `tui_textarea` 包装为 `EditBuffer` 由 AppState 持有；Esc/Ctrl+C 在正文非空且与原内容不同时进入丢弃确认（y 放弃 / n 继续编辑）；保存失败保持编辑器和正文。
- **Why**: 在 TUI 内支持多行输入同时防止误丢内容。
- **Pinned by**: [12-app-core.md](./12-app-core.md) § 6.5、[30-tui.md](./30-tui.md) § 4、§ 6.4
- **Date**: 2026-12-22
## D12 — Phase 0 优先用官方一键注册预填权限，并由应用自动准备表格

- **Context**: 手动在开发者后台创建自建应用、逐项开权限、发布/等审核、建表、加协作者步骤多，用户希望尽量只需点链接同意。
- **Alternatives considered**: 全程手动配置（可靠但步骤多）；在应用运行时内嵌浏览器 OAuth（与个人 TUI 无交互定位冲突）；把注册脚本写入生产代码（增加 runtime 依赖与安全面）。
- **Decision**: Phase 0 用一次性脚本调用 `lark-oapi` 的 `register_app`（Device Authorization Grant，RFC 8628），预填应用名称/描述、`addons.preset=false`、`addons.scopes.tenant=["bitable:app"]`、`create_only=true`；用户打开链接/扫码确认后获得 App ID/Secret 与 `user_info`（含 `open_id`），再由应用身份创建 Base/字段并共享给用户（或转移所有者并保留应用访问）。若租户审核/接口行为不符合，回退手动创建应用与表格。脚本不属于生产代码。
- **Why**: 把飞书侧配置压缩为一次链接确认；`bitable:app` 已覆盖建表、字段、记录与所有者转移所需能力（共享协作者权限在 Phase 0 实测，不足则用转移所有者或手动加协作者），权限不扩大。注册/建表行为由 Phase 0 live spike 验证。
- **Pinned by**: [survey-feishu-bitable-api.md](../research/survey-feishu-bitable-api.md) § 6、[91-impl-plan.md](./91-impl-plan.md) Phase 0、[70-security.md](./70-security.md) § 3
- **Date**: 2026-12-22

## D13 — 平台目录由 directories::ProjectDirs 统一解析

- **Context**: 手写 `XDG_CONFIG_HOME` / `XDG_STATE_HOME` / `HOME` 回退只适用于 Unix；原生 Windows 上配置目录解析失败、日志静默失效。
- **Alternatives considered**: 继续手写各平台分支（重复平台规则、易漏 XDG 边界）；使用 `dirs`（仍需自行拼子目录与回退）；只支持 Unix（Windows 原生不可用）。
- **Decision**: 引入 `directories` crate，`ProjectDirs::from("", "", "jot-box")` 统一提供配置目录与状态/本地数据目录；`src/config.rs` 暴露 `config_path()` / `log_dir()`，业务代码不直接拼 XDG/HOME 路径（见 [ADR-0002](../adr/0002-platform-directories.md)）。
- **Why**: 单一来源、跨平台一致；Linux 现有路径保持不变，Windows/macOS 首次可用。
- **Pinned by**: [12-app-core.md](./12-app-core.md) § 3.1–3.2、[70-security.md](./70-security.md)、[README.md](../../README.md)
- **Date**: 2026-12-23
