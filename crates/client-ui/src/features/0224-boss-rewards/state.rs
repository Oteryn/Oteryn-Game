use super::*;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BossRewardsPanel {
    pub selected: bool,
    pub open: bool,
    pub death: [u8; 16],
    pub after_ordinal: u16,
    pub selected_ordinal: u16,
    pub browse: Option<boss_rewards::BrowseReply>,
    pub item_names: std::collections::BTreeMap<u32, String>,
    pub collection_receipt: Option<boss_rewards::CollectReply>,
    pub pending: bool,
    /// The reward of the Take in flight.
    pub taking: Option<u16>,
    pub feedback: Option<&'static str>,
}

impl BossRewardsPanel {
    #[must_use]
    pub fn next_ordinal(&self) -> Option<u16> {
        let page = self.browse.as_ref()?;
        if page.death != self.death
            || page.status != boss_rewards::BossRewardStatus::Ok
            || !page.more
        {
            return None;
        }
        page.rows.last().map(|row| row.ordinal)
    }
}
