use oteryn_client_runtime::highscores::{
    catalogue::BattlEyeStatus,
    wire::{
        HighscoresQuery, HighscoresResult, MAX_HIGHSCORES_LIST_ROWS, MAX_HIGHSCORES_PAGE_ROWS,
        WorldId,
    },
};
use std::collections::BTreeMap;
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HighscoresPanel {
    pub selected: bool,
    /// Capability 498 or 667 enables category 13, Loyalty.
    pub loyalty_selected: bool,
    pub loyalty_v2_selected: bool,
    pub catalogue_selected: bool,
    pub battleye_selected: bool,
    pub battleye: BTreeMap<WorldId, BattlEyeStatus>,
    pub catalogue_loaded: bool,
    pub catalogue_pending: bool,
    pub catalogue: Vec<oteryn_client_runtime::highscores::catalogue::Entry>,
    pub world_type: Option<oteryn_client_runtime::highscores::catalogue::WorldType>,
    pub open: bool,
    pub pending: bool,
    pub world: Option<oteryn_client_runtime::highscores::wire::WorldId>,
    pub category: u32,
    pub vocation: u32,
    pub reply: Option<HighscoresResult>,
    pub feedback: Option<String>,
    pub(super) query: Option<HighscoresQuery>,
    pub(super) admitted_world: Option<WorldId>,
    pub(super) refresh_expired_snapshot: bool,
}
impl Default for HighscoresPanel {
    fn default() -> Self {
        Self {
            selected: false,
            loyalty_selected: false,
            loyalty_v2_selected: false,
            catalogue_selected: false,
            battleye_selected: false,
            battleye: BTreeMap::new(),
            catalogue_loaded: false,
            catalogue_pending: false,
            catalogue: Vec::new(),
            world_type: None,
            open: false,
            pending: false,
            world: None,
            category: 1,
            vocation: 0,
            reply: None,
            feedback: None,
            query: None,
            admitted_world: None,
            refresh_expired_snapshot: false,
        }
    }
}
impl HighscoresPanel {
    fn page_limit(&self) -> u32 {
        if super::loyalty_v2::is_active(self) {
            6
        } else {
            MAX_HIGHSCORES_LIST_ROWS / MAX_HIGHSCORES_PAGE_ROWS as u32
        }
    }

    pub fn can_advance(&self) -> bool {
        self.reply
            .as_ref()
            .is_some_and(|reply| reply.has_more && reply.page < self.page_limit())
    }

    pub fn own_page(&self) -> Option<u32> {
        let page = self.reply.as_ref()?.own_page?;
        (page <= self.page_limit()).then_some(page)
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Action {
    Catalogue,
    WorldType(Option<oteryn_client_runtime::highscores::catalogue::WorldType>),
    Refresh,
    World(Option<oteryn_client_runtime::highscores::wire::WorldId>),
    ShowMe,
    Next,
    Previous,
    Filter { category: u32, vocation: u32 },
}
