# AGENTS.md — Rust

本文件是 Rust 项目的 AI 编码助手和人类贡献者规范。开始修改前，同时阅读 `docs/ai/context.md`。

## 项目定制区

<!-- PROJECT_CUSTOMIZATION_START -->
维护者可在此添加常用技术栈、指定 crate 和版本、目录边界、禁止事项及额外验收要求。
技术选型与下方默认约定冲突时，以本区为准并补充 ADR；安全约束不得降低。本区未填写时，不推断额外偏好。
<!-- PROJECT_CUSTOMIZATION_END -->

## 项目基线

- 名称：`jot-box`
- 目标：A terminal user interface (TUI) idea recorder backed by Feishu Bitable.
- 形态：终端交互应用；飞书多维表格为唯一数据源，TUI 与手机飞书双向读写同一张表。
- 默认栈：Rust 2024、ratatui、crossterm、tokio、reqwest（rustls）、tui-textarea、serde、thiserror、jiff、directories。
- 入口：`src/main.rs`；可测试逻辑放在 `src/lib.rs` 及其模块中，集成测试位于 `tests/`。

## 工作方式

1. 先阅读相关代码和测试，再提出最小可行修改；不要凭文件名猜测实现。
2. 跨模块改动、公共 API 变化或新增基础设施前，先依据 `docs/specs/feature-template.md` 或 `.agents/skills/spec/SKILL.md` 明确范围。
3. 新增重要 crate、替换框架或改变架构边界时，在 `docs/adr/` 添加 ADR。
4. 优先复用现有配置、错误类型、tracing 和测试模式，不平行引入第二套机制。
5. 修改后更新受影响的文档和 AI 上下文，不留下刻意失败但未说明的测试。

## Agent Skills 与规格流程

跨模块、公共 API 变化、新基础设施或多阶段功能，先按本地 Skill 走流程，不要直接开写：

- 规格：读取 `.agents/skills/spec/SKILL.md`，在 `docs/specs/` 产出编号规格集和 `91-impl-plan.md`。
- 研究：读取 `.agents/skills/research/SKILL.md`，在 `docs/research/` 写备忘，上游代码 vendor 到 `vendors/`。
- 实现：读取 `.agents/skills/impl/SKILL.md`，一次实现一个 Phase，完成后做独立评审。
- 交付：读取 `.agents/skills/delivery/SKILL.md`，在 `docs/delivery/` 维护模块看板和证据；每个模块 Demo 后暂停，由用户验收并授权继续。

`make doc-backend` 当前输出 `local`。多模块项目用 `docs/delivery/` 追踪模块状态、Demo 和证据；没有实际证据不得声称 Demo 或 verified。小功能仍可直接使用 `docs/specs/feature-template.md`。

## Rust 工程约束

- 优先复用当前 crate；新增依赖必须有明确收益。依赖尽可能使用最新版本：添加依赖使用原生命令 `cargo add <crate>`，不在 `Cargo.toml` 手工填写版本，并提交 `Cargo.lock`。
- 应用和库代码不使用 `unwrap`、`expect` 或隐式 panic 处理可恢复错误；错误类型保持可匹配、可测试。
- 不在异步任务中执行阻塞 IO 或长 CPU 任务；必须阻塞时使用明确的边界并说明理由。
- 新任务和外部连接必须有取消、超时及资源释放路径；保留优雅退出和 tracing span。
- 不通过新增 `allow` 或 Clippy 豁免隐藏警告；确需豁免时限定范围并解释原因。

## 通用工程约束

- 配置与日志目录由 `directories`（`ProjectDirs`）统一解析平台路径，业务代码不手写 XDG/HOME 拼接；配置可由环境变量覆盖，凭据、`.env` 和真实客户数据不得入库。
- 不在日志中记录密钥、完整认证头、请求体或敏感个人信息。
- 外部输入必须在边界校验；公共行为或对外接口变化必须同步文档和测试。
- 数据库访问、外部调用和后台任务在引入时必须设置超时、重试边界和可观测性。
- 避免在尚无第二个使用方时设计通用抽象层。

## 常用命令

| 命令 | 用途 |
| --- | --- |
| `make setup` | 安装 rustfmt、Clippy 并获取锁定依赖 |
| `make register` | 一键注册飞书应用、创建多维表格与字段并写入配置（`ARGS="--force"` 可覆盖） |
| `make dev` | 使用锁文件启动应用 |
| `make fmt` / `make fmt-check` | 格式化 / 检查 rustfmt |
| `make check` | 检查全部 target 和 feature |
| `make lint` | 全部 target 和 feature 上执行 Clippy，警告视为错误 |
| `make test` | 使用锁文件运行全部测试 |
| `make build` | 构建 release 二进制 |
| `make verify` | `check` + `fmt-check` + `lint` + `test` + `build` |
| `make tools` | 安装 cargo-audit 和 cargo-deny |
| `make audit` | 审计漏洞、许可证和依赖来源 |
| `make security` | 等同 `make audit` |
| `make doc-backend` | 输出规格文档后端（本模板为 `local`） |

## 提交与隐私检查

- Use Conventional Commits for new commits.
- Commit messages must be written entirely in English, including the type, scope, subject, body, and footer.
- Run `make setup` or `make hooks` after cloning to install Git hooks. Commits must pass formatting and lint checks; pre-push runs the test suite.
- The commit-msg hook enforces Conventional Commits and rejects non-ASCII text, including Chinese characters and emoji, anywhere in the committed message.
- Commit messages must not contain `Co-Authored-By` trailers or any AI attribution; the commit-msg hook rejects these lines.
- 每次执行 `git commit` 前，必须激活并完整阅读 `.agents/skills/secret-scan/SKILL.md`，按流程检查暂存改动是否包含凭据或隐私泄露；扫描通过，或剩余项均被确认为假阳性并由用户明确接受后，才能提交。
- 仓库开源或首次公开推送前，读取 `.agents/skills/open-source-audit/SKILL.md` 做全仓库隐私、Git 历史与打包面审计。
- 若通过 `dev-template skills <agent>` 生成专用目录，则读取 `.<agent>/skills/secret-scan/SKILL.md`。不得用 `--no-verify`、降低阈值或批量忽略绕过检查；扫描未完成时不要提交，并明确说明原因。

## 完成定义

- 需求范围内的行为已实现，未顺手修改无关模块。
- 正常路径、关键错误路径和边界条件有适当测试。
- `make verify` 通过；无法运行时明确说明原因，不把建议运行写成已经通过。
- 按 Phase 实现时，阶段退出标准有可观察证据；独立评审发现已修复或进入 `docs/specs/93-improvements-review.md`。
- 若本次工作对应已跟踪的交付模块，已同步 `docs/delivery/` 看板和模块证据；没有证据不得声称 Demo 或 verified。
- 配置、公共接口、架构或操作方式变化已同步到对应文档。
- 变更不包含秘密、临时调试输出、`target/` 等生成缓存或无关文件。
