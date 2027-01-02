use super::*;
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DailyRewardPanel {
    pub returner: super::ReturnerRewardPanel,
    pub returner_pending: Option<u32>,
    pub returner_notified: Option<[u8; 16]>,
    pub returner_open: bool,
    pub details: Option<daily_reward::details::Details>,
    pub details_pending: bool,
    /// Set once the reward catalogue was requested, so the window loads it a single time.
    pub details_attempted: bool,
    pub selected: bool,
    pub open: bool,
    pub access_selected: bool,
    pub access: Option<daily_reward::DailyRewardAccess>,
    pub wall: Option<daily_reward::DailyRewardWall>,
    pub pending: bool,
    /// Latest confirmed claim observations in this session, not account-wide history.
    pub claim_receipts: [Option<(u8, u32)>; 8],
    pub feedback: Option<&'static str>,
    /// The reward calendar. The server has no message for it yet, so a game leaves it empty.
    pub calendar: Option<super::Calendar>,
    pub calendar_open: bool,
}

impl DailyRewardPanel {
    #[must_use]
    pub fn remote_claim_available(&self) -> bool {
        self.access_selected
            && self.wall.is_some_and(|wall| !wall.claimed)
            && self
                .access
                .is_some_and(|access| access.remote_eligible && access.instant_access_tokens > 0)
    }
}
