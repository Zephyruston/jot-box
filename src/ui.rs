//! Ratatui rendering: read-only list, detail panel, startup and error screens.

use std::path::Path;

use jiff::{Timestamp, ZonedDateTime, tz::TimeZone};
use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Clear, Paragraph, Wrap};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::app::{
    AppState, Busy, EditState, MIN_TERMINAL_HEIGHT, MIN_TERMINAL_WIDTH, Mode, Phase, UserError,
};
use crate::editor::EditBuffer;
use crate::model::{Idea, MAX_CONTENT_CHARS, Status, visible_ideas};
use crate::setup::{SetupField, SetupState};

pub fn render(frame: &mut Frame<'_>, state: &AppState, no_color: bool, startup_tick: u64) {
    let area = frame.area();
    if area.width < MIN_TERMINAL_WIDTH || area.height < MIN_TERMINAL_HEIGHT {
        render_too_small(frame, area);
        return;
    }
    match &state.phase {
        Phase::Starting => render_starting(frame, area, startup_tick, no_color),
        Phase::StartupError(err) => render_startup_error(frame, area, err, no_color),
        Phase::Ready => render_ready(frame, area, state, no_color),
    }
}

/// Render the first-run setup wizard shown when required config is missing.
pub fn render_setup(frame: &mut Frame<'_>, state: &SetupState, path: &Path, no_color: bool) {
    let area = frame.area();
    if area.width < MIN_TERMINAL_WIDTH || area.height < MIN_TERMINAL_HEIGHT {
        render_too_small(frame, area);
        return;
    }
    frame.render_widget(Clear, area);
    let modal = overlay_rect(area, 84, 70, 16);
    let block = Block::bordered().title("jot-box 首次配置");
    let inner = block.inner(modal);
    frame.render_widget(block, modal);
    if inner.width < 20 || inner.height < 10 {
        return;
    }
    let inner_width = inner.width as usize;
    let accent = if no_color {
        Style::default().add_modifier(Modifier::BOLD)
    } else {
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD)
    };
    let dim = if no_color {
        Style::default().add_modifier(Modifier::DIM)
    } else {
        Style::default().fg(Color::DarkGray)
    };
    let error_style = if no_color {
        Style::default().add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::Red).add_modifier(Modifier::BOLD)
    };

    let mut lines: Vec<Line> = vec![
        Line::from(""),
        Line::from("填写下面 4 项飞书配置，保存后会自动连接并校验表格。"),
        Line::from(Span::styled(
            truncate_width(&format!("保存位置：{}", path.display()), inner_width),
            dim,
        )),
        Line::from(""),
    ];
    let label_width = SetupField::ALL
        .iter()
        .map(|field| field.label().width())
        .max()
        .unwrap_or(0);
    let prefix_width = 2 + label_width + 2;
    let value_width = inner_width.saturating_sub(prefix_width + 1).max(8);
    let mut cursor: Option<(u16, u16)> = None;
    for (idx, field) in SetupField::ALL.iter().enumerate() {
        let row = lines.len();
        let active = idx == state.active;
        let marker = if active { "> " } else { "  " };
        let label = field.label();
        let padded_label = format!(
            "{label}{}",
            " ".repeat(label_width.saturating_sub(label.width()))
        );
        let raw_value = state.display_value(idx);
        let (shown, cursor_offset) = if active {
            let shown = tail_window(&raw_value, value_width);
            let offset = prefix_width + shown.width();
            (shown, Some(offset))
        } else {
            (truncate_width(&raw_value, value_width), None)
        };
        if let Some(offset) = cursor_offset {
            let x = inner
                .x
                .saturating_add(u16::try_from(offset).unwrap_or(u16::MAX))
                .min(inner.x + inner.width.saturating_sub(1));
            let y = inner
                .y
                .saturating_add(u16::try_from(row).unwrap_or(u16::MAX))
                .min(inner.y + inner.height.saturating_sub(1));
            cursor = Some((x, y));
        }
        lines.push(Line::from(vec![
            Span::styled(marker, accent),
            Span::styled(
                padded_label,
                if active {
                    accent
                } else {
                    Style::default().add_modifier(Modifier::BOLD)
                },
            ),
            Span::raw(": "),
            Span::raw(shown),
        ]));
    }
    lines.push(Line::from(""));
    if let Some(error) = &state.error {
        lines.push(Line::from(Span::styled(
            truncate_width(error, inner_width),
            error_style,
        )));
    } else {
        lines.push(Line::from(""));
    }
    lines.push(Line::from(Span::styled(
        truncate_width("Enter 下一项/保存  Tab/↑↓ 切换  Ctrl+S 保存", inner_width),
        dim,
    )));
    lines.push(Line::from(Span::styled(
        truncate_width("Ctrl+U 清空  Esc 退出", inner_width),
        dim,
    )));
    frame.render_widget(Paragraph::new(Text::from(lines)), inner);
    if let Some((x, y)) = cursor {
        frame.set_cursor_position((x, y));
    }
}

fn render_too_small(frame: &mut Frame<'_>, area: Rect) {
    let message = format!(
        "终端窗口过小（当前 {}x{}，至少 {}x{}）",
        area.width, area.height, MIN_TERMINAL_WIDTH, MIN_TERMINAL_HEIGHT
    );
    let rect = centered_rect(area, area.height.min(3));
    frame.render_widget(
        Paragraph::new(Text::from(message))
            .alignment(Alignment::Center)
            .wrap(Wrap { trim: false }),
        rect,
    );
}

const SPLASH_ART: [&str; 6] = [
    "  _       _          _               ",
    " (_) ___ | |_       | |__   _____  __",
    " | |/ _ \\| __|      | '_ \\ / _ \\ \\/ /",
    " | | (_) | |_       | |_) | (_) >  < ",
    "_/ |\\___/ \\__|      |_.__/ \\___/_/\\_\\",
    "|__/                                 ",
];
const SPLASH_COLUMNS: usize = 37;
const SPLASH_COLUMNS_PER_TICK: usize = 2;
const SPLASH_SPINNER: [&str; 4] = ["|", "/", "-", "\\"];

fn splash_revealed_columns(tick: u64) -> usize {
    let steps = usize::try_from(tick)
        .unwrap_or(usize::MAX)
        .saturating_add(1);
    steps
        .saturating_mul(SPLASH_COLUMNS_PER_TICK)
        .min(SPLASH_COLUMNS)
}

fn render_starting(frame: &mut Frame<'_>, area: Rect, tick: u64, no_color: bool) {
    let revealed = splash_revealed_columns(tick);
    let banner_style = if no_color {
        Style::default().add_modifier(Modifier::BOLD)
    } else {
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD)
    };
    let status_style = if no_color {
        Style::default()
    } else {
        Style::default().fg(Color::Yellow)
    };
    let mut lines: Vec<Line> = SPLASH_ART
        .iter()
        .map(|row| {
            let prefix: String = row.chars().take(revealed).collect();
            Line::from(Span::styled(prefix, banner_style))
        })
        .collect();
    let spinner =
        SPLASH_SPINNER[usize::try_from(tick / 2).unwrap_or(usize::MAX) % SPLASH_SPINNER.len()];
    lines.extend([
        Line::from(""),
        Line::from(Span::styled(
            format!("{spinner} 正在连接飞书并校验表格…"),
            status_style,
        )),
        Line::from(""),
        Line::from("q 退出"),
    ]);
    let rect = centered_rect(area, u16::try_from(lines.len()).unwrap_or(u16::MAX));
    frame.render_widget(
        Paragraph::new(Text::from(lines)).alignment(Alignment::Center),
        rect,
    );
}

fn render_startup_error(frame: &mut Frame<'_>, area: Rect, err: &UserError, no_color: bool) {
    let error_style = if no_color {
        Style::default().add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::Red).add_modifier(Modifier::BOLD)
    };
    let mut lines = vec![
        Line::from(Span::styled("无法连接灵感表格", error_style)),
        Line::from(err.summary.clone()),
    ];
    if let Some(hint) = &err.hint {
        lines.push(Line::from(hint.clone()));
    }
    lines.extend([
        Line::from(""),
        Line::from("检查项：FEISHU_APP_ID / FEISHU_APP_SECRET / FEISHU_BITABLE_APP_TOKEN / FEISHU_BITABLE_TABLE_ID"),
        Line::from("表格字段要求：正文（多行文本）、时间（创建时间）、状态（单选：只记录/开工中/已完结）、置顶（复选框）"),
        Line::from(""),
        Line::from("r 重试    q 退出"),
    ]);
    let inner = Block::bordered().inner(area);
    frame.render_widget(
        Paragraph::new(Text::from(lines)).wrap(Wrap { trim: false }),
        Rect {
            x: inner.x + 2.min(inner.width.saturating_sub(1)),
            y: inner.y + 1.min(inner.height.saturating_sub(1)),
            width: inner.width.saturating_sub(4),
            height: inner.height.saturating_sub(2),
        },
    );
}

fn render_ready(frame: &mut Frame<'_>, area: Rect, state: &AppState, no_color: bool) {
    // Modals own the whole screen: clear first so background list/header/footer fragments
    // cannot bleed through around the modal border.
    match &state.mode {
        Mode::Editing(edit) => {
            frame.render_widget(Clear, area);
            render_editor_modal(frame, area, edit, no_color);
            return;
        }
        Mode::ConfirmDelete { .. } => {
            frame.render_widget(Clear, area);
            render_delete_modal(frame, area, state, no_color);
            return;
        }
        Mode::Help => {
            frame.render_widget(Clear, area);
            render_help_modal(frame, area, no_color);
            return;
        }
        Mode::Normal | Mode::Search => {}
    }
    let show_search = !state.query.is_empty() || matches!(state.mode, Mode::Search);
    let error_lines = state
        .error
        .as_ref()
        .map(|error| error_banner_lines(error, area.width as usize, true))
        .unwrap_or_default();
    let mut constraints = vec![Constraint::Length(1)];
    if show_search {
        constraints.push(Constraint::Length(1));
    }
    if !error_lines.is_empty() {
        constraints.push(Constraint::Length(
            u16::try_from(error_lines.len()).unwrap_or(2),
        ));
    }
    constraints.push(Constraint::Min(1));
    if state.notice.is_some() {
        constraints.push(Constraint::Length(1));
    }
    constraints.push(Constraint::Length(1));
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints(constraints)
        .split(area);
    let mut idx = 0;
    render_header(frame, chunks[idx], state);
    idx += 1;
    if show_search {
        render_search(frame, chunks[idx], state, no_color);
        idx += 1;
    }
    if let Some(error) = &state.error {
        render_error_banner(frame, chunks[idx], error, no_color, true);
        idx += 1;
    }
    render_body(frame, chunks[idx], state, no_color);
    idx += 1;
    if let Some(notice) = &state.notice {
        render_notice(frame, chunks[idx], notice, no_color);
        idx += 1;
    }
    render_footer(frame, chunks[idx], state, no_color);
}

fn render_header(frame: &mut Frame<'_>, area: Rect, state: &AppState) {
    let visible = visible_ideas(&state.records, &state.query);
    let mut parts = vec![format!("jot-box — 灵感记录  {} 条", state.records.len())];
    if !state.query.is_empty() || matches!(state.mode, Mode::Search) {
        parts.push(format!(
            "匹配 {} / {} 条",
            visible.len(),
            state.records.len()
        ));
    }
    if matches!(state.busy, Some(Busy::Refresh)) {
        parts.push("同步中…".to_owned());
    } else if matches!(state.busy, Some(Busy::Update)) {
        parts.push("更新中…".to_owned());
    } else if matches!(state.busy, Some(Busy::Delete)) {
        parts.push("删除中…".to_owned());
    } else if let Some(time) = state.last_synced_at
        && let Ok(local) = ZonedDateTime::try_from(time)
    {
        parts.push(format!("已同步 {}", local.strftime("%H:%M")));
    }
    let text = truncate_width(&parts.join(" · "), area.width as usize);
    let style = Style::default().add_modifier(Modifier::BOLD);
    frame.render_widget(Paragraph::new(Span::styled(text, style)), area);
}

fn render_search(frame: &mut Frame<'_>, area: Rect, state: &AppState, no_color: bool) {
    let prefix = "搜索: ";
    let editing = matches!(state.mode, Mode::Search);
    let total_width = area.width as usize;
    let prefix_width = prefix.width();
    let content_width = total_width.saturating_sub(prefix_width);
    let (display_query, cursor_offset) = if editing {
        // Reserve one cell for the terminal cursor after the query.
        let max_query_width = content_width.saturating_sub(1);
        if state.query.width() <= max_query_width {
            (state.query.clone(), prefix_width + state.query.width())
        } else if max_query_width == 0 {
            (
                String::new(),
                prefix_width.min(total_width.saturating_sub(1)),
            )
        } else {
            let mut tail: Vec<char> = Vec::new();
            let mut used = 0usize;
            let budget = max_query_width.saturating_sub(1);
            for ch in state.query.chars().rev() {
                let w = ch.width().unwrap_or(0);
                if used + w > budget {
                    break;
                }
                used += w;
                tail.push(ch);
            }
            tail.reverse();
            let mut window = String::from("…");
            window.extend(tail);
            let offset = prefix_width + window.width();
            (window, offset)
        }
    } else {
        let truncated = truncate_width(&state.query, content_width);
        (truncated, prefix_width)
    };
    let text = truncate_width(&format!("{prefix}{display_query}"), total_width);
    let style = if no_color {
        Style::default()
    } else {
        Style::default().fg(Color::Cyan)
    };
    frame.render_widget(Paragraph::new(Span::styled(text, style)), area);
    if editing && area.width > 0 && area.height > 0 {
        let max_x = area.x + area.width.saturating_sub(1);
        let x = area
            .x
            .saturating_add(u16::try_from(cursor_offset).unwrap_or(u16::MAX))
            .min(max_x);
        frame.set_cursor_position((x, area.y));
    }
}

fn error_banner_lines(err: &UserError, width: usize, show_esc_hint: bool) -> Vec<String> {
    let mut text = format!("[错误] {}", err.summary);
    if let Some(hint) = &err.hint {
        text.push_str("  ");
        text.push_str(hint);
    }
    if show_esc_hint {
        text.push_str("  Esc 关闭");
    }
    wrap_limited(&text, width, 2)
}

fn render_error_banner(
    frame: &mut Frame<'_>,
    area: Rect,
    err: &UserError,
    no_color: bool,
    show_esc_hint: bool,
) {
    let style = if no_color {
        Style::default().add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::Red)
    };
    let lines = error_banner_lines(err, area.width as usize, show_esc_hint);
    frame.render_widget(
        Paragraph::new(Text::from(
            lines
                .into_iter()
                .map(|line| Line::from(Span::styled(line, style)))
                .collect::<Vec<_>>(),
        )),
        area,
    );
}

fn render_notice(frame: &mut Frame<'_>, area: Rect, notice: &str, no_color: bool) {
    let style = if no_color {
        Style::default().add_modifier(Modifier::DIM)
    } else {
        Style::default().fg(Color::Green)
    };
    frame.render_widget(
        Paragraph::new(Span::styled(
            truncate_width(notice, area.width as usize),
            style,
        )),
        area,
    );
}

fn render_body(frame: &mut Frame<'_>, area: Rect, state: &AppState, no_color: bool) {
    let chunks = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(45), Constraint::Percentage(55)])
        .split(area);
    render_list(frame, chunks[0], state, no_color);
    render_detail(frame, chunks[1], state, no_color);
}

fn render_list(frame: &mut Frame<'_>, area: Rect, state: &AppState, no_color: bool) {
    let block = Block::bordered().title("灵感");
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.height == 0 || inner.width == 0 {
        return;
    }
    let visible = visible_ideas(&state.records, &state.query);
    if visible.is_empty() {
        let text = if state.query.trim().is_empty() {
            "还没有灵感，按 n 记录第一条".to_owned()
        } else {
            format!("没有匹配「{}」的灵感", state.query.trim())
        };
        frame.render_widget(
            Paragraph::new(text)
                .alignment(Alignment::Center)
                .wrap(Wrap { trim: true }),
            inner,
        );
        return;
    }
    let capacity = (inner.height as usize) / 2;
    if capacity == 0 {
        return;
    }
    let selected_index = state
        .selected
        .as_ref()
        .and_then(|id| visible.iter().position(|idea| &idea.id == id))
        .unwrap_or(0);
    let start = if selected_index >= capacity {
        selected_index + 1 - capacity
    } else {
        0
    };
    for (row, (i, idea)) in visible
        .iter()
        .enumerate()
        .skip(start)
        .take(capacity)
        .enumerate()
    {
        let row_area = Rect {
            x: inner.x,
            y: inner.y + (row as u16) * 2,
            width: inner.width,
            height: 2,
        };
        let selected = i == selected_index;
        let style = if selected {
            Style::default().add_modifier(Modifier::REVERSED)
        } else {
            Style::default()
        };
        let meta = meta_line(idea, inner.width as usize, no_color);
        let preview = preview_line(&idea.content, inner.width as usize);
        frame.render_widget(
            Paragraph::new(Text::from(vec![meta, preview]))
                .style(style)
                .wrap(Wrap { trim: false }),
            row_area,
        );
    }
}

fn meta_line(idea: &Idea, width: usize, no_color: bool) -> Line<'static> {
    let pin = if idea.pinned { "★ " } else { "  " };
    let status_style = status_style(idea.status, no_color);
    let time = format_minute(idea.created_at_ms, true);
    let mut spans = vec![
        Span::raw(pin.to_owned()),
        Span::styled(format!("[{}]", idea.status.label()), status_style),
        Span::raw(format!(" {time}")),
    ];
    if pin.width() + idea.status.label().width() + 2 + time.width() + 1 > width {
        spans = vec![
            Span::raw(pin.to_owned()),
            Span::styled(format!("[{}]", idea.status.label()), status_style),
        ];
    }
    Line::from(spans)
}

fn preview_line(content: &str, width: usize) -> Line<'static> {
    let collapsed = content.split_whitespace().collect::<Vec<_>>().join(" ");
    Line::from(truncate_width(&collapsed, width))
}

fn render_detail(frame: &mut Frame<'_>, area: Rect, state: &AppState, no_color: bool) {
    let block = Block::bordered().title("详情");
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.width == 0 || inner.height == 0 {
        return;
    }
    let Some(idea) = state.selected_idea() else {
        return;
    };
    let meta_height = 1u16;
    let content_height = inner.height.saturating_sub(meta_height + 1) as usize;
    let content_width = inner.width as usize;
    let mut lines = wrap_text(&idea.content, content_width);
    if lines.len() > content_height {
        lines.truncate(content_height);
        if let Some(last) = lines.last_mut() {
            *last = truncate_width(&format!("{last}…"), content_width);
        }
    }
    let text: Vec<Line> = lines.into_iter().map(Line::from).collect();
    let content_area = Rect {
        x: inner.x,
        y: inner.y,
        width: inner.width,
        height: content_height as u16,
    };
    frame.render_widget(Paragraph::new(Text::from(text)), content_area);
    let meta = format!(
        "[{}] · {} · {}",
        idea.status.label(),
        format_minute(idea.created_at_ms, false),
        if idea.pinned { "置顶" } else { "未置顶" }
    );
    let meta_area = Rect {
        x: inner.x,
        y: inner.y + inner.height.saturating_sub(meta_height),
        width: inner.width,
        height: meta_height,
    };
    let style = if no_color {
        Style::default().add_modifier(Modifier::DIM)
    } else {
        Style::default().fg(Color::DarkGray)
    };
    frame.render_widget(
        Paragraph::new(Span::styled(
            truncate_width(&meta, inner.width as usize),
            style,
        )),
        meta_area,
    );
}

fn render_footer(frame: &mut Frame<'_>, area: Rect, state: &AppState, no_color: bool) {
    let text = match &state.mode {
        Mode::Normal => "n 新建 e 编辑 s 状态 p 置顶 d 删除 / 搜索 r 刷新 ? 帮助 q 退出".to_owned(),
        Mode::Search => "输入关键词  Enter 确认  Esc 取消".to_owned(),
        Mode::Editing(_) | Mode::ConfirmDelete { .. } | Mode::Help => String::new(),
    };
    let text = truncate_width(&text, area.width as usize);
    let style = if no_color {
        Style::default().add_modifier(Modifier::DIM)
    } else {
        Style::default().fg(Color::DarkGray)
    };
    frame.render_widget(Paragraph::new(Span::styled(text, style)), area);
}

fn render_editor_modal(frame: &mut Frame<'_>, area: Rect, edit: &EditState, no_color: bool) {
    let modal = modal_rect(area);
    frame.render_widget(Clear, modal);
    let title = if edit.target.is_some() {
        "编辑灵感"
    } else {
        "新建灵感"
    };
    let block = Block::bordered().title(title);
    let inner = block.inner(modal);
    frame.render_widget(block, modal);
    if inner.width == 0 || inner.height < 5 {
        return;
    }
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(1),
            Constraint::Length(2),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .split(inner);
    let text_area = chunks[0];
    let width = text_area.width as usize;
    let height = text_area.height as usize;
    let (rows, cursor_abs) = layout_editor(&edit.buffer, width);
    let top = cursor_abs
        .map(|(row, _)| row.saturating_sub(height.saturating_sub(1)))
        .unwrap_or(0);
    let visible = rows
        .iter()
        .skip(top)
        .take(height)
        .map(|row| Line::from(row.as_str()))
        .collect::<Vec<_>>();
    frame.render_widget(Paragraph::new(Text::from(visible)), text_area);
    if !edit.saving
        && let Some((row, col)) = cursor_abs
        && width > 0
        && height > 0
    {
        let x = text_area
            .x
            .saturating_add(u16::try_from(col.min(width.saturating_sub(1))).unwrap_or(0));
        let y = text_area.y.saturating_add(
            u16::try_from(row.saturating_sub(top).min(height.saturating_sub(1))).unwrap_or(0),
        );
        frame.set_cursor_position((x, y));
    }

    let error_text = match &edit.error {
        Some(err) => {
            let mut text = format!("[错误] {}", err.summary);
            if let Some(hint) = &err.hint {
                text.push('；');
                text.push_str(hint);
            }
            text
        }
        None => String::new(),
    };
    let error_style = if no_color {
        Style::default().add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::Red)
    };
    let error_lines = wrap_limited(&error_text, chunks[1].width as usize, 2);
    frame.render_widget(
        Paragraph::new(Text::from(
            error_lines
                .into_iter()
                .map(|line| Line::from(Span::styled(line, error_style)))
                .collect::<Vec<_>>(),
        )),
        chunks[1],
    );

    let count = format!("字符数 {}/{MAX_CONTENT_CHARS}", edit.buffer.char_count());
    frame.render_widget(
        Paragraph::new(truncate_width(&count, chunks[2].width as usize)),
        chunks[2],
    );

    let hint = if edit.saving {
        "保存中…"
    } else if edit.confirm_discard {
        "放弃未保存的修改？ y 放弃 / n 继续编辑"
    } else {
        "Ctrl+S 保存    Esc 取消"
    };
    let hint_style = if no_color {
        Style::default().add_modifier(Modifier::DIM)
    } else {
        Style::default().fg(Color::DarkGray)
    };
    frame.render_widget(
        Paragraph::new(Span::styled(
            truncate_width(hint, chunks[3].width as usize),
            hint_style,
        )),
        chunks[3],
    );
}

fn render_delete_modal(frame: &mut Frame<'_>, area: Rect, state: &AppState, no_color: bool) {
    let Mode::ConfirmDelete { id } = &state.mode else {
        return;
    };
    let modal = modal_rect(area);
    frame.render_widget(Clear, modal);
    let block = Block::bordered().title("删除灵感");
    let inner = block.inner(modal);
    frame.render_widget(block, modal);
    if inner.width == 0 || inner.height < 3 {
        return;
    }
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .split(inner);
    let meta_style = if no_color {
        Style::default().add_modifier(Modifier::DIM)
    } else {
        Style::default().fg(Color::DarkGray)
    };
    let idea = state.records.iter().find(|idea| &idea.id == id);
    if let Some(idea) = idea {
        let meta = format!(
            "[{}] · {} · {}",
            idea.status.label(),
            format_minute(idea.created_at_ms, false),
            if idea.pinned { "置顶" } else { "未置顶" }
        );
        frame.render_widget(
            Paragraph::new(Span::styled(
                truncate_width(&meta, chunks[0].width as usize),
                meta_style,
            )),
            chunks[0],
        );
        let preview = wrap_limited(&idea.content, chunks[1].width as usize, 3);
        frame.render_widget(
            Paragraph::new(Text::from(
                preview.into_iter().map(Line::from).collect::<Vec<_>>(),
            )),
            chunks[1],
        );
    } else {
        frame.render_widget(Paragraph::new("记录已不存在"), chunks[1]);
    }
    let hint_style = if no_color {
        Style::default().add_modifier(Modifier::DIM)
    } else {
        Style::default().fg(Color::DarkGray)
    };
    frame.render_widget(
        Paragraph::new(Span::styled(
            truncate_width("y 确认删除    n / Esc 取消", chunks[2].width as usize),
            hint_style,
        )),
        chunks[2],
    );
}

fn render_help_modal(frame: &mut Frame<'_>, area: Rect, no_color: bool) {
    let modal = overlay_rect(area, 85, 90, 14);
    frame.render_widget(Clear, modal);
    let block = Block::bordered().title("快捷键");
    let inner = block.inner(modal);
    frame.render_widget(block, modal);
    if inner.width == 0 || inner.height < 2 {
        return;
    }
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(1), Constraint::Length(1)])
        .split(inner);
    let lines = [
        "[Normal] j/k↑↓ 选择  g/G 首末  PgUp/PgDn 翻页",
        " Ctrl+u/d 翻页  n 新建  e/Enter 编辑  s 状态",
        " p 置顶  d 删除  / 搜索  r 刷新  ? 帮助",
        " q/Ctrl+C 退出  Esc 清错/搜索",
        "[Search] 输入过滤  Enter 保留  Backspace 删字",
        " Esc/Ctrl+C 取消",
        "[Editor]",
        " 输入/Enter/Backspace/Delete 编辑  PgUp/PgDn 翻页",
        " 方向/Home/End 移动  Ctrl+S 保存  Esc/Ctrl+C 取消",
        " 脏内容确认: y 放弃  n 继续编辑",
        "[ConfirmDelete] y/Enter 删除 n/Esc 取消 Ctrl+C 退出",
    ];
    let body: Vec<Line> = lines
        .into_iter()
        .map(|line| {
            if line.starts_with('[') {
                Line::from(Span::styled(
                    truncate_width(line, chunks[0].width as usize),
                    Style::default().add_modifier(Modifier::BOLD),
                ))
            } else {
                Line::from(truncate_width(line, chunks[0].width as usize))
            }
        })
        .collect();
    frame.render_widget(Paragraph::new(Text::from(body)), chunks[0]);
    let hint_style = if no_color {
        Style::default().add_modifier(Modifier::DIM)
    } else {
        Style::default().fg(Color::DarkGray)
    };
    frame.render_widget(
        Paragraph::new(Span::styled(
            truncate_width("Esc / ? 关闭", chunks[1].width as usize),
            hint_style,
        )),
        chunks[1],
    );
}

/// Layout editor lines with soft wrapping and map the logical cursor to a visual cell.
fn layout_editor(buffer: &EditBuffer, width: usize) -> (Vec<String>, Option<(usize, usize)>) {
    let width = width.max(1);
    let (cursor_row, cursor_col) = buffer.cursor();
    let mut rows: Vec<String> = Vec::new();
    let mut cursor_abs: Option<(usize, usize)> = None;
    for (row_idx, line) in buffer.textarea().lines().iter().enumerate() {
        let chars: Vec<char> = line.chars().collect();
        let len = chars.len();
        let mut current = String::new();
        let mut used = 0usize;
        for (idx, ch) in chars.iter().copied().enumerate() {
            if row_idx == cursor_row && idx == cursor_col {
                if used >= width {
                    rows.push(std::mem::take(&mut current));
                    used = 0;
                }
                cursor_abs = Some((rows.len(), used));
            }
            let w = if ch == '\t' {
                4
            } else {
                ch.width().unwrap_or(0)
            };
            if !current.is_empty() && used + w > width {
                rows.push(std::mem::take(&mut current));
                used = 0;
            }
            if ch == '\t' {
                current.push_str("    ");
            } else {
                current.push(ch);
            }
            used += w;
            if idx + 1 == len && row_idx == cursor_row && cursor_col == len {
                if used >= width {
                    rows.push(std::mem::take(&mut current));
                    used = 0;
                }
                cursor_abs = Some((rows.len(), used));
            }
        }
        if len == 0 && row_idx == cursor_row && cursor_col == 0 {
            cursor_abs = Some((rows.len(), 0));
        }
        rows.push(current);
    }
    if rows.is_empty() {
        rows.push(String::new());
    }
    if cursor_abs.is_none() {
        cursor_abs = Some((0, 0));
    }
    (rows, cursor_abs)
}

fn modal_rect(area: Rect) -> Rect {
    overlay_rect(area, 80, 80, 12)
}

fn overlay_rect(area: Rect, width_pct: u32, height_pct: u32, min_height: u16) -> Rect {
    let width = ((u32::from(area.width) * width_pct) / 100)
        .max(40)
        .min(u32::from(area.width)) as u16;
    let height = ((u32::from(area.height) * height_pct) / 100)
        .max(u32::from(min_height))
        .min(u32::from(area.height)) as u16;
    Rect {
        x: area.x + area.width.saturating_sub(width) / 2,
        y: area.y + area.height.saturating_sub(height) / 2,
        width,
        height,
    }
}

fn status_style(status: Status, no_color: bool) -> Style {
    if no_color {
        return match status {
            Status::Todo => Style::default().add_modifier(Modifier::DIM),
            Status::InProgress | Status::Done => Style::default(),
        };
    }
    match status {
        Status::Todo => Style::default().add_modifier(Modifier::DIM),
        Status::InProgress => Style::default().fg(Color::Yellow),
        Status::Done => Style::default().fg(Color::Green),
    }
}

fn centered_rect(area: Rect, height: u16) -> Rect {
    let height = height.min(area.height);
    Rect {
        x: area.x,
        y: area.y + area.height.saturating_sub(height) / 2,
        width: area.width,
        height,
    }
}

pub fn format_minute(ms: i64, compact: bool) -> String {
    if ms <= 0 {
        return "未知时间".to_owned();
    }
    match Timestamp::from_millisecond(ms) {
        Ok(ts) => {
            let dt = ts.to_zoned_datetime(TimeZone::system());
            let now_year = ZonedDateTime::now().year();
            if compact && dt.year() == now_year {
                dt.strftime("%m-%d %H:%M").to_string()
            } else {
                dt.strftime("%Y-%m-%d %H:%M").to_string()
            }
        }
        Err(_) => "未知时间".to_owned(),
    }
}

fn truncate_width(text: &str, max_width: usize) -> String {
    if max_width == 0 {
        return String::new();
    }
    if text.width() <= max_width {
        return text.to_owned();
    }
    let mut out = String::new();
    let mut used = 0usize;
    for ch in text.chars() {
        let w = ch.width().unwrap_or(0);
        if used + w + 1 > max_width {
            break;
        }
        out.push(ch);
        used += w;
    }
    out.push('…');
    out
}

/// Keep the tail of `text` within `max_width`, prefixing `…` when truncated.
fn tail_window(text: &str, max_width: usize) -> String {
    if max_width == 0 {
        return String::new();
    }
    if text.width() <= max_width {
        return text.to_owned();
    }
    let budget = max_width.saturating_sub(1);
    let mut tail: Vec<char> = Vec::new();
    let mut used = 0usize;
    for ch in text.chars().rev() {
        let w = ch.width().unwrap_or(0);
        if used + w > budget {
            break;
        }
        used += w;
        tail.push(ch);
    }
    tail.reverse();
    let mut out = String::from("…");
    out.extend(tail);
    out
}

fn wrap_text(text: &str, width: usize) -> Vec<String> {
    if width == 0 {
        return Vec::new();
    }
    let mut lines = Vec::new();
    for raw_line in text.split('\n') {
        if raw_line.is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut current = String::new();
        let mut used = 0usize;
        for ch in raw_line.chars() {
            let w = ch.width().unwrap_or(0);
            if used + w > width && !current.is_empty() {
                lines.push(current);
                current = String::new();
                used = 0;
            }
            current.push(ch);
            used += w;
        }
        lines.push(current);
    }
    lines
}

fn wrap_limited(text: &str, width: usize, max_lines: usize) -> Vec<String> {
    if max_lines == 0 {
        return Vec::new();
    }
    let mut lines = wrap_text(text, width.max(1));
    if lines.len() > max_lines {
        lines.truncate(max_lines);
        if let Some(last) = lines.last_mut() {
            let truncated = truncate_width(last, width.max(1).saturating_sub(1));
            *last = if truncated.ends_with('…') {
                truncated
            } else {
                format!("{truncated}…")
            };
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{AppState, EditState, Phase};
    use crate::editor::EditBuffer;
    use crate::model::{Idea, IdeaId, Status};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn idea(id: &str, content: &str, ms: i64, status: Status, pinned: bool) -> Idea {
        Idea {
            id: IdeaId::parse(id).unwrap(),
            content: content.to_owned(),
            created_at_ms: ms,
            status,
            pinned,
        }
    }

    fn buffer_text(terminal: &Terminal<TestBackend>) -> String {
        let buffer = terminal.backend().buffer();
        let mut out = String::new();
        for y in 0..buffer.area.height {
            let mut x = 0;
            while x < buffer.area.width {
                if let Some(cell) = buffer.cell((x, y)) {
                    let symbol = cell.symbol();
                    out.push_str(symbol);
                    let step = UnicodeWidthStr::width(symbol).max(1) as u16;
                    x += step;
                } else {
                    x += 1;
                }
            }
            out.push('\n');
        }
        out
    }

    fn render_state(state: &AppState, width: u16, height: u16, no_color: bool) -> String {
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| render(frame, state, no_color, 0))
            .unwrap();
        buffer_text(&terminal)
    }

    fn render_starting_at(tick: u64, no_color: bool) -> String {
        let state = AppState::new((100, 30));
        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| render(frame, &state, no_color, tick))
            .unwrap();
        buffer_text(&terminal)
    }

    fn ready_state() -> AppState {
        let mut state = AppState::new((100, 30));
        state.phase = Phase::Ready;
        state.busy = None;
        state.records = vec![
            idea(
                "rec1",
                "pinned idea",
                1_767_000_000_000,
                Status::InProgress,
                true,
            ),
            idea(
                "rec2",
                "second idea\nline two",
                1_766_000_000_000,
                Status::Todo,
                false,
            ),
        ];
        state.selected = Some(IdeaId::parse("rec1").unwrap());
        state.last_synced_at = Some(std::time::SystemTime::now());
        state
    }

    #[test]
    fn normal_renders_header_list_detail_footer() {
        let state = ready_state();
        let text = render_state(&state, 100, 30, false);
        assert!(text.contains("jot-box — 灵感记录"));
        assert!(text.contains("2 条"));
        assert!(text.contains("已同步"));
        assert!(text.contains("★"));
        assert!(text.contains("[开工中]"));
        assert!(text.contains("[只记录]"));
        assert!(text.contains("pinned idea"));
        assert!(text.contains("置顶"));
        assert!(text.contains("e 编辑"));
        assert!(text.contains("s 状态"));
        assert!(text.contains("p 置顶"));
        assert!(text.contains("d 删除"));
        assert!(text.contains("/ 搜索"));
        assert!(text.contains("r 刷新"));
        assert!(text.contains("? 帮助"));
        assert!(text.contains("q 退出"));
    }

    #[test]
    fn empty_list_and_no_results_show_prompts() {
        let mut state = ready_state();
        state.records.clear();
        state.selected = None;
        let text = render_state(&state, 100, 30, false);
        assert!(text.contains("还没有灵感，按 n 记录第一条"));

        state.records = vec![idea("rec1", "alpha", 100, Status::Todo, false)];
        state.query = "zzz".to_owned();
        state.selected = None;
        let text = render_state(&state, 100, 30, false);
        assert!(text.contains("没有匹配「zzz」的灵感"));
        assert!(text.contains("匹配 0 / 1 条"));
    }

    #[test]
    fn starting_splash_reveals_banner_and_spins() {
        let first = render_starting_at(0, false);
        assert!(first.contains("| 正在连接飞书并校验表格"));
        assert!(first.contains("q 退出"));
        assert!(!first.contains("(_) ___"));

        let partial = render_starting_at(5, false);
        assert!(partial.contains("(_) ___"));
        assert!(!partial.contains("\\___/_/\\_\\"));

        let done = render_starting_at(18, false);
        for row in SPLASH_ART {
            assert!(done.contains(row.trim_end()), "missing row {row:?}");
        }
        assert!(done.contains("/ 正在连接飞书并校验表格"));

        assert!(render_starting_at(2, false).contains("/ 正在连接飞书并校验表格"));
        assert!(render_starting_at(4, false).contains("- 正在连接飞书并校验表格"));
        assert!(render_starting_at(6, false).contains("\\ 正在连接飞书并校验表格"));

        let state = AppState::new((100, 30));
        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| render(frame, &state, true, 18))
            .unwrap();
        let plain = buffer_text(&terminal);
        for row in SPLASH_ART {
            assert!(plain.contains(row.trim_end()), "missing row {row:?}");
        }
        for cell in terminal.backend().buffer().content() {
            assert_eq!(cell.fg, Color::Reset);
            assert_eq!(cell.bg, Color::Reset);
        }
        assert!(
            terminal
                .backend()
                .buffer()
                .content()
                .iter()
                .any(|cell| cell.modifier.contains(Modifier::BOLD))
        );
    }

    #[test]
    fn setup_screen_renders_fields_masks_secret_and_places_cursor() {
        use crate::config::SetupValues;
        let mut state = SetupState::new(SetupValues {
            app_id: "cli_test".to_owned(),
            app_secret: "example-secret".to_owned(),
            bitable_app_token: "example-app-token".to_owned(),
            bitable_table_id: "tbl_1".to_owned(),
        });
        let path = Path::new("/home/tester/.config/jot-box/config.toml");
        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| render_setup(frame, &state, path, false))
            .unwrap();
        let text = buffer_text(&terminal);
        assert!(text.contains("jot-box 首次配置"));
        assert!(text.contains("飞书 App ID"));
        assert!(text.contains("cli_test"));
        assert!(text.contains("飞书 App Secret"));
        let stars = "*".repeat("example-secret".len());
        assert!(text.contains(&stars));
        assert!(!text.contains("example-secret"));
        assert!(text.contains("多维表格 app_token"));
        assert!(text.contains("example-app-token"));
        assert!(text.contains("保存位置：/home/tester/.config/jot-box/config.toml"));
        assert!(text.contains("Enter 下一项/保存"));
        assert!(text.contains("Esc 退出"));

        let lines: Vec<&str> = text.lines().collect();
        let row = lines
            .iter()
            .position(|line| line.contains("cli_test"))
            .unwrap();
        let cursor = terminal.get_cursor_position().unwrap();
        assert_eq!(cursor.y as usize, row);
        let end = lines[row].find("cli_test").unwrap() + "cli_test".len();
        assert_eq!(
            cursor.x as usize,
            UnicodeWidthStr::width(&lines[row][..end])
        );

        state.active = 1;
        state.error = Some("请先填写：飞书 App ID".to_owned());
        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| render_setup(frame, &state, path, false))
            .unwrap();
        let text = buffer_text(&terminal);
        assert!(text.contains("请先填写：飞书 App ID"));
        let lines: Vec<&str> = text.lines().collect();
        let row = lines.iter().position(|line| line.contains(&stars)).unwrap();
        let end = lines[row].find(&stars).unwrap() + stars.len();
        let cursor = terminal.get_cursor_position().unwrap();
        assert_eq!(cursor.y as usize, row);
        assert_eq!(
            cursor.x as usize,
            UnicodeWidthStr::width(&lines[row][..end])
        );
    }

    #[test]
    fn setup_screen_fits_min_terminal_respects_no_color_and_scrolls_tail() {
        use crate::config::SetupValues;
        let state = SetupState::new(SetupValues {
            app_id: format!("cli_{}", "a".repeat(200)),
            ..SetupValues::default()
        });
        let path = Path::new("/home/tester/.config/jot-box/config.toml");
        let backend = TestBackend::new(64, 16);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| render_setup(frame, &state, path, true))
            .unwrap();
        let text = buffer_text(&terminal);
        assert!(text.contains("jot-box 首次配置"));
        assert!(text.contains("Ctrl+S 保存"));
        assert!(text.contains("Esc 退出"));
        assert!(text.contains('…'));
        let cursor = terminal.get_cursor_position().unwrap();
        assert!(cursor.x < 64 && cursor.y < 16);
        for cell in terminal.backend().buffer().content() {
            assert_eq!(cell.fg, Color::Reset);
            assert_eq!(cell.bg, Color::Reset);
        }
        assert!(
            terminal
                .backend()
                .buffer()
                .content()
                .iter()
                .any(|cell| cell.modifier.contains(Modifier::BOLD)
                    || cell.modifier.contains(Modifier::DIM))
        );

        let tiny = TestBackend::new(40, 10);
        let mut tiny_terminal = Terminal::new(tiny).unwrap();
        tiny_terminal
            .draw(|frame| render_setup(frame, &state, path, false))
            .unwrap();
        assert!(buffer_text(&tiny_terminal).contains("终端窗口过小"));

        assert_eq!(tail_window("abcdef", 4), "…def");
        assert_eq!(tail_window("灵感记录", 6), "…记录");
        assert_eq!(tail_window("abc", 4), "abc");
        assert_eq!(tail_window("abc", 0), "");
    }

    #[test]
    fn starting_and_startup_error_screens() {
        let mut state = AppState::new((100, 30));
        let text = render_state(&state, 100, 30, false);
        assert!(text.contains("正在连接飞书并校验表格"));
        assert!(text.contains("q 退出"));

        state.phase = Phase::StartupError(UserError {
            summary: "表格结构不符合要求：缺少字段「置顶」".to_owned(),
            hint: Some("按提示修复飞书表结构后按 `r` 重试".to_owned()),
        });
        state.busy = None;
        let text = render_state(&state, 100, 30, false);
        assert!(text.contains("无法连接灵感表格"));
        assert!(text.contains("缺少字段「置顶」"));
        assert!(text.contains("按提示修复飞书表结构后"));
        assert!(text.contains("FEISHU_APP_ID"));
        assert!(text.contains("r 重试"));
        assert!(text.contains("q 退出"));
    }

    #[test]
    fn error_banner_search_bar_and_small_terminal() {
        let mut state = ready_state();
        state.error = Some(UserError {
            summary: "网络错误：连接超时".to_owned(),
            hint: Some("检查网络后按 `r` 重试".to_owned()),
        });
        state.query = "pinned".to_owned();
        state.mode = Mode::Search;
        let text = render_state(&state, 100, 30, false);
        assert!(text.contains("[错误]"));
        assert!(text.contains("网络错误：连接超时"));
        assert!(text.contains("Esc 关闭"));
        assert!(text.contains("搜索: pinned"));
        assert!(text.contains("匹配 1 / 2 条"));

        let mut tiny = AppState::new((40, 10));
        tiny.phase = Phase::Ready;
        let text = render_state(&tiny, 40, 10, false);
        assert!(text.contains("终端窗口过小"));
        assert!(text.contains("至少 64x16"));
    }

    #[test]
    fn no_color_removes_colors_but_keeps_plain_labels() {
        let mut scenarios = vec![ready_state()];
        let mut state = ready_state();
        state.mode = Mode::Editing(Box::new(EditState {
            target: None,
            original: String::new(),
            buffer: EditBuffer::new("灵感"),
            saving: false,
            error: Some(UserError {
                summary: "请求飞书超时".to_owned(),
                hint: Some("按 `r` 重试".to_owned()),
            }),
            confirm_discard: false,
        }));
        scenarios.push(state);
        let mut search = ready_state();
        search.query = "pinned".to_owned();
        search.mode = Mode::Search;
        search.error = Some(UserError {
            summary: "网络错误：连接超时".to_owned(),
            hint: Some("检查网络后按 `r` 重试".to_owned()),
        });
        scenarios.push(search);
        let mut notice = ready_state();
        notice.notice = Some("已保存".to_owned());
        scenarios.push(notice);
        let mut help = ready_state();
        help.mode = Mode::Help;
        scenarios.push(help);
        let mut confirm = ready_state();
        confirm.mode = Mode::ConfirmDelete {
            id: IdeaId::parse("rec1").unwrap(),
        };
        scenarios.push(confirm);
        let mut startup = AppState::new((100, 30));
        startup.phase = Phase::StartupError(UserError {
            summary: "飞书鉴权失败".to_owned(),
            hint: Some("检查配置".to_owned()),
        });
        scenarios.push(startup);
        for state in scenarios {
            let backend = TestBackend::new(100, 30);
            let mut terminal = Terminal::new(backend).unwrap();
            terminal
                .draw(|frame| render(frame, &state, true, 0))
                .unwrap();
            let buffer = terminal.backend().buffer();
            for cell in buffer.content() {
                assert_eq!(cell.fg, Color::Reset);
                assert_eq!(cell.bg, Color::Reset);
            }
            let text = buffer_text(&terminal);
            assert!(!text.trim().is_empty());
            let has_modifier = buffer.content().iter().any(|cell| {
                cell.modifier
                    .intersects(Modifier::BOLD | Modifier::DIM | Modifier::REVERSED)
            });
            assert!(has_modifier);
        }
    }

    #[test]
    fn long_content_truncated_and_detail_wraps() {
        let mut state = ready_state();
        let long = "很长的灵感".repeat(50);
        state.records = vec![idea("rec1", &long, 100, Status::Todo, false)];
        state.selected = Some(IdeaId::parse("rec1").unwrap());
        let text = render_state(&state, 100, 24, false);
        assert!(text.contains('…'));

        let preview = preview_line(&long, 20);
        assert!(preview.spans.iter().any(|span| span.content.ends_with('…')));

        let four_lines = "第一行\n第二行\n第三行\n第四行不应在列表预览";
        let preview = preview_line(four_lines, 100);
        assert!(
            preview
                .spans
                .iter()
                .any(|span| span.content.contains("第一行 第二行"))
        );
        state.records = vec![idea("rec1", four_lines, 100, Status::Todo, false)];
        let text = render_state(&state, 100, 24, false);
        assert!(text.contains("第一行"));
        assert!(text.contains("第四行不应在列表预览"));
    }

    #[test]
    fn list_scrolls_to_keep_selected_visible() {
        let mut state = ready_state();
        state.records = (1..=10)
            .rev()
            .map(|i| {
                let title = format!("条目{i:02}");
                idea(&format!("rec{i:02}"), &title, i as i64, Status::Todo, false)
            })
            .collect();
        state.selected = Some(IdeaId::parse("rec01").unwrap());
        let text = render_state(&state, 80, 16, false);
        assert!(text.contains("条目01"));
        assert!(!text.contains("条目10"));
    }

    #[test]
    fn modal_footer_hints_render() {
        let mut state = ready_state();
        state.mode = Mode::Editing(Box::new(EditState {
            target: None,
            original: String::new(),
            buffer: EditBuffer::new("draft"),
            saving: false,
            error: None,
            confirm_discard: false,
        }));
        let text = render_state(&state, 100, 30, false);
        assert_eq!(text.matches("Ctrl+S 保存").count(), 1);
        state.mode = Mode::ConfirmDelete {
            id: IdeaId::parse("rec1").unwrap(),
        };
        let text = render_state(&state, 100, 30, false);
        assert!(text.contains("y 确认删除"));
        state.mode = Mode::Help;
        let text = render_state(&state, 100, 30, false);
        assert!(text.contains("Esc / ? 关闭"));
    }

    #[test]
    fn open_modals_clear_background_fragments() {
        let mut help = ready_state();
        help.mode = Mode::Help;
        let text = render_state(&help, 100, 30, false);
        assert!(text.contains("快捷键"));
        assert!(!text.contains("jot-box — 灵感记录"));
        assert!(!text.contains("pinned idea"));
        assert!(!text.contains("second idea"));
        assert!(!text.contains("q 退出"));

        let mut confirm = ready_state();
        confirm.mode = Mode::ConfirmDelete {
            id: IdeaId::parse("rec1").unwrap(),
        };
        let text = render_state(&confirm, 100, 30, false);
        assert!(text.contains("删除灵感"));
        assert!(text.contains("pinned idea"));
        assert!(!text.contains("jot-box — 灵感记录"));
        assert!(!text.contains("second idea"));
        assert!(!text.contains("q 退出"));

        let mut edit = ready_state();
        edit.mode = Mode::Editing(Box::new(EditState {
            target: None,
            original: String::new(),
            buffer: EditBuffer::new("草稿"),
            saving: false,
            error: None,
            confirm_discard: false,
        }));
        let text = render_state(&edit, 100, 30, false);
        assert!(text.contains("新建灵感"));
        assert!(text.contains("草稿"));
        assert!(!text.contains("jot-box — 灵感记录"));
        assert!(!text.contains("pinned idea"));
        assert!(!text.contains("second idea"));
        assert!(!text.contains("q 退出"));
    }

    #[test]
    fn header_shows_update_and_delete_progress() {
        let mut state = ready_state();
        state.busy = Some(Busy::Update);
        let text = render_state(&state, 100, 30, false);
        assert!(text.contains("更新中…"));
        state.busy = Some(Busy::Delete);
        let text = render_state(&state, 100, 30, false);
        assert!(text.contains("删除中…"));
        state.busy = Some(Busy::Refresh);
        let text = render_state(&state, 100, 30, false);
        assert!(text.contains("同步中…"));
    }

    #[test]
    fn short_error_uses_one_row_and_long_error_uses_two() {
        let mut state = ready_state();
        state.error = Some(UserError {
            summary: "旧错误".to_owned(),
            hint: None,
        });
        let text = render_state(&state, 100, 30, false);
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines[1].contains("[错误] 旧错误"));
        assert!(lines[2].contains("┌灵感"));

        state.error = Some(UserError {
            summary: "很长的错误摘要".repeat(25),
            hint: Some("很长的提示".repeat(20)),
        });
        let text = render_state(&state, 100, 30, false);
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines[1].contains("[错误]"));
        assert!(lines[2].contains('…'));
        assert!(lines[3].contains("┌灵感"));
    }

    #[test]
    fn notice_row_keeps_footer_hints_at_min_width() {
        let mut state = ready_state();
        state.notice = Some("已保存".to_owned());
        let text = render_state(&state, 64, 16, false);
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines[14].contains("已保存"));
        assert!(lines[15].contains("q 退出"));
        for needle in [
            "n 新建", "e 编辑", "s 状态", "p 置顶", "d 删除", "/ 搜索", "? 帮助",
        ] {
            assert!(
                lines[15].contains(needle),
                "missing {needle} in {lines:15?}"
            );
        }
    }

    #[test]
    fn selected_row_is_reversed() {
        let state = ready_state();
        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| render(frame, &state, false, 0))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let row_has_reversed = (0..buffer.area.width).any(|x| {
            buffer
                .cell((x, 2))
                .is_some_and(|cell| cell.modifier.contains(Modifier::REVERSED))
        });
        assert!(row_has_reversed);
    }

    #[test]
    fn delete_modal_renders_meta_first_three_lines_and_hint() {
        let mut state = ready_state();
        state.records = vec![idea(
            "rec1",
            "第一行\n第二行\n第三行\n第四行不应显示",
            1_767_000_000_000,
            Status::InProgress,
            true,
        )];
        state.selected = Some(IdeaId::parse("rec1").unwrap());
        state.mode = Mode::ConfirmDelete {
            id: IdeaId::parse("rec1").unwrap(),
        };
        let text = render_state(&state, 100, 30, false);
        assert!(text.contains("删除灵感"));
        assert!(text.contains("[开工中]"));
        assert!(text.contains("置顶"));
        assert!(text.contains("第一行"));
        assert!(text.contains("第二行"));
        assert!(text.contains("第三行"));
        assert!(!text.contains("第四行不应显示"));
        assert!(text.contains('…'));
        assert!(text.contains("y 确认删除"));
        assert!(text.contains("n / Esc 取消"));
    }

    #[test]
    fn help_modal_fits_min_terminal_and_lists_all_groups() {
        let mut state = ready_state();
        state.mode = Mode::Help;
        let text = render_state(&state, 64, 16, false);
        assert!(text.contains("快捷键"));
        for needle in [
            "[Normal]",
            "[Search]",
            "[Editor]",
            "[ConfirmDelete]",
            "PgUp/PgDn",
            "Ctrl+u/d",
            "q/Ctrl+C",
            "Esc/Ctrl+C",
            "e/Enter",
            "Enter/Backspace/Delete",
            "Ctrl+S",
            "y/Enter",
            "Esc / ? 关闭",
        ] {
            assert!(text.contains(needle), "missing {needle} in:\n{text}");
        }
    }

    #[test]
    fn search_cursor_position_and_normal_hidden_cursor() {
        let mut state = ready_state();
        state.query = "灵a".to_owned();
        state.mode = Mode::Search;
        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| render(frame, &state, false, 0))
            .unwrap();
        assert_eq!(
            terminal.get_cursor_position().unwrap(),
            ratatui::layout::Position::new(9, 1)
        );

        state.mode = Mode::Normal;
        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| render(frame, &state, false, 0))
            .unwrap();
        assert_eq!(
            terminal.get_cursor_position().unwrap(),
            ratatui::layout::Position::new(0, 0)
        );
    }

    #[test]
    fn long_search_query_keeps_tail_visible_and_cursor_inside() {
        let mut state = ready_state();
        state.mode = Mode::Search;
        state.query = "abcdefghijklmnop".to_owned();
        let backend = TestBackend::new(20, 2);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| render_search(frame, Rect::new(0, 0, 20, 2), &state, false))
            .unwrap();
        let text = buffer_text(&terminal);
        assert!(text.contains("搜索: …efghijklmnop"), "{text}");
        assert_eq!(
            terminal.get_cursor_position().unwrap(),
            ratatui::layout::Position::new(19, 0)
        );

        state.query = "一二三四五六七八九十".to_owned();
        let backend = TestBackend::new(16, 2);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| render_search(frame, Rect::new(0, 0, 16, 2), &state, false))
            .unwrap();
        let text = buffer_text(&terminal);
        assert!(text.contains("搜索: …七八九十"), "{text}");
        assert_eq!(
            terminal.get_cursor_position().unwrap(),
            ratatui::layout::Position::new(15, 0)
        );
    }

    #[test]
    fn normal_footer_shows_all_phase3_hints_at_min_width() {
        let state = ready_state();
        let text = render_state(&state, 64, 16, false);
        for needle in [
            "n 新建", "e 编辑", "s 状态", "p 置顶", "d 删除", "/ 搜索", "r 刷新", "? 帮助",
            "q 退出",
        ] {
            assert!(text.contains(needle), "missing {needle} in:\n{text}");
        }
    }

    #[test]
    fn editor_modal_renders_title_content_count_error_and_save_states() {
        let mut state = ready_state();
        let normal_text = render_state(&state, 100, 30, false);
        assert!(normal_text.contains("n 新建"));
        state.mode = Mode::Editing(Box::new(EditState {
            target: None,
            original: String::new(),
            buffer: EditBuffer::new("灵感"),
            saving: false,
            error: None,
            confirm_discard: false,
        }));
        let text = render_state(&state, 100, 30, false);
        assert!(text.contains("新建灵感"));
        assert!(text.contains("字符数 2/100000"));
        assert!(text.contains("Ctrl+S 保存"));
        assert!(text.contains("Esc 取消"));

        if let Mode::Editing(edit) = &mut state.mode {
            edit.error = Some(UserError {
                summary: "正文不能为空".to_owned(),
                hint: None,
            });
        }
        let text = render_state(&state, 100, 30, false);
        assert!(text.contains("[错误] 正文不能为空"));

        if let Mode::Editing(edit) = &mut state.mode {
            edit.error = None;
            edit.saving = true;
        }
        let text = render_state(&state, 100, 30, false);
        assert_eq!(text.matches("保存中…").count(), 1);

        if let Mode::Editing(edit) = &mut state.mode {
            edit.saving = false;
            edit.confirm_discard = true;
        }
        let text = render_state(&state, 100, 30, false);
        assert_eq!(
            text.matches("放弃未保存的修改？ y 放弃 / n 继续编辑")
                .count(),
            1
        );

        state.mode = Mode::Editing(Box::new(EditState {
            target: Some(IdeaId::parse("rec1").unwrap()),
            original: "灵感".to_owned(),
            buffer: EditBuffer::new("灵感"),
            saving: false,
            error: None,
            confirm_discard: false,
        }));
        let text = render_state(&state, 100, 30, false);
        assert!(text.contains("编辑灵感"));
    }

    #[test]
    fn modal_rect_is_centered_and_bounded_on_normal_and_min_terminal() {
        let normal = modal_rect(Rect::new(0, 0, 100, 30));
        assert_eq!(normal, Rect::new(10, 3, 80, 24));
        let minimum = modal_rect(Rect::new(0, 0, 64, 16));
        assert_eq!(minimum.width, 51);
        assert_eq!(minimum.height, 12);
        assert_eq!(minimum.x, 6);
        assert_eq!(minimum.y, 2);
        assert!(minimum.width <= 64 && minimum.height <= 16);
    }

    #[test]
    fn editor_modal_clears_background_and_sets_cursor_for_cjk() {
        let mut state = ready_state();
        state.records = vec![idea(
            "rec1",
            "背景正文不应在弹窗内出现",
            100,
            Status::Todo,
            false,
        )];
        state.selected = Some(IdeaId::parse("rec1").unwrap());
        state.mode = Mode::Editing(Box::new(EditState {
            target: None,
            original: String::new(),
            buffer: EditBuffer::new("灵感"),
            saving: false,
            error: None,
            confirm_discard: false,
        }));
        let mut buffer = EditBuffer::new("灵感");
        buffer.end();
        if let Mode::Editing(edit) = &mut state.mode {
            edit.buffer = buffer;
        }
        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| render(frame, &state, false, 0))
            .unwrap();
        let text = buffer_text(&terminal);
        assert!(text.contains("新建灵感"));
        // Underlying record content remains outside, not inside the cleared modal body.
        let modal = modal_rect(Rect::new(0, 0, 100, 30));
        let inner = Block::bordered().inner(modal);
        let inner_text: String = (inner.y..inner.y + inner.height)
            .map(|y| {
                (inner.x..inner.x + inner.width)
                    .map(|x| terminal.backend().buffer().cell((x, y)).unwrap().symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!inner_text.contains("背景正文不应在弹窗内出现"));
        assert!(inner_text.contains('灵') && inner_text.contains('感'));
        assert_eq!(
            terminal.get_cursor_position().unwrap(),
            ratatui::layout::Position::new(15, 4)
        );
    }

    #[test]
    fn editor_modal_wraps_long_lines_and_scrolls_cursor_and_hides_cursor_while_saving() {
        let mut buffer = EditBuffer::new("abcd\nefghij");
        buffer.move_cursor(crate::model::MoveDir::First);
        let (rows, cursor) = layout_editor(&buffer, 4);
        assert_eq!(rows, vec!["abcd", "efgh", "ij"]);
        assert_eq!(cursor, Some((0, 0)));

        let mut wrapped = EditBuffer::new("灵感想法");
        let (rows, cursor) = layout_editor(&wrapped, 4);
        assert_eq!(rows, vec!["灵感", "想法"]);
        assert_eq!(cursor, Some((0, 0)));
        wrapped.move_cursor(crate::model::MoveDir::Last);
        wrapped.end();
        let (rows, cursor) = layout_editor(&wrapped, 4);
        assert_eq!(rows, vec!["灵感", "想法", ""]);
        assert_eq!(cursor, Some((2, 0)));

        let mut state = ready_state();
        let mut long =
            EditBuffer::new("第一行\n第二行\n第三行\n第四行\n第五行\n第六行\n第七行\n第八行");
        long.move_cursor(crate::model::MoveDir::Last);
        state.mode = Mode::Editing(Box::new(EditState {
            target: None,
            original: String::new(),
            buffer: long,
            saving: false,
            error: None,
            confirm_discard: false,
        }));
        let backend = TestBackend::new(64, 16);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| render(frame, &state, false, 0))
            .unwrap();
        let text = buffer_text(&terminal);
        assert!(text.contains("第八行"));
        assert!(text.contains("第三行"));
        assert_eq!(
            terminal.get_cursor_position().unwrap(),
            ratatui::layout::Position::new(7, 8)
        );

        if let Mode::Editing(edit) = &mut state.mode {
            edit.saving = true;
        }
        let backend = TestBackend::new(64, 16);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| render(frame, &state, false, 0))
            .unwrap();
        assert_eq!(
            terminal.get_cursor_position().unwrap(),
            ratatui::layout::Position::new(0, 0)
        );
    }

    #[test]
    fn narrow_modal_shows_two_error_lines_and_banner_avoids_generic_esc_hint_in_editor() {
        let mut state = ready_state();
        state.error = Some(UserError {
            summary: "请求飞书超时".to_owned(),
            hint: Some(
                "保存结果未知，请按 Esc 返回后刷新确认是否已保存；写操作不会自动重试".to_owned(),
            ),
        });
        state.mode = Mode::Editing(Box::new(EditState {
            target: None,
            original: String::new(),
            buffer: EditBuffer::new("正文"),
            saving: false,
            error: Some(UserError {
                summary: "请求飞书超时".to_owned(),
                hint: Some(
                    "保存结果未知，请按 Esc 返回后刷新确认是否已保存；写操作不会自动重试"
                        .to_owned(),
                ),
            }),
            confirm_discard: false,
        }));
        let text = render_state(&state, 64, 16, false);
        assert!(text.contains("保存结果未知"));
        assert!(text.contains("不会自动重试"));
        assert!(!text.contains("Esc 关闭"));
    }

    #[test]
    fn layout_editor_handles_tabs_and_wraps_wide_characters() {
        let mut buffer = EditBuffer::new("a\tb");
        let (rows, cursor) = layout_editor(&buffer, 8);
        assert_eq!(rows, vec!["a    b"]);
        assert_eq!(cursor, Some((0, 0)));
        buffer.end();
        let (_, cursor) = layout_editor(&buffer, 8);
        assert_eq!(cursor, Some((0, 6)));
    }

    #[test]
    fn timestamp_format_handles_unknown_and_current_year() {
        assert_eq!(format_minute(0, false), "未知时间");
        let now_ms = ZonedDateTime::now().timestamp().as_millisecond();
        assert_eq!(format_minute(now_ms, true).len(), 11);
        assert_eq!(format_minute(now_ms, false).len(), 16);
    }
}
