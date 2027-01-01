use std::collections::VecDeque;
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NoticePanel {
    pub open: bool,
    pub events: crate::notifications::NotificationCenter,
    pub tutorial_selected: bool,
    pub save_selected: bool,
    pub tutorial: VecDeque<String>,
    /// The number of the hint in each line of `tutorial`, 0 for a line without one.
    pub tutorial_ids: VecDeque<u8>,
    pub save_minutes: Option<u8>,
}
