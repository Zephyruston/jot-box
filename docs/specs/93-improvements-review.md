# 延期问题清单

当前阶段之外的问题、延期项和暴露出的规格缺陷统一记录在这里。impl skill 在评审后追加条目；未获用户确认前不静默修改 stable 规格。

| ID | 严重级 | 位置 | 问题 | 建议修复形态 | 状态 |
| -- | ------ | ---- | ---- | ------------ | ---- |
| R1 | P2 | `docs/specs/12-app-core.md` §4；`src/app.rs` `AppState.seq` | 12 §5/§7 要求请求序号与过期结果丢弃，但 §4 `AppState` 字段表漏列 `seq: u64` | 已在 12 §4 补 `pub seq: u64` 并注明初始 0；实现按 §5/§7 使用 | 已关闭（用户确认回写，2026-12-22） |
| R2 | P2 | `docs/specs/12-app-core.md` §5 `MoveDir`；`src/model.rs` | 30 §6.4 编辑器需左右移动光标，但 `MoveDir` 未列 `Left/Right` | 已在 12 §5 注明 `Left/Right` 仅编辑器使用、列表忽略；实现已补 | 已关闭（用户确认回写，2026-12-22） |
| R3 | P3 | `docs/specs/12-app-core.md` §4 `Mode`；`src/app.rs` | `EditState` 内含大体积 `TextArea`，直接放入枚举触发 `clippy::large_enum_variant` | 规格已同步为 `Editing(Box<EditState>)`；实现已 boxing，行为不变 | 已关闭（用户确认回写，2026-12-22） |
| R4 | P2 | `docs/specs/30-tui.md` §4；`src/ui.rs` | 弹窗覆盖层：Phase 1 尚未绘制；Phase 2 已实现新建/编辑器弹窗，删除确认、帮助与搜索交互仍待 Phase 3 | Phase 3 任务 3.2/3.3 补删除确认、帮助、搜索交互（编辑器弹窗可复用） | 已关闭（Phase 3 完成，2026-12-22） |
| R5 | P3 | `src/ui.rs` `render_search` | Search 模式用 `█` 字符占位而非 `Frame::set_cursor_position`；Phase 1 未启用 `/` | Phase 3 搜索交互改用终端光标定位，长查询保留尾部窗口并补 CJK 断言 | 已关闭（Phase 3 完成，2026-12-22） |
| R6 | P3 | `Makefile` `audit`；本机环境 | 本机缺 `cargo-deny`，`make security` 退出 1；`cargo audit` 因网络索引等待超时被终止；`make verify` 已通过（fmt/clippy/73 tests/release build） | 后续运行 `make tools` 安装 `cargo-deny` 并执行 `make security`；CI 仍跑 audit-check 与 cargo-deny | 已关闭（2026-12-23，见下文 R6 关闭记录） |
| R7 | P3 | `src/main.rs` `to_draft`；`src/app.rs` `map_error` | 写 Effect 在编排器重新构造 `IdeaDraft` 失败时被映射为 `FeishuError::Decode`，会显示“飞书响应格式异常”而非校验错误；Phase 1 写操作不可达 | Phase 2 将 `Effect::Create` / `UpdateContent` 改为携带 reducer 已校验的 `IdeaDraft`，删除 `to_draft` 的 Decode 映射；12 §4 已同步 | 已关闭（Phase 2，2026-12-22） |
| R8 | P2 | `src/config.rs` `save_setup_values`；Windows | `std::fs::rename` 在目标 `config.toml` 已存在时于 Windows 失败（未使用 `MOVEFILE_REPLACE_EXISTING`），首次配置向导无法覆盖保存并残留 `config.toml.tmp` | 改用 `tempfile::NamedTempFile::persist` 跨平台覆盖式原子写入 | 已关闭（2026-12-23，见下文 R8 关闭记录） |

## 约定

- 严重级使用 P0 / P1 / P2 / P3。
- 位置使用 `文件:行`，方便下一阶段直接定位。
- 不要把本文件当 changelog；只记录仍未解决、需要后续处理的事项。

## Phase 1 独立评审（2026-12-22）

- 评审方式：`codebuddy -p --model deepseek-v4.1-flash --tools "Read,Grep,Glob"`，在 `git archive HEAD` 的脱敏快照 `/tmp/jot-box-review` 中分核心层与终端/入口层两次只读评审；不读 `.env`，不改文件。完整记录见 [review-phase-1.md](../research/review-phase-1.md)。
- 结论：两轮均 PASS（无 P0/P1）。共 6 条有效问题：P2 3 条、P3 3 条。
- 本阶段已修复（5 条，含新增测试 2 个）：
  - P2：请求日志 endpoint 改为逻辑名（`fields.list`/`records.search`/`records.create`/`records.update`/`records.delete`），不再把含 `app_token`/`table_id`/`record_id` 的路径写入日志（`src/feishu/mod.rs`）。
  - P2：Create 的 `Decode`（如记录可能已建但缺 `record_id`）提示“保存结果未知，请按 Esc 返回后刷新确认”（`src/app.rs`）。
  - P2：token 端点 HTTP 非 2xx 且非 JSON（如 502 HTML）归类为 `Transport`（`src/feishu/mod.rs`）。
  - P3：编辑保存“内容未变”改为比较 `buffer.text()` 与原 `original`，远端正文含首尾空白时不会误发 `UpdateContent`（`src/app.rs`）。
  - P3：输入线程关闭后不再在写操作进行中反复 `draw` 空转；记录关闭状态并在写操作结束后派发一次 `InputClosed`（`src/main.rs`）。
  - P3：补充 HTTP 非 2xx→`Api`/`Transport`、错误 `Display` 不含 token/响应原文、Create `Decode` 映射、原正文空白保存取消等回归测试（`src/feishu/tests.rs`、`src/app.rs`）。
- 原延期 1 条 R7：Phase 2 改为写 Effect 携带已校验 `IdeaDraft`，已消除误导性 Decode 通路并关闭。
- 复审证据：`make verify` 通过（60 tests、fmt-check、clippy -D warnings、release build）；真实 `.env` PTY（`RUST_LOG=debug`）只读启动 1 条记录、`q` 退出码 0、日志出现 `endpoint=records.search` 且不含 app_token/table_id/secret/Bearer。

## Phase 2 独立评审（2026-12-22）

- 评审方式：`codebuddy -p --model deepseek-v4.1-flash --tools "Read,Grep,Glob"`，在 `git archive HEAD` 的脱敏快照 `/tmp/jot-box-review-p2` 中分核心层与 UI/终端层两次只读评审；不读 `.env`，不改文件。完整记录见 [review-phase-2.md](../research/review-phase-2.md)。
- 结论：无 P0；核心层发现 3 P2 + 7 P3，UI/终端层发现 1 P1 + 7 P2 + 3 P3（部分重叠合并）。
- 已在本阶段修复的有效问题：
  - P1/P2：编辑器改为按可用宽度自行软换行渲染（CJK 双宽、Tab、横向/纵向滚动与光标统一映射），通过 `Frame::set_cursor_position` 绘制单一光标，`saving` 时隐藏；不再复用 TextArea 自带反显光标（`src/ui.rs`、`src/editor.rs`）。
  - P2：输入线程关闭且无写请求时 reducer 强制退出，避免脏编辑器停在无人可应答的丢弃确认；写操作进行中仍禁止退出（`src/app.rs`、12 §6.1、30 §2.1）。
  - P2：`translate_key` 将写操作/保存中守卫置于小终端判断之前；Normal 字母动作过滤 Ctrl/Alt 修饰（`src/terminal.rs`、30 §6.1）。
  - P2：`pending_select` 仅在其可见并生效时清空，过滤期间保留（`src/app.rs`）。
  - P2：弹窗错误区改为最多 2 行换行显示；错误横幅超限省略且编辑模式下不显示通用 `Esc 关闭`；编辑模式底栏不再重复提示（`src/ui.rs`、30 §3/§4）。
  - P2：补齐弹窗区域/居中尺寸/背景清除/光标显隐/软换行/窄终端错误、saving/confirm_discard/修饰键/未开放 Phase 3 键、InputClosed、pending_select、TooLong、过期 seq 等测试。
  - P3：权限错误 hint 与 12 §8 对齐；字符计数改为与 `IdeaDraft` 校验一致的 trim 口径；NO_COLOR 扩展覆盖编辑弹窗与启动错误并断言保留修饰符；补充光标/CJK 断言（`src/app.rs`、`src/editor.rs`、`src/ui.rs`）。
- 复审证据：`make verify` 通过（73 tests、fmt-check、clippy -D warnings、release build）；最终 Demo 证据见 MOD-001 卡片。



## Phase 3 独立评审（2026-12-22）

- 评审方式：`codebuddy -p --model deepseek-v4.1-flash --tools "Read,Grep,Glob"`，在 `git archive HEAD`（Phase 3 实现提交 `88d470f`）的脱敏快照 `/tmp/jot-box-review-p3` 中分核心层与 UI/终端层两次只读评审；不读 `.env`，不改文件。完整记录见 [review-phase-3.md](../research/review-phase-3.md)。
- 结论：核心层无 P0/P1（1 P2 + 7 P3）；UI/终端层无 P0，发现 1 P1 + 2 P2 + 6 P3（部分重叠）。
- 本阶段已修复的有效问题：
  - P1/P2：顶栏在 `Busy::Update` 显示 `更新中…`、`Busy::Delete` 显示 `删除中…`、`Busy::Refresh` 显示 `同步中…`，避免写操作期间界面无反馈；同步 30 §3 并补渲染测试（`src/ui.rs`）。
  - P2：搜索栏长查询改为保留尾部窗口（前导 `…`），按实际渲染宽度定位终端光标并预留光标格；补 ASCII/CJK 长查询测试（`src/ui.rs`）。
  - P2：编辑器补充 `PageUp/PageDown` 映射（固定 5 行，与 12 §5 一致），同步 30 §6.4 并补测试（`src/terminal.rs`、`src/editor.rs`）。
  - P3：普通特殊键统一拒绝 Ctrl/Alt 修饰键；帮助弹窗补全 `Ctrl+C`、`Ctrl+u/d`、`Enter/Backspace/Delete` 等键位；`notice` 改为底栏上方独立 1 行，64 列不再挤掉底栏提示；短错误横幅按实际 1 行布局（长错误最多 2 行）；补选中 REVERSED、NO_COLOR Search/错误/notice、列表滚动、启动 hint、键位/输入事件过滤、编辑缓冲边界、错误映射表驱动测试（`src/terminal.rs`、`src/ui.rs`、`src/app.rs`、`src/editor.rs`）。
  - P3：`move_selection` 空列表直接返回，无选中时先选中首项；输入线程阻塞到进程退出的生命周期已注明（`src/app.rs`、`src/terminal.rs`）。
- 复验与残余：`make verify` 通过（96 tests、fmt-check、clippy `-D warnings`、release build）。同一终端切换 Search→Normal 的光标可见性受 ratatui 0.29 `TestBackend` 不暴露可见标志限制，保留独立终端隐藏光标断言；非功能问题。R6 环境缺口仍保留。

## R6 关闭记录（2026-12-23）

- 安装：`cargo install cargo-deny --locked --registry crates-io` → `cargo-deny 0.22.3`（本机已有 `cargo-audit 0.23.0`）。
- 首次 `make security`：`cargo audit` 退出 0（4 条 allowed warnings）；`cargo deny check` 因 `RUSTSEC-2026-0543`（chrono unmaintained）失败。
- 处理：按 ADR-0001 以 `jiff 1.1.1` 替换 `chrono`（仅 `src/ui.rs` 本地时间格式化），`Cargo.toml` / `Cargo.lock` 更新；未在 `deny.toml` 添加忽略。
- 复验：`make verify` 通过（112 tests、fmt-check、clippy `-D warnings`、release build）；`make security` 退出 0，`cargo-deny` 结论 `advisories ok, bans ok, licenses ok, sources ok`（`cargo audit` 剩余 3 条 allowed warnings：`paste 1.0.15` unmaintained ×1、`lru 0.12.5` unsound ×2，均来自 `ratatui 0.29.0` 传递依赖，暂无兼容升级路径，不阻塞门禁）。

## R8 关闭记录（2026-12-23）

- 处理：`save_setup_values` 改为 `tempfile::NamedTempFile::new_in(parent)` → 写入 → `sync_all` → Unix 设置 `0600` → `persist(path)`；Windows 下 `persist` 使用 `MoveFileExW(..., MOVEFILE_REPLACE_EXISTING)`，Unix 使用 `rename`；失败自动清理临时文件。`tempfile` 由 dev-dependency 提升为运行时依赖。
- 复验：`make verify` 通过（113 tests）；`make security` 通过；新增单测覆盖“已有 `config.toml` 再次保存成功且目录无临时文件残留”。
