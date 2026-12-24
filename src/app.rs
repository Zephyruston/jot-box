//! Application state, pure reducer, actions, effects and events.

use std::time::SystemTime;

pub const MIN_TERMINAL_WIDTH: u16 = 64;
pub const MIN_TERMINAL_HEIGHT: u16 = 16;

use crate::editor::EditBuffer;
use crate::feishu::FeishuError;
use crate::model::{
    DraftError, Idea, IdeaDraft, IdeaId, MoveDir, Status, choose_selection, sort_ideas,
    visible_ideas as filter_visible, visible_index,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserError {
    pub summary: String,
    pub hint: Option<String>,
}

impl UserError {
    pub fn from_draft(err: &DraftError) -> Self {
        match err {
            DraftError::Empty => Self {
                summary: err.to_string(),
                hint: None,
            },
            DraftError::TooLong { .. } => Self {
                summary: err.to_string(),
                hint: Some("精简后重试".to_owned()),
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    Starting,
    Ready,
    StartupError(UserError),
}

pub struct EditState {
    pub target: Option<IdeaId>,
    pub original: String,
    pub buffer: EditBuffer,
    pub saving: bool,
    pub error: Option<UserError>,
    pub confirm_discard: bool,
}

pub enum Mode {
    Normal,
    Search,
    Editing(Box<EditState>),
    ConfirmDelete { id: IdeaId },
    Help,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Busy {
    Bootstrap,
    Refresh,
    Create,
    Update,
    Delete,
}

pub struct AppState {
    pub phase: Phase,
    pub records: Vec<Idea>,
    pub query: String,
    pub selected: Option<IdeaId>,
    pub mode: Mode,
    pub busy: Option<Busy>,
    pub error: Option<UserError>,
    pub notice: Option<String>,
    pub last_synced_at: Option<SystemTime>,
    pub pending_select: Option<IdeaId>,
    pub should_quit: bool,
    pub terminal_size: (u16, u16),
    pub seq: u64,
}

impl AppState {
    pub fn new(terminal_size: (u16, u16)) -> Self {
        Self {
            phase: Phase::Starting,
            records: Vec::new(),
            query: String::new(),
            selected: None,
            mode: Mode::Normal,
            busy: Some(Busy::Bootstrap),
            error: None,
            notice: None,
            last_synced_at: None,
            pending_select: None,
            should_quit: false,
            terminal_size,
            seq: 0,
        }
    }

    pub fn visible_ideas(&self) -> Vec<&Idea> {
        filter_visible(&self.records, &self.query)
    }

    pub fn selected_idea(&self) -> Option<&Idea> {
        let id = self.selected.as_ref()?;
        self.records.iter().find(|idea| &idea.id == id)
    }

    pub fn is_writing(&self) -> bool {
        matches!(self.busy, Some(Busy::Create | Busy::Update | Busy::Delete))
    }

    fn visible_index(&self) -> usize {
        let Some(selected) = &self.selected else {
            return 0;
        };
        visible_index(&self.records, &self.query, selected).unwrap_or(0)
    }

    fn reconcile_selection(
        &mut self,
        old_selected: Option<IdeaId>,
        old_index: usize,
        use_pending: bool,
    ) {
        let pending = if use_pending {
            self.pending_select.as_ref()
        } else {
            None
        };
        let visible = filter_visible(&self.records, &self.query);
        self.selected = choose_selection(&visible, old_selected.as_ref(), old_index, pending);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Quit,
    Move(MoveDir),
    NewIdea,
    EditSelected,
    CycleStatus,
    TogglePin,
    RequestDelete,
    ConfirmDelete,
    CancelDelete,
    OpenSearch,
    SearchChar(char),
    SearchBackspace,
    SearchSubmit,
    SearchCancel,
    Refresh,
    DismissError,
    OpenHelp,
    CloseHelp,
    EditorInsert(char),
    EditorNewline,
    EditorBackspace,
    EditorDelete,
    EditorMove(MoveDir),
    EditorHome,
    EditorEnd,
    EditorSave,
    EditorCancel,
    EditorDiscardConfirm(bool),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    Bootstrap,
    Refresh,
    Create { draft: IdeaDraft },
    UpdateContent { id: IdeaId, draft: IdeaDraft },
    UpdateStatus { id: IdeaId, status: Status },
    UpdatePinned { id: IdeaId, pinned: bool },
    Delete { id: IdeaId },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MutationKind {
    Create,
    Update,
    Delete,
}

pub struct MutationOutcome {
    pub created_id: Option<IdeaId>,
}

pub enum AppEvent {
    Action(Action),
    InputClosed,
    Resize {
        width: u16,
        height: u16,
    },
    BootstrapFinished {
        seq: u64,
        result: Result<Vec<Idea>, FeishuError>,
    },
    RecordsLoaded {
        seq: u64,
        result: Result<Vec<Idea>, FeishuError>,
    },
    MutationFinished {
        seq: u64,
        kind: MutationKind,
        result: Result<MutationOutcome, FeishuError>,
    },
}

pub fn update(state: &mut AppState, event: AppEvent) -> Vec<Effect> {
    match event {
        AppEvent::Resize { width, height } => {
            state.terminal_size = (width, height);
            Vec::new()
        }
        AppEvent::InputClosed => {
            let effects = handle_action(state, Action::Quit);
            // With the input thread gone there is nobody to answer a discard prompt.
            if !state.should_quit && !state.is_writing() {
                state.should_quit = true;
            }
            effects
        }
        AppEvent::Action(action) => handle_action(state, action),
        AppEvent::BootstrapFinished { seq, result } => {
            if seq != state.seq || !matches!(state.phase, Phase::Starting) {
                return Vec::new();
            }
            match result {
                Ok(mut ideas) => {
                    sort_ideas(&mut ideas);
                    state.records = ideas;
                    state.phase = Phase::Ready;
                    state.last_synced_at = Some(SystemTime::now());
                    state.busy = None;
                    state.error = None;
                    let old_selected = state.selected.take();
                    state.reconcile_selection(old_selected, 0, true);
                }
                Err(err) => {
                    state.phase = Phase::StartupError(map_error(&err, None));
                    state.busy = None;
                }
            }
            Vec::new()
        }
        AppEvent::RecordsLoaded { seq, result } => {
            if seq != state.seq {
                return Vec::new();
            }
            match result {
                Ok(mut ideas) => {
                    let old_selected = state.selected.clone();
                    let old_index = state.visible_index();
                    sort_ideas(&mut ideas);
                    state.records = ideas;
                    state.last_synced_at = Some(SystemTime::now());
                    state.busy = None;
                    state.error = None;
                    let visible = filter_visible(&state.records, &state.query);
                    let pending = state
                        .pending_select
                        .clone()
                        .filter(|id| visible.iter().any(|idea| &idea.id == id));
                    state.selected = choose_selection(
                        &visible,
                        old_selected.as_ref(),
                        old_index,
                        pending.as_ref(),
                    );
                    if pending.is_some() {
                        state.pending_select = None;
                    }
                }
                Err(err) => {
                    state.busy = None;
                    state.error = Some(map_error(&err, None));
                }
            }
            Vec::new()
        }
        AppEvent::MutationFinished { seq, kind, result } => {
            if seq != state.seq {
                return Vec::new();
            }
            match result {
                Ok(outcome) => {
                    match kind {
                        MutationKind::Delete => {
                            state.mode = Mode::Normal;
                            state.notice = Some("已删除".to_owned());
                        }
                        MutationKind::Create => {
                            if matches!(state.mode, Mode::Editing(_)) {
                                state.mode = Mode::Normal;
                            }
                            state.pending_select = outcome.created_id;
                            state.notice = Some("已保存".to_owned());
                        }
                        MutationKind::Update => {
                            if matches!(state.mode, Mode::Editing(_)) {
                                state.mode = Mode::Normal;
                            }
                            state.notice = Some("已保存".to_owned());
                        }
                    }
                    state.busy = Some(Busy::Refresh);
                    state.error = None;
                    vec![Effect::Refresh]
                }
                Err(err) => {
                    let user_error = map_error(&err, Some(kind));
                    state.busy = None;
                    state.error = Some(user_error.clone());
                    if matches!(kind, MutationKind::Create | MutationKind::Update)
                        && let Mode::Editing(edit) = &mut state.mode
                    {
                        edit.saving = false;
                        edit.error = Some(user_error);
                    }
                    if kind == MutationKind::Delete
                        && matches!(state.mode, Mode::ConfirmDelete { .. })
                    {
                        state.mode = Mode::Normal;
                    }
                    Vec::new()
                }
            }
        }
    }
}

fn handle_action(state: &mut AppState, action: Action) -> Vec<Effect> {
    if state.is_writing() {
        return Vec::new();
    }
    if let Mode::Editing(edit) = &state.mode
        && edit.saving
    {
        return Vec::new();
    }
    if matches!(state.busy, Some(Busy::Bootstrap | Busy::Refresh)) && action_requires_idle(&action)
    {
        return Vec::new();
    }
    if matches!(state.phase, Phase::StartupError(_)) {
        return handle_startup_error_action(state, action);
    }
    if matches!(state.phase, Phase::Starting) {
        if action == Action::Quit {
            state.should_quit = true;
        }
        return Vec::new();
    }
    if action != Action::Quit {
        state.notice = None;
    }

    match &mut state.mode {
        Mode::Normal => handle_normal(state, action),
        Mode::Search => handle_search(state, action),
        Mode::Editing(_) => handle_editing(state, action),
        Mode::ConfirmDelete { .. } => handle_confirm_delete(state, action),
        Mode::Help => handle_help(state, action),
    }
}

fn action_requires_idle(action: &Action) -> bool {
    matches!(
        action,
        Action::NewIdea
            | Action::EditSelected
            | Action::CycleStatus
            | Action::TogglePin
            | Action::RequestDelete
            | Action::Refresh
            | Action::EditorSave
            | Action::ConfirmDelete
    )
}

fn handle_startup_error_action(state: &mut AppState, action: Action) -> Vec<Effect> {
    match action {
        Action::Quit => state.should_quit = true,
        Action::Refresh => {
            state.phase = Phase::Starting;
            state.busy = Some(Busy::Bootstrap);
            state.error = None;
            return vec![Effect::Bootstrap];
        }
        _ => {}
    }
    Vec::new()
}

fn handle_normal(state: &mut AppState, action: Action) -> Vec<Effect> {
    match action {
        Action::Quit => state.should_quit = true,
        Action::Move(dir) => move_selection(state, dir),
        Action::NewIdea => {
            state.mode = Mode::Editing(Box::new(EditState {
                target: None,
                original: String::new(),
                buffer: EditBuffer::new(""),
                saving: false,
                error: None,
                confirm_discard: false,
            }));
            state.notice = None;
        }
        Action::EditSelected => {
            if let Some(idea) = state.selected_idea().cloned() {
                state.mode = Mode::Editing(Box::new(EditState {
                    target: Some(idea.id),
                    original: idea.content.clone(),
                    buffer: EditBuffer::new(&idea.content),
                    saving: false,
                    error: None,
                    confirm_discard: false,
                }));
                state.notice = None;
            }
        }
        Action::CycleStatus => {
            if let Some(idea) = state.selected_idea().cloned() {
                let next = idea.status.next();
                state.busy = Some(Busy::Update);
                state.notice = None;
                return vec![Effect::UpdateStatus {
                    id: idea.id,
                    status: next,
                }];
            }
        }
        Action::TogglePin => {
            if let Some(idea) = state.selected_idea().cloned() {
                let pinned = !idea.pinned;
                state.busy = Some(Busy::Update);
                state.notice = None;
                return vec![Effect::UpdatePinned {
                    id: idea.id,
                    pinned,
                }];
            }
        }
        Action::RequestDelete => {
            if let Some(id) = state.selected.clone() {
                state.mode = Mode::ConfirmDelete { id };
                state.notice = None;
            }
        }
        Action::Refresh => {
            if state.busy.is_none() {
                state.busy = Some(Busy::Refresh);
                state.notice = None;
                return vec![Effect::Refresh];
            }
        }
        Action::OpenSearch => {
            state.mode = Mode::Search;
            state.notice = None;
        }
        Action::OpenHelp => state.mode = Mode::Help,
        Action::DismissError => {
            if state.error.is_some() {
                state.error = None;
            } else if !state.query.is_empty() {
                let old_index = state.visible_index();
                let old_selected = state.selected.clone();
                state.query.clear();
                state.reconcile_selection(old_selected, old_index, false);
            }
        }
        _ => {}
    }
    Vec::new()
}

fn move_selection(state: &mut AppState, dir: MoveDir) {
    const PAGE_STEP: usize = 5;
    if matches!(dir, MoveDir::Left | MoveDir::Right) {
        return;
    }
    let visible = filter_visible(&state.records, &state.query);
    if visible.is_empty() {
        return;
    }
    let Some(current) = state
        .selected
        .as_ref()
        .and_then(|id| visible.iter().position(|idea| &idea.id == id))
    else {
        state.selected = Some(visible[0].id.clone());
        return;
    };
    let len = visible.len();
    let next = match dir {
        MoveDir::Up => current.saturating_sub(1),
        MoveDir::Down => (current + 1).min(len - 1),
        MoveDir::PageUp => current.saturating_sub(PAGE_STEP),
        MoveDir::PageDown => (current + PAGE_STEP).min(len - 1),
        MoveDir::First => 0,
        MoveDir::Last => len - 1,
        MoveDir::Left | MoveDir::Right => return,
    };
    state.selected = Some(visible[next].id.clone());
}

fn handle_search(state: &mut AppState, action: Action) -> Vec<Effect> {
    match action {
        Action::Quit => state.should_quit = true,
        Action::SearchChar(c) => {
            let old_index = state.visible_index();
            let old_selected = state.selected.clone();
            state.query.push(c);
            state.reconcile_selection(old_selected, old_index, false);
        }
        Action::SearchBackspace => {
            let old_index = state.visible_index();
            let old_selected = state.selected.clone();
            state.query.pop();
            state.reconcile_selection(old_selected, old_index, false);
        }
        Action::SearchSubmit => state.mode = Mode::Normal,
        Action::SearchCancel => {
            let old_index = state.visible_index();
            let old_selected = state.selected.clone();
            state.query.clear();
            state.reconcile_selection(old_selected, old_index, false);
            state.mode = Mode::Normal;
        }
        _ => {}
    }
    Vec::new()
}

fn handle_editing(state: &mut AppState, action: Action) -> Vec<Effect> {
    let (saving, confirm_discard) = match &state.mode {
        Mode::Editing(edit) => (edit.saving, edit.confirm_discard),
        _ => return Vec::new(),
    };
    if saving {
        return Vec::new();
    }
    if confirm_discard {
        match action {
            Action::EditorDiscardConfirm(true) => state.mode = Mode::Normal,
            Action::EditorDiscardConfirm(false) => {
                if let Mode::Editing(edit) = &mut state.mode {
                    edit.confirm_discard = false;
                }
            }
            _ => {}
        }
        return Vec::new();
    }
    match action {
        Action::EditorInsert(c) => {
            if let Mode::Editing(edit) = &mut state.mode {
                edit.buffer.insert_char(c);
            }
        }
        Action::EditorNewline => {
            if let Mode::Editing(edit) = &mut state.mode {
                edit.buffer.newline();
            }
        }
        Action::EditorBackspace => {
            if let Mode::Editing(edit) = &mut state.mode {
                edit.buffer.backspace();
            }
        }
        Action::EditorDelete => {
            if let Mode::Editing(edit) = &mut state.mode {
                edit.buffer.delete();
            }
        }
        Action::EditorMove(dir) => {
            if let Mode::Editing(edit) = &mut state.mode {
                edit.buffer.move_cursor(dir);
            }
        }
        Action::EditorHome => {
            if let Mode::Editing(edit) = &mut state.mode {
                edit.buffer.home();
            }
        }
        Action::EditorEnd => {
            if let Mode::Editing(edit) = &mut state.mode {
                edit.buffer.end();
            }
        }
        Action::EditorSave => {
            let draft = {
                let Mode::Editing(edit) = &mut state.mode else {
                    return Vec::new();
                };
                edit.error = None;
                match IdeaDraft::new(edit.buffer.text()) {
                    Ok(draft) => draft,
                    Err(err) => {
                        edit.error = Some(UserError::from_draft(&err));
                        return Vec::new();
                    }
                }
            };
            let (target, original) = match &state.mode {
                Mode::Editing(edit) => (edit.target.clone(), edit.original.clone()),
                _ => return Vec::new(),
            };
            match target {
                None => {
                    if let Mode::Editing(edit) = &mut state.mode {
                        edit.saving = true;
                    }
                    state.busy = Some(Busy::Create);
                    state.notice = None;
                    return vec![Effect::Create { draft }];
                }
                Some(id) => {
                    let unchanged = match &state.mode {
                        Mode::Editing(edit) => edit.buffer.text() == original,
                        _ => false,
                    };
                    if unchanged {
                        state.mode = Mode::Normal;
                        return Vec::new();
                    }
                    if let Mode::Editing(edit) = &mut state.mode {
                        edit.saving = true;
                    }
                    state.busy = Some(Busy::Update);
                    state.notice = None;
                    return vec![Effect::UpdateContent { id, draft }];
                }
            }
        }
        Action::EditorCancel | Action::Quit => {
            let (dirty, non_blank) = match &state.mode {
                Mode::Editing(edit) => (
                    edit.buffer.is_dirty(&edit.original),
                    !edit.buffer.text().trim().is_empty(),
                ),
                _ => return Vec::new(),
            };
            if dirty && non_blank {
                if let Mode::Editing(edit) = &mut state.mode {
                    edit.confirm_discard = true;
                }
            } else {
                state.mode = Mode::Normal;
            }
        }
        _ => {}
    }
    Vec::new()
}

fn handle_confirm_delete(state: &mut AppState, action: Action) -> Vec<Effect> {
    let Mode::ConfirmDelete { id } = &state.mode else {
        return Vec::new();
    };
    let id = id.clone();
    match action {
        Action::ConfirmDelete => {
            state.mode = Mode::Normal;
            state.busy = Some(Busy::Delete);
            state.notice = None;
            vec![Effect::Delete { id }]
        }
        Action::CancelDelete | Action::DismissError => {
            state.mode = Mode::Normal;
            Vec::new()
        }
        Action::Quit => {
            state.should_quit = true;
            Vec::new()
        }
        _ => Vec::new(),
    }
}

fn handle_help(state: &mut AppState, action: Action) -> Vec<Effect> {
    match action {
        Action::CloseHelp | Action::DismissError | Action::OpenHelp => state.mode = Mode::Normal,
        Action::Quit => state.should_quit = true,
        _ => {}
    }
    Vec::new()
}

fn map_error(err: &FeishuError, kind: Option<MutationKind>) -> UserError {
    let mut mapped = match err {
        FeishuError::Auth { code, message } => {
            let code = code
                .map(|c| c.to_string())
                .unwrap_or_else(|| "未知".to_owned());
            UserError {
                summary: format!("飞书鉴权失败（code={code}）：{message}"),
                hint: Some(
                    "检查 FEISHU_APP_ID / FEISHU_APP_SECRET，确认应用已发布并对当前租户启用"
                        .to_owned(),
                ),
            }
        }
        FeishuError::Api { code, message } => match *code {
            1254302 | 1254305 | 1254301 => UserError {
                summary: "飞书应用缺少多维表格权限".to_owned(),
                hint: Some(
                    "确认 `bitable:app` 已生效且应用可访问该多维表格（所有者或协作者；手动配置时在开发者后台开通权限并添加应用为协作者）"
                        .to_owned(),
                ),
            },
            1254041 | 1254004 => UserError {
                summary: "找不到数据表".to_owned(),
                hint: Some("检查 FEISHU_BITABLE_TABLE_ID".to_owned()),
            },
            1254003 => UserError {
                summary: "找不到多维表格".to_owned(),
                hint: Some("检查 FEISHU_BITABLE_APP_TOKEN".to_owned()),
            },
            1254045 => UserError {
                summary: "表格缺少字段或字段名不匹配".to_owned(),
                hint: Some("按规格创建 `正文`/`时间`/`状态`/`置顶` 字段".to_owned()),
            },
            1254290 => UserError {
                summary: "飞书接口限流".to_owned(),
                hint: Some("稍候按 `r` 重试".to_owned()),
            },
            1254291 => UserError {
                summary: "飞书写入冲突".to_owned(),
                hint: Some("稍候按 `r` 刷新后重试，避免连续快速写入".to_owned()),
            },
            1255040 | 1254607 => UserError {
                summary: "飞书服务暂时未就绪".to_owned(),
                hint: Some("稍候按 `r` 重试".to_owned()),
            },
            _ => UserError {
                summary: format!("飞书接口错误（code={code}）：{message}"),
                hint: Some("按 `r` 重试或查看日志".to_owned()),
            },
        },
        FeishuError::Schema { problems } => UserError {
            summary: format!("表格结构不符合要求：{}", problems.join("；")),
            hint: Some("按提示修复飞书表结构后按 `r` 重试".to_owned()),
        },
        FeishuError::Timeout => UserError {
            summary: "请求飞书超时".to_owned(),
            hint: Some("按 `r` 重试；写操作先刷新确认结果".to_owned()),
        },
        FeishuError::Transport { message } => UserError {
            summary: format!("网络错误：{message}"),
            hint: Some("检查网络后按 `r` 重试".to_owned()),
        },
        FeishuError::Decode { message } => UserError {
            summary: format!("飞书响应格式异常：{message}"),
            hint: Some("按 `r` 重试；持续失败时查看日志".to_owned()),
        },
    };

    if let Some(kind) = kind {
        let unknown_create = kind == MutationKind::Create
            && matches!(
                err,
                FeishuError::Timeout | FeishuError::Transport { .. } | FeishuError::Decode { .. }
            );
        let mut hint = if unknown_create {
            "保存结果未知，请按 Esc 返回后刷新确认是否已保存".to_owned()
        } else {
            mapped.hint.take().unwrap_or_default()
        };
        if !hint.is_empty() {
            hint.push('；');
        }
        hint.push_str("写操作不会自动重试");
        mapped.hint = Some(hint);
    }
    mapped
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::IdeaId;

    fn id(raw: &str) -> IdeaId {
        IdeaId::parse(raw).expect("valid id")
    }

    fn idea(raw_id: &str, content: &str, ms: i64, status: Status, pinned: bool) -> Idea {
        Idea {
            id: id(raw_id),
            content: content.to_owned(),
            created_at_ms: ms,
            status,
            pinned,
        }
    }

    fn ready_state(records: Vec<Idea>) -> AppState {
        let mut state = AppState::new((100, 30));
        state.phase = Phase::Ready;
        state.records = records;
        state.busy = None;
        state
    }

    #[test]
    fn bootstrap_ok_sorts_and_selects_first_visible() {
        let mut state = AppState::new((80, 24));
        state.seq = 1;
        let events = update(
            &mut state,
            AppEvent::BootstrapFinished {
                seq: 1,
                result: Ok(vec![
                    idea("rec1", "old", 100, Status::Todo, false),
                    idea("rec2", "pinned", 50, Status::Todo, true),
                ]),
            },
        );
        assert!(events.is_empty());
        assert!(matches!(state.phase, Phase::Ready));
        assert_eq!(state.records[0].id.as_str(), "rec2");
        assert_eq!(state.selected.as_ref().map(|i| i.as_str()), Some("rec2"));
        assert_eq!(state.busy, None);
        assert!(state.last_synced_at.is_some());
        assert!(state.error.is_none());
    }

    #[test]
    fn bootstrap_error_enters_startup_error_and_refresh_restarts() {
        let mut state = AppState::new((80, 24));
        state.seq = 1;
        update(
            &mut state,
            AppEvent::BootstrapFinished {
                seq: 1,
                result: Err(FeishuError::Schema {
                    problems: vec!["缺少字段「置顶」".to_owned()],
                }),
            },
        );
        assert!(matches!(state.phase, Phase::StartupError(_)));
        assert_eq!(state.busy, None);
        state.seq = 2;
        let effects = update(&mut state, AppEvent::Action(Action::Refresh));
        assert_eq!(effects, vec![Effect::Bootstrap]);
        assert!(matches!(state.phase, Phase::Starting));
        assert_eq!(state.busy, Some(Busy::Bootstrap));
        assert!(state.error.is_none());
    }

    #[test]
    fn refresh_success_keeps_query_and_selection_and_failure_keeps_records() {
        let mut state = ready_state(vec![
            idea("rec1", "alpha", 200, Status::Todo, false),
            idea("rec2", "beta", 100, Status::Todo, false),
        ]);
        state.query = "a".to_owned();
        state.selected = Some(id("rec1"));
        let effects = update(&mut state, AppEvent::Action(Action::Refresh));
        assert_eq!(effects, vec![Effect::Refresh]);
        assert_eq!(state.busy, Some(Busy::Refresh));

        state.seq = 3;
        let loaded = update(
            &mut state,
            AppEvent::RecordsLoaded {
                seq: 3,
                result: Ok(vec![
                    idea("rec2", "beta", 100, Status::Todo, false),
                    idea("rec1", "alpha", 200, Status::Todo, false),
                    idea("rec3", "another", 300, Status::Todo, false),
                ]),
            },
        );
        assert!(loaded.is_empty());
        assert_eq!(state.query, "a");
        assert_eq!(state.selected.as_ref().map(|i| i.as_str()), Some("rec1"));
        assert_eq!(state.busy, None);

        state.seq = 4;
        let before = state.records.len();
        state.busy = Some(Busy::Refresh);
        update(
            &mut state,
            AppEvent::RecordsLoaded {
                seq: 4,
                result: Err(FeishuError::Timeout),
            },
        );
        assert_eq!(state.records.len(), before);
        assert!(state.error.is_some());
        assert_eq!(state.busy, None);
    }

    #[test]
    fn busy_write_ignores_all_actions_including_quit() {
        let mut state = ready_state(vec![idea("rec1", "a", 1, Status::Todo, false)]);
        state.selected = Some(id("rec1"));
        state.busy = Some(Busy::Create);
        assert!(update(&mut state, AppEvent::Action(Action::Quit)).is_empty());
        assert!(!state.should_quit);
        assert!(update(&mut state, AppEvent::Action(Action::TogglePin)).is_empty());
        assert_eq!(state.busy, Some(Busy::Create));
    }

    #[test]
    fn busy_refresh_allows_local_actions_and_blocks_writes_and_quit() {
        let mut state = ready_state(vec![
            idea("rec1", "a", 2, Status::Todo, false),
            idea("rec2", "b", 1, Status::Todo, false),
        ]);
        state.selected = Some(id("rec1"));
        state.busy = Some(Busy::Refresh);
        assert!(update(&mut state, AppEvent::Action(Action::TogglePin)).is_empty());
        assert!(update(&mut state, AppEvent::Action(Action::Refresh)).is_empty());
        let _ = update(&mut state, AppEvent::Action(Action::Move(MoveDir::Down)));
        assert_eq!(state.selected.as_ref().map(|i| i.as_str()), Some("rec2"));
        assert!(update(&mut state, AppEvent::Action(Action::Quit)).is_empty());
        assert!(state.should_quit);
    }

    #[test]
    fn status_and_pin_emit_effects_and_set_busy() {
        let mut state = ready_state(vec![idea("rec1", "a", 1, Status::Todo, false)]);
        state.selected = Some(id("rec1"));
        let effects = update(&mut state, AppEvent::Action(Action::CycleStatus));
        assert_eq!(
            effects,
            vec![Effect::UpdateStatus {
                id: id("rec1"),
                status: Status::InProgress
            }]
        );
        assert_eq!(state.busy, Some(Busy::Update));
        state.busy = None;
        let effects = update(&mut state, AppEvent::Action(Action::TogglePin));
        assert_eq!(
            effects,
            vec![Effect::UpdatePinned {
                id: id("rec1"),
                pinned: true
            }]
        );
        let mut empty = ready_state(Vec::new());
        assert!(update(&mut empty, AppEvent::Action(Action::TogglePin)).is_empty());
    }

    #[test]
    fn editor_validates_and_cancel_requires_confirmation_when_dirty() {
        let mut state = ready_state(Vec::new());
        update(&mut state, AppEvent::Action(Action::NewIdea));
        assert!(matches!(state.mode, Mode::Editing(_)));
        let effects = update(&mut state, AppEvent::Action(Action::EditorSave));
        assert!(effects.is_empty());
        let Mode::Editing(edit) = &state.mode else {
            panic!()
        };
        assert!(
            edit.error
                .as_ref()
                .is_some_and(|e| e.summary == "正文不能为空")
        );

        update(&mut state, AppEvent::Action(Action::EditorInsert('a')));
        let effects = update(&mut state, AppEvent::Action(Action::EditorCancel));
        assert!(effects.is_empty());
        let Mode::Editing(edit) = &state.mode else {
            panic!()
        };
        assert!(edit.confirm_discard);
        update(
            &mut state,
            AppEvent::Action(Action::EditorDiscardConfirm(false)),
        );
        let Mode::Editing(edit) = &state.mode else {
            panic!()
        };
        assert!(!edit.confirm_discard);
        update(&mut state, AppEvent::Action(Action::EditorCancel));
        let Mode::Editing(edit) = &state.mode else {
            panic!()
        };
        assert!(edit.confirm_discard);
        update(
            &mut state,
            AppEvent::Action(Action::EditorDiscardConfirm(true)),
        );
        assert!(matches!(state.mode, Mode::Normal));
    }

    #[test]
    fn editor_save_creates_effect_and_failure_preserves_buffer() {
        let mut state = ready_state(Vec::new());
        update(&mut state, AppEvent::Action(Action::NewIdea));
        update(&mut state, AppEvent::Action(Action::EditorInsert('x')));
        let effects = update(&mut state, AppEvent::Action(Action::EditorSave));
        assert_eq!(
            effects,
            vec![Effect::Create {
                draft: IdeaDraft::new("x".to_owned()).unwrap()
            }]
        );
        assert_eq!(state.busy, Some(Busy::Create));
        state.seq = 5;
        update(
            &mut state,
            AppEvent::MutationFinished {
                seq: 5,
                kind: MutationKind::Create,
                result: Err(FeishuError::Timeout),
            },
        );
        let Mode::Editing(edit) = &state.mode else {
            panic!()
        };
        assert!(!edit.saving);
        assert_eq!(edit.buffer.text(), "x");
        assert!(edit.error.as_ref().is_some_and(|e| {
            e.hint
                .as_deref()
                .is_some_and(|h| h.contains("保存结果未知"))
        }));
        assert!(state.error.is_some());

        state.busy = None;
        state.seq = 6;
        let effects = update(&mut state, AppEvent::Action(Action::EditorSave));
        assert_eq!(
            effects,
            vec![Effect::Create {
                draft: IdeaDraft::new("x".to_owned()).unwrap()
            }]
        );
        state.seq = 7;
        let effects = update(
            &mut state,
            AppEvent::MutationFinished {
                seq: 7,
                kind: MutationKind::Create,
                result: Ok(MutationOutcome {
                    created_id: Some(id("rec9")),
                }),
            },
        );
        assert_eq!(effects, vec![Effect::Refresh]);
        assert!(matches!(state.mode, Mode::Normal));
        assert_eq!(
            state.pending_select.as_ref().map(|i| i.as_str()),
            Some("rec9")
        );
        assert_eq!(state.notice.as_deref(), Some("已保存"));
    }

    #[test]
    fn create_success_then_refresh_selects_created_idea_and_clears_pending() {
        let mut state = ready_state(vec![idea("rec1", "old", 100, Status::Todo, false)]);
        state.selected = Some(id("rec1"));
        update(&mut state, AppEvent::Action(Action::NewIdea));
        update(&mut state, AppEvent::Action(Action::EditorInsert('n')));
        update(&mut state, AppEvent::Action(Action::EditorNewline));
        update(&mut state, AppEvent::Action(Action::EditorInsert('e')));
        let effects = update(&mut state, AppEvent::Action(Action::EditorSave));
        assert_eq!(
            effects,
            vec![Effect::Create {
                draft: IdeaDraft::new("n\ne".to_owned()).unwrap()
            }]
        );
        assert_eq!(state.busy, Some(Busy::Create));
        state.seq = 9;
        let effects = update(
            &mut state,
            AppEvent::MutationFinished {
                seq: 9,
                kind: MutationKind::Create,
                result: Ok(MutationOutcome {
                    created_id: Some(id("rec2")),
                }),
            },
        );
        assert_eq!(effects, vec![Effect::Refresh]);
        assert_eq!(state.busy, Some(Busy::Refresh));
        assert!(matches!(state.mode, Mode::Normal));
        assert_eq!(state.notice.as_deref(), Some("已保存"));

        state.seq = 10;
        let effects = update(
            &mut state,
            AppEvent::RecordsLoaded {
                seq: 10,
                result: Ok(vec![
                    idea("rec1", "old", 100, Status::Todo, false),
                    idea("rec2", "n\ne", 200, Status::Todo, false),
                ]),
            },
        );
        assert!(effects.is_empty());
        assert_eq!(state.busy, None);
        assert_eq!(state.selected.as_ref().map(|i| i.as_str()), Some("rec2"));
        assert_eq!(state.pending_select, None);
        assert_eq!(state.notice.as_deref(), Some("已保存"));
    }

    #[test]
    fn edit_unchanged_save_cancels_and_edit_dirty_save_updates() {
        let mut state = ready_state(vec![idea("rec1", "orig", 1, Status::Todo, false)]);
        state.selected = Some(id("rec1"));
        update(&mut state, AppEvent::Action(Action::EditSelected));
        assert!(update(&mut state, AppEvent::Action(Action::EditorSave)).is_empty());
        assert!(matches!(state.mode, Mode::Normal));
        state.selected = Some(id("rec1"));
        update(&mut state, AppEvent::Action(Action::EditSelected));
        update(&mut state, AppEvent::Action(Action::EditorInsert('!')));
        let effects = update(&mut state, AppEvent::Action(Action::EditorSave));
        assert_eq!(
            effects,
            vec![Effect::UpdateContent {
                id: id("rec1"),
                draft: IdeaDraft::new("!orig".to_owned()).unwrap()
            }]
        );

        // Original content with surrounding whitespace still counts as unchanged.
        let mut whitespace = ready_state(vec![idea("rec1", "orig ", 1, Status::Todo, false)]);
        whitespace.selected = Some(id("rec1"));
        update(&mut whitespace, AppEvent::Action(Action::EditSelected));
        assert!(update(&mut whitespace, AppEvent::Action(Action::EditorSave)).is_empty());
        assert!(matches!(whitespace.mode, Mode::Normal));
    }

    #[test]
    fn delete_confirm_emits_effect_and_failure_returns_to_normal() {
        let mut state = ready_state(vec![idea("rec1", "a", 1, Status::Todo, false)]);
        state.selected = Some(id("rec1"));
        update(&mut state, AppEvent::Action(Action::RequestDelete));
        assert!(matches!(state.mode, Mode::ConfirmDelete { .. }));
        let effects = update(&mut state, AppEvent::Action(Action::ConfirmDelete));
        assert_eq!(effects, vec![Effect::Delete { id: id("rec1") }]);
        assert!(matches!(state.mode, Mode::Normal));
        assert_eq!(state.busy, Some(Busy::Delete));
        state.seq = 8;
        update(
            &mut state,
            AppEvent::MutationFinished {
                seq: 8,
                kind: MutationKind::Delete,
                result: Err(FeishuError::Timeout),
            },
        );
        assert!(matches!(state.mode, Mode::Normal));
        assert!(state.error.is_some());
        assert_eq!(state.records.len(), 1);
        assert_eq!(state.records[0].id.as_str(), "rec1");
        assert_eq!(state.selected.as_ref().map(|i| i.as_str()), Some("rec1"));
    }

    #[test]
    fn search_updates_query_and_reconciles_selection() {
        let mut state = ready_state(vec![
            idea("rec1", "alpha", 2, Status::Todo, false),
            idea("rec2", "beta", 1, Status::Todo, false),
        ]);
        state.selected = Some(id("rec2"));
        update(&mut state, AppEvent::Action(Action::OpenSearch));
        assert!(matches!(state.mode, Mode::Search));
        for c in "alpha".chars() {
            update(&mut state, AppEvent::Action(Action::SearchChar(c)));
        }
        assert_eq!(state.query, "alpha");
        assert_eq!(state.selected.as_ref().map(|i| i.as_str()), Some("rec1"));
        update(&mut state, AppEvent::Action(Action::SearchCancel));
        assert_eq!(state.query, "");
        assert!(matches!(state.mode, Mode::Normal));
    }

    #[test]
    fn stale_seq_results_are_ignored() {
        let mut state = ready_state(vec![idea("rec1", "a", 1, Status::Todo, false)]);
        state.seq = 10;
        let effects = update(
            &mut state,
            AppEvent::RecordsLoaded {
                seq: 9,
                result: Ok(vec![idea("rec2", "b", 2, Status::Todo, false)]),
            },
        );
        assert!(effects.is_empty());
        assert_eq!(state.records[0].id.as_str(), "rec1");
    }

    #[test]
    fn input_closed_forces_quit_when_editing_dirty_but_not_during_write() {
        let mut state = ready_state(Vec::new());
        update(&mut state, AppEvent::Action(Action::NewIdea));
        update(&mut state, AppEvent::Action(Action::EditorInsert('x')));
        update(&mut state, AppEvent::InputClosed);
        assert!(state.should_quit);
        assert!(matches!(state.mode, Mode::Editing(_)));

        let mut writing = ready_state(Vec::new());
        update(&mut writing, AppEvent::Action(Action::NewIdea));
        update(&mut writing, AppEvent::Action(Action::EditorInsert('x')));
        let _ = update(&mut writing, AppEvent::Action(Action::EditorSave));
        assert!(writing.is_writing());
        update(&mut writing, AppEvent::InputClosed);
        assert!(!writing.should_quit);
    }

    #[test]
    fn pending_select_is_kept_when_filter_hides_created_record() {
        let mut state = ready_state(vec![idea("rec1", "old", 100, Status::Todo, false)]);
        state.query = "old".to_owned();
        state.pending_select = Some(id("rec2"));
        update(
            &mut state,
            AppEvent::RecordsLoaded {
                seq: 0,
                result: Ok(vec![
                    idea("rec1", "old", 100, Status::Todo, false),
                    idea("rec2", "hidden", 200, Status::Todo, false),
                ]),
            },
        );
        assert_eq!(state.selected.as_ref().map(|i| i.as_str()), Some("rec1"));
        assert_eq!(
            state.pending_select.as_ref().map(|i| i.as_str()),
            Some("rec2")
        );
        update(&mut state, AppEvent::Action(Action::DismissError));
        assert_eq!(state.query, "");
        assert_eq!(
            state.pending_select.as_ref().map(|i| i.as_str()),
            Some("rec2")
        );
        update(
            &mut state,
            AppEvent::RecordsLoaded {
                seq: 0,
                result: Ok(vec![
                    idea("rec1", "old", 100, Status::Todo, false),
                    idea("rec2", "visible", 200, Status::Todo, false),
                ]),
            },
        );
        assert_eq!(state.selected.as_ref().map(|i| i.as_str()), Some("rec2"));
        assert_eq!(state.pending_select, None);
    }

    #[test]
    fn editor_rejects_too_long_and_saving_ignores_all_actions() {
        let mut state = ready_state(Vec::new());
        state.mode = Mode::Editing(Box::new(EditState {
            target: None,
            original: String::new(),
            buffer: EditBuffer::new(&"x".repeat(crate::model::MAX_CONTENT_CHARS + 1)),
            saving: false,
            error: None,
            confirm_discard: false,
        }));
        let effects = update(&mut state, AppEvent::Action(Action::EditorSave));
        assert!(effects.is_empty());
        let Mode::Editing(edit) = &state.mode else {
            panic!()
        };
        assert!(edit.error.as_ref().is_some_and(|e| {
            e.summary.contains("正文过长") && e.hint.as_deref() == Some("精简后重试")
        }));

        if let Mode::Editing(edit) = &mut state.mode {
            edit.saving = true;
        }
        for action in [
            Action::EditorInsert('x'),
            Action::EditorBackspace,
            Action::EditorSave,
            Action::EditorCancel,
            Action::Quit,
        ] {
            update(&mut state, AppEvent::Action(action));
        }
        assert!(!state.should_quit);
        let Mode::Editing(edit) = &state.mode else {
            panic!()
        };
        assert!(edit.saving);
        assert_eq!(
            edit.buffer.text().chars().count(),
            crate::model::MAX_CONTENT_CHARS + 1
        );

        state.mode = Mode::Editing(Box::new(EditState {
            target: None,
            original: String::new(),
            buffer: EditBuffer::new(""),
            saving: false,
            error: None,
            confirm_discard: false,
        }));
        update(&mut state, AppEvent::Action(Action::EditorCancel));
        assert!(matches!(state.mode, Mode::Normal));
    }

    #[test]
    fn stale_bootstrap_and_mutation_results_are_ignored() {
        let mut starting = AppState::new((80, 24));
        starting.seq = 5;
        starting.phase = Phase::Starting;
        starting.busy = Some(Busy::Bootstrap);
        update(
            &mut starting,
            AppEvent::BootstrapFinished {
                seq: 4,
                result: Ok(vec![idea("rec1", "x", 1, Status::Todo, false)]),
            },
        );
        assert!(matches!(starting.phase, Phase::Starting));
        assert!(starting.records.is_empty());

        let mut ready = ready_state(Vec::new());
        ready.busy = Some(Busy::Create);
        ready.seq = 8;
        update(
            &mut ready,
            AppEvent::MutationFinished {
                seq: 7,
                kind: MutationKind::Create,
                result: Ok(MutationOutcome {
                    created_id: Some(id("rec9")),
                }),
            },
        );
        assert_eq!(ready.busy, Some(Busy::Create));
        assert!(ready.pending_select.is_none());
        assert!(ready.notice.is_none());
    }

    #[test]
    fn update_content_failure_preserves_editor_buffer_and_shows_error() {
        let mut state = ready_state(vec![idea("rec1", "orig", 1, Status::Todo, false)]);
        state.selected = Some(id("rec1"));
        update(&mut state, AppEvent::Action(Action::EditSelected));
        update(&mut state, AppEvent::Action(Action::EditorInsert('!')));
        let effects = update(&mut state, AppEvent::Action(Action::EditorSave));
        assert_eq!(
            effects,
            vec![Effect::UpdateContent {
                id: id("rec1"),
                draft: IdeaDraft::new("!orig".to_owned()).unwrap(),
            }]
        );
        assert_eq!(state.busy, Some(Busy::Update));
        state.seq = 20;
        update(
            &mut state,
            AppEvent::MutationFinished {
                seq: 20,
                kind: MutationKind::Update,
                result: Err(FeishuError::Timeout),
            },
        );
        let Mode::Editing(edit) = &state.mode else {
            panic!("edit modal should remain open")
        };
        assert!(!edit.saving);
        assert_eq!(edit.buffer.text(), "!orig");
        assert!(edit.error.as_ref().is_some_and(|e| {
            e.summary == "请求飞书超时"
                && e.hint
                    .as_deref()
                    .is_some_and(|h| h.contains("写操作不会自动重试"))
        }));
        assert!(state.error.is_some());
        assert_eq!(state.busy, None);

        // Retry uses the preserved buffer.
        state.seq = 21;
        let effects = update(&mut state, AppEvent::Action(Action::EditorSave));
        assert_eq!(
            effects,
            vec![Effect::UpdateContent {
                id: id("rec1"),
                draft: IdeaDraft::new("!orig".to_owned()).unwrap(),
            }]
        );
    }

    #[test]
    fn status_pin_success_refreshes_and_failure_keeps_records() {
        let mut state = ready_state(vec![idea("rec1", "a", 1, Status::Todo, false)]);
        state.selected = Some(id("rec1"));
        let _ = update(&mut state, AppEvent::Action(Action::CycleStatus));
        state.seq = 30;
        let effects = update(
            &mut state,
            AppEvent::MutationFinished {
                seq: 30,
                kind: MutationKind::Update,
                result: Ok(MutationOutcome { created_id: None }),
            },
        );
        assert_eq!(effects, vec![Effect::Refresh]);
        assert_eq!(state.notice.as_deref(), Some("已保存"));
        assert_eq!(state.busy, Some(Busy::Refresh));
        assert_eq!(state.records[0].status, Status::Todo);

        state.busy = None;
        let _ = update(&mut state, AppEvent::Action(Action::TogglePin));
        state.seq = 31;
        update(
            &mut state,
            AppEvent::MutationFinished {
                seq: 31,
                kind: MutationKind::Update,
                result: Err(FeishuError::Api {
                    code: 1254291,
                    message: "conflict".to_owned(),
                }),
            },
        );
        assert_eq!(state.busy, None);
        assert!(!state.records[0].pinned);
        assert!(state.error.is_some());
    }

    #[test]
    fn delete_success_refresh_selects_neighbor_or_none() {
        let mut state = ready_state(vec![
            idea("rec1", "a", 3, Status::Todo, false),
            idea("rec2", "b", 2, Status::Todo, false),
            idea("rec3", "c", 1, Status::Todo, false),
        ]);
        state.selected = Some(id("rec2"));
        update(&mut state, AppEvent::Action(Action::RequestDelete));
        assert!(matches!(state.mode, Mode::ConfirmDelete { .. }));
        let effects = update(&mut state, AppEvent::Action(Action::CancelDelete));
        assert!(effects.is_empty());
        assert!(matches!(state.mode, Mode::Normal));

        update(&mut state, AppEvent::Action(Action::RequestDelete));
        let effects = update(&mut state, AppEvent::Action(Action::ConfirmDelete));
        assert_eq!(effects, vec![Effect::Delete { id: id("rec2") }]);
        assert!(matches!(state.mode, Mode::Normal));
        assert_eq!(state.busy, Some(Busy::Delete));
        state.seq = 40;
        let effects = update(
            &mut state,
            AppEvent::MutationFinished {
                seq: 40,
                kind: MutationKind::Delete,
                result: Ok(MutationOutcome { created_id: None }),
            },
        );
        assert_eq!(effects, vec![Effect::Refresh]);
        assert_eq!(state.notice.as_deref(), Some("已删除"));

        state.seq = 41;
        update(
            &mut state,
            AppEvent::RecordsLoaded {
                seq: 41,
                result: Ok(vec![
                    idea("rec1", "a", 3, Status::Todo, false),
                    idea("rec3", "c", 1, Status::Todo, false),
                ]),
            },
        );
        assert_eq!(state.selected.as_ref().map(|i| i.as_str()), Some("rec3"));

        // Deleting the last visible item falls back to the new last item.
        state.selected = Some(id("rec3"));
        update(&mut state, AppEvent::Action(Action::RequestDelete));
        let _ = update(&mut state, AppEvent::Action(Action::ConfirmDelete));
        state.seq = 42;
        let _ = update(
            &mut state,
            AppEvent::MutationFinished {
                seq: 42,
                kind: MutationKind::Delete,
                result: Ok(MutationOutcome { created_id: None }),
            },
        );
        state.seq = 43;
        update(
            &mut state,
            AppEvent::RecordsLoaded {
                seq: 43,
                result: Ok(vec![idea("rec1", "a", 3, Status::Todo, false)]),
            },
        );
        assert_eq!(state.selected.as_ref().map(|i| i.as_str()), Some("rec1"));

        // Deleting the only record leaves no selection.
        update(&mut state, AppEvent::Action(Action::RequestDelete));
        let _ = update(&mut state, AppEvent::Action(Action::ConfirmDelete));
        state.seq = 44;
        let _ = update(
            &mut state,
            AppEvent::MutationFinished {
                seq: 44,
                kind: MutationKind::Delete,
                result: Ok(MutationOutcome { created_id: None }),
            },
        );
        state.seq = 45;
        update(
            &mut state,
            AppEvent::RecordsLoaded {
                seq: 45,
                result: Ok(Vec::new()),
            },
        );
        assert_eq!(state.selected, None);
    }

    #[test]
    fn search_submit_keeps_query_and_esc_clears_error_before_query() {
        let mut state = ready_state(vec![
            idea("rec1", "alpha", 2, Status::Todo, false),
            idea("rec2", "beta", 1, Status::Todo, false),
        ]);
        state.selected = Some(id("rec1"));
        state.error = Some(UserError {
            summary: "旧错误".to_owned(),
            hint: None,
        });
        update(&mut state, AppEvent::Action(Action::OpenSearch));
        for c in "beta".chars() {
            update(&mut state, AppEvent::Action(Action::SearchChar(c)));
        }
        assert_eq!(state.selected.as_ref().map(|i| i.as_str()), Some("rec2"));
        update(&mut state, AppEvent::Action(Action::SearchSubmit));
        assert!(matches!(state.mode, Mode::Normal));
        assert_eq!(state.query, "beta");

        update(&mut state, AppEvent::Action(Action::DismissError));
        assert!(state.error.is_none());
        assert_eq!(state.query, "beta");
        assert_eq!(state.selected.as_ref().map(|i| i.as_str()), Some("rec2"));

        update(&mut state, AppEvent::Action(Action::DismissError));
        assert_eq!(state.query, "");
        assert_eq!(state.selected.as_ref().map(|i| i.as_str()), Some("rec2"));

        state.selected = Some(id("rec2"));
        update(&mut state, AppEvent::Action(Action::OpenSearch));
        update(&mut state, AppEvent::Action(Action::SearchCancel));
        assert_eq!(state.query, "");
        assert!(matches!(state.mode, Mode::Normal));
    }

    #[test]
    fn help_mode_opens_closes_and_quit_is_allowed() {
        let mut state = ready_state(Vec::new());
        state.notice = Some("已保存".to_owned());
        update(&mut state, AppEvent::Action(Action::OpenHelp));
        assert!(matches!(state.mode, Mode::Help));
        assert!(state.notice.is_none());
        update(&mut state, AppEvent::Action(Action::CloseHelp));
        assert!(matches!(state.mode, Mode::Normal));
        update(&mut state, AppEvent::Action(Action::OpenHelp));
        update(&mut state, AppEvent::Action(Action::OpenHelp));
        assert!(matches!(state.mode, Mode::Normal));
        update(&mut state, AppEvent::Action(Action::OpenHelp));
        update(&mut state, AppEvent::Action(Action::Quit));
        assert!(state.should_quit);
    }

    #[test]
    fn busy_refresh_blocks_all_write_and_reload_actions() {
        let mut state = ready_state(vec![idea("rec1", "a", 1, Status::Todo, false)]);
        state.selected = Some(id("rec1"));
        for action in [
            Action::NewIdea,
            Action::EditSelected,
            Action::CycleStatus,
            Action::TogglePin,
            Action::RequestDelete,
            Action::Refresh,
        ] {
            state.busy = Some(Busy::Refresh);
            assert!(
                update(&mut state, AppEvent::Action(action.clone())).is_empty(),
                "{action:?}"
            );
            assert_eq!(state.busy, Some(Busy::Refresh));
            assert!(matches!(state.mode, Mode::Normal));
            assert_eq!(state.records.len(), 1);
        }

        state.busy = Some(Busy::Refresh);
        state.mode = Mode::ConfirmDelete { id: id("rec1") };
        assert!(update(&mut state, AppEvent::Action(Action::ConfirmDelete)).is_empty());
        assert!(matches!(state.mode, Mode::ConfirmDelete { .. }));
        assert_eq!(state.busy, Some(Busy::Refresh));

        state.busy = Some(Busy::Refresh);
        state.mode = Mode::Editing(Box::new(EditState {
            target: None,
            original: String::new(),
            buffer: EditBuffer::new("x"),
            saving: false,
            error: None,
            confirm_discard: false,
        }));
        assert!(update(&mut state, AppEvent::Action(Action::EditorSave)).is_empty());
        assert_eq!(state.busy, Some(Busy::Refresh));
        assert!(matches!(state.mode, Mode::Editing(_)));

        // Local actions remain available during refresh.
        state.mode = Mode::Normal;
        state.busy = Some(Busy::Refresh);
        assert!(update(&mut state, AppEvent::Action(Action::Move(MoveDir::Down))).is_empty());
        assert!(update(&mut state, AppEvent::Action(Action::OpenSearch)).is_empty());
        assert!(matches!(state.mode, Mode::Search));
        state.mode = Mode::Normal;
        assert!(update(&mut state, AppEvent::Action(Action::OpenHelp)).is_empty());
        assert!(matches!(state.mode, Mode::Help));
    }

    #[test]
    fn update_success_closes_editor_clears_error_and_refreshes() {
        let mut state = ready_state(vec![idea("rec1", "orig", 1, Status::Todo, false)]);
        state.selected = Some(id("rec1"));
        state.error = Some(UserError {
            summary: "旧错误".to_owned(),
            hint: None,
        });
        update(&mut state, AppEvent::Action(Action::EditSelected));
        update(&mut state, AppEvent::Action(Action::EditorInsert('!')));
        let effects = update(&mut state, AppEvent::Action(Action::EditorSave));
        assert_eq!(
            effects,
            vec![Effect::UpdateContent {
                id: id("rec1"),
                draft: IdeaDraft::new("!orig".to_owned()).unwrap(),
            }]
        );
        state.seq = 50;
        let effects = update(
            &mut state,
            AppEvent::MutationFinished {
                seq: 50,
                kind: MutationKind::Update,
                result: Ok(MutationOutcome { created_id: None }),
            },
        );
        assert_eq!(effects, vec![Effect::Refresh]);
        assert!(matches!(state.mode, Mode::Normal));
        assert!(state.error.is_none());
        assert_eq!(state.notice.as_deref(), Some("已保存"));
        assert_eq!(state.busy, Some(Busy::Refresh));
    }

    #[test]
    fn editing_quit_requires_discard_confirmation_not_immediate_exit() {
        let mut state = ready_state(vec![idea("rec1", "orig", 1, Status::Todo, false)]);
        state.selected = Some(id("rec1"));
        update(&mut state, AppEvent::Action(Action::EditSelected));
        update(&mut state, AppEvent::Action(Action::EditorInsert('!')));
        update(&mut state, AppEvent::Action(Action::Quit));
        assert!(!state.should_quit);
        let Mode::Editing(edit) = &state.mode else {
            panic!("editor should stay open")
        };
        assert!(edit.confirm_discard);
        update(
            &mut state,
            AppEvent::Action(Action::EditorDiscardConfirm(true)),
        );
        assert!(matches!(state.mode, Mode::Normal));
        assert!(!state.should_quit);
        update(&mut state, AppEvent::Action(Action::Quit));
        assert!(state.should_quit);
    }

    #[test]
    fn move_without_selection_selects_first_and_empty_list_is_noop() {
        let mut empty = ready_state(Vec::new());
        assert!(update(&mut empty, AppEvent::Action(Action::Move(MoveDir::Down))).is_empty());
        assert_eq!(empty.selected, None);

        let mut state = ready_state(vec![
            idea("rec1", "a", 2, Status::Todo, false),
            idea("rec2", "b", 1, Status::Todo, false),
        ]);
        state.selected = None;
        update(&mut state, AppEvent::Action(Action::Move(MoveDir::Down)));
        assert_eq!(state.selected.as_ref().map(|i| i.as_str()), Some("rec1"));
        state.selected = None;
        update(
            &mut state,
            AppEvent::Action(Action::Move(MoveDir::PageDown)),
        );
        assert_eq!(state.selected.as_ref().map(|i| i.as_str()), Some("rec1"));
        state.selected = Some(id("rec1"));
        update(&mut state, AppEvent::Action(Action::Move(MoveDir::Left)));
        assert_eq!(state.selected.as_ref().map(|i| i.as_str()), Some("rec1"));
    }

    #[test]
    fn map_error_matches_all_documented_categories() {
        let auth = map_error(
            &FeishuError::Auth {
                code: Some(12345),
                message: "invalid".to_owned(),
            },
            None,
        );
        assert_eq!(auth.summary, "飞书鉴权失败（code=12345）：invalid");
        assert_eq!(
            auth.hint.as_deref(),
            Some("检查 FEISHU_APP_ID / FEISHU_APP_SECRET，确认应用已发布并对当前租户启用")
        );
        let auth_no_code = map_error(
            &FeishuError::Auth {
                code: None,
                message: "bad".to_owned(),
            },
            None,
        );
        assert_eq!(auth_no_code.summary, "飞书鉴权失败（code=未知）：bad");

        let cases = [
            (
                1254302,
                "飞书应用缺少多维表格权限",
                "确认 `bitable:app` 已生效且应用可访问该多维表格（所有者或协作者；手动配置时在开发者后台开通权限并添加应用为协作者）",
            ),
            (1254041, "找不到数据表", "检查 FEISHU_BITABLE_TABLE_ID"),
            (1254003, "找不到多维表格", "检查 FEISHU_BITABLE_APP_TOKEN"),
            (
                1254045,
                "表格缺少字段或字段名不匹配",
                "按规格创建 `正文`/`时间`/`状态`/`置顶` 字段",
            ),
            (1254290, "飞书接口限流", "稍候按 `r` 重试"),
            (
                1254291,
                "飞书写入冲突",
                "稍候按 `r` 刷新后重试，避免连续快速写入",
            ),
            (1255040, "飞书服务暂时未就绪", "稍候按 `r` 重试"),
            (
                999,
                "飞书接口错误（code=999）：oops",
                "按 `r` 重试或查看日志",
            ),
        ];
        for (code, summary, hint) in cases {
            let out = map_error(
                &FeishuError::Api {
                    code,
                    message: "oops".to_owned(),
                },
                None,
            );
            assert_eq!(out.summary, summary, "code {code}");
            assert_eq!(out.hint.as_deref(), Some(hint), "code {code}");
        }

        let schema = map_error(
            &FeishuError::Schema {
                problems: vec![
                    "缺少字段「置顶」".to_owned(),
                    "字段「状态」类型错误".to_owned(),
                ],
            },
            None,
        );
        assert_eq!(
            schema.summary,
            "表格结构不符合要求：缺少字段「置顶」；字段「状态」类型错误"
        );
        assert_eq!(
            schema.hint.as_deref(),
            Some("按提示修复飞书表结构后按 `r` 重试")
        );
        let timeout = map_error(&FeishuError::Timeout, None);
        assert_eq!(timeout.summary, "请求飞书超时");
        assert_eq!(
            timeout.hint.as_deref(),
            Some("按 `r` 重试；写操作先刷新确认结果")
        );
        let transport = map_error(
            &FeishuError::Transport {
                message: "down".to_owned(),
            },
            None,
        );
        assert_eq!(transport.summary, "网络错误：down");
        assert_eq!(transport.hint.as_deref(), Some("检查网络后按 `r` 重试"));
        let decode = map_error(
            &FeishuError::Decode {
                message: "bad".to_owned(),
            },
            None,
        );
        assert_eq!(decode.summary, "飞书响应格式异常：bad");
        assert_eq!(
            decode.hint.as_deref(),
            Some("按 `r` 重试；持续失败时查看日志")
        );
        let write_update = map_error(&FeishuError::Timeout, Some(MutationKind::Update));
        assert!(
            write_update
                .hint
                .as_deref()
                .is_some_and(|h| h.ends_with("写操作不会自动重试"))
        );
    }

    #[test]
    fn map_error_categories_and_no_secret_leak() {
        let auth = map_error(
            &FeishuError::Auth {
                code: Some(10003),
                message: "bad".to_owned(),
            },
            None,
        );
        assert!(auth.summary.contains("飞书鉴权失败"));
        let schema = map_error(
            &FeishuError::Schema {
                problems: vec!["缺少字段「置顶」".to_owned()],
            },
            None,
        );
        assert!(schema.summary.contains("表格结构不符合要求"));
        for code in [
            1254302, 1254041, 1254003, 1254045, 1254290, 1254291, 1255040,
        ] {
            let out = map_error(
                &FeishuError::Api {
                    code,
                    message: "server".to_owned(),
                },
                None,
            );
            assert!(!out.summary.is_empty());
            assert!(out.hint.is_some());
        }
        let permission = map_error(
            &FeishuError::Api {
                code: 1254302,
                message: "no permission".to_owned(),
            },
            None,
        );
        assert!(
            permission
                .hint
                .as_deref()
                .is_some_and(|h| h.contains("所有者或协作者"))
        );
        let write_timeout = map_error(&FeishuError::Timeout, Some(MutationKind::Create));
        assert!(
            write_timeout
                .hint
                .as_deref()
                .is_some_and(|h| h.contains("保存结果未知"))
        );
        assert!(
            write_timeout
                .hint
                .as_deref()
                .is_some_and(|h| h.contains("不会自动重试"))
        );
        assert!(!write_timeout.summary.contains("正文"));

        let write_decode = map_error(
            &FeishuError::Decode {
                message: "新增记录响应缺少 record_id".to_owned(),
            },
            Some(MutationKind::Create),
        );
        assert!(
            write_decode
                .hint
                .as_deref()
                .is_some_and(|h| h.contains("保存结果未知"))
        );
        let read_decode = map_error(
            &FeishuError::Decode {
                message: "飞书响应不是合法 JSON".to_owned(),
            },
            None,
        );
        assert!(!read_decode.summary.contains("保存结果未知"));
    }
}
