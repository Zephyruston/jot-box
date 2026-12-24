# 30-tui: 终端界面与键位

Status: stable · Owner: jot-box · Depends on: [10-data-model.md](./10-data-model.md)、[12-app-core.md](./12-app-core.md)

## 1. Purpose

负责终端生命周期（raw mode、alternate screen、光标）、crossterm 事件线程、原始按键到 `Action` 的翻译、ratatui 布局与渲染。只读 `AppState`，不直接调用 `FeishuClient`，不把业务状态存在 UI 组件里。

## 2. 终端生命周期

```text
main（见 12-app-core § 3.3）
 ├─ 检查 stdout 是 TTY（std::io::IsTerminal）── 否 ─▶ stderr 错误 + exit(1)
 ├─ TerminalGuard::enter()
 │    enable_raw_mode()
 │    execute!(stdout, EnterAlternateScreen, Hide)
 │    安装 panic hook：先恢复终端，再调用原 hook
 ├─ 启动事件线程
 ├─ 事件循环（退出条件见 12-app-core § 7）
 └─ drop TerminalGuard（正常退出 / 错误传播 / panic 展开）
      disable_raw_mode()
      execute!(stdout, LeaveAlternateScreen, Show)
```

- `TerminalGuard` 的 `Drop` 必须幂等、best-effort（忽略恢复时的 IO 错误），保证不二次破坏终端。
- panic hook：保存 `std::panic::take_hook()`，新 hook 先调用与 `TerminalGuard::drop` 相同的恢复函数，再调用原 hook。不能吞掉 panic 信息。
- 进入 raw mode 后 Ctrl+C 是普通按键事件；按 30 § 6 映射为 `Quit` 或取消操作，而不是依赖 SIGINT 默认行为。
- 退出后不向 stdout 打印任何 TUI 残留内容；`NoConfigDir` / `Read` / `Parse` 等配置错误在进入终端 raw mode 之前写 stderr（见 12-app-core § 3.1）；`Missing` 则在 `TerminalGuard` 内进入首次配置向导（30 § 3.4）。
- 最小终端尺寸：`64 列 × 16 行`。小于该尺寸时整屏居中渲染 `终端窗口过小（当前 WxH，至少 64x16）`，此时主循环只派发 `q` / `Ctrl+C` 的 `Quit`，其他按键丢弃。

### 2.1 事件线程

- 独立 `std::thread` 循环 `crossterm::event::read()`；只处理 `KeyEventKind::Press`（忽略 Release/Repeat 或把 Repeat 视作 Press 由实现决定，测试锁定行为）。
- 通过 `tokio::sync::mpsc::UnboundedSender<InputEvent>` 发送：

```rust
pub enum InputEvent {
    Key(crossterm::event::KeyEvent),
    Resize { width: u16, height: u16 },
    Closed, // read() 返回 Err 或 EOF
}
```

- 主循环收到 `InputEvent` 后：
  - `Resize` → `AppEvent::Resize`，更新 `AppState.terminal_size`；
  - `Key` → `translate_key(&state, key) -> Option<Action>`，再交给 `app::update`；
  - `Closed` → `AppEvent::InputClosed`（等价 Quit；无写请求时直接强制退出，避免输入已断仍等待丢弃确认）。
- `translate_key` 是无 I/O 的纯函数，按 30 § 6 的当前 `phase`/`mode`/`busy` 决定映射，方便单元测试。

## 3. 正常界面布局

```text
┌ jot-box ─ 灵感记录 ───────────────────────────── 12 条 · 已同步 14:32 ┐  ← 顶栏（1 行）
│ 搜索: tui                                                             │  ← 仅 query 非空或 Search 模式显示
│ [错误] 网络错误：连接超时                                Esc 关闭      │  ← 仅 error 存在时显示（最多 2 行）
├───────────────────────────────────┬───────────────────────────────────┤
│ ★ [开工中] 12-22 14:30            │ 把灵感记录器做成 TUI，飞书多维表格  │
│   把灵感记录器做成 TUI，飞书多维表…│ 当唯一数据源，手机端直接编辑同一张表。│
│   [只记录] 12-22 09:12            │                                   │
│   周末去爬山的想法…                │ [开工中] · 2026-12-22 14:30 · 置顶  │
│                                   │                                   │
├───────────────────────────────────┴───────────────────────────────────┤
│ n 新建  e 编辑  s 状态  p 置顶  d 删除  / 搜索  r 刷新  ? 帮助  q 退出 │  ← 底栏（1 行）
└───────────────────────────────────────────────────────────────────────┘
```

- 垂直布局：顶栏 1 行；可选搜索栏 1 行；可选错误横幅（根据实际宽度取 1–2 行，最多 2 行，超限在第二行以省略号截断；编辑弹窗打开时不附加 `Esc 关闭` 提示）；主区域 `Min(1)`；可选 notice 行 1 行；底栏 1 行。
- 主区域水平切分：`Percentage(45)` 列表 / `Percentage(55)` 详情，使用 `ratatui::widgets::Block` 带边框与标题。
- 顶栏右侧显示 `N 条`；`Search` 模式或 `query` 非空时显示 `匹配 M / N 条`；`busy == Some(Refresh)` 显示 `同步中…`，`Some(Update)` 显示 `更新中…`，`Some(Delete)` 显示 `删除中…`（`Some(Create)` 由编辑器内 `保存中…` 覆盖）；否则 `last_synced_at` 存在时显示本地时间 `已同步 HH:MM`。
- 底栏按当前模式显示对应键位提示（Normal / Search）；弹窗模式（Editing / ConfirmDelete / Help）底栏留空，提示只由弹窗显示。

### 3.1 列表项

每条可见 `Idea` 渲染为两行（列表高度不够时列表滚动，不压缩行高）：

1. 元信息行：`★ `（置顶）或两个空格 + `[状态]` + 本地时间。时间格式：与当前年份相同用 `MM-DD HH:mm`，否则 `YYYY-MM-DD HH:mm`。
2. 预览行：正文折叠（换行和连续空白替换为单个空格）后按可用宽度截断，超出加 `…`。

- 状态始终以文字标签 `[只记录]` / `[开工中]` / `[已完结]` 显示，不依赖颜色区分。
- 选中行使用 `Modifier::REVERSED`（或等价高亮），并保证选中项滚动可见。
- 空列表：列表区域居中显示 `还没有灵感，按 n 记录第一条`。
- 搜索无结果：显示 `没有匹配「<query>」的灵感`。
- 加载中（`Phase::Starting`）：整屏居中显示启动动画：
  - 6 行 37 列 ASCII 小字 `jot-box`，按帧从左到右逐列揭示（事件循环每 70ms 递增 `startup_tick`，每帧揭示 2 列，约 1.3 秒完整显示）；
  - banner 下方显示 ASCII spinner（`| / - \`，每 2 帧切换）与 `正在连接飞书并校验表格…`，再下方显示 `q 退出`；
  - 完整揭示后 spinner 继续旋转，直到进入 `Ready` 或 `StartupError`；
  - 从 `StartupError` 按 `r` 重试回到 `Starting` 时，`startup_tick` 归零并重新播放动画；
  - `NO_COLOR` 下 banner 保留 `BOLD` 修饰、不使用颜色，动画与文字不变。

### 3.2 详情面板

- 选中项正文按宽度自动换行显示；空间不足时垂直裁剪，末尾显示 `…`。v1 不做详情面板滚动（按 `e` 可查看/编辑全文）。
- 元信息行放在详情底部：`[状态] · YYYY-MM-DD HH:mm · 置顶/未置顶`（时间未知显示 `未知时间`）。
- 无选中项时详情区为空或显示提示。

### 3.3 启动错误屏（`Phase::StartupError`）

整屏居中偏左显示：

```text
无法连接灵感表格
<error.summary>
<error.hint（如有）>

检查项：FEISHU_APP_ID / FEISHU_APP_SECRET / FEISHU_BITABLE_APP_TOKEN / FEISHU_BITABLE_TABLE_ID
表格字段要求：正文（多行文本）、时间（创建时间）、状态（单选：只记录/开工中/已完结）、置顶（复选框）

r 重试    q 退出
```

### 3.4 首次配置向导（`render_setup`）

当 `Config::load()` 返回 `Missing` 时，在进入应用事件循环前同步运行首次配置屏（不启动 crossterm 事件线程，主线程直接 `crossterm::event::read()`，只处理 `KeyEventKind::Press`）：

- 小于 64x16 时走统一的 `终端窗口过小` 提示；否则整屏 `Clear`，居中绘制约 84% × 70%（最小高度 16 行）的 `Block::bordered()` 弹窗，标题 `jot-box 首次配置`。
- 内容自上而下：说明文字、`保存位置：<config.toml 路径>`、四个字段行、错误行、键位提示。字段顺序固定为 `飞书 App ID`、`飞书 App Secret`、`多维表格 app_token`、`数据表 table_id`；当前字段以 `> ` 前缀 + `Cyan`/`BOLD` 高亮，其余 `BOLD`；输入值超宽时保留尾部窗口并加前导 `…`，用 `Frame::set_cursor_position` 在活动字段末尾显示光标。
- `App Secret` 以等长 `*` 掩码显示；其他字段明文显示。预填配置文件中已有的值（`config::load_setup_values`）。
- 空项保存时在字段下方显示红色 `BOLD` 错误 `请先填写：<缺失字段标签>`，编辑后清空错误；写入失败显示错误（不含字段值）。写入沿用平台配置文件路径（`directories` 解析，12-app-core § 3.1）、权限与保留 `log_filter` 的规则。
- 保存成功后清屏，再由应用创建新的 `Terminal` 进入启动动画并继续同步；`Esc` / `Ctrl+C` 退出向导并返回退出码 0，不写入文件。
- `NO_COLOR` 下禁用颜色、保留 `BOLD`/`DIM`。

```text
┌jot-box 首次配置──────────────────────────────────────┐
│填写下面 4 项飞书配置，保存后会自动连接并校验表格。    │
│保存位置：<平台配置目录>/jot-box/config.toml（Linux 示例）│
│                                                       │
│> 飞书 App ID       : cli_xxxxxxxx                     │
│  飞书 App Secret   : ************                      │
│  多维表格 app_token: bascnxxxxxxxxxxxxxxxxxxxx         │
│  数据表 table_id   : tblxxxxxxxxxxxxxx                 │
│                                                       │
│Enter 下一项/保存  Tab/↑↓ 切换  Ctrl+S 保存            │
│Ctrl+U 清空  Esc 退出                                  │
└───────────────────────────────────────────────────────┘
```

## 4. 弹窗与覆盖层

打开弹窗时先整屏 `Clear`（不渲染背景列表、顶栏、底栏，避免弹窗四周露出背景文字碎片），再居中绘制弹窗；宽度不超过终端宽度，高度不超过终端高度。

| 弹窗 | 标题 | 内容 | 提示 |
| --- | --- | --- | --- |
| 编辑器（新建） | `新建灵感` | 多行 `TextArea`，满宽自动换行，显示光标；底部 `字符数 n/100000`；错误在底部红字/`[错误]` 前缀 | `Ctrl+S 保存    Esc 取消`；`saving` 时显示 `保存中…`；`confirm_discard` 时替换为 `放弃未保存的修改？ y 放弃 / n 继续编辑` |
| 编辑器（编辑） | `编辑灵感` | 同上，预填原正文 | 同上 |
| 删除确认 | `删除灵感` | 显示元信息 + 正文前 3 行预览（截断） | `y 确认删除    n / Esc 取消` |
| 帮助 | `快捷键` | 分组列出 Normal / Search / Editor / 确认键位（30 § 6） | `Esc / ? 关闭` |

- 编辑器占终端约 80% × 80%，最小可用高度 12 行；以 `tui_textarea::TextArea` 作为编辑缓冲与逻辑光标模型，UI 按可用宽度做软换行（含 CJK 双宽与 Tab）、在可视区域内滚动，并用 ratatui `Frame::set_cursor_position` 绘制光标；`saving` 时隐藏终端光标；错误区最多 2 行（超限第二行省略）。
- Search 模式下搜索栏显示光标；Normal 模式下隐藏光标。
- `notice` 不单独做 toast，显示在底栏上方/底栏左侧（如 `已保存`），下一次操作清空（reducer 在开始新操作时清空）。

## 5. 样式

- 只使用终端默认前景/背景 + 命名 ANSI 颜色（如 Status：`Todo=Reset/Dim`、`InProgress=Yellow`、`Done=Green`；错误 `Red`；选中 `REVERSED`）；不使用固定 RGB/背景色，保证浅色和深色主题可读。
- 当环境变量 `NO_COLOR` 存在且非空时，禁用所有颜色 `fg/bg` 样式，只保留 `BOLD` / `DIM` / `REVERSED` 等修饰符；状态文字标签仍然完整可见。
- 每次事件处理后重绘整屏（ratatui 差量刷新），窗口 Resize 自动重绘。

## 6. 键位映射（`translate_key`）

### 6.1 全局规则

- `busy` 为 `Create/Update/Delete`（写操作进行中）或 `mode == Editing` 且 `saving == true`：所有键忽略（包括 `Ctrl+C`、`Esc`、`q`）。
- 终端尺寸小于 64x16（且当前不在写操作/保存中）：仅 `q`、`Ctrl+C` → `Action::Quit`，其余忽略。
- `Phase::StartupError`：`r` → `Action::Refresh`；`q`/`Ctrl+C` → `Quit`；其余忽略。
- `Phase::Starting`：`q`/`Ctrl+C` → `Quit`；其余忽略。
- Normal 的字母动作忽略 Ctrl/Alt 修饰键（`Ctrl+C/d/u` 为明确特例）；其余表中的普通特殊键（`Enter` / `Esc` / `Backspace` / `Delete` / 方向键等）同样忽略 Ctrl/Alt 修饰键，仅显式列出的 `Ctrl+…` 特例除外。

### 6.2 Normal

字母键仅在无 Ctrl/Alt 时生效（`Ctrl+d` / `Ctrl+u` 为翻页特例）。

| 按键 | Action |
| --- | --- |
| `q`、`Ctrl+C` | `Quit` |
| `j` / `↓` | `Move(Down)` |
| `k` / `↑` | `Move(Up)` |
| `PgDn`、`Ctrl+d` | `Move(PageDown)` |
| `PgUp`、`Ctrl+u` | `Move(PageUp)` |
| `g`、`Home` | `Move(First)` |
| `G`、`End` | `Move(Last)` |
| `n` | `NewIdea` |
| `e`、`Enter` | `EditSelected` |
| `s` | `CycleStatus` |
| `p` | `TogglePin` |
| `d` | `RequestDelete` |
| `/` | `OpenSearch` |
| `r` | `Refresh` |
| `?` | `OpenHelp` |
| `Esc` | `DismissError`（有错误先清错误，否则清空搜索过滤） |

### 6.3 Search

| 按键 | Action |
| --- | --- |
| 可打印字符（无 Ctrl/Alt） | `SearchChar(c)` |
| `Backspace` | `SearchBackspace` |
| `Enter` | `SearchSubmit` |
| `Esc`、`Ctrl+C` | `SearchCancel` |
| 其他 | 忽略 |

### 6.4 Editing

`confirm_discard == true` 时：

| 按键 | Action |
| --- | --- |
| `y` / `Y` | `EditorDiscardConfirm(true)` |
| `n` / `N`、`Esc` | `EditorDiscardConfirm(false)` |
| 其他 | 忽略 |

否则（正常编辑）：

| 按键 | Action |
| --- | --- |
| 可打印字符（无 Ctrl/Alt） | `EditorInsert(c)`（含 `q`、`y`、`n` 等普通字符） |
| `Enter` | `EditorNewline` |
| `Backspace` | `EditorBackspace` |
| `Delete` | `EditorDelete` |
| 方向键 | `EditorMove` |
| `PgUp` / `PgDn` | `EditorMove(PageUp / PageDown)`（固定 5 行，与 12 §5 一致） |
| `Home` / `End` | `EditorHome` / `EditorEnd` |
| `Ctrl+S` | `EditorSave` |
| `Esc`、`Ctrl+C` | `EditorCancel`（脏内容触发丢弃确认） |
| 其他 | 忽略 |

### 6.5 ConfirmDelete

| 按键 | Action |
| --- | --- |
| `y` / `Y`、`Enter` | `ConfirmDelete` |
| `n` / `N`、`Esc` | `CancelDelete` |
| `Ctrl+C` | `Quit`（此时未开始写请求） |
| 其他 | 忽略 |

### 6.6 Help

| 按键 | Action |
| --- | --- |
| `Esc`、`?`、`Enter`、`q` | `CloseHelp` |
| `Ctrl+C` | `Quit` |
| 其他 | 忽略 |

### 6.7 Setup（首次配置向导，`translate_setup_key`）

| 按键 | SetupAction |
| --- | --- |
| 可打印字符（无 Ctrl/Alt/裸 Meta） | `Insert(c)`（忽略控制字符，单字段上限 512 字符） |
| `Backspace` | `Backspace` |
| `Ctrl+U` | `ClearField` |
| `Tab`、`↓`、`Enter`（非末项） | `NextField`（末项 `Enter` 等同 `Save`，由状态机 `Confirm` 处理） |
| `Shift+Tab`、`↑` | `PrevField` |
| `Ctrl+S` | `Save` |
| `Esc`、`Ctrl+C` | `Quit` |
| 其他（含 Alt 组合与未列出的 Ctrl 组合） | 忽略 |

## 7. 交叉引用

- ← Depends on: [10-data-model.md](./10-data-model.md)、[12-app-core.md](./12-app-core.md)
- ↔ Testing: [72-testing-strategy.md](./72-testing-strategy.md)（ratatui `TestBackend` 渲染测试、键位纯函数测试）
- ↔ Decisions: [99-key-decisions.md](./99-key-decisions.md)