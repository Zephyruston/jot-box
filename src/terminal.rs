//! Terminal lifecycle guard, input event thread and pure key translation.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};

use crossterm::cursor::{Hide, Show};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use tokio::sync::mpsc::UnboundedSender;

use crate::app::{Action, AppState, MIN_TERMINAL_HEIGHT, MIN_TERMINAL_WIDTH, Mode, Phase};
use crate::model::MoveDir;
use crate::setup::SetupAction;

static TERMINAL_ACTIVE: AtomicBool = AtomicBool::new(false);

#[derive(Debug)]
pub enum InputEvent {
    Key(KeyEvent),
    Resize { width: u16, height: u16 },
    Closed,
}

/// Restore the terminal; safe to call multiple times and on panic.
pub fn restore_terminal() {
    if TERMINAL_ACTIVE.swap(false, Ordering::SeqCst) {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen, Show);
    }
}

pub struct TerminalGuard {
    _private: (),
}

impl TerminalGuard {
    /// Enter raw mode, alternate screen and hide the cursor; install panic hook.
    pub fn enter() -> io::Result<Self> {
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        if let Err(err) = execute!(stdout, EnterAlternateScreen, Hide) {
            let _ = execute!(io::stdout(), LeaveAlternateScreen, Show);
            let _ = disable_raw_mode();
            return Err(err);
        }
        TERMINAL_ACTIVE.store(true, Ordering::SeqCst);
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            restore_terminal();
            previous(info);
        }));
        Ok(Self { _private: () })
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        restore_terminal();
    }
}

/// Map terminal events to input events; key releases/repeats are ignored.
fn map_terminal_event(event: Event) -> Option<InputEvent> {
    match event {
        Event::Key(key) if key.kind == KeyEventKind::Press => Some(InputEvent::Key(key)),
        Event::Resize(width, height) => Some(InputEvent::Resize { width, height }),
        _ => None,
    }
}

/// Spawn the blocking crossterm reader thread.
///
/// The thread stays blocked in `event::read()` after `run_app` returns; the process exits
/// immediately afterward, which is the documented lifecycle without an explicit join.
pub fn spawn_input_thread(sender: UnboundedSender<InputEvent>) -> io::Result<()> {
    let result = std::thread::Builder::new()
        .name("jot-box-input".to_owned())
        .spawn(move || {
            loop {
                match event::read() {
                    Ok(event) => {
                        if let Some(input) = map_terminal_event(event)
                            && sender.send(input).is_err()
                        {
                            break;
                        }
                    }
                    Err(_) => {
                        let _ = sender.send(InputEvent::Closed);
                        break;
                    }
                }
            }
        });
    if result.is_err() {
        return Err(io::Error::other("failed to spawn input thread"));
    }
    Ok(())
}

fn is_tiny(state: &AppState) -> bool {
    state.terminal_size.0 < MIN_TERMINAL_WIDTH || state.terminal_size.1 < MIN_TERMINAL_HEIGHT
}

fn is_ctrl(key: &KeyEvent, c: char) -> bool {
    key.modifiers.contains(KeyModifiers::CONTROL)
        && !key.modifiers.contains(KeyModifiers::ALT)
        && key.code == KeyCode::Char(c)
}

fn has_ctrl_or_alt(key: &KeyEvent) -> bool {
    key.modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
}

fn is_plain_char(key: &KeyEvent) -> Option<char> {
    if key.modifiers.contains(KeyModifiers::CONTROL) || key.modifiers.contains(KeyModifiers::ALT) {
        return None;
    }
    match key.code {
        KeyCode::Char(c) => Some(c),
        _ => None,
    }
}

/// Translate a raw key event into an action according to current app state.
pub fn translate_key(state: &AppState, key: KeyEvent) -> Option<Action> {
    if state.is_writing() {
        return None;
    }
    if let Mode::Editing(edit) = &state.mode
        && edit.saving
    {
        return None;
    }
    if is_tiny(state) {
        return if is_ctrl(&key, 'c') || is_plain_char(&key) == Some('q') {
            Some(Action::Quit)
        } else {
            None
        };
    }
    match &state.phase {
        Phase::StartupError(_) => {
            if is_ctrl(&key, 'c') || is_plain_char(&key) == Some('q') {
                Some(Action::Quit)
            } else if is_plain_char(&key) == Some('r') {
                Some(Action::Refresh)
            } else {
                None
            }
        }
        Phase::Starting => {
            if is_ctrl(&key, 'c') || is_plain_char(&key) == Some('q') {
                Some(Action::Quit)
            } else {
                None
            }
        }
        Phase::Ready => match &state.mode {
            Mode::Normal => translate_normal(&key),
            Mode::Search => translate_search(&key),
            Mode::Editing(edit) => translate_editing(&key, edit.confirm_discard),
            Mode::ConfirmDelete { .. } => translate_confirm_delete(&key),
            Mode::Help => translate_help(&key),
        },
    }
}

fn translate_normal(key: &KeyEvent) -> Option<Action> {
    if is_ctrl(key, 'c') || is_plain_char(key) == Some('q') {
        return Some(Action::Quit);
    }
    if is_ctrl(key, 'd') {
        return Some(Action::Move(MoveDir::PageDown));
    }
    if is_ctrl(key, 'u') {
        return Some(Action::Move(MoveDir::PageUp));
    }
    if let Some(c) = is_plain_char(key) {
        return match c {
            'j' => Some(Action::Move(MoveDir::Down)),
            'k' => Some(Action::Move(MoveDir::Up)),
            'g' => Some(Action::Move(MoveDir::First)),
            'G' => Some(Action::Move(MoveDir::Last)),
            'n' => Some(Action::NewIdea),
            'e' => Some(Action::EditSelected),
            's' => Some(Action::CycleStatus),
            'p' => Some(Action::TogglePin),
            'd' => Some(Action::RequestDelete),
            '/' => Some(Action::OpenSearch),
            'r' => Some(Action::Refresh),
            '?' => Some(Action::OpenHelp),
            _ => None,
        };
    }
    if has_ctrl_or_alt(key) {
        return None;
    }
    match key.code {
        KeyCode::Down => Some(Action::Move(MoveDir::Down)),
        KeyCode::Up => Some(Action::Move(MoveDir::Up)),
        KeyCode::PageDown => Some(Action::Move(MoveDir::PageDown)),
        KeyCode::PageUp => Some(Action::Move(MoveDir::PageUp)),
        KeyCode::Home => Some(Action::Move(MoveDir::First)),
        KeyCode::End => Some(Action::Move(MoveDir::Last)),
        KeyCode::Enter => Some(Action::EditSelected),
        KeyCode::Esc => Some(Action::DismissError),
        _ => None,
    }
}

fn translate_search(key: &KeyEvent) -> Option<Action> {
    if is_ctrl(key, 'c') {
        return Some(Action::SearchCancel);
    }
    if has_ctrl_or_alt(key) {
        return None;
    }
    match key.code {
        KeyCode::Esc => Some(Action::SearchCancel),
        KeyCode::Enter => Some(Action::SearchSubmit),
        KeyCode::Backspace => Some(Action::SearchBackspace),
        _ => is_plain_char(key).map(Action::SearchChar),
    }
}

fn translate_editing(key: &KeyEvent, confirm_discard: bool) -> Option<Action> {
    if confirm_discard {
        if has_ctrl_or_alt(key) {
            return None;
        }
        return match is_plain_char(key) {
            Some('y' | 'Y') => Some(Action::EditorDiscardConfirm(true)),
            Some('n' | 'N') => Some(Action::EditorDiscardConfirm(false)),
            _ if key.code == KeyCode::Esc => Some(Action::EditorDiscardConfirm(false)),
            _ => None,
        };
    }
    if is_ctrl(key, 's') {
        return Some(Action::EditorSave);
    }
    if is_ctrl(key, 'c') {
        return Some(Action::EditorCancel);
    }
    if has_ctrl_or_alt(key) {
        return None;
    }
    match key.code {
        KeyCode::Esc => Some(Action::EditorCancel),
        KeyCode::Enter => Some(Action::EditorNewline),
        KeyCode::Backspace => Some(Action::EditorBackspace),
        KeyCode::Delete => Some(Action::EditorDelete),
        KeyCode::Up => Some(Action::EditorMove(MoveDir::Up)),
        KeyCode::Down => Some(Action::EditorMove(MoveDir::Down)),
        KeyCode::Left => Some(Action::EditorMove(MoveDir::Left)),
        KeyCode::Right => Some(Action::EditorMove(MoveDir::Right)),
        KeyCode::PageUp => Some(Action::EditorMove(MoveDir::PageUp)),
        KeyCode::PageDown => Some(Action::EditorMove(MoveDir::PageDown)),
        KeyCode::Home => Some(Action::EditorHome),
        KeyCode::End => Some(Action::EditorEnd),
        _ => is_plain_char(key).map(Action::EditorInsert),
    }
}

fn translate_confirm_delete(key: &KeyEvent) -> Option<Action> {
    if is_ctrl(key, 'c') {
        return Some(Action::Quit);
    }
    if has_ctrl_or_alt(key) {
        return None;
    }
    match key.code {
        KeyCode::Esc => Some(Action::CancelDelete),
        KeyCode::Enter => Some(Action::ConfirmDelete),
        _ => match is_plain_char(key) {
            Some('y' | 'Y') => Some(Action::ConfirmDelete),
            Some('n' | 'N') => Some(Action::CancelDelete),
            _ => None,
        },
    }
}

fn translate_help(key: &KeyEvent) -> Option<Action> {
    if is_ctrl(key, 'c') {
        return Some(Action::Quit);
    }
    if has_ctrl_or_alt(key) {
        return None;
    }
    match key.code {
        KeyCode::Esc | KeyCode::Enter => Some(Action::CloseHelp),
        _ => match is_plain_char(key) {
            Some('?' | 'q') => Some(Action::CloseHelp),
            _ => None,
        },
    }
}

/// Translate a raw key event into a first-run setup action.
pub fn translate_setup_key(key: KeyEvent) -> Option<SetupAction> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    if ctrl && !alt {
        return match key.code {
            KeyCode::Char('c' | 'C') => Some(SetupAction::Quit),
            KeyCode::Char('s' | 'S') => Some(SetupAction::Save),
            KeyCode::Char('u' | 'U') => Some(SetupAction::ClearField),
            _ => None,
        };
    }
    if alt {
        return None;
    }
    match key.code {
        KeyCode::Esc => Some(SetupAction::Quit),
        KeyCode::Tab | KeyCode::Down => Some(SetupAction::NextField),
        KeyCode::BackTab | KeyCode::Up => Some(SetupAction::PrevField),
        KeyCode::Enter => Some(SetupAction::Confirm),
        KeyCode::Backspace => Some(SetupAction::Backspace),
        KeyCode::Char(c) if !c.is_control() => Some(SetupAction::Insert(c)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{AppState, Busy};

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn key_mod(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, mods)
    }

    fn init_state() -> AppState {
        let mut state = AppState::new((80, 24));
        state.phase = crate::app::Phase::Ready;
        state.busy = None;
        state
    }

    #[test]
    fn normal_navigation_and_action_keys() {
        let state = init_state();
        for (code, expected) in [
            (KeyCode::Char('j'), Action::Move(MoveDir::Down)),
            (KeyCode::Char('k'), Action::Move(MoveDir::Up)),
            (KeyCode::Down, Action::Move(MoveDir::Down)),
            (KeyCode::Up, Action::Move(MoveDir::Up)),
            (KeyCode::PageDown, Action::Move(MoveDir::PageDown)),
            (KeyCode::PageUp, Action::Move(MoveDir::PageUp)),
            (KeyCode::Char('g'), Action::Move(MoveDir::First)),
            (KeyCode::Home, Action::Move(MoveDir::First)),
            (KeyCode::Char('G'), Action::Move(MoveDir::Last)),
            (KeyCode::End, Action::Move(MoveDir::Last)),
            (KeyCode::Char('n'), Action::NewIdea),
            (KeyCode::Char('e'), Action::EditSelected),
            (KeyCode::Enter, Action::EditSelected),
            (KeyCode::Char('s'), Action::CycleStatus),
            (KeyCode::Char('p'), Action::TogglePin),
            (KeyCode::Char('d'), Action::RequestDelete),
            (KeyCode::Char('/'), Action::OpenSearch),
            (KeyCode::Char('r'), Action::Refresh),
            (KeyCode::Char('?'), Action::OpenHelp),
            (KeyCode::Esc, Action::DismissError),
            (KeyCode::Char('q'), Action::Quit),
        ] {
            assert_eq!(
                translate_key(&state, key(code)),
                Some(expected),
                "key {code:?}"
            );
        }
        assert_eq!(
            translate_key(&state, key_mod(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            Some(Action::Quit)
        );
        assert_eq!(
            translate_key(&state, key_mod(KeyCode::Char('d'), KeyModifiers::CONTROL)),
            Some(Action::Move(MoveDir::PageDown))
        );
        assert_eq!(
            translate_key(&state, key_mod(KeyCode::Char('u'), KeyModifiers::CONTROL)),
            Some(Action::Move(MoveDir::PageUp))
        );
        // Character actions ignore Ctrl/Alt modifiers.
        for c in ['n', 'e', 's', 'p', '/', 'r', '?', 'g'] {
            assert_eq!(
                translate_key(&state, key_mod(KeyCode::Char(c), KeyModifiers::ALT)),
                None,
                "alt {c}"
            );
            assert_eq!(
                translate_key(&state, key_mod(KeyCode::Char(c), KeyModifiers::CONTROL)),
                None,
                "ctrl {c}"
            );
        }
        assert_eq!(
            translate_key(&state, key_mod(KeyCode::Char('d'), KeyModifiers::ALT)),
            None
        );
        assert_eq!(
            translate_key(&state, key_mod(KeyCode::Char('d'), KeyModifiers::CONTROL)),
            Some(Action::Move(MoveDir::PageDown))
        );
    }

    #[test]
    fn search_mode_keys() {
        let mut state = init_state();
        state.mode = Mode::Search;
        assert_eq!(
            translate_key(&state, key(KeyCode::Char('a'))),
            Some(Action::SearchChar('a'))
        );
        assert_eq!(
            translate_key(&state, key(KeyCode::Backspace)),
            Some(Action::SearchBackspace)
        );
        assert_eq!(
            translate_key(&state, key(KeyCode::Enter)),
            Some(Action::SearchSubmit)
        );
        assert_eq!(
            translate_key(&state, key(KeyCode::Esc)),
            Some(Action::SearchCancel)
        );
        assert_eq!(
            translate_key(&state, key_mod(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            Some(Action::SearchCancel)
        );
        assert_eq!(
            translate_key(&state, key(KeyCode::Char('q'))),
            Some(Action::SearchChar('q'))
        );
        for mods in [KeyModifiers::CONTROL, KeyModifiers::ALT] {
            assert_eq!(translate_key(&state, key_mod(KeyCode::Enter, mods)), None);
            assert_eq!(
                translate_key(&state, key_mod(KeyCode::Backspace, mods)),
                None
            );
            assert_eq!(translate_key(&state, key_mod(KeyCode::Esc, mods)), None);
        }
    }

    #[test]
    fn editing_mode_keys_include_plain_q_as_text() {
        let mut state = init_state();
        state.mode = Mode::Editing(Box::new(crate::app::EditState {
            target: None,
            original: String::new(),
            buffer: crate::editor::EditBuffer::new(""),
            saving: false,
            error: None,
            confirm_discard: false,
        }));
        assert_eq!(
            translate_key(&state, key(KeyCode::Char('q'))),
            Some(Action::EditorInsert('q'))
        );
        assert_eq!(
            translate_key(&state, key(KeyCode::Enter)),
            Some(Action::EditorNewline)
        );
        assert_eq!(
            translate_key(&state, key(KeyCode::Backspace)),
            Some(Action::EditorBackspace)
        );
        assert_eq!(
            translate_key(&state, key(KeyCode::Left)),
            Some(Action::EditorMove(MoveDir::Left))
        );
        assert_eq!(
            translate_key(&state, key_mod(KeyCode::Char('s'), KeyModifiers::CONTROL)),
            Some(Action::EditorSave)
        );
        assert_eq!(
            translate_key(&state, key_mod(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            Some(Action::EditorCancel)
        );
        assert_eq!(
            translate_key(&state, key(KeyCode::Esc)),
            Some(Action::EditorCancel)
        );
        assert_eq!(
            translate_key(&state, key(KeyCode::Char('?'))),
            Some(Action::EditorInsert('?'))
        );
        for (code, expected) in [
            (KeyCode::Delete, Action::EditorDelete),
            (KeyCode::Up, Action::EditorMove(MoveDir::Up)),
            (KeyCode::Down, Action::EditorMove(MoveDir::Down)),
            (KeyCode::Right, Action::EditorMove(MoveDir::Right)),
            (KeyCode::PageUp, Action::EditorMove(MoveDir::PageUp)),
            (KeyCode::PageDown, Action::EditorMove(MoveDir::PageDown)),
            (KeyCode::Home, Action::EditorHome),
            (KeyCode::End, Action::EditorEnd),
        ] {
            assert_eq!(translate_key(&state, key(code)), Some(expected));
        }
        for mods in [KeyModifiers::CONTROL, KeyModifiers::ALT] {
            for code in [
                KeyCode::Enter,
                KeyCode::Backspace,
                KeyCode::Delete,
                KeyCode::Esc,
                KeyCode::Left,
                KeyCode::Right,
                KeyCode::PageUp,
                KeyCode::PageDown,
            ] {
                assert_eq!(
                    translate_key(&state, key_mod(code, mods)),
                    None,
                    "{mods:?} {code:?}"
                );
            }
        }
        assert_eq!(
            translate_key(
                &state,
                key_mod(
                    KeyCode::Char('s'),
                    KeyModifiers::CONTROL | KeyModifiers::ALT
                )
            ),
            None
        );
        assert_eq!(
            translate_key(&state, key_mod(KeyCode::Char('a'), KeyModifiers::ALT)),
            None
        );
        assert_eq!(
            translate_key(&state, key_mod(KeyCode::Char('x'), KeyModifiers::CONTROL)),
            None
        );

        if let Mode::Editing(edit) = &mut state.mode {
            edit.saving = true;
        }
        for (code, mods) in [
            (KeyCode::Char('q'), KeyModifiers::NONE),
            (KeyCode::Char('s'), KeyModifiers::CONTROL),
            (KeyCode::Char('c'), KeyModifiers::CONTROL),
            (KeyCode::Esc, KeyModifiers::NONE),
            (KeyCode::Enter, KeyModifiers::NONE),
            (KeyCode::Char('a'), KeyModifiers::NONE),
        ] {
            assert_eq!(translate_key(&state, key_mod(code, mods)), None);
        }
    }

    #[test]
    fn discard_confirm_and_delete_and_help_keys() {
        let mut state = init_state();
        state.mode = Mode::Editing(Box::new(crate::app::EditState {
            target: None,
            original: "x".to_owned(),
            buffer: crate::editor::EditBuffer::new("x"),
            saving: false,
            error: None,
            confirm_discard: true,
        }));
        assert_eq!(
            translate_key(&state, key(KeyCode::Char('y'))),
            Some(Action::EditorDiscardConfirm(true))
        );
        assert_eq!(
            translate_key(&state, key(KeyCode::Char('N'))),
            Some(Action::EditorDiscardConfirm(false))
        );
        assert_eq!(
            translate_key(&state, key(KeyCode::Esc)),
            Some(Action::EditorDiscardConfirm(false))
        );
        assert_eq!(translate_key(&state, key(KeyCode::Char('x'))), None);
        assert_eq!(
            translate_key(&state, key_mod(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            None
        );
        assert_eq!(
            translate_key(&state, key_mod(KeyCode::Char('s'), KeyModifiers::CONTROL)),
            None
        );
        assert_eq!(
            translate_key(&state, key_mod(KeyCode::Esc, KeyModifiers::ALT)),
            None
        );
        assert_eq!(
            translate_key(&state, key_mod(KeyCode::Char('y'), KeyModifiers::ALT)),
            None
        );

        state.mode = Mode::ConfirmDelete {
            id: crate::model::IdeaId::parse("rec1").unwrap(),
        };
        assert_eq!(
            translate_key(&state, key(KeyCode::Char('y'))),
            Some(Action::ConfirmDelete)
        );
        assert_eq!(
            translate_key(&state, key(KeyCode::Char('Y'))),
            Some(Action::ConfirmDelete)
        );
        assert_eq!(
            translate_key(&state, key(KeyCode::Enter)),
            Some(Action::ConfirmDelete)
        );
        assert_eq!(
            translate_key(&state, key(KeyCode::Char('n'))),
            Some(Action::CancelDelete)
        );
        assert_eq!(
            translate_key(&state, key(KeyCode::Esc)),
            Some(Action::CancelDelete)
        );
        assert_eq!(translate_key(&state, key(KeyCode::Char('x'))), None);
        assert_eq!(
            translate_key(&state, key_mod(KeyCode::Enter, KeyModifiers::CONTROL)),
            None
        );
        assert_eq!(
            translate_key(&state, key_mod(KeyCode::Esc, KeyModifiers::ALT)),
            None
        );
        assert_eq!(
            translate_key(&state, key_mod(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            Some(Action::Quit)
        );

        state.mode = Mode::Help;
        assert_eq!(
            translate_key(&state, key(KeyCode::Char('?'))),
            Some(Action::CloseHelp)
        );
        assert_eq!(
            translate_key(&state, key(KeyCode::Enter)),
            Some(Action::CloseHelp)
        );
        assert_eq!(
            translate_key(&state, key(KeyCode::Esc)),
            Some(Action::CloseHelp)
        );
        assert_eq!(
            translate_key(&state, key(KeyCode::Char('q'))),
            Some(Action::CloseHelp)
        );
        assert_eq!(
            translate_key(&state, key_mod(KeyCode::Enter, KeyModifiers::CONTROL)),
            None
        );
        assert_eq!(
            translate_key(&state, key_mod(KeyCode::Char('?'), KeyModifiers::ALT)),
            None
        );
        assert_eq!(
            translate_key(&state, key_mod(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            Some(Action::Quit)
        );
    }

    #[test]
    fn terminal_event_filtering_ignores_release_and_repeat() {
        let press =
            KeyEvent::new_with_kind(KeyCode::Char('a'), KeyModifiers::NONE, KeyEventKind::Press);
        assert!(matches!(
            map_terminal_event(Event::Key(press)),
            Some(InputEvent::Key(_))
        ));
        for kind in [KeyEventKind::Release, KeyEventKind::Repeat] {
            let key = KeyEvent::new_with_kind(KeyCode::Char('a'), KeyModifiers::NONE, kind);
            assert!(map_terminal_event(Event::Key(key)).is_none());
        }
        assert!(matches!(
            map_terminal_event(Event::Resize(70, 20)),
            Some(InputEvent::Resize {
                width: 70,
                height: 20
            })
        ));
        assert!(map_terminal_event(Event::FocusGained).is_none());
    }

    #[test]
    fn restore_terminal_is_safe_when_inactive() {
        restore_terminal();
        assert!(!TERMINAL_ACTIVE.load(Ordering::SeqCst));
    }

    #[test]
    fn tiny_terminal_only_allows_quit_unless_writing_or_saving() {
        let mut state = init_state();
        state.terminal_size = (40, 10);
        assert_eq!(
            translate_key(&state, key(KeyCode::Char('q'))),
            Some(Action::Quit)
        );
        assert_eq!(translate_key(&state, key(KeyCode::Char('j'))), None);
        assert_eq!(
            translate_key(&state, key_mod(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            Some(Action::Quit)
        );
        state.busy = Some(Busy::Create);
        assert_eq!(translate_key(&state, key(KeyCode::Char('q'))), None);
        assert_eq!(
            translate_key(&state, key_mod(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            None
        );
        state.busy = None;
        state.mode = Mode::Editing(Box::new(crate::app::EditState {
            target: None,
            original: String::new(),
            buffer: crate::editor::EditBuffer::new(""),
            saving: true,
            error: None,
            confirm_discard: false,
        }));
        assert_eq!(translate_key(&state, key(KeyCode::Char('q'))), None);
        assert_eq!(
            translate_key(&state, key_mod(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            None
        );
    }

    #[test]
    fn startup_and_busy_rules() {
        let mut state = AppState::new((80, 24));
        assert_eq!(translate_key(&state, key(KeyCode::Char('r'))), None);
        assert_eq!(
            translate_key(&state, key(KeyCode::Char('q'))),
            Some(Action::Quit)
        );
        state.phase = Phase::StartupError(crate::app::UserError {
            summary: "x".to_owned(),
            hint: None,
        });
        state.busy = None;
        assert_eq!(
            translate_key(&state, key(KeyCode::Char('r'))),
            Some(Action::Refresh)
        );
        assert_eq!(translate_key(&state, key(KeyCode::Char('j'))), None);
        assert_eq!(
            translate_key(&state, key(KeyCode::Char('q'))),
            Some(Action::Quit)
        );
        assert_eq!(
            translate_key(&state, key_mod(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            Some(Action::Quit)
        );
        assert_eq!(
            translate_key(&state, key_mod(KeyCode::Char('r'), KeyModifiers::ALT)),
            None
        );
        state.phase = Phase::Starting;
        assert_eq!(
            translate_key(&state, key_mod(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            Some(Action::Quit)
        );
        state.phase = Phase::Ready;
        state.busy = Some(Busy::Create);
        assert_eq!(translate_key(&state, key(KeyCode::Char('q'))), None);
        assert_eq!(
            translate_key(&state, key_mod(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            None
        );
    }

    #[test]
    fn setup_key_translation_covers_editing_navigation_and_save() {
        assert_eq!(
            translate_setup_key(key(KeyCode::Char('a'))),
            Some(SetupAction::Insert('a'))
        );
        assert_eq!(
            translate_setup_key(key(KeyCode::Char(' '))),
            Some(SetupAction::Insert(' '))
        );
        assert_eq!(
            translate_setup_key(key(KeyCode::Backspace)),
            Some(SetupAction::Backspace)
        );
        assert_eq!(
            translate_setup_key(key(KeyCode::Tab)),
            Some(SetupAction::NextField)
        );
        assert_eq!(
            translate_setup_key(key(KeyCode::Down)),
            Some(SetupAction::NextField)
        );
        assert_eq!(
            translate_setup_key(key(KeyCode::BackTab)),
            Some(SetupAction::PrevField)
        );
        assert_eq!(
            translate_setup_key(key(KeyCode::Up)),
            Some(SetupAction::PrevField)
        );
        assert_eq!(
            translate_setup_key(key(KeyCode::Enter)),
            Some(SetupAction::Confirm)
        );
        assert_eq!(
            translate_setup_key(key_mod(KeyCode::Char('s'), KeyModifiers::CONTROL)),
            Some(SetupAction::Save)
        );
        assert_eq!(
            translate_setup_key(key_mod(KeyCode::Char('u'), KeyModifiers::CONTROL)),
            Some(SetupAction::ClearField)
        );
        assert_eq!(
            translate_setup_key(key(KeyCode::Esc)),
            Some(SetupAction::Quit)
        );
        assert_eq!(
            translate_setup_key(key_mod(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            Some(SetupAction::Quit)
        );
        assert_eq!(
            translate_setup_key(key_mod(KeyCode::Char('a'), KeyModifiers::ALT)),
            None
        );
        assert_eq!(
            translate_setup_key(key_mod(KeyCode::Char('x'), KeyModifiers::CONTROL)),
            None
        );
        assert_eq!(translate_setup_key(key(KeyCode::Delete)), None);
    }
}
