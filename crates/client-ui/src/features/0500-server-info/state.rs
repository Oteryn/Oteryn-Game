use super::Query;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum QuestTitleRefresh {
    #[default]
    FirstAttempt,
    RetryAttempt,
    Complete,
}

#[derive(Debug, Clone, Default)]
pub struct Panel {
    pub selected: bool,
    pub pending: Vec<Query>,
    pub quest_title_refresh: QuestTitleRefresh,
}
