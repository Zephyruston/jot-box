# MOD-001 — 飞书灵感采集闭环

> 当前状态、Demo 验收、阻塞和下一步以 `../README.md` 的模块看板为准。
> 本文件拥有模块范围、Demo 契约、验收条件和证据历史。

- 里程碑：M0
- 规格：[00-prd.md](../../specs/00-prd.md)、[10-data-model.md](../../specs/10-data-model.md)、[11-feishu-integration.md](../../specs/11-feishu-integration.md)、[12-app-core.md](../../specs/12-app-core.md)、[30-tui.md](../../specs/30-tui.md)
- 实施计划：[91-impl-plan.md](../../specs/91-impl-plan.md) Phase 0–2
- 创建日期：2026-12-22
- 最近重计划：无

## 1. 可交付结果

用户打开 `jot-box` 能连接飞书多维表格并看到与手机端一致的灵感列表；按 `n` 输入多行正文并 `Ctrl+S` 保存后，飞书多维表格出现新记录；在手机飞书新增灵感后按 `r` 能在 TUI 看到。配置错误、鉴权失败、表结构不符、网络/保存失败都有可读提示，保存失败不丢失已输入内容，退出后终端恢复正常。

## 2. 范围

### 包含

- 配置加载（环境变量 / 本地 `.env`）、缺失变量一次性报错、Secret 脱敏。
- 飞书自建应用鉴权（新版 OAuth token 接口）、token 缓存与失效重试。
- 启动时字段 schema 校验（`正文`/`时间`/`状态`/`置顶`）。
- 分页拉取全部记录，映射为 `Idea` 并按置顶 + 时间排序。
- TUI 主界面：顶栏、列表（置顶/状态/时间/正文预览）、详情、空状态、加载屏、启动错误屏、错误横幅。
- 新建灵感弹窗（多行编辑、字符计数、校验、`Ctrl+S` 保存、保存中只读、失败保留正文、丢弃确认）。
- 手动 `r` 刷新；写成功后的自动刷新与 notice；启动/刷新失败错误处理。
- 终端 raw mode / alternate screen 守卫与 panic 恢复。
- 自动化测试：model/config/feishu(mock)/app reducer/键位/UI 渲染。

### 明确不包含（属于 MOD-002）

- 编辑已有灵感、状态循环、切换置顶、删除、搜索过滤、帮助弹窗。
- 本地数据库、离线队列、飞书事件订阅/实时推送、多表切换。
- 自动创建/修改飞书表结构。

## 3. 依赖与准备度

- 前置模块：无。
- 外部依赖：飞书自建应用（Phase 0 一键注册优先，App ID / App Secret）；`bitable:app` 权限；多维表格 `app_token`、`table_id`（应用自动创建并共享，或手动建表后加应用为协作者）；Phase 0 live spike 完成。
- 阻塞性未知：无（Phase 0 已关闭，见 [spike-feishu-bitable-live.md](../../research/spike-feishu-bitable-live.md)）。
- 进入 ready 的依据：用户已确认规格（2026-12-22）；Phase 0 完成，飞书应用/表格/`.env`/live spike 均已就绪。

## 4. Demo 契约

### 前置条件

- 本地 `.env` 配置好 4 个飞书变量；飞书表格字段符合规格，应用有读写权限。
- 使用本地构建的 `jot-box` 二进制，在网络可访问飞书的终端中运行。

### 命令或操作步骤

1. 运行 `jot-box`，观察主界面加载完成并显示表格已有记录（或空状态提示）。
2. 按 `n`，输入多行正文，按 `Ctrl+S`；观察提示与列表变化。
3. 切换到手机/飞书页面，确认新增记录（正文、自动时间、状态 `只记录`、置顶未勾选）。
4. 在飞书/手机页面新增一条灵感；回到 TUI 按 `r`，确认列表出现该记录。
5. 用错误 App Secret 或断网重启，观察启动错误屏；再恢复配置/网络按 `r` 重试。
6. 人为制造保存失败（断网或指向不可写环境），确认编辑器保留输入并显示错误；恢复后重试成功。

### 预期可观察结果

- 步骤 1–4 数据与飞书双向一致；步骤 5 错误摘要与提示可读且不泄露凭据；步骤 6 不丢失正文；退出后终端提示符与光标正常。

### 不适用 UI 时的替代证据

无（本模块核心为用户可见 TUI，需实际 Demo）。

## 5. 验收条件

- [x] AC1：配置缺失时进入 TUI 前一次性报告全部缺失变量名；`App Secret` 不出现在界面/日志/错误中
- [x] AC2：启动时校验四个字段，缺失或类型不符时启动错误屏逐条说明问题并可 `r` 重试
- [x] AC3：列表按置顶优先、时间降序显示飞书记录；空表显示空状态
- [x] AC4：`n` 新建多行正文并 `Ctrl+S` 后写入飞书（状态 `只记录`、置顶关闭、时间由飞书生成），列表刷新可见
- [x] AC5：飞书/手机新增记录后 `r` 刷新可见
- [x] AC6：保存失败时编辑器保留正文并显示错误；写请求不自动重试
- [x] AC7：`q`/`Ctrl+C` 正常退出、异常退出后终端恢复；`make verify` 通过；独立评审完成
- 证据：E-001–E-008（M0 Demo 证据见 E-006、E-007；质量门禁与独立评审见 E-005、E-007）

## 6. 证据日志

### E-001 — Phase 0 环境就绪（非 Demo）

- 日期：2026-12-22
- 来源：Agent 实际执行（本地 `.env`、飞书 OpenAPI）；用户通过一键注册链接确认应用。
- 步骤：`register_app` 预填 `bitable:app` → 交换 `tenant_access_token` → 创建 Base「灵感记录」/数据表「灵感记录」/四字段 → 将 Base 以 `full_access` 共享给注册用户 → 用 `/tmp/jot-box-spikes/feishu-bitable-live/spike.py` 执行字段校验、新增、搜索、更新、删除。
- 预期：字段类型与规格一致；token/CRUD/搜索返回可用；`.env` 不入库。
- 实际：全部通过；`expires_in=7200`、`scope` 含 `bitable:app`；字段 `正文=1`、`时间=1001`、`状态=3`（三个选项）、`置顶=7`；搜索返回 `时间` 毫秒时间戳与记录级 `created_time`；删除后记录清空。详见 [spike-feishu-bitable-live.md](../../research/spike-feishu-bitable-live.md)。
- 质量门禁：Phase 0 无生产代码；未运行 `make verify`（仓库尚无 `src/`，预期）。
- 用户决定：未进入 Demo 验收（状态 `ready`，Demo 验收仍为 `—`）。
- 遗留缺口：Phase 1 实现与 M0 Demo；手机端只确认 Base URL 可打开即可。

### E-002 — 进入 Phase 1 实现

- 日期：2026-12-22
- 来源：user（确认飞书表格可见可编辑，并同意开始 Phase 1）
- 状态变化：`ready → in_progress`
- 说明：用户确认 Base「灵感记录」在飞书可见可编辑；按实施计划开始 Phase 1（基础层与只读列表），本阶段结束不进入 Demo 验收。

### E-003 — Phase 1 基础层与只读列表完成（非 Demo）

- 日期：2026-12-22
- 来源：Agent 本地执行（`make verify`；真实 `.env` 的 PTY 只读启动）
- 步骤：`make verify` → 用伪终端 30x100 启动 `./target/release/jot-box` 等待加载 → 发送 `q` → 检查退出码与终端控制序列；另在无 `.env` 环境检查配置错误退出码。
- 预期：`make verify` 全部通过；真实环境显示飞书记录并注明同步时间；`q` 退出码 0 且离开 alternate screen/恢复光标；缺配置退出码 2 并列出全部缺失变量。
- 实际：`make verify` 通过（58 tests、fmt-check、clippy -D warnings、release build）；PTY 启动显示 `jot-box — 灵感记录`、`1 条 · 已同步`、列表与详情，`q` 退出码 0，检测到 alternate screen enter/leave 与光标显示；无 `.env` 环境退出码 2 并列出 4 个变量名。
- 质量门禁：`make verify` 通过；`make security` 因本机缺 `cargo-deny` 未完成（另记录 93 R6）。
- 评审：完成内部代码评审并修复终端初始化失败恢复、底栏重复提示、测试命名、Phase 1 键位范围；本环境隔离 CLI 评审因模型权限 403 未运行，未取得独立评审报告（记录在 93 / 最终报告）。
- 用户决定：未进入 Demo 验收（Phase 1 按计划不 Demo）。
- 遗留缺口：弹窗 UI/写操作/搜索交互/帮助按 Phase 2/3 实现；规格缺口见 `docs/specs/93-improvements-review.md` R1–R6。

### E-004 — Phase 1 独立评审与修复（非 Demo）

- 日期：2026-12-22
- 来源：Agent 调用 `codebuddy -p --model deepseek-v4.1-flash --tools "Read,Grep,Glob"` 对 `git archive HEAD` 脱敏快照做只读评审；详见 [review-phase-1.md](../../research/review-phase-1.md)
- 步骤：核心层与终端/入口层两轮独立评审 → 分类 6 条有效问题 → 修复本阶段内 5 条（3 P2 + 2 P3）并补测试 → 复跑 `make verify` 与真实 `.env` PTY 只读启动/日志脱敏检查 → `make security` 仍因缺 `cargo-deny` 未完成（93 R6）
- 预期：无 P0/P1；P2 全部修复；P3 已修或记录延期；门禁与真实启动回归通过
- 实际：两轮均 `PASS`（无 P0/P1）；修复日志 endpoint 泄露路径、Create Decode 结果未知提示、token 502 归类 Transport、编辑未变判断、输入关闭空转，补 2 个测试；`make verify` 通过（60 tests）；PTY 启动显示 1 条记录、`q` 退出码 0、日志含 `endpoint=records.search` 且不含 app_token/table_id/secret/Bearer；剩余 P3 R7（编排器 `to_draft` 映射）延期 Phase 2
- 评审：独立评审完成，0 P0/P1；未修复问题 1 条 P3（93 R7）
- 用户决定：Phase 1 按计划不进入 Demo 验收；MOD-001 仍 in_progress
- 遗留缺口：Phase 2 新建灵感闭环与 M0 Demo；`make security` 环境缺口


### E-005 — Phase 2 实现、独立评审与修复（非 Demo）

- 日期：2026-12-22
- 来源：Agent 本地实现与验证；`codebuddy -p --model deepseek-v4.1-flash --tools "Read,Grep,Glob"` 对 `git archive HEAD` 脱敏快照（无 `.env`）两轮只读评审；详见 [review-phase-2.md](../../research/review-phase-2.md)
- 步骤：实现 Phase 2 新建灵感闭环（提交 `a0932ca`）→ 核心层与 UI/终端层两轮独立评审 → 修复本阶段内有效问题（编辑器按显示宽度软换行与单一光标、输入关闭强制退出、`pending_select` 仅在可见时清空、错误提示与字符计数口径、键位/UI/reducer 测试扩充）→ 提交 `4c76c8c` → 复跑 `make verify`。
- 预期：无 P0/P1；有效 P2/P3 在本阶段修复或记录延期；`make verify` 全部通过。
- 实际：两轮均无 P0/P1；核心层 3 P2 + 7 P3、UI/终端层 1 P1 + 7 P2 + 3 P3（部分重叠）中有效问题均已修复并补测试，重复/误报项逐条说明；`make verify` 通过（73 tests、fmt-check、clippy `-D warnings`、release build）；R1–R3、R7 已关闭，R4 仅余 Phase 3 删除确认/帮助/搜索交互，R5（Search 模式光标）延期 Phase 3，R6（本机缺 `cargo-deny`，`make security` 未完成）保留。
- 评审：独立评审完成，0 未处置 P0/P1；残余项已记录 `93-improvements-review.md`。
- 用户决定：未进入验收；继续完成最终代码上的 M0 Demo。
- 遗留缺口：Phase 3 的 MOD-002 功能；`make security` 环境缺口。

### E-006 — 最终代码真实新建闭环 Demo

- 日期：2026-12-22
- 来源：Agent 在本地真实 `.env` 环境下用 PTY（30x100）运行 `./target/release/jot-box`（提交 `4c76c8c`，`make verify` 产物）
- 步骤：启动 TUI 看到表中 3 条记录 → 按 `n` → 输入两行正文 `Demo：最终闭环验证` / `临时记录（验证后删除）`（弹窗显示字符数 `23/100000`）→ 按 `Ctrl+S` → 观察列表与提示 → 用飞书 API 核对临时记录字段 → 测试后删除临时记录 → 按 `q` 退出。
- 预期：终端显示 `已保存`，列表变为 4 条并选中新记录；飞书记录正文两行、状态 `只记录`、置顶未勾选、时间自动生成；退出码 0 且恢复终端。
- 实际：保存后顶栏 `4 条 · 已同步 23:40`，新记录位于列表首项且详情显示两行正文、`[只记录] · 2026-12-22 23:40 · 未置顶`，底栏显示 `已保存`；飞书 API 核对临时记录的 `正文`、`状态=只记录`、`置顶=False`、自动 `时间=1797954011000` 均正确，随后删除该临时记录；PTY 退出码 0，检测到 alternate screen 进入/离开与光标恢复。演示后真实表保留 3 条既有 Demo 记录。
- 质量门禁：`make verify` 通过（E-005）；真实表记录与接口字段核对通过。
- 评审：独立评审与修复已完成（E-005）。
- 用户决定：未自行验收；等待用户验收（E-008）。
- 遗留缺口：见 E-005（Phase 3 范围与 `make security` 环境缺口）。

### E-007 — 最终代码刷新、鉴权失败与保存失败回归 Demo

- 日期：2026-12-22
- 来源：Agent 本地真实 `.env` 的 PTY（30x100）运行与真实飞书 API；提交 `4c76c8c`
- 步骤：
  1. 启动 TUI（3 条）→ 通过飞书 API 在运行期间新增临时记录 `Demo：刷新临时记录` → 回到 TUI 按 `r` → 确认列表更新为 4 条并出现该记录 → 删除临时记录。
  2. 使用错误 `FEISHU_APP_SECRET` 启动 → 观察启动错误屏 → 按 `q` 退出，检查退出码与终端控制序列。
  3. 本地临时 CONNECT 代理启动后关闭以模拟保存时断网 → 按 `n` 输入两行正文 → 按 `Ctrl+S` → 观察错误与输入保留 → 按 `Esc`/退出确认，检查退出码与终端控制序列。
- 预期：`r` 刷新出现外部新增记录；错误凭据显示可读错误屏且不崩溃、不残留 raw mode；保存失败保留正文并显示 `[错误]` 与结果未知提示，不自动重试；退出码均为 0。
- 实际：
  1. 按 `r` 后顶栏从 `3 条` 变为 `4 条`，列表出现 `Demo：刷新临时记录`，临时记录已清理，退出码 0。
  2. 启动错误屏显示 `无法连接灵感表格`、`飞书鉴权失败（code=20002）` 与检查 `FEISHU_APP_ID / FEISHU_APP_SECRET` 提示，底部 `r 重试  q 退出`；`q` 退出码 0，alternate screen 离开且光标恢复。
  3. 保存失败后弹窗保留正文 `保存失败保留正文测试` / `第二行不能被清空`，显示两行 `[错误] 网络错误：error sending request；保存结果未知，请按 Esc 返回后刷新确认是否已保存；写操作不会自动重试`，退出码 0，终端恢复。
- 质量门禁：`make verify` 通过（E-005）；临时记录/代理均已清理。
- 评审：独立评审与修复已完成（E-005）。
- 用户决定：等待用户验收（E-008）。
- 遗留缺口：本轮未重测 schema 不符的真实表场景（由 Phase 1/2 自动化测试覆盖）；`make security` 环境缺口见 R6。

### E-008 — M0 Demo 完成，进入等待用户验收

- 日期：2026-12-22
- 来源：Agent 更新交付台账
- 状态变化：`in_progress → demoable`；Demo 验收：`— → pending`
- 说明：AC1–AC7 均有测试或真实 Demo 证据；`make verify` 通过；独立评审完成且有效问题已修复；真实飞书演示后数据清理到 3 条既有记录。
- 用户决定：pending（等待用户选择接受或要求修改，并授权是否继续 Phase 3）。
- 下一步：**立即停止**。用户明确接受并授权后才更新 `verified` 并开始 Phase 3；若要求修改则重新实现、评审、Demo 与验收。


### E-009 — 用户验收 M0 Demo 并授权继续

- 日期：2026-12-22
- 来源：user
- 用户决定：在 Agent 提交“接受 / 要求修改，以及是否授权继续 Phase 3”的验收请求后，用户回复“继续”；确认接受 MOD-001 Demo 并授权进入 Phase 3。
- 状态变化：Demo 验收 `pending → accepted`；成熟度 `demoable → verified`。
- 说明：AC1–AC7、质量门禁（`make verify` 73 tests）、独立评审与有效问题处置均有证据；无阻塞性遗留问题；阶段外事项记录在 `93-improvements-review.md`。
- 授权继续：是（Phase 3 / MOD-002）。
