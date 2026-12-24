# ADR-0002：使用 directories 统一解析平台目录

- 状态：Accepted
- 日期：2026-12-23
- 决策者：维护者（用户明确要求引入平台目录解析 crate，不手写 XDG 路径）

## 背景

- 配置路径与日志目录原先由代码手写 `XDG_CONFIG_HOME` / `XDG_STATE_HOME` / `HOME` 回退，只适用于 Unix。
- 原生 Windows 通常不设置 `HOME`/`XDG_*`，导致 `Config::load()` 返回 `NoConfigDir`，首次配置向导无法进入；日志也会被静默禁用。
- 手写分支还遗漏了 XDG 规范要求的“相对路径视为未设置”等细节。

## 决策

- 引入 `directories 6.0.0`，用 `ProjectDirs::from("", "", "jot-box")` 统一解析平台目录；业务代码不再直接读取 `XDG_*` / `HOME` 等目录环境变量来拼路径。
- 配置：`ProjectDirs::config_dir()/config.toml`。
  - Linux：`$XDG_CONFIG_HOME/jot-box/config.toml`，缺省 `~/.config/jot-box/config.toml`（与原行为兼容）。
  - macOS：`~/Library/Application Support/jot-box/config.toml`。
  - Windows：`%APPDATA%\jot-box\config\config.toml`。
- 日志目录：`ProjectDirs::state_dir()`，不可用时（macOS/Windows）回退 `data_local_dir()`。
  - Linux：`$XDG_STATE_HOME/jot-box/jot-box.log`，缺省 `~/.local/state/jot-box/jot-box.log`。
  - macOS：`~/Library/Application Support/jot-box/jot-box.log`。
  - Windows：`%LOCALAPPDATA%\jot-box\data\jot-box.log`。
- 解析函数集中在 `src/config.rs`（`config_path()` / `log_dir()`），`src/main.rs` 只调用 `config::log_dir()`。

## 备选方案

- 继续手写 macOS/Windows 分支（`APPDATA`、`USERPROFILE` 等）：重复实现平台规则，容易遗漏 XDG 边界条件，且与用户要求不符。
- 使用 `dirs`：只提供基础目录，`jot-box` 子目录与状态/数据回退规则仍需自己拼装。
- 继续只支持 Unix 路径：Windows 原生启动仍然失败。

## 后果

- Linux 现有配置与日志位置不变，无需迁移。
- macOS 配置位置改为系统惯例目录；若已有用户把配置放在 `~/.config/jot-box/config.toml`，需要手动移动（当前未发布，影响可忽略）。
- `config.rs` 的路径单测改为基于 `ProjectDirs::from_path` 的派生逻辑；Linux 下 XDG 细节由 `directories` 负责。
- 覆盖已有 `config.toml`：`save_setup_values` 使用 `tempfile::NamedTempFile::new_in` + `sync_all` + `persist` 替代 `std::fs::rename`；`persist` 在 Windows 下调用带 `MOVEFILE_REPLACE_EXISTING` 的 `MoveFileExW`，在 Unix 下调用 `rename`，两端都能覆盖已有文件且不残留临时文件（见 93 R8）。

## 验证与回滚

- 验证：`make verify` 通过；`src/config.rs` 单测覆盖配置/日志路径从 `ProjectDirs` 派生，以及覆盖已有 `config.toml` 保存后无临时文件残留。
- 回滚：移除 `directories` 依赖并恢复手写的 `XDG_CONFIG_HOME` / `HOME` 解析；Linux 行为不变，但 Windows/macOS 将回到不可用状态。
