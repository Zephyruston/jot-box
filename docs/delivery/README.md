# 交付跟踪

本目录追踪多模块项目的当前交付状态、Demo 和验收证据。

- 当前状态、Demo 验收、依赖、阻塞和下一步以本文件的模块看板为准。
- 模块范围、Demo 契约、验收条件和证据历史以 `modules/MOD-NNN-*.md` 为准。
- 项目目标与里程碑以 `../specs/00-prd.md`、`../specs/90-roadmap.md` 为准。
- 小功能无需强制使用本目录。

## 状态

`draft → ready → in_progress → demoable → verified`

- `draft`：意图已识别，但范围、依赖或阻塞性未知尚未解决。
- `ready`：范围、依赖、Demo 和验收条件完整，可以开始实现。
- `in_progress`：实现已开始，尚无有效 Demo 证据。
- `demoable`：约定 Demo 已实际得到预期结果，并有证据记录；首次进入时必须停止并等待用户验收。
- `verified`：用户已接受 Demo，且全部验收条件、相关质量门禁和适用的独立评审均有证据。

`blocked` 不是状态。阻塞写入看板和模块证据日志，不覆盖当前成熟度。

“Demo 验收”独立记录为 `— / pending / accepted / changes_requested`。每个模块 Demo 后设为 `pending` 并立即停止；只有用户明确接受并授权继续后才可恢复工作。Phase/M0 批量指令不能豁免。

## 当前焦点

- 当前里程碑：无（M0 与 M1 均已完成并验收，Phase 0–3 关闭）。
- 当前状态：没有待实现或待验收模块。
- 当前工作范围：规格已确认（stable v1，2026-12-22）；Phase 0–3 全部完成。MOD-001 已 `verified`（E-008/E-009）；MOD-002 已完成实现、独立评审修复、真实飞书 Demo 与用户验收（E-002–E-006），看板为 `MOD-002 = verified + accepted`；当前无进行中模块、无待验收 Demo、无阻塞，M0 / M1 均已验收闭环。

## 模块看板

| ID | 模块 | 里程碑 | 状态 | Demo 验收 | 阻塞 | 下一步 | 卡片 |
| -- | ---- | ------ | ---- | --------- | ---- | ---- | ---- |
| MOD-001 | 飞书灵感采集闭环 | M0 | verified | accepted | 无 | 已完成并验收（E-009） | [MOD-001](./modules/MOD-001-feishu-capture.md) |
| MOD-002 | 灵感管理与搜索 | M1 | verified | accepted | 无 | 已完成并验收（E-006）；M0 / M1 交付闭环 | [MOD-002](./modules/MOD-002-idea-management.md) |

模块 ID 使用 `MOD-NNN`，永久稳定、不复用。卡片文件名为
`modules/MOD-NNN-<lower-kebab-slug>.md`。没有真实模块时保持此表为空，不添加示例进度。

## 更新规则

1. 状态或 Demo 验收变化必须同时更新本表和对应模块的证据日志。
2. 进入 `demoable` 前记录真实命令或操作、预期结果、实际结果、日期和来源。
3. 每次 Demo 后将验收设为 `pending` 并停止；Agent 不得自行验收或继续下一模块。
4. 用户接受、要求修改和授权继续均追加证据；修改后重新 Demo、重新验收。
5. 进入 `verified` 前核对用户 Demo 验收、所有 AC、相关质量门禁和适用的独立评审。
6. 代码存在不等于 Demo 已运行；Demo 已运行不等于用户已验收或模块已验证。
7. 实质范围变化先回到 spec；新能力优先创建新模块，不重写旧模块历史。
8. 证据不记录秘密、令牌、隐私数据或无关的完整日志。

## 使用 delivery Skill

读取 `.agents/skills/delivery/SKILL.md`，可以请求：

- 汇总当前进度和下一步（默认只读）。
- 从已确认规格建立或补充模块台账。
- 执行或记录一个模块的 Demo。
- 审核模块是否具备 verified 证据。
- 在研究结论或计划变化后更新阻塞和交付顺序。