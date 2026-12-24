# Phase 1 独立评审记录

- 日期：2026-12-22
- 模型/工具：`codebuddy -p --model deepseek-v4.1-flash --tools "Read,Grep,Glob"`
- 输入快照：`git archive HEAD` 导出到 `/tmp/jot-box-review`（脱敏、无 `.env`、无未跟踪文件）；只读评审，不修改文件
- 范围：`src/config.rs`、`src/model.rs`、`src/editor.rs`、`src/feishu/{mod,tests}.rs`、`src/app.rs`、`src/terminal.rs`、`src/ui.rs`、`src/main.rs`、`src/lib.rs`；规格 10/11/12/30/70/72/91 Phase 1/93
- 说明：写操作弹窗与搜索交互在 Phase 1 故意延期（93 R4/R5），评审 prompt 已说明，不重复计入问题

## 核心层评审结论

`PASS`（无 P0/P1）。有效问题：

1. **P2** `src/feishu/mod.rs`：请求日志 `endpoint` 使用完整路径，包含 `app_token`、`table_id`、`record_id`，不符合 11 §5 与 70 §1 的逻辑 endpoint 要求。
2. **P2** `src/feishu/mod.rs` / `src/app.rs`：Create 响应缺 `record_id` 返回 `Decode` 时记录可能已创建，但 `map_error` 仅对 Timeout/Transport 提示“保存结果未知”。
3. **P2** `src/feishu/mod.rs`：`request_token` 在 HTTP 非 2xx 且响应非 JSON（如 502 HTML）时返回 `Decode`，应归为 `Transport`。
4. **P3** `src/app.rs`：编辑保存未变判断用 trim 后草稿对比 `original`，远端正文含首尾空白时会误发更新。
5. **P3** `src/feishu/tests.rs`：缺少 HTTP 非 2xx → Api/Transport 与错误 Display 不含 token/响应原文的断言。

## 终端/UI/入口层评审结论

`PASS`（无 P0/P1）。有效问题：

1. **P3** `src/main.rs`：输入通道关闭后在写操作 busy 期间会被反复派发 `InputClosed` 并空转重绘。
2. **P3** `src/main.rs`：`to_draft` 把 `DraftError` 映射为 `FeishuError::Decode`，接入编辑器后校验失败会显示“飞书响应格式异常”；Phase 1 不可达，列为 R7 延期到 Phase 2。

## 处置

- 核心 1–5、终端 1 已在本阶段修复并补回归测试。
- 终端 2 记录为 93 R7，Phase 2 接入编辑器时消除。
- 修复后复验：`make verify` 通过（60 tests）；真实 `.env` PTY 只读启动、退出与终端恢复通过；debug 日志仅出现逻辑 endpoint 名，不含 app_token/table_id/secret/Bearer。
