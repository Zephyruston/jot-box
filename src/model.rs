//! Domain types and invariants for ideas stored in Feishu Bitable.

use std::fmt;

pub const MAX_CONTENT_CHARS: usize = 100_000;

pub const FIELD_CONTENT: &str = "正文";
pub const FIELD_TIME: &str = "时间";
pub const FIELD_STATUS: &str = "状态";
pub const FIELD_PINNED: &str = "置顶";

pub const STATUS_TODO: &str = "只记录";
pub const STATUS_IN_PROGRESS: &str = "开工中";
pub const STATUS_DONE: &str = "已完结";

/// Feishu Bitable `record_id`; always non-empty.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct IdeaId(String);

impl IdeaId {
    /// Construct an id, rejecting an empty or whitespace-only value.
    pub fn parse(raw: &str) -> Option<Self> {
        if raw.trim().is_empty() {
            None
        } else {
            Some(Self(raw.to_owned()))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for IdeaId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Todo,
    InProgress,
    Done,
}

impl Status {
    /// Canonical Feishu single-select label.
    pub fn label(self) -> &'static str {
        match self {
            Self::Todo => STATUS_TODO,
            Self::InProgress => STATUS_IN_PROGRESS,
            Self::Done => STATUS_DONE,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Todo => Self::InProgress,
            Self::InProgress => Self::Done,
            Self::Done => Self::Todo,
        }
    }

    /// Normalize a raw Feishu value; unknown values become `Todo` with a warn log.
    pub fn parse(raw: Option<&str>) -> Self {
        match raw {
            Some(STATUS_IN_PROGRESS) => Self::InProgress,
            Some(STATUS_DONE) => Self::Done,
            Some(STATUS_TODO) | None => Self::Todo,
            Some(other) if other.trim().is_empty() => Self::Todo,
            Some(_) => {
                tracing::warn!("unknown idea status; normalizing to Todo");
                Self::Todo
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveDir {
    Up,
    Down,
    PageUp,
    PageDown,
    First,
    Last,
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Idea {
    pub id: IdeaId,
    pub content: String,
    /// UTC milliseconds; `0` means unknown.
    pub created_at_ms: i64,
    pub status: Status,
    pub pinned: bool,
}

/// Validated content ready to be written to Feishu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdeaDraft {
    content: String,
}

impl IdeaDraft {
    /// Trim the input, require non-empty and at most `MAX_CONTENT_CHARS` Unicode scalar values.
    pub fn new(raw: String) -> Result<Self, DraftError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(DraftError::Empty);
        }
        let actual = trimmed.chars().count();
        if actual > MAX_CONTENT_CHARS {
            return Err(DraftError::TooLong {
                max: MAX_CONTENT_CHARS,
                actual,
            });
        }
        Ok(Self {
            content: trimmed.to_owned(),
        })
    }

    pub fn as_str(&self) -> &str {
        &self.content
    }

    pub fn into_string(self) -> String {
        self.content
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum DraftError {
    #[error("正文不能为空")]
    Empty,
    #[error("正文过长：最多 {max} 个字符，当前 {actual} 个")]
    TooLong { max: usize, actual: usize },
}

/// Canonical order: pinned first, newer first, then id ascending.
pub fn sort_ideas(ideas: &mut [Idea]) {
    ideas.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| b.created_at_ms.cmp(&a.created_at_ms))
            .then_with(|| a.id.cmp(&b.id))
    });
}

/// Case-insensitive substring match; blank queries match everything.
pub fn matches_query(content: &str, query: &str) -> bool {
    let needle = query.trim().to_lowercase();
    needle.is_empty() || content.to_lowercase().contains(&needle)
}

/// Visible ideas in canonical order (records are expected to be sorted already).
pub fn visible_ideas<'a>(records: &'a [Idea], query: &str) -> Vec<&'a Idea> {
    records
        .iter()
        .filter(|idea| matches_query(&idea.content, query))
        .collect()
}

/// Find the visible index of an id.
pub fn visible_index(records: &[Idea], query: &str, id: &IdeaId) -> Option<usize> {
    records
        .iter()
        .filter(|idea| matches_query(&idea.content, query))
        .position(|idea| &idea.id == id)
}

/// Choose the selected id after the visible set changes.
///
/// A pending-created id wins; otherwise an id still visible is kept; otherwise
/// the previous visible index is clamped to the new visible set.
pub fn choose_selection(
    visible: &[&Idea],
    old_selected: Option<&IdeaId>,
    old_index: usize,
    pending_select: Option<&IdeaId>,
) -> Option<IdeaId> {
    if let Some(pending) = pending_select
        && visible.iter().any(|idea| &idea.id == pending)
    {
        return Some(pending.clone());
    }
    if let Some(old) = old_selected
        && visible.iter().any(|idea| &idea.id == old)
    {
        return Some(old.clone());
    }
    if visible.is_empty() {
        None
    } else {
        let idx = old_index.min(visible.len() - 1);
        Some(visible[idx].id.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn idea(id: &str, content: &str, ms: i64, status: Status, pinned: bool) -> Idea {
        Idea {
            id: IdeaId::parse(id).expect("valid test id"),
            content: content.to_owned(),
            created_at_ms: ms,
            status,
            pinned,
        }
    }

    #[test]
    fn draft_trims_outer_whitespace_but_keeps_inner_newlines() {
        let draft = IdeaDraft::new("  first line\n  second line \n".to_owned()).unwrap();
        assert_eq!(draft.as_str(), "first line\n  second line");
    }

    #[test]
    fn draft_rejects_empty_and_whitespace_only() {
        assert_eq!(IdeaDraft::new("   \n\t".to_owned()), Err(DraftError::Empty));
    }

    #[test]
    fn draft_accepts_exact_limit_and_rejects_one_over() {
        let ok = "a".repeat(MAX_CONTENT_CHARS);
        assert!(IdeaDraft::new(ok).is_ok());
        let too_long = "a".repeat(MAX_CONTENT_CHARS + 1);
        assert_eq!(
            IdeaDraft::new(too_long),
            Err(DraftError::TooLong {
                max: MAX_CONTENT_CHARS,
                actual: MAX_CONTENT_CHARS + 1,
            })
        );
    }

    #[test]
    fn draft_counts_unicode_scalar_values() {
        let text = "灵".repeat(MAX_CONTENT_CHARS + 1);
        assert_eq!(
            IdeaDraft::new(text),
            Err(DraftError::TooLong {
                max: MAX_CONTENT_CHARS,
                actual: MAX_CONTENT_CHARS + 1,
            })
        );
        assert!(IdeaDraft::new("灵".repeat(MAX_CONTENT_CHARS)).is_ok());
    }

    #[test]
    fn status_label_parse_and_cycle() {
        assert_eq!(Status::Todo.label(), STATUS_TODO);
        assert_eq!(Status::InProgress.label(), STATUS_IN_PROGRESS);
        assert_eq!(Status::Done.label(), STATUS_DONE);
        assert_eq!(Status::Todo.next(), Status::InProgress);
        assert_eq!(Status::InProgress.next(), Status::Done);
        assert_eq!(Status::Done.next(), Status::Todo);
        assert_eq!(Status::parse(Some(STATUS_TODO)), Status::Todo);
        assert_eq!(Status::parse(Some(STATUS_IN_PROGRESS)), Status::InProgress);
        assert_eq!(Status::parse(Some(STATUS_DONE)), Status::Done);
        assert_eq!(Status::parse(None), Status::Todo);
        assert_eq!(Status::parse(Some("")), Status::Todo);
        assert_eq!(Status::parse(Some("unknown")), Status::Todo);
    }

    #[test]
    fn idea_id_rejects_empty() {
        assert!(IdeaId::parse("").is_none());
        assert!(IdeaId::parse("   ").is_none());
        let id = IdeaId::parse("recABC").unwrap();
        assert_eq!(id.as_str(), "recABC");
        assert_eq!(id.to_string(), "recABC");
    }

    #[test]
    fn canonical_sort_pinned_then_time_desc_then_id() {
        let mut ideas = vec![
            idea("rec2", "b", 100, Status::Todo, false),
            idea("rec1", "a", 100, Status::Todo, false),
            idea("rec3", "pinned old", 10, Status::Todo, true),
            idea("rec4", "newest", 200, Status::Todo, false),
            idea("rec0", "unknown time", 0, Status::Todo, false),
        ];
        sort_ideas(&mut ideas);
        let ids: Vec<&str> = ideas.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, vec!["rec3", "rec4", "rec1", "rec2", "rec0"]);
    }

    #[test]
    fn search_is_case_insensitive_multiline_and_keeps_order() {
        assert!(matches_query("Line One\nSecond", "one\nsec"));
        assert!(matches_query("Hello", "HELLO"));
        assert!(matches_query("anything", "   "));
        assert!(!matches_query("Hello", "world"));

        let records = vec![
            idea("rec1", "First TUI", 200, Status::Todo, false),
            idea("rec2", "Other idea", 100, Status::Todo, false),
        ];
        let visible = visible_ideas(&records, "tui");
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].id.as_str(), "rec1");
        assert_eq!(visible_ideas(&records, "  ").len(), 2);
    }

    #[test]
    fn selection_keeps_id_clamps_or_becomes_none() {
        let records = vec![
            idea("rec1", "one", 300, Status::Todo, false),
            idea("rec2", "two", 200, Status::Todo, false),
            idea("rec3", "three", 100, Status::Todo, false),
        ];
        let visible = visible_ideas(&records, "");
        let rec2 = IdeaId::parse("rec2").unwrap();
        let rec3 = IdeaId::parse("rec3").unwrap();

        // Keep selected id when it still exists.
        let selected = choose_selection(&visible, Some(&rec2), 1, None);
        assert_eq!(selected.as_ref().map(|id| id.as_str()), Some("rec2"));

        // Clamp old index after filtering.
        let filtered = visible_ideas(&records, "one");
        let selected = choose_selection(&filtered, Some(&rec3), 2, None);
        assert_eq!(selected.as_ref().map(|id| id.as_str()), Some("rec1"));

        // Pending selection wins when visible.
        let pending = IdeaId::parse("rec3").unwrap();
        let selected = choose_selection(&visible, Some(&rec2), 1, Some(&pending));
        assert_eq!(selected.as_ref().map(|id| id.as_str()), Some("rec3"));

        // Empty visible list.
        assert_eq!(choose_selection(&[], Some(&rec2), 1, None), None);
    }
}
