//! First-run setup wizard state machine.
//!
//! Pure state and actions only; key translation lives in `terminal` and rendering in `ui`.

use std::path::Path;

use crate::config::{self, SetupValues};

pub const MAX_FIELD_CHARS: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupField {
    AppId,
    AppSecret,
    AppToken,
    TableId,
}

impl SetupField {
    pub const ALL: [SetupField; 4] = [
        SetupField::AppId,
        SetupField::AppSecret,
        SetupField::AppToken,
        SetupField::TableId,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SetupField::AppId => "飞书 App ID",
            SetupField::AppSecret => "飞书 App Secret",
            SetupField::AppToken => "多维表格 app_token",
            SetupField::TableId => "数据表 table_id",
        }
    }

    pub fn masked(self) -> bool {
        matches!(self, SetupField::AppSecret)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetupAction {
    Insert(char),
    Backspace,
    ClearField,
    NextField,
    PrevField,
    Confirm,
    Save,
    Quit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetupOutcome {
    Continue,
    Saved,
    Quit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetupState {
    pub values: [String; 4],
    pub active: usize,
    pub error: Option<String>,
}

impl SetupState {
    pub fn new(prefill: SetupValues) -> Self {
        Self {
            values: [
                prefill.app_id,
                prefill.app_secret,
                prefill.bitable_app_token,
                prefill.bitable_table_id,
            ],
            active: 0,
            error: None,
        }
    }

    pub fn active_field(&self) -> SetupField {
        SetupField::ALL[self.active.min(SetupField::ALL.len() - 1)]
    }

    /// Value shown for a field; the secret is masked with one `*` per character.
    pub fn display_value(&self, index: usize) -> String {
        let Some(field) = SetupField::ALL.get(index) else {
            return String::new();
        };
        let value = &self.values[index];
        if field.masked() {
            "*".repeat(value.chars().count())
        } else {
            value.clone()
        }
    }

    pub fn apply(&mut self, action: SetupAction, path: &Path) -> SetupOutcome {
        match action {
            SetupAction::Insert(c) => {
                if !c.is_control() {
                    let field = &mut self.values[self.active];
                    if field.chars().count() < MAX_FIELD_CHARS {
                        field.push(c);
                        self.error = None;
                    }
                }
                SetupOutcome::Continue
            }
            SetupAction::Backspace => {
                self.values[self.active].pop();
                self.error = None;
                SetupOutcome::Continue
            }
            SetupAction::ClearField => {
                self.values[self.active].clear();
                self.error = None;
                SetupOutcome::Continue
            }
            SetupAction::NextField => {
                self.active = (self.active + 1) % SetupField::ALL.len();
                SetupOutcome::Continue
            }
            SetupAction::PrevField => {
                self.active = (self.active + SetupField::ALL.len() - 1) % SetupField::ALL.len();
                SetupOutcome::Continue
            }
            SetupAction::Confirm => {
                if self.active + 1 == SetupField::ALL.len() {
                    self.save(path)
                } else {
                    self.active += 1;
                    SetupOutcome::Continue
                }
            }
            SetupAction::Save => self.save(path),
            SetupAction::Quit => SetupOutcome::Quit,
        }
    }

    fn save(&mut self, path: &Path) -> SetupOutcome {
        let missing: Vec<&str> = SetupField::ALL
            .iter()
            .enumerate()
            .filter(|(idx, _)| self.values[*idx].trim().is_empty())
            .map(|(_, field)| field.label())
            .collect();
        if !missing.is_empty() {
            self.error = Some(format!("请先填写：{}", missing.join("、")));
            return SetupOutcome::Continue;
        }
        let values = SetupValues {
            app_id: self.values[0].trim().to_owned(),
            app_secret: self.values[1].trim().to_owned(),
            bitable_app_token: self.values[2].trim().to_owned(),
            bitable_table_id: self.values[3].trim().to_owned(),
        };
        match config::save_setup_values(path, &values) {
            Ok(()) => {
                self.error = None;
                SetupOutcome::Saved
            }
            Err(err) => {
                self.error = Some(err.to_string());
                SetupOutcome::Continue
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filled_state() -> SetupState {
        SetupState::new(SetupValues {
            app_id: "cli_test".to_owned(),
            app_secret: "example-secret".to_owned(),
            bitable_app_token: "example-app-token".to_owned(),
            bitable_table_id: "tbl_1".to_owned(),
        })
    }

    #[test]
    fn edits_active_field_and_ignores_control_chars() {
        let mut state = SetupState::new(SetupValues::default());
        let path = Path::new("/tmp/unused.toml");
        for c in "cli_1".chars() {
            state.apply(SetupAction::Insert(c), path);
        }
        state.apply(SetupAction::Insert('\n'), path);
        assert_eq!(state.values[0], "cli_1");
        state.apply(SetupAction::Backspace, path);
        assert_eq!(state.values[0], "cli_");
        state.apply(SetupAction::ClearField, path);
        assert_eq!(state.values[0], "");

        state.active = 2;
        for c in "x".repeat(MAX_FIELD_CHARS + 5).chars() {
            state.apply(SetupAction::Insert(c), path);
        }
        assert_eq!(state.values[2].chars().count(), MAX_FIELD_CHARS);
    }

    #[test]
    fn navigation_wraps_and_confirm_advances_or_saves_last_field() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("jot-box").join("config.toml");
        let mut state = filled_state();

        assert_eq!(
            state.apply(SetupAction::PrevField, &path),
            SetupOutcome::Continue
        );
        assert_eq!(state.active, 3);
        assert_eq!(
            state.apply(SetupAction::NextField, &path),
            SetupOutcome::Continue
        );
        assert_eq!(state.active, 0);

        assert_eq!(
            state.apply(SetupAction::Confirm, &path),
            SetupOutcome::Continue
        );
        assert_eq!(state.active, 1);
        state.apply(SetupAction::NextField, &path);
        state.apply(SetupAction::NextField, &path);
        assert_eq!(state.active, 3);
        assert_eq!(
            state.apply(SetupAction::Confirm, &path),
            SetupOutcome::Saved
        );
        assert!(path.exists());
        assert!(!path.with_extension("toml.tmp").exists());
    }

    #[test]
    fn save_reports_missing_fields_and_clears_error_on_edit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let mut state = SetupState::new(SetupValues {
            app_id: "cli_test".to_owned(),
            ..SetupValues::default()
        });
        assert_eq!(
            state.apply(SetupAction::Save, &path),
            SetupOutcome::Continue
        );
        let error = state.error.clone().unwrap();
        assert!(error.contains("飞书 App Secret"));
        assert!(error.contains("多维表格 app_token"));
        assert!(error.contains("数据表 table_id"));
        assert!(!path.exists());

        state.apply(SetupAction::Insert('a'), &path);
        assert!(state.error.is_none());
        state.apply(SetupAction::Quit, &path);
    }

    #[test]
    fn save_reports_write_errors_without_leaving_saved_state() {
        let dir = tempfile::tempdir().unwrap();
        let blocker = dir.path().join("blocker");
        std::fs::write(&blocker, "file").unwrap();
        let path = blocker.join("config.toml");
        let mut state = filled_state();
        assert_eq!(
            state.apply(SetupAction::Save, &path),
            SetupOutcome::Continue
        );
        let error = state.error.clone().unwrap();
        assert!(error.contains("无法写入配置文件"), "{error}");
        assert!(!error.contains("example-secret"), "{error}");
    }

    #[test]
    fn secret_is_masked_and_quit_outcome_is_reported() {
        let state = filled_state();
        assert_eq!(state.display_value(1), "*".repeat("example-secret".len()));
        assert_eq!(state.display_value(0), "cli_test");
        assert_eq!(
            SetupState::new(SetupValues::default())
                .apply(SetupAction::Quit, Path::new("/tmp/unused.toml")),
            SetupOutcome::Quit
        );
    }
}
