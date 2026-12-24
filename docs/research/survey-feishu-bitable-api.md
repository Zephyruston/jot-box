# Survey: 飞书多维表格 OpenAPI 用于 TUI 读写

Status: Done · Owner: jot-box · Date: 2026-12-22 · Outcome: **GO-with-caveat**

## Question

jot-box 需要在本地 Rust TUI 中以应用身份读写一个飞书多维表格（Base）：列出记录、新增、更新、删除、校验表结构；并且手机端可以在同一张表里直接编辑。需要确认：

1. 自建应用如何获取访问凭证，当前推荐接口是什么；
2. 需要哪些权限、如何让应用访问目标多维表格；
3. 记录查询/增删改的接口路径、分页、字段值格式；
4. 是否存在未验证、必须在写代码前用真实凭据确认的假设。

## Sources

- 飞书开放平台：多维表格概述（2025-05-07 更新）<https://open.feishu.cn/document/server-docs/docs/bitable-v1/bitable-overview?lang=zh-CN>
- 飞书开放平台：自建应用获取 tenant_access_token（英文页，2026-10-14 更新）<https://open.feishu.cn/document/uAjLw4CM/ukTMukTMukTM/authentication-management/access-token/tenant_access_token>
- 飞书开放平台：获取访问凭证（2025-05-20 更新）<https://open.feishu.cn/document/server-docs/api-call-guide/calling-process/get-access-token?lang=zh-CN>
- 飞书开放平台：查询记录（2025-05-08 更新）<https://open.feishu.cn/document/docs/bitable-v1/app-table-record/search?lang=zh-CN>
- 飞书开放平台：新增记录（2025-07-21 更新）<https://open.feishu.cn/document/server-docs/docs/bitable-v1/app-table-record/create?lang=zh-CN>
- 飞书开放平台：多维表格记录数据结构（2025-04-01 更新）<https://open.feishu.cn/document/docs/bitable-v1/app-table-record/bitable-record-data-structure-overview?lang=zh-CN>
- 飞书开放平台：列出字段（2025-07-21 更新）<https://open.feishu.cn/document/server-docs/docs/bitable-v1/app-table-field/list?lang=zh-CN>
- 飞书开放平台：API 权限列表（含 `bitable:app` 与 `base:record:*` 说明）<https://open.feishu.cn/document/ukTMukTMukTM/uYTM5UjL2ETO14iNxkTN/scope-list?lang=zh-CN>
- 飞书开放平台：企业自建应用开发流程（2025-05-30 更新）<https://open.feishu.cn/document/home/introduction-to-custom-app-development/self-built-application-development-process?lang=zh-CN>
- 飞书开放平台：一键创建应用（Python，2026-07-17 更新）<https://open.feishu.cn/document/mcp_open_tools/scan-to-create-an-app-in-one-click>
- 飞书开放平台：本地调用 OpenAPI MCP（含 `bitable:app` 可创建多维表格/数据表）<https://open.feishu.cn/document/uAjLw4CM/ukTMukTMukTM/mcp_integration/mcp_installation?lang=zh-CN>
- 飞书开放平台：转移云文档所有者（接受 `bitable:app`）<https://open.feishu.cn/document/server-docs/docs/permission/permission-member/transfer_owner.md?lang=zh-CN>

## Findings

### 1. 访问凭证

- ✅ 自建应用使用 `tenant_access_token` 以应用身份调用 OpenAPI。旧的 `POST /open-apis/auth/v3/tenant_access_token/internal` 仍出现在旧文档中，但 2026-10-14 更新的官方页面给出了新的 OAuth 2.0 Client Credentials 接口：
  - `POST https://accounts.feishu.cn/oauth/v3/token`
  - 请求体字段：`grant_type=client_credentials`、`client_id`（即 App ID）、`client_secret`（即 App Secret）；支持 `application/x-www-form-urlencoded`（推荐）或 JSON。
  - 成功响应：`access_token`、`expires_in`（秒）、`token_type: "Bearer"`、可选 `scope`；调用 OpenAPI 时使用 `Authorization: Bearer <access_token>`。
  - 文档明确说明新版本 token 为 JWT 格式、长度显著变长，响应字段是 `access_token` 而不是旧的 `tenant_access_token`，并建议按 `expires_in` 缓存复用（上限 2 小时），不要硬编码有效期。
- ⚠️ 新旧接口的兼容/启用条件尚未用真实应用实测；Phase 0 必须用真实凭据验证新接口返回格式。实现优先使用新接口，失败时按错误信息排查而不是静默回退到旧接口。

### 2. 权限与访问范围

- ✅ 记录读写与字段读取都可以使用 `bitable:app`（「查看、评论、编辑和管理多维表格」，高级权限，支持应用身份/用户身份）；也可拆成 `base:record:retrieve`（查询记录）、`base:record:create`、`base:record:update`、`base:record:delete`、`base:field:read`。实现默认申请 `bitable:app`，减少权限碎片。
- ✅ 官方概述说明：使用 `tenant_access_token` 访问 Base 时，应用必须是 Base 的所有者或协作者，否则调用失败；若 Base 开启高级权限，还需通过「添加文档应用」给应用可管理权限，否则可能出现调用成功但查询结果为空。
- ⚠️ 自建应用发布需要企业管理员审核；个人/小团队环境下通常由本人同时作为管理员完成。应用发布与权限生效属于 Phase 0 的用户操作，不能在 CI 中自动验证。

### 3. 记录接口

- ✅ 查询记录：`POST /open-apis/bitable/v1/apps/{app_token}/tables/{table_id}/records/search`
  - 查询参数：`page_size`（默认 20，最大 500）、`page_token`；接口频率限制 20 次/秒。
  - 请求体支持 `field_names`、`sort`、`filter`、`automatic_fields`（是否返回记录级 `created_time` 等）。
  - 响应：`data.items[]`（含 `record_id`、`fields`、可选 `created_time`）、`data.has_more`、`data.page_token`。
  - 注意：当 `filter` 或 `sort` 非空时会忽略 `view_id` 并作用于全表。
- ✅ 新增记录：`POST /open-apis/bitable/v1/apps/{app_token}/tables/{table_id}/records`，请求体 `{"fields": {...}}`；写文本传字符串，单选传选项名文本，复选框传 boolean。
- ✅ 更新记录：`PUT /open-apis/bitable/v1/apps/{app_token}/tables/{table_id}/records/{record_id}`，同样使用 `{"fields": {...}}`。
- ✅ 删除记录：`DELETE /open-apis/bitable/v1/apps/{app_token}/tables/{table_id}/records/{record_id}`。
- ✅ 列出字段：`GET /open-apis/bitable/v1/apps/{app_token}/tables/{table_id}/fields`，用于启动时校验表结构；接口频率限制 20 次/秒，支持分页。
- ✅ 文档列出的部分错误码：`1254290`（TooManyRequest）、`1254291`（Write conflict，建议避免并发读写）、`1254302`（缺少高级权限）、`1254041`（TableIdNotFound）、`1254045`（FieldNameNotFound）、`1255040`（Request timed out）、`1254607`（Data not ready）；另外 `1254301` 等与高级权限相关。

### 4. 字段值格式

- ✅ 字段类型：文本 `1`、单选 `3`、日期 `5`、复选框 `7`、创建时间 `1001`、最后更新时间 `1002`。
- ✅ 文本字段：写入时是 `string`；返回时是 `list of object`（如 `[{"text":"…","type":"text"}]`），单个单元格最多 10 万个字符。
- ✅ 单选字段：字符串选项名；写入新选项值会自动创建新选项。
- ✅ 复选框：boolean。
- ✅ 创建时间字段（type `1001`）：毫秒 Unix 时间戳 number，由飞书自动填充，不应由写接口传入；创建时间字段的 `date_formatter` 可设为 `"yyyy-MM-dd HH:mm"`。
- ⚠️ 需要 Phase 0 实测确认：`records/search` 的 `fields["时间"]` 是否直接返回毫秒时间戳、以及记录级 `created_time` 在 `automatic_fields=true` 时是否稳定返回，以便作为兜底。

### 5. 建议的表结构

| 字段名 | 类型 | 说明 |
| --- | --- | --- |
| 正文 | 多行文本（type 1） | 灵感正文，必填，非空 |
| 时间 | 创建时间（type 1001） | 飞书自动记录创建时间，`yyyy-MM-dd HH:mm` 展示 |
| 状态 | 单选（type 3） | 选项固定为 `只记录`、`开工中`、`已完结` |
| 置顶 | 复选框（type 7） | 默认未勾选 |

手机端可额外创建一个只包含「正文」的表单视图用于快速录入；表单元数据不参与 TUI 逻辑。

### 6. 一键创建应用与自动准备表格（2026-12-22 补充调研）

- ✅ 官方 Python SDK `lark-oapi`（≥1.5.5）提供 `lark.register_app`（基于 OAuth 2.0 Device Authorization Grant，RFC 8628）：调用后返回一个验证链接/二维码；用户在飞书或 Lark 打开并确认后，SDK 轮询返回 `client_id`（App ID）、`client_secret`（App Secret）以及可选 `user_info.open_id` / `tenant_brand`，无需手动进开发者后台创建应用。
- ✅ `register_app` 支持 `app_preset`（预填应用名称、描述、头像）与 `addons`（预填 `scopes.tenant` / `scopes.user`、事件、回调）；预填内容显示在确认页，用户确认后生效。`addons.preset=false` 使用最小模板，只保留显式声明的配置；`create_only=true` 只允许新建应用。SDK 只校验结构，不校验 scope 名，未知权限会被平台忽略。
- ✅ 候选注册参数：`app_preset.name="jot-box 灵感记录"`、`app_preset.desc="个人灵感记录器（只访问指定多维表格）"`、`addons.preset=false`、`addons.scopes.tenant=["bitable:app"]`、`create_only=true`。
- ✅ `bitable:app` 可用于创建多维表格（`bitable.v1.app.create`）、数据表和记录；应用创建的 Base 中应用天然是所有者。云文档所有者转移接口接受 `bitable:app`，可把 Base 转给注册返回的用户 `open_id`；另一种做法是保留应用为所有者，把用户加为全权限协作者。Phase 0 需确认转移后应用仍可读写，必要时追加应用自身为协作者。
- ⚠️ 一键流程仍受租户自建应用发布/审核规则约束：扫码用户是管理员或命中免审规则时确认后即生效；否则可能进入管理员审核。该流程只用于 Phase 0 一次性准备环境，不进入应用运行时或 CI。
- ⚠️ 上述 `register_app`、最小模板、`bitable:app` 确认结果与建表/共享接口未用真实租户验证；Phase 0 先 live 验证，失败则回退为手动在开发者后台创建应用与建表。

## Decision

**GO-with-caveat**：以官方文档为准先设计规格，Phase 0 必须用真实自建应用和真实多维表格做一次 live spike（新增 → 列记录 → 更新 → 删除 → 字段校验），优先验证一键注册与自动建表，再验证：

1. 新 token 接口 `https://accounts.feishu.cn/oauth/v3/token` 的请求/响应；
2. `records/search` 对文本、单选、复选框、创建时间字段的返回形态，以及 `automatic_fields=true` 的 `created_time`；
3. 应用作为 Base 所有者或协作者并开通 `bitable:app` 后能正常读写；
4. 一键注册确认页是否真正带上 `bitable:app` 并即时生效；若租户审核/接口行为不符，回退手动操作并记录原因。

尚未验证时的实现规则：

- 规格采用新 token 接口、`bitable:app`、启动时字段校验、客户端分页拉取与本地排序/过滤；
- 写请求不因网络超时自动重试，避免重复记录；
- 若 live spike 发现字段返回形态与上述不一致，先回写本备忘和规格再写对应代码。

## Risks identified

- 飞书开发者后台改版或权限名称变化：Phase 0 手工确认，以控制台实际文案为准。
- 多维表格开启高级权限后应用数据为空：需要在 Base 右上角「添加文档应用」并授予可管理权限。
- 并发写入冲突（`1254291`）：TUI 限制同一时间只有一个写请求；用户快速连续操作时禁用按钮并等待刷新完成。
- 创建时间字段在部分旧版表格中可能不存在：启动 schema 校验会给出明确错误，要求用户按规格建字段。