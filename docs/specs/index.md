# 规格索引 — jot-box 灵感记录器

本目录存放 jot-box 的编号规格集。小改动仍可使用 [`feature-template.md`](./feature-template.md)；跨模块/多阶段功能按编号规格执行。

## 规格目录

| 文件 | 类型 | 用途 |
| --- | --- | --- |
| [`00-prd.md`](./00-prd.md) | PRD | 问题、愿景、目标、非目标、成功指标、命名约定 |
| [`10-data-model.md`](./10-data-model.md) | 数据模型 | `Idea`/`Status`/`IdeaDraft`、飞书字段映射、排序/搜索/选择不变量 |
| [`11-feishu-integration.md`](./11-feishu-integration.md) | 组件设计 | 飞书鉴权、HTTP 超时/重试、schema 校验、记录 CRUD 与错误分类 |
| [`12-app-core.md`](./12-app-core.md) | 组件设计 | 配置、`AppState`/`Mode`/Action/Effect、reducer、异步编排、用户错误映射 |
| [`30-tui.md`](./30-tui.md) | 组件设计 | 终端生命周期、ratatui 布局、弹窗、键位映射、样式 |
| [`70-security.md`](./70-security.md) | 横切 | 凭据、日志脱敏、飞书权限最小化、威胁与缓解 |
| [`72-testing-strategy.md`](./72-testing-strategy.md) | 横切 | 单元/组件/UI 测试矩阵、mock 策略、真实环境 Demo 清单 |
| [`90-roadmap.md`](./90-roadmap.md) | 路线图 | 里程碑 M0/M1、退出标准、估算、交付暂停验收规则 |
| [`91-impl-plan.md`](./91-impl-plan.md) | 实施计划 | Phase 0–3 任务、退出标准、验证方式、依赖顺序理由 |
| [`93-improvements-review.md`](./93-improvements-review.md) | 延期清单 | 阶段外问题与规格缺陷（impl 评审后追加） |
| [`99-key-decisions.md`](./99-key-decisions.md) | 决策记录 | D1–D13 关键设计选择、备选方案与理由 |

相关目录：

- [`../research/survey-feishu-bitable-api.md`](../research/survey-feishu-bitable-api.md)：飞书多维表格 API 文档调研（GO-with-caveat，Phase 0 需 live 验证）。
- [`../delivery/README.md`](../delivery/README.md)：多模块交付状态、Demo 验收与证据的权威看板。
- [`../research/README.md`](../research/README.md)：研究备忘索引。
- [`../adr/README.md`](../adr/README.md)：架构决策记录模板（含 ADR-0001 chrono→jiff、ADR-0002 平台目录）。
- [`../../vendors/README.md`](../../vendors/README.md)：vendored 参考仓库。

## 阅读顺序

1. `00-prd.md`：确认问题和目标。
2. `10-data-model.md`：确认领域形状、飞书字段契约与排序/搜索规则。
3. `11-feishu-integration.md`：确认飞书鉴权、接口与错误/重试策略。
4. `12-app-core.md`：确认配置、状态机与异步编排。
5. `30-tui.md`：确认终端行为与键位。
6. `70-security.md`、`72-testing-strategy.md`：横切约束与验证方式。
7. `90-roadmap.md`：看里程碑与退出标准。
8. `91-impl-plan.md`：看当前 Phase 任务与验证。
9. 需要理解“为什么”时查 `99-key-decisions.md`。

## 构建顺序图

```text
┌──────────┐    ┌────────────────┐    ┌────────────────────────┐
│ 00 PRD   │───▶│ 10 Data Model  │───▶│ 11 Feishu Integration  │
└──────────┘    └───────┬────────┘    └───────────┬────────────┘
                        │                         │
                        ▼                         ▼
                ┌──────────────────────────────────────────┐
                │ 12 App Core（config / state / reducer）   │
                └──────────────────┬───────────────────────┘
                                   │
                                   ▼
                ┌──────────────────────────────────────────┐
                │ 30 TUI（terminal / ratatui / keymap）     │
                └──────────────────┬───────────────────────┘
                                   │
                    ┌──────────────┴──────────────┐
                    ▼                             ▼
          ┌──────────────────┐         ┌──────────────────┐
          │ M0 · MOD-001     │ ──────▶ │ M1 · MOD-002     │
          │ 采集闭环（只读+新建）│ 用户验收  │ 管理与搜索         │
          └──────────────────┘         └──────────────────┘
```

## 当前状态

- 规格：stable v1（用户已确认，2026-12-22）。
- Phase 0（飞书应用/表格配置 + live spike）：已完成；一键注册预填 `bitable:app`，自动创建 Base/表/四字段并共享给用户，配置就绪，live spike 通过（见 [`../research/spike-feishu-bitable-live.md`](../research/spike-feishu-bitable-live.md)）。
- 交付看板：`MOD-001`（M0）`ready`，`MOD-002`（M1）`draft`。详见 [`../delivery/README.md`](../delivery/README.md)。