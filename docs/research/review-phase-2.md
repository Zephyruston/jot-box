# Phase 2 独立评审记录

- 日期：2026-12-22
- 模型/工具：`codebuddy -p --model deepseek-v4.1-flash --tools "Read,Grep,Glob"`
- 输入快照：`git archive HEAD`（Phase 2 实现提交 `a0932ca`）导出到 `/tmp/jot-box-review-p2`（脱敏、无 `.env`、无未跟踪文件）；只读评审，不修改文件
- 范围：Phase 2 新建灵感闭环；核心层评审 `src/app.rs`、`src/main.rs`、`src/editor.rs`、`src/model.rs`、`src/feishu/mod.rs` 与测试；UI/终端层评审 `src/ui.rs`、`src/terminal.rs`、`src/editor.rs` 与测试
- 规格：12 §4–§8、30 §3/§4/§6、70、72 §6.2、91 Phase 2

## 核心层评审结论

无 P0/P1；有效问题：

1. **P2** `src/main.rs` / `src/app.rs`：输入线程关闭后若编辑器为脏状态，`InputClosed → Quit` 会进入 `confirm_discard`，而输入已关闭无人能答，事件循环永久挂起。修复：`InputClosed` 在无写请求时强制设置 `should_quit`，写操作中仍保持不退出；同步 12 §6.1 / 30 §2.1。
2. **P2** `src/ui.rs` / `src/editor.rs`：编辑器光标用逻辑 `(row, col)` 直接定位，未考虑 CJK 双宽、滚动与换行；且 TextArea 自带反显光标与终端光标双重绘制。修复：改为 UI 自行按宽度软换行并统一映射光标，单一使用 `Frame::set_cursor_position`，saving 时隐藏。
3. **P2** `src/ui.rs`：`tui-textarea 0.7` 默认不软换行，长行会横向裁切，与 30 §4 不符。修复：同一软换行渲染层，补长行/CJK/Tab 测试。
4. **P3** `src/terminal.rs`：小终端判断早于写操作/保存守卫。修复：守卫前移，补 tiny + busy/saving 测试。
5. **P3** `src/app.rs`：`pending_select.take()` 在记录被过滤不可见时也清空。修复：仅可见并选中时清空，过滤期间保留；补测试。
6. **P3** `src/app.rs`：权限错误 hint 短于 12 §8。修复：补齐“所有者或协作者；手动配置时…”并断言。
7. **P3** `src/ui.rs`：弹窗错误单行截断、弹窗与底栏提示重复。修复：错误最多 2 行换行；编辑模式底栏留空；测试收敛为恰好一处提示。
8. **P3** 测试缺口：TooLong、saving 忽略全部输入、Bootstrap/Mutation 过期 seq、干净取消、InputClosed 等。修复：补充 reducer/终端测试。
9. **P3** 交付文档尚未反映 Phase 2：按 delivery 流程在 Demo 后更新看板与 MOD-001 证据，不提前声称 demoable。

## UI/终端层评审结论

无 P0；P1 1 条（光标定位/双重绘制，见核心 2）、P2 7 条（部分重叠：提示重复、错误截断、软换行、tiny 守卫、错误横幅 Esc 提示不一致、UI 测试未验证弹窗结构、键位测试缺口）、P3 3 条（Normal 字符未过滤 Ctrl/Alt、字符计数口径、NO_COLOR 覆盖不足、光标测试缺口）。

- 全部有效问题已在本阶段修复；未发现需要延期的 Phase 2 新问题。
- 额外确认：弹窗 `Clear` + 80%×80% 居中 + 最小高度 12 行成立；Normal 仅开放 `n`，未提前暴露 Phase 3 键；`saving`/`confirm_discard` 键位行为符合 30 §6.4；NO_COLOR 仅保留 BOLD/DIM/REVERSED。

## 处置与复验

- 修复在 Phase 2 review 修复提交中完成；`make verify` 通过（73 tests、fmt-check、clippy `-D warnings`、release build）。
- 最终真实 Demo 记录写入 `docs/delivery/modules/MOD-001-feishu-capture.md`（E-005+）。
