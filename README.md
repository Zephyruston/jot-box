# jot-box

个人灵感记录 TUI：飞书多维表格是唯一数据源，电脑端在终端里读写，手机端直接在飞书里编辑同一张表。

当前状态：核心功能已完成并验收（MOD-001、MOD-002 均为 `verified`），详见[交付看板](docs/delivery/README.md)。

## 下载与安装

从 [GitHub Releases](https://github.com/Zephyruston/jot-box/releases) 下载对应平台的二进制压缩包：macOS（Apple Silicon / Intel）、Linux（x86_64 / aarch64）、Windows（x86_64）。

也可使用安装脚本：

macOS / Linux：

```bash
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/Zephyruston/jot-box/releases/latest/download/jot-box-installer.sh | sh
```

Windows PowerShell：

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://github.com/Zephyruston/jot-box/releases/latest/download/jot-box-installer.ps1 | iex"
```

也可以按下方[快速开始](#快速开始)从源码构建。

## 特性

- **终端内完成记录与管理**：查看列表、新建、编辑、循环切换状态、置顶、删除确认、搜索与帮助。
- **飞书是唯一数据源**：不维护本地数据库；每次写操作成功后自动刷新，手机端改动在终端按 `r` 即可看到。
- **首次启动配置向导**：缺少配置时在 TUI 内填写四项必填参数，保存后自动重载并连接飞书。
- **保存失败不丢内容**：写操作失败时保留编辑器中的正文，错误以可读提示展示。
- **终端状态可恢复**：正常退出、错误退出或 panic 后恢复 raw mode、光标与主屏幕。

## 前置条件

- Rust 工具链（stable，支持 edition 2024）与 Cargo。
- 一个飞书账号。
- 终端尺寸至少 64 列 × 16 行。

## 快速开始

### 1. 一键注册并自动配置

```bash
make register
```

首次运行会先构建 release 程序，随后终端直接给出飞书确认链接（也可发送到手机飞书打开）。确认后程序会调用飞书官方设备授权流程，自动完成：

- 创建企业自建应用「jot-box 灵感记录」，只申请 `bitable:app` 权限；
- 创建多维表格「灵感记录」及 `正文`、`时间`、`状态`、`置顶` 四个字段；
- 将多维表格以可管理权限共享给你；
- 将 `app_id`、`app_secret`、`bitable_app_token`、`bitable_table_id` 写入平台配置文件（Unix 权限 `600`）。

租户要求应用发布审核时，确认链接后需先通过管理员审核，程序会自动等待。已有配置文件时会提示并停止；确需重新初始化可运行 `make register ARGS="--force"`。

<details>
<summary>手动创建飞书应用（一键注册不可用时）</summary>

- 在[飞书开放平台](https://open.feishu.cn/)创建企业自建应用，开通 `bitable:app` 权限并发布。
- 新建多维表格，字段名必须精确匹配：

  | 字段名 | 类型 | 说明 |
  | --- | --- | --- |
  | `正文` | 多行文本 | 灵感正文 |
  | `时间` | 创建时间 | 显示格式 `yyyy-MM-dd HH:mm` |
  | `状态` | 单选 | 选项固定为 `只记录`、`开工中`、`已完结` |
  | `置顶` | 复选框 | 默认未勾选 |

- 确保应用能访问该表：应用为表格所有者，或在多维表格的「添加文档应用」中授予可管理权限（开启高级权限时尤其需要）。
- 从浏览器打开多维表格，地址形如 `https://<租户>.feishu.cn/base/<bitable_app_token>?table=<bitable_table_id>`，取其中的 `app_token` 与 `table_id`，启动时在配置向导中填写。

</details>

### 2. 构建并启动

```bash
cargo build --release --locked
./target/release/jot-box
```

配置就绪后会直接连接飞书并显示表里的灵感。若尚未写入配置，启动时会进入配置向导，依次填写 `app_id`、`app_secret`、`bitable_app_token`、`bitable_table_id`（`Enter` 下一项、`Ctrl+S` 保存、`Esc` 退出）。

### 3. 手机端

直接在飞书打开同一张多维表格即可读写；如需快速录入，可在飞书中为该表添加只含「正文」字段的表单视图。

## 使用

| 场景 | 按键 |
| --- | --- |
| 移动选中项 | `j` / `k`、方向键、`PgUp` / `PgDn`、`g` / `G`、`Home` / `End` |
| 新建 / 编辑选中项 | `n` / `e` 或 `Enter` |
| 状态循环 / 置顶 | `s` / `p` |
| 删除（需确认） | `d`，确认时 `y` 或 `Enter`，取消时 `n` 或 `Esc` |
| 搜索 | `/` 进入，输入关键字后 `Enter` 提交，`Esc` 取消 |
| 刷新 / 帮助 / 退出 | `r` / `?` / `q` 或 `Ctrl+C` |
| 编辑器内 | `Ctrl+S` 保存，`Esc` 取消；有未保存内容时需 `y` 放弃或 `n` 继续编辑 |

界面内按 `?` 可查看完整快捷键列表。

## 配置

配置目录由 `directories` 按平台解析，与启动目录无关：

| 平台 | 配置文件路径 |
| --- | --- |
| Linux | `$XDG_CONFIG_HOME/jot-box/config.toml`（缺省 `~/.config/jot-box/config.toml`） |
| macOS | `~/Library/Application Support/jot-box/config.toml` |
| Windows | `%APPDATA%\jot-box\config\config.toml` |

占位符示例见 [`config.example.toml`](config.example.toml)。配置向导保存时使用原子写入，Unix 权限为 `600`。

| 配置项 | 环境变量 | 必填 | 默认值 | 说明 |
| --- | --- | --- | --- | --- |
| `app_id` | `FEISHU_APP_ID` | 是 | — | 飞书应用 App ID |
| `app_secret` | `FEISHU_APP_SECRET` | 是 | — | 飞书应用 App Secret（向导中掩码输入） |
| `bitable_app_token` | `FEISHU_BITABLE_APP_TOKEN` | 是 | — | 多维表格 `app_token` |
| `bitable_table_id` | `FEISHU_BITABLE_TABLE_ID` | 是 | — | 数据表 `table_id` |
| `log_filter` | `RUST_LOG` | 否 | `info` | 日志过滤级别 |
| — | `NO_COLOR` | 否 | — | 存在且非空时禁用颜色，保留加粗/反显等文字修饰 |

`FEISHU_*` 与 `RUST_LOG` 环境变量优先于配置文件，空值不覆盖文件中的设置；程序不再读取当前目录的 `.env`。

## 开发

`Cargo.lock` 必须提交，构建和 CI 均使用 `--locked`。

```bash
make setup   # 安装 rustfmt、Clippy、拉取锁定依赖并安装 Git hooks
make dev     # 使用锁文件运行应用
make verify  # check + fmt-check + lint + test + release build
```

| 命令 | 用途 |
| --- | --- |
| `make check` | `cargo check --all-targets --all-features` |
| `make fmt` / `make fmt-check` | 格式化 / 检查格式 |
| `make lint` | 全部 target 和 feature 执行 Clippy，警告视为错误 |
| `make test` | 运行全部测试 |
| `make build` | 构建 release 二进制 |
| `make security` | 运行 `cargo audit` 与 `cargo deny check`（需要 `make tools` 安装 `cargo-audit`、`cargo-deny`） |

## 发布

推送 SemVer tag（如 `v0.1.0`）会触发 `.github/workflows/release.yml`，由 [cargo-dist](https://axodotdev.github.io/cargo-dist/) 构建 macOS（Apple Silicon / Intel）、Linux（x86_64 / aarch64）、Windows（x86_64）归档及 shell / PowerShell 安装脚本，并创建 GitHub Release。配置位于 [`dist-workspace.toml`](dist-workspace.toml)；可用 `dist plan` 本地检查将要发布的产物。

项目结构：

```text
src/     # 入口、配置与向导、领域模型、应用状态机、飞书客户端、终端界面
docs/    # 规格、研究备忘、ADR、交付看板与 AI 上下文
scripts/ # Git 提交信息校验脚本
```

提交与贡献规范见 [`CONTRIBUTING.md`](CONTRIBUTING.md) 与 [`AGENTS.md`](AGENTS.md)。

## 许可证

本项目采用 [MIT License](LICENSE)。

## 相关链接

- [规格索引](docs/specs/index.md)
- [交付看板](docs/delivery/README.md)
- [研究备忘](docs/research/README.md)
- [架构决策记录](docs/adr/README.md)
- [贡献指南](CONTRIBUTING.md)
- [安全政策](SECURITY.md)
- [AI 上下文](docs/ai/context.md)