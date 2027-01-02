use std::collections::VecDeque;
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NoticePanel {
    pub guide: GuideProgress,
    pub open: bool,
    pub events: crate::notifications::NotificationCenter,
    pub tutorial_selected: bool,
    pub save_selected: bool,
    pub tutorial: VecDeque<String>,
    /// The number of the hint in each line of `tutorial`, 0 for a line without one.
    pub tutorial_ids: VecDeque<u8>,
    pub save_minutes: Option<u8>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GuideProgress {
    pub selected: bool,
    pub loading: bool,
    pub failed: bool,
    pub unlocked: u16,
    pub read: u16,
    pub pending: u16,
}
