use super::*;
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Discovery {
    pub loot: Panel,
    pub inspection: crate::inspection::Panel,
    pub leader: crate::team_finder_leader::Panel,
    pub teams: crate::team_finder::Panel,
    pub history: crate::purchase_history::Panel,
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Panel {
    pub selected: bool,
    /// Capability 799: items are addressed by session target handles on command 6253.
    pub handles_selected: bool,
    /// Capability 800: command 6253 carries the V2 target grammar.
    pub v2_selected: bool,
    pub open: bool,
    pub pending: Option<Action>,
    pub feedback: String,
    /// Only confirmed edits from this session; the existing wire has no settings query.
    pub confirmed: Vec<Action>,
    /// Current destinations confirmed in this session, at most one per category.
    pub destinations: Vec<Action>,
    pub destinations_selected: bool,
    pub destinations_refresh: bool,
    pub saved_destinations: Option<QuickLootDestinations>,
    /// The container that the player chose last, until the server lists it.
    pub assigned: Option<(
        DestinationKind,
        Option<QuickLootCategory>,
        oteryn_client_runtime::inventory::ItemHandle,
    )>,
    /// The containers that the player chose in this session, by the server's number for them.
    pub bags: std::collections::BTreeMap<[u8; 16], oteryn_client_runtime::inventory::ItemHandle>,
    pub managed: bool,
    pub active_filter_mode: Option<QuickLootFilterMode>,
    pub skipped: std::collections::BTreeSet<u32>,
    pub accepted: std::collections::BTreeSet<u32>,
    pub result: Option<QuickLootResult>,
}

impl Discovery {
    pub fn end(&mut self) {
        *self = Self::default();
        self.loot.feedback = tr!("Session ended").into();
        self.inspection.feedback = tr!("Session ended").into();
        self.leader.feedback = tr!("Session ended").into();
        self.teams.feedback = tr!("Session ended").into();
        self.history.feedback = tr!("Session ended").into();
    }
}
