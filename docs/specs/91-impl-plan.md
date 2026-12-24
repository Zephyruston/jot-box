# Implementation Plan — 按依赖排序的构建计划

Status: stable · Owner: jot-box · Last updated: 2026-12-22

## 0. Readiness assessment

**已就绪**：

- 需求已与用户确认：TUI + 手机飞书双向读写同一份飞书多维表格；字段为正文、时间、状态（只记录/开工中/已完结）、置顶；支持搜索；不走本地存储。
- 规格集 `00`、`10`、`11`、`12`、`30`、`70`、`72`、`90`、`99` 已写完（待用户确认）。
- 飞书 API 已做官方文档调研：[survey-feishu-bitable-api.md](../research/survey-feishu-bitable-api.md)。

**Phase 0 已完成（2026-12-22，证据见 [spike-feishu-bitable-live.md](../research/spike-feishu-bitable-live.md)）**：

1. 用户通过官方一键注册完成自建应用确认，`bitable:app` 生效；脚本自动创建多维表格「灵感记录」、数据表「灵感记录」及 `正文`/`时间`/`状态`/`置顶` 四字段，并把 Base 以 `full_access` 共享给用户。
2. 本地 `.env` 已就绪（`chmod 600`，不入库）；真实 token 新接口、字段 schema、`records/search`、CRUD 与共享权限均已验证。

**Phase 1 已完成（2026-12-22，含独立评审）**：基础层与只读列表落地；`make verify` 通过（60 个单元/集成测试、fmt、clippy、release build），本地真实 `.env` 的 PTY 只读启动显示飞书记录（1 条）并能正常退出恢复终端。独立评审（`codebuddy --model deepseek-v4.1-flash`）两轮均 PASS，3 条 P2 与 2 条 P3 已修复，1 条 P3 延期（93 R7）；规格缺口与延期项见 [93-improvements-review.md](./93-improvements-review.md) 与 [review-phase-1.md](../research/review-phase-1.md)。

**下一步**：Phase 2 新建灵感闭环（关闭 M0 / MOD-001）。

## 1. Why dependency order ≠ feature order

- **先钉住数据模型和飞书映射，再做 UI**：排序、搜索、状态归一、文本数组拼接等规则如果写进 UI，后续无法用 mock 测试，也会在 M1 管理操作时重复实现。所以 `10 → 11 → 12 → 30`。
- **先有纯 reducer，再接终端**：`12-app-core` 把所有模式和 busy 守卫表达为 `AppState + Action/Event → Vec<Effect>` 的纯函数，能不开终端就覆盖保存失败保留正文、写中禁止退出等关键路径；如果直接写事件循环，这些只能靠人工按键盘验证。
- **先完成读路径与 schema 校验，再做写路径**：schema 校验错误和鉴权错误是 M0 最高频的失败场景；先让只读列表跑通，再接新建，能把「连不上/表不对」与「表单逻辑」分开排查。
- **M0 写后刷新契约先成立，M1 管理操作才能复用**：状态切换/置顶/删除与新建共享同一套「写 → 成功 → 刷新 → 保持选择」流程；先在新建立项里验证，M1 只是增加入口与弹窗。

## 2. Estimated total effort

一名开发者约 **5–6 个开发日**（不含飞书应用审核等待）：

| Phase | 内容 | 估算 |
| --- | --- | --- |
| 0 | 飞书应用/表格配置 + curl live spike | 0.5 天 + 外部等待 |
| 1 | Cargo 骨架、config/model/editor、FeishuClient、App reducer、终端与只读列表 | 2 天 |
| 2 | 新建编辑器闭环 + M0 Demo 与验收 | 1 天 |
| 3 | 编辑/状态/置顶/删除/搜索/帮助 + M1 Demo 与验收 | 1.5–2 天 |
|  | 独立评审与修复缓冲 | 含在各 Phase 内 |

并行说明：只有 Phase 1 的代码任务可拆给多人并行（model / feishu / app reducer 独立），但 Phase 2/3 依赖 Phase 1 契约，串行更省沟通成本。

## 3. Phase 0 — 风险退役与飞书环境准备

**不写生产代码。** 产出是配置好的飞书表和一份真实接口验证记录。

| # | 任务 | Spec/Research | 估算 |
| --- | --- | --- | --- |
| 0.1 | 运行一次性注册脚本（`uv run --with 'lark-oapi>=1.5.5' python -`，不写入生产代码）：调用 `lark.register_app`，预填 `app_preset.name="jot-box 灵感记录"`、`app_preset.desc`、`addons.preset=false`、`addons.scopes.tenant=["bitable:app"]`、`create_only=true`；把飞书确认链接/二维码交给用户，用户打开并同意后脚本回收 App ID/Secret 与 `user_info.open_id`（不打印 Secret，写入本地 `.env`，`chmod 600`）。若一键流程不可用或需管理员审核，回退为手动在开发者后台创建应用并开通 `bitable:app`/发布启用 | survey § 6、00 § 7、11 § 2、70 § 3 | 用户点击/扫码 + 可能等待审核 |
| 0.2 | 用 App 凭据自动准备表格：创建多维表格「灵感记录」，配置数据表与字段 `正文`（多行文本）、`时间`（创建时间，格式 `yyyy-MM-dd HH:mm`）、`状态`（单选：`只记录`/`开工中`/`已完结`）、`置顶`（复选框）；把 Base 共享给注册返回的用户 `open_id`（全权限，或转移所有者并保留应用可管理权限），把 `app_token`/`table_id` 写入 `.env`；打印 Base 链接供手机确认。若自动建表/共享未通过 live 验证，回退为用户手动建表并把应用添加为 Base 协作者（可管理） | 00 § 7、11 § 2、70 § 3、survey § 6 | 0.2 天 |
| 0.3 | 用 curl 完成 live spike：`POST https://accounts.feishu.cn/oauth/v3/token` 获取 token；`GET .../fields` 校验字段；`POST .../records/search` 查看返回结构（含 `automatic_fields: true`）；新增 → 查询 → 更新状态/置顶/正文 → 删除；在新增的正文中放测试标记便于手机飞书侧确认 | 11 § 3–4、survey | 0.3 天 |
| 0.4 | 将脱敏后的请求/响应与结论写入 `docs/research/spike-feishu-bitable-live.md`；若与 survey 假设不一致，先修订 10/11 规格与 `99-key-decisions.md`，再进入 Phase 1 | survey § Decision | 0.25 天 |

**Exit gate**：一键注册（或手动回退）完成并确认 `bitable:app` 生效；多维表格与四字段就绪且用户/手机可访问；live spike 完成并记录；真实 token 接口、字段返回结构、CRUD 均确认；规格按发现更新；`.env` 已在本地就绪（`git status` 不显示 `.env`）。

## 4. Phase 1 — 基础层与只读列表

目标：建立可测试的领域层、飞书客户端、应用状态机与终端最小骨架，在真实环境下能显示飞书表里的记录（只读）。对应 MOD-001 的进行中部分，尚不可 Demo 验收。

| # | Task | Spec | Effort |
| --- | --- | --- | --- |
| 1.1 | 恢复 crate：`src/main.rs`、`src/lib.rs`；用 `cargo add` 添加确认依赖（ratatui、crossterm、tokio、reqwest(rustls)、serde、serde_json、thiserror、dotenvy、chrono、tracing、tracing-subscriber、tracing-appender、tui-textarea；dev: tempfile、wiremock 等）；生成并提交 `Cargo.lock`；`.env.example` 写入占位符；`config.rs`（`Config`/`ConfigError`/`SecretString`）+ 单元测试 | 12 § 2–3、70 | 0.4 天 |
| 1.2 | `model.rs`：`Idea`/`IdeaId`/`Status`/`IdeaDraft`、校验、排序、搜索、选择保持 + 单元测试；`editor.rs` 包装 `tui_textarea::TextArea` 提供 `EditBuffer` + 测试 | 10 § 2–6 | 0.3 天 |
| 1.3 | `feishu/`：token 管理器（form 请求、缓存、提前刷新、并发单飞、失效重试）、HTTP 客户端超时、错误分类、重试策略、字段分页校验、记录分页与解析、CRUD 方法、tracing span；用 wiremock 写完 72 § 4 的集成测试 | 11 § 2–5、70、72 § 4 | 0.7 天 |
| 1.4 | `app.rs`：`AppState`/`Phase`/`Mode`/`Busy`/`Action`/`Effect`/`AppEvent`、`update()` 的启动/刷新/选择/搜索基础路径、`UserError` 映射 + reducer 单元测试 | 12 § 4–8、72 § 3.3 | 0.35 天 |
| 1.5 | `terminal.rs` + `ui.rs` + `main.rs`：`TerminalGuard` 与 panic 恢复、事件线程、`translate_key` 基础键位、ratatui 顶栏/列表/详情/底栏、`Starting`/`StartupError` 屏幕；事件循环与 tokio 编排器；`TestBackend` 渲染测试；只读列表可启动 | 30 § 2–6、12 § 7、72 § 5 | 0.55 天 |

**Exit criteria**：

- `make verify` 通过（`check` + `fmt-check` + `lint` + `test` + `build`）。
- 单元测试覆盖 10、12 的规则；mock 集成测试覆盖 11 的鉴权/schema/列表/错误/重试；UI 测试覆盖 Normal 列表与启动错误屏。
- 在本地 `.env` 就绪的环境运行 `jot-box` 能看到真实飞书记录（无凭据环境下由 mock + 测试验证，并在交付记录中注明阻塞项）。
- 终端退出/panic 后恢复正常（有测试或人工证据）。

**Verification**：`make verify`（通过，60 tests）；本地真实飞书只读启动检查（PTY 30x100，加载 1 条记录，`q` 退出码 0，alternate screen 离开与光标恢复）；`make security` 因本机缺 `cargo-deny` 未完成（见 93 R6）。

**Phase 1 完成记录（2026-12-22）**：1.1–1.5 全部完成；独立评审完成并修复有效问题；额外使用 `unicode-width 0.2.0` 用于宽字符截断/对齐（与 ratatui 0.29 依赖版本对齐）。规格偏差与延期项见 93。

## 5. Phase 2 — 新建灵感闭环（关闭 M0 / MOD-001）

目标：在终端新建灵感并写入飞书，写后刷新，失败保留正文；完成 MOD-001 Demo 并停止等待用户验收。

| # | Task | Spec | Effort |
| --- | --- | --- | --- |
| 2.1 | 编辑器实现：新建弹窗、多行输入与光标、字符计数、`IdeaDraft` 校验错误、`EditorSave` → Effect::Create、saving 只读态、失败保留正文、成功关闭并触发刷新与 `pending_select` | 12 § 6.5–6.8、30 § 4 | 0.35 天 |
| 2.2 | 事件循环补全：写请求进行中禁止退出、过期 seq 丢弃、刷新结果更新列表与选择、notice/error 横幅、`r` 刷新；补齐 reducer/渲染/集成测试 | 12 § 6.2–6.3、30 § 3 | 0.25 天 |
| 2.3 | 按 72 § 6.2 在真实飞书表完成 MOD-001 Demo：记录证据到 `docs/delivery/modules/MOD-001-feishu-capture.md`，看板更新 `demoable + pending`；独立代码评审并修复有效问题；随后**停止等待用户验收与授权** | 90 M0、delivery skill | 0.4 天 |

**Exit criteria**：

- MOD-001 的全部验收条件有实际证据（命令/操作、预期、实际）。
- `make verify` 通过；独立评审完成并处置。
- 看板 `MOD-001 = demoable`、Demo 验收 `pending`；向用户展示 Demo 证据与剩余缺口；**不开始 Phase 3**，直到用户明确接受并授权继续。

**Verification**：`make verify`（通过，73 tests）；codebuddy deepseek-v4.1-flash 两轮独立评审并修复有效问题（`docs/research/review-phase-2.md`）；72 § 6.2 清单在真实飞书表完成（E-006/E-007）；交付看板 `MOD-001 = demoable + pending`（E-008）。

**Phase 2 完成记录（2026-12-22）**：2.1–2.3 全部完成；提交 `a0932ca`（实现）与 `4c76c8c`（评审修复）；R1–R3、R7 已关闭，R4 余项/R5 延期 Phase 3，R6 保留。当前等待用户验收 MOD-001，不开始 Phase 3。

## 6. Phase 3 — 灵感管理与搜索（关闭 M1 / MOD-002）

目标：补齐编辑、状态循环、置顶、删除确认、搜索、帮助与丢弃确认；完成 MOD-002 Demo 并停止等待验收。

| # | Task | Spec | Effort |
| --- | --- | --- | --- |
| 3.1 | 编辑已有灵感：`e`/Enter 预填正文、保存走 `UpdateContent`、内容未变视为取消、脏内容取消触发丢弃确认 | 12 § 6.3、6.5；30 § 6.2、6.4 | 0.3 天 |
| 3.2 | 状态循环 `s`、置顶 `p`、删除确认 `d` + 弹窗、写后刷新与选择保持（删除选中项后落到相邻项）；对应测试 | 10 § 5–6、12 § 6.3、6.6、6.8；30 § 4 | 0.4 天 |
| 3.3 | 搜索 `/`（实时过滤、Enter 保留、Esc 清空、刷新保留）、排序展示、无结果/空状态、帮助弹窗、错误横幅关闭、NO_COLOR 与最小尺寸；补齐 UI/键位测试 | 10 § 5.2–5.3、30 § 3–6 | 0.4 天 |
| 3.4 | 按 72 § 6.3 在真实飞书表完成 MOD-002 Demo；更新模块卡片与看板为 `demoable + pending`；独立代码评审并修复有效问题；**停止等待用户验收** | 90 M1、delivery skill | 0.4 天 |

**Exit criteria**：

- MOD-002 全部验收条件有实际证据；`make verify` 通过；独立评审完成。
- 看板 `MOD-002 = demoable`、Demo 验收 `pending`；等待用户接受后按 delivery skill 更新 verified（需 AC、门禁、评审证据齐全）。

**Verification**：`make verify`（通过，96 tests）；codebuddy deepseek-v4.1-flash 两轮独立评审并修复有效问题（`docs/research/review-phase-3.md`）；72 § 6.3 清单在真实飞书表完成（MOD-002 E-003/E-004）；交付看板 `MOD-002 = demoable + pending`（E-005）→ 用户验收通过后为 `verified + accepted`（E-006）。

**Phase 3 完成记录（2026-12-22）**：3.1–3.4 全部完成；提交 `88d470f`（实现）与 `a0e1a5b`（评审修复）；R4、R5 已关闭，R6 保留。用户于 2026-12-23 回复“验收通过”（MOD-002 E-006），`MOD-002 = verified + accepted`，Phase 3 关闭；M0 / M1 与 Phase 0–3 全部完成。

## 7. What makes this order *correct*, not just plausible

1. **契约先行**：领域模型与飞书映射（10/11）是所有 UI 状态和写操作的基础；先写它们并用 mock 锁定，后续每个功能都只是在已验证的契约上加入口。
2. **纯函数先于副作用**：reducer 与键位翻译是纯函数，能在没有终端/网络的情况下覆盖 90% 的状态机风险（busy 守卫、失败保留内容、选择保持），终端与 HTTP 只是薄适配层。
3. **失败路径先于成功路径完善**：schema/鉴权/超时/写失败在 M0 就纳入验收，而不是最后补错误处理；M1 的管理操作直接复用验证过的写→刷新机制。
4. **交付门禁不可绕过**：每个模块 Demo 后强制暂停验收；M1 只有在 M0 被用户接受并授权后才开始。