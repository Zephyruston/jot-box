# 研究备忘

本目录存放前期研究备忘，由 `.agents/skills/research/SKILL.md` 产出。

## 文件命名

- `spike-<slug>.md`：单问题、限时验证，≤ 2 页。
- `study-<slug>.md`：对一个或多个 vendored 仓库的深潜，3–10 页。
- `survey-<slug>.md`：纯 Web/文档调研，注明来源日期。

## 索引

| 备忘 | 结论 | 日期 |
| ---- | ---- | ---- |
| [survey-feishu-bitable-api.md](./survey-feishu-bitable-api.md) | GO-with-caveat：飞书多维表格 OpenAPI 路线可行；Phase 0 需用真实凭据验证新版 OAuth token 接口与 `records/search` 字段返回形态 | 2026-12-22 |
| [spike-feishu-bitable-live.md](./spike-feishu-bitable-live.md) | PASS-with-caveat：一键注册 + `bitable:app` + 自动建表/共享 + 真实 token/字段/CRUD 全部通过；文本解析需兼容 search 的 list 与写响应的 string | 2026-12-22 |
| [review-phase-1.md](./review-phase-1.md) | PASS（无 P0/P1）：独立评审发现 3 P2 + 3 P3，5 条已修复，R7 延期 Phase 2 | 2026-12-22 |
| [review-phase-2.md](./review-phase-2.md) | PASS（无 P0；1 P1 + 多项 P2/P3 全部在本阶段修复；R7 关闭，弹窗/软换行/光标/输入关闭等问题修复并补测） | 2026-12-22 |
| [review-phase-3.md](./review-phase-3.md) | 无 P0（1 P1 + 3 P2 + 多项 P3 全部在本阶段修复；R4/R5 关闭，96 tests） | 2026-12-22 |

## 约定

- 每条行为断言引用 `vendors/<repo>/路径:行` 或可复现的输出。
- 每条性能断言带数字、单位和基准命令。
- 备忘结论要能落到规格或决策里；不要只写“需要更多调查”。
- 上游代码放在仓库根目录 `vendors/`，固定 commit，不直接修改。