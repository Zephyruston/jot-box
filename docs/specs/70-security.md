# 70-security: 安全与凭据处理

Status: stable · Owner: jot-box · Depends on: [11-feishu-integration.md](./11-feishu-integration.md)、[12-app-core.md](./12-app-core.md)

## 1. 资产

| 资产 | 敏感级 | 存放位置 | 保护要求 |
| --- | --- | --- | --- |
| `FEISHU_APP_SECRET` | 高 | 平台配置文件 `config.toml`（Unix 权限 600）或环境变量 | 不入库、不打印、不进日志/错误/终端界面、不写进崩溃信息 |
| `tenant_access_token` | 高 | 仅进程内存（`TokenManager`） | 不落盘、不日志、不进 URL；`Debug` 脱敏 |
| 灵感正文 | 中（个人隐私） | 仅飞书多维表格 + TUI 内存快照 | 不写本地文件、不日志、错误消息不包含正文 |
| `FEISHU_APP_ID`、`app_token`、`table_id` | 低-中 | 平台配置文件/环境变量 | 可出现在配置错误提示中，但不随请求日志外泄 |

## 2. 凭据流程

```text
平台配置目录（`directories` 解析，见 12 §3.1）`/config.toml` / 环境变量 ──▶ Config（SecretString，Debug=***）
                        │
                        ▼
              POST accounts.feishu.cn/oauth/v3/token
              form body: grant_type, client_id, client_secret（TLS）
                        │
                        ▼
              access_token（内存缓存，到期前 5 分钟刷新）
                        │
                        ▼
              Authorization: Bearer <token> ──▶ open.feishu.cn
```

- 只通过 HTTPS 访问 `accounts.feishu.cn` 与 `open.feishu.cn`；使用 rustls。
- 不在 URL query 中传递 `client_secret` 或 `access_token`。
- 错误消息只包含飞书错误码、错误描述（截断至 200 字符）和本地端点名，不包含请求头/body。
- 配置文件建议权限 `chmod 600`；`config.example.toml` 只含占位符。首次配置向导保存时在 Unix 下以 `0600` 创建配置（必要时以 `0700` 创建目录），经同目录临时文件 + `sync_all` + rename 原子落盘；写入错误不包含字段值。
- 首次配置向导中 `App Secret` 以等长 `*` 掩码显示，不输出明文，也不进入日志/错误提示；保存路径仅显示平台配置路径。
- `config.example.toml` 只含占位符。
- 仓库开源/推送前按 `AGENTS.md` 执行 `secret-scan` 与 `open-source-audit`。

## 3. 飞书侧权限最小化

- 应用只申请 `bitable:app`（或等价的 `base:record:*` + `base:field:read`），不申请通讯录、IM、云盘等无关权限。
- 应用只访问目标多维表格（作为可管理协作者，或由应用创建并作为所有者后把用户设为全权限协作者），不授予全租户文档权限。
- 若由应用自动创建 Base：应用保持最小访问，注册返回的用户 `open_id` 获得全权限；不把 App Secret 写入 Base 描述、文档或日志。
- 高级权限开启时，必须通过「添加文档应用」将应用加入 Base，否则接口可能返回空数据；这是用户设置步骤，不是代码绕过项。

## 4. 威胁与缓解

| 威胁 | 缓解 |
| --- | --- |
| App Secret 误提交 | 配置在仓库外的平台用户配置目录；`.gitignore` 仍忽略 `.env`/`.env.*` 与仓库内 `/config.toml`；提交前 `secret-scan` |
| 终端/日志泄露 token 或正文 | `SecretString` 脱敏；tracing 只写元数据；不 log 请求/响应 body；错误摘要截断 |
| 误删除灵感 | 删除前必须 `d` → `y` 二次确认；不做快捷键直接删除 |
| 写超时导致重复记录 | 写请求不自动重试；超时提示先刷新确认；同一时间只允许一个写操作 |
| 并发写冲突 | 单在途网络操作（`busy` 状态机）+ 写成功后刷新 |
| 恶意/错误服务端响应 | 解析边界严格校验 `code`、`record_id`、字段类型；坏记录降级默认值并 warn，不 panic |
| 依赖漏洞 | `Cargo.lock` 锁定；CI 执行 `cargo audit` / `cargo deny check`；`make security` |

## 5. 非目标

- 不提供多用户隔离、访问控制或审计日志（个人工具，飞书账号本身即权限边界）。
- 不对本地终端做防肩窥处理。
- 不实现系统钥匙串集成；凭据来自平台配置文件或环境变量（如未来需要可另立 ADR）。

## 6. 交叉引用

- ← Depends on: [11-feishu-integration.md](./11-feishu-integration.md)、[12-app-core.md](./12-app-core.md)
- ↔ Research: [survey-feishu-bitable-api.md](../research/survey-feishu-bitable-api.md)
- ↔ Testing: [72-testing-strategy.md](./72-testing-strategy.md)