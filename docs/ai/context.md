# 项目上下文

> 这是 AI 助手快速恢复上下文的事实来源。只记录稳定、已确认的信息；临时推理和聊天过程不写入此处。

## 已确认事实

- 项目名称：`jot-box`。
- 项目目标：个人灵感记录 TUI，飞书多维表格是唯一数据源；电脑端用 TUI，手机端直接用飞书读写同一张表。
- 当前版本：`0.1.2`。
- 用户已确认需求：字段为正文、时间、状态（只记录 / 开工中 / 已完结）、置顶；支持搜索；接受全走飞书、不做本地存储；技术栈 `ratatui + crossterm + reqwest`。
- 并发与写入策略：单人自用，不会同时在电脑与手机写同一条灵感；采用乐观并发（不加锁、不引入版本号或冲突合并，最后写入生效）；TUI 不做界面乐观更新，保存成功后再刷新。
- 当前状态：规格集 `docs/specs/` 已确认（stable v1）；Phase 0 完成（一键注册、自动建表/共享、`.env`、live spike）；Phase 1 完成（只读列表，证据 E-003/E-004）；Phase 2 完成（新建灵感弹窗、写后刷新、保存失败保留正文，`make verify` 73 tests 通过；独立评审 codebuddy deepseek-v4.1-flash 两轮 PASS，有效问题已修复，证据 E-005）；Phase 3 完成（灵感管理与搜索，96 tests，独立评审修复与真实飞书 Demo，证据 MOD-002 E-002–E-004）；用户于 2026-12-23 回复“验收通过”（MOD-002 E-006）；`MOD-001 = verified`（accepted），`MOD-002 = verified`（accepted）；M0 / M1 与 Phase 0–3 全部完成，无待验收 Demo。R6 已关闭（2026-12-23）：本机已安装 `cargo-deny 0.22.3`，`chrono` 因 `RUSTSEC-2026-0543` 已由 `jiff` 替换（ADR-0001），`make security` 通过；剩余 3 条 `cargo audit` allowed warnings 来自 ratatui 0.29 传递依赖，见 `docs/specs/93-improvements-review.md`。
- 本地与 CI 的统一命令定义在 `Makefile`。
- 跨模块/多阶段功能的规格位于 `docs/specs/`，研究备忘位于 `docs/research/`。
- 多模块项目的交付状态和证据位于 `docs/delivery/`，模块看板是该目录的 `README.md`。
- `.agents/skills/{spec,research,impl,delivery}/SKILL.md` 定义了从规格到交付的工作流。
- 配置：目录由 `directories::ProjectDirs::from("", "", "jot-box")` 统一解析（ADR-0002）——Linux `$XDG_CONFIG_HOME/jot-box/config.toml`（缺省 `~/.config/jot-box/config.toml`，`chmod 600`）、macOS `~/Library/Application Support/jot-box/config.toml`、Windows `%APPDATA%\jot-box\config\config.toml`；日志目录 `config::log_dir()`（`state_dir` 不可用时回退 `data_local_dir`）。进程环境变量优先覆盖（空环境变量不覆盖文件值）；不再读取当前目录 `.env`。启动目录不影响配置读取。首次启动 `Config::load()` 返回 `Missing` 时在 TUI 中进入首次配置向导（`src/setup.rs` + `ui::render_setup`），保存后清屏并重新加载继续启动。
- 开源或首次公开推送前使用 `.agents/skills/open-source-audit/SKILL.md` 审计全仓库隐私、Git 历史与打包面；日常提交前使用 `secret-scan`。

## 架构边界

- 入口与装配：`src/main.rs`（配置/首次配置向导、日志、终端、事件循环）。
- 首次配置：`src/setup.rs`（四字段表单状态机与校验；`config::save_setup_values` 原子写入 `0600` 的平台配置，Unix 权限位）。
- 一键初始化：`src/register.rs`（`jot-box --register [--force]` / `make register`）：飞书设备授权链接注册应用（`bitable:app`、`create_only`）→ 创建多维表格与四字段 → 共享给用户 → 复用 `config::save_setup_values` 写入平台 `config.toml`（`0600` 原子写入）；已有配置需 `--force`。新增直接依赖 `base64`、`flate2` 用于 addons 参数 gzip+base64url。
- 领域模型：`src/model.rs`（`Idea`/`Status`/`IdeaDraft`、排序、搜索、校验）。
- 飞书集成：`src/feishu/`（新版 OAuth token 接口、Bitable 记录 CRUD、schema 校验、错误分类）。
- 应用内核：`src/app.rs`（`AppState`/`Mode`/Action/Effect、纯 reducer、busy 守卫、错误映射）。
- 终端界面：`src/terminal.rs` + `src/ui.rs` + `src/editor.rs`（ratatui 渲染、crossterm 事件线程、键位翻译）。
- 模块依赖方向：`model` ← `feishu`、`app` ← `ui`/`terminal`/`main`；`app` 不依赖 ratatui/crossterm/reqwest。

## 当前非目标

- 不做本地数据库、离线队列、双向同步引擎。
- 不做飞书机器人、事件订阅/实时推送、多表切换。
- 不做标签、提醒、AI 整理、富文本渲染、附件/图片/语音。
- 不做自动创建或迁移飞书表结构；只做启动校验。
- 不规划 HTTP 服务、容器化或微服务拆分。

## 已知扩展点

- 新架构决策：复制 ADR 模板并记录备选方案、后果和回滚方式。
- 新外部依赖：明确配置、超时、重试边界和失败语义。
- 关键规格：`docs/specs/index.md` 是导航入口；`91-impl-plan.md` 的 Phase 0–3 均已完成；MOD-001 与 MOD-002 均 verified + accepted。

## 变更记录

- 初始模板：建立工程骨架、测试、容器化和 AI 协作规范。
- 清理模板：移除 HTTP 示例代码、OpenAPI 契约、健康检查测试、容器配置和对应文档，项目转向 TUI。
- 规格设计：确定飞书多维表格灵感记录器方案，产出编号规格集、API survey 研究备忘与 M0/M1 交付看板。
- Phase 0：完成官方一键注册（预填 `bitable:app`）、自动建表/共享、`.env` 与真实 CRUD live spike，证据写入 `docs/research/spike-feishu-bitable-live.md`。
- Phase 1：完成基础层与只读列表（60 tests 通过，真实 PTY 只读启动成功）；独立评审完成并修复有效问题，规格缺口/延期项记录在 `docs/specs/93-improvements-review.md` 与 `docs/research/review-phase-1.md`。
- Phase 2：完成新建灵感闭环与评审修复（提交 `a0932ca`、`4c76c8c`，73 tests）；真实飞书完成 M0 Demo，MOD-001 已由用户验收为 `verified`。
- Phase 3：完成灵感管理与搜索（编辑/丢弃确认/状态/置顶/删除确认/搜索/帮助，提交 `88d470f`、`a0e1a5b`，96 tests）；两轮独立评审完成；真实飞书完成 MOD-002 Demo（E-003/E-004）；用户于 2026-12-23 验收通过（E-006），`MOD-002 = verified + accepted`；R4/R5 关闭，R6 保留。
- 启动动画：`Phase::Starting` 屏改为逐列揭示 6 行 ASCII `jot-box` banner + ASCII spinner 的 tick 驱动动画（`main` 事件循环 70ms tick，`ui::render` 新增 `startup_tick` 参数）；`NO_COLOR` 下保留 BOLD，规格 30 §3.1 已同步。
- 弹窗重影修复：打开编辑器/删除确认/帮助弹窗时改为整屏 `Clear` 后只绘制弹窗，不再渲染底层列表/顶栏/底栏，避免周围露出背景文字碎片；规格 30 §4 同步。
- 配置迁移（breaking change）：移除 `dotenvy` 与 cwd `.env` 读取，改为 `$XDG_CONFIG_HOME/jot-box/config.toml`（缺省 `~/.config/jot-box/config.toml`，TOML，`deny_unknown_fields`），环境变量仍优先覆盖；`Config::load()` 替代 `Config::from_env()`；`.env.example` 替换为 `config.example.toml`，规格 12 §3.1、70、72 与 README/AGENTS 同步。
- Windows 覆盖保存修复（R8）：`save_setup_values` 改用 `tempfile::NamedTempFile::persist`（Unix `rename`，Windows `MoveFileExW(MOVEFILE_REPLACE_EXISTING)`）原子覆盖已有 `config.toml`，移除手写 `config.toml.tmp` + `std::fs::rename`；`tempfile` 提升为运行时依赖；新增覆盖保存单测，规格 12 §3.1、ADR-0002 与 93 R8 同步。
- 平台目录统一：引入 `directories 6.0.0`，`src/config.rs` 用 `ProjectDirs::from("", "", "jot-box")` 解析配置与日志目录（`config_path()` / `log_dir()`），移除手写的 `XDG_*` / `HOME` 拼接；`src/main.rs` 日志目录改用 `config::log_dir()`；ADR-0002，同步规格 12/30/70/72/99/00、README、AGENTS 与 `config.example.toml`。
- R6 关闭（2026-12-23）：安装 `cargo-deny 0.22.3`；`make security` 暴露 `RUSTSEC-2026-0543`（chrono unmaintained），按 ADR-0001 迁移本地时间格式化到 `jiff 1.1.1`（`src/ui.rs`、`Cargo.toml`、`Cargo.lock`）；`make verify` 112 tests 通过，`make security` 退出 0；R6 关闭。
- 首次配置向导：`ConfigError::Missing` 时在 TUI 内预填并编辑 4 个必填项（App Secret 掩码、`Enter` 下一项、`Ctrl+S` 保存、`Esc` 退出），保存保留 `log_filter` 并以 `0600` 原子写入；清屏后重新加载进入启动动画。`ui::render_setup` + `terminal::translate_setup_key` + `setup` 状态机，规格 12 §3.1/§3.3、30 §3.4/§6.7、70、72 与 README 同步。
- 文档整理（2026-12-24）：README 当前状态同步为 `make verify` 122 tests，并补充启动动画与首次配置向导说明；新增「快速开始」（飞书应用/字段准备、构建启动、配置向导、手机端表单视图）；`config.example.toml` 权限由 `600` 调整为 `644`（真实配置仍由向导以 `0600` 写入）。验证 `~/.config/jot-box/config.toml` 可正常启动（真实 `records.search` 200，`q` 退出码 0）后删除仓库根目录遗留的 `.env`（代码已不再读取）。
- 一键注册引导（2026-12-24）：改为纯 Rust 实现 `src/register.rs` 与 `jot-box --register [--force]`（`make register` 执行 `cargo run --release --locked -- --register`），设备授权、建应用/建表/字段、共享与配置写入全部在进程内完成，新增 8 个 wiremock/单测；移除 Python 注册脚本与 uv 前置；README 快速开始、Makefile、AGENTS 同步。
- 发布分发（2026-12-24）：接入 cargo-dist 0.32.0（`dist-workspace.toml` + `.github/workflows/release.yml` + ADR-0003）；推送 `v*` tag 自动构建 macOS（arm64/x64）、Linux（arm64/x64）、Windows x64 归档与 shell/PowerShell 安装脚本并创建 GitHub Release；`Cargo.toml` 补充 `repository` 与 dist 元数据，README 增加下载/安装与发布说明。修复 macOS arm64 使用已退役 `macos-14` runner 的问题：通过 `github-custom-runners` 改用 `macos-latest`（`macos-15` 排队过久），以 `v0.1.2` 发布。
