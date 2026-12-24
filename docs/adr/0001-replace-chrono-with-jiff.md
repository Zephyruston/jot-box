# ADR-0001：以 jiff 替换 chrono 做本地时间格式化

- 状态：Accepted
- 日期：2026-12-23
- 决策者：维护者（用户委托处理 R6）

## 背景

- R6 要求安装 `cargo-deny` 并跑通 `make security`。
- `cargo-deny 0.22.3` 的 advisories 检查因 `RUSTSEC-2026-0543`（chrono is unmaintained，所有版本受影响，无安全升级）失败。
- 本项目只使用 chrono 的本地时间格式化：顶栏「已同步 HH:MM」与列表时间 `format_minute`，替换成本低。

## 决策

- 移除 `chrono`，改用 `jiff 1.1.1`（`Timestamp`、`ZonedDateTime`、`TimeZone::system()`）完成毫秒时间戳/`SystemTime` 到本地时间的格式化。
- 不通过 `deny.toml` ignore 豁免该公告；`[advisories] ignore` 保持为空。

## 备选方案

- 在 `deny.toml` 忽略 `RUSTSEC-2026-0543`：隐藏了真实维护风险，且 `cargo audit` 仍会持续告警，不采纳。
- 使用已在依赖树中的 `time`（`local-offset` 特性）：进程为多线程（事件线程）时获取本地偏移存在已知 soundness 限制，可能失败或需要额外约束，不采纳。
- 只格式化为 UTC：会改变面向本机用户的时间显示语义，不采纳。

## 后果

- 依赖树新增 jiff 系列 crate，构建时间略增；`make verify`（112 tests）通过。
- `make security` 通过；仍保留 3 条上游依赖的 allowed warnings（`paste`、`lru`，见 93 R6），不影响门禁退出码。
- 时间显示逻辑集中在 `src/ui.rs`；后续如需时区/本地化能力可直接使用 jiff。

## 验证与回滚

- 验证：`make verify` 通过（112 tests）；`make security` 退出 0（`advisories ok, bans ok, licenses ok, sources ok`）。
- 回滚：恢复 `chrono = "0.4.46"` 并还原 `src/ui.rs` 的两处格式化实现；但 `make security` 会因 `RUSTSEC-2026-0543` 再次失败，除非补充显式豁免决策。
