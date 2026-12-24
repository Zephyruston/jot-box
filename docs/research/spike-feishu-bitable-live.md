# Spike: 飞书一键注册 + 多维表格 CRUD 在真实租户上可行吗？

Status: Done · Owner: jot-box · Date: 2026-12-22 · Outcome: **PASS-with-caveat**

## Question

验证 [91-impl-plan.md](../specs/91-impl-plan.md) Phase 0 的两个承重假设：

1. 官方一键注册流程（`lark-oapi` 的 `register_app` + 预填 `bitable:app`）能否让用户只打开链接/扫码确认就拿到可用凭据；
2. 用 `tenant_access_token` 访问新建多维表格时，token 新接口、字段 schema、`records/search` 返回形态、CRUD 与共享权限是否符合 [11-feishu-integration.md](../specs/11-feishu-integration.md) 与 [10-data-model.md](../specs/10-data-model.md) 的约定。

## Method

- 可运行产物：`/tmp/jot-box-spikes/feishu-bitable-live/spike.py`（一次性脚本，不进入仓库）；注册脚本使用 `uv run --with 'lark-oapi>=1.5.5' python`。
- 环境：真实飞书租户；Python 3 + 标准库 `urllib`；凭据仅从本地 `.env` 读取，日志不打印 secret/token。
- 步骤：运行 `register_app`（`app_preset.name="jot-box 灵感记录"`、`addons.preset=false`、`addons.scopes.tenant=["bitable:app"]`、`create_only=true`）→ 用户打开链接确认 → `POST /oauth/v3/token` → 建 Base/数据表/四字段 → 共享给注册用户 → `GET .../fields` → 新增测试记录 → `POST .../records/search`（`automatic_fields=true`）→ 更新状态/置顶/正文 → 再次搜索 → 删除 → 再次搜索。

## Findings

- ✅ 一键注册：脚本拿到确认链接，用户在飞书确认后返回 `client_id` / `client_secret` / `user_info.open_id`；无需进入开发者后台。确认页预填的 `bitable:app` 在 token 的 `scope` 中可见（实际为 `bitable:app auth:user.id:read`）。
- ✅ 新 token 接口：`POST https://accounts.feishu.cn/oauth/v3/token`，`application/x-www-form-urlencoded`，`grant_type=client_credentials` + `client_id` + `client_secret`；返回 `token_type: "Bearer"`、`expires_in: 7200`、`access_token`（JWT 形态，约 826 字符）。`access_token` 只在内存使用，未写入文档。
- ✅ 自动建表：`bitable:app` 允许 `POST /bitable/v1/apps` 创建 Base，并允许新增数据表、字段与删除默认表。新建表「灵感记录」字段校验结果为：`正文` type=1、`时间` type=1001（`date_formatter=yyyy-MM-dd HH:mm`）、`状态` type=3（选项 `只记录`/`开工中`/`已完结`）、`置顶` type=7。
- ✅ 共享：`POST /drive/v1/permissions/{app_token}/members?type=bitable`，`member_type=openid`、`perm=full_access`，成功把注册用户加入 Base；应用保持所有者，用户可管理。未实际执行所有者转移。
- ✅ 新增/更新/删除/搜索：
  - 新增返回 `data.record.record_id`；新增/更新响应的 `fields` 中文本为 `string`；
  - `records/search`（`page_size=500`，body `{"automatic_fields": true}`）返回 `items[].record_id`、`items[].fields`、`items[].created_time`、`has_more`；
  - 文本在搜索响应中是 `[{"text":"…","type":"text"}]`；
  - `时间`（创建时间字段）在搜索响应中直接是毫秒时间戳 `number`，且与记录级 `created_time` 一致；
  - 空表/删除后返回 `items: []`、`total: 0`、`has_more: false`。
- ✅ 更新按字段局部生效：`PUT .../records/{record_id}` 只含 `状态`/`置顶`/`正文` 时不会覆盖 `时间`；删除返回 `data.deleted: true`。
- ⚠️ 一键注册仍依赖租户审核策略；本次用户可正常确认并立即使用，但该流程不进入运行时/CI，仅在 Phase 0 使用。
- ⚠️ 本次仅验证 1 条记录与单页（`page_size=500`）；多页 `page_token` 与 429/写冲突重试留给 mock 集成测试/后续验证。

## Decision

**GO-with-caveat**：Phase 0 风险已退役；规格假设成立，修正如下实现规则：

- 文本解析必须同时接受列记录中的 `list[{type,text}]` 与写接口响应中的 `string`（[10-data-model.md](../specs/10-data-model.md) § 4 已有此规则，实现时写入测试）。
- 记录时间优先取 `fields["时间"]`（毫秒 number），缺失时回退 `items[].created_time`，再否则 `0`。
- `.env` 已由一次性脚本生成在本地并 `chmod 600`；不把 App Secret、token、`open_id` 写进仓库文档或日志。

## Risks identified

- 一键注册方法属于飞书官方 SDK 的设备授权流程，未来参数/确认页行为可能变化；本项目的运行时只依赖 `.env` 中的 App ID/Secret、app_token、table_id，不依赖注册脚本。
- 共享升级为「转移所有者」时，应用可能需要保留协作者权限；本次采用“应用保持所有者 + 用户 full_access”已满足个人使用，不阻塞 Phase 1。
- 手机端表单视图未创建；不影响 TUI 读写，后续可按需在飞书里手动添加只含「正文」的表单视图。