use oteryn_client_runtime::cyclopedia_character::CharacterTab;
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CyclopediaCharacterPanel {
    pub protection: super::Protection,
    pub items: super::ItemSummary,
    pub inbox_items: super::ItemSummary,
    pub gallery: super::Gallery,
    pub badges: Option<Vec<u8>>,
    pub badge_filter: BadgeFilter,
    pub badge_visibility_known: bool,
    pub server_hidden_badges: std::collections::BTreeSet<u8>,
    pub hidden_badges: std::collections::BTreeSet<u8>,
    pub augments: super::AugmentPanel,
    pub selected: bool,
    pub holdings_selected: bool,
    pub blessings: super::protocol::BlessingsPanel,
    pub open: bool,
    pub pending: bool,
    pub command_kind: u32,
    pub tab: CharacterTab,
    pub requested_tab: Option<CharacterTab>,
    pub misc_resources_due: bool,
    pub auxiliary_pending: bool,
    pub misc_general: Option<oteryn_client_runtime::cyclopedia_character::GeneralStats>,
    pub achievements: crate::account_achievements::AchievementsPanel,
    pub achievement_completion:
        Option<oteryn_client_runtime::cyclopedia_character::achievements::Completion>,
    pub achievement_requested_completion:
        Option<oteryn_client_runtime::cyclopedia_character::achievements::Completion>,
    pub achievement_character: Option<[u8; 16]>,
    pub achievement_profile: Option<([u8; 16], String)>,
    pub achievement_pending: bool,
    pub profile_generation: u64,
    pub profile: Option<oteryn_client_runtime::cyclopedia_character::profile::Profile>,
    pub profile_pending: bool,
    pub badges_open: bool,
    pub offset: u16,
    /// Offset of the history rows published by the last accepted reply.
    pub displayed_offset: Option<u16>,
    pub limit: u8,
    pub target: Option<[u8; 16]>,
    pub result: Option<String>,
    pub store: Option<oteryn_client_runtime::cyclopedia_character::StoreSummary>,
    pub combat: Option<oteryn_client_runtime::cyclopedia_character::combat::CombatStats>,
    pub general: Option<oteryn_client_runtime::cyclopedia_character::GeneralStats>,
    pub movement_speed: Option<oteryn_client_runtime::cyclopedia_character::MovementSpeed>,
    pub movement_speed_selected: bool,
    pub kill_credits: crate::combat_occurrences::KillCredits,
    pub history_tab: Option<CharacterTab>,
    pub history: Vec<HistoryRow>,
    /// Capabilities 487 and 488 selected by this session: they append fields to the tab replies.
    pub extensions: TabExtensions,
    /// Capability 487: the vocation id of the last confirmed General Stats reply.
    pub vocation_id: Option<u8>,
    /// Last confirmed self vocation, independent of the profile being inspected.
    pub own_vocation_id: Option<u8>,
    pub own_statistics: OwnStatistics,
    pub kill_filter: Option<oteryn_client_runtime::cyclopedia_character::KillStatus>,
    pub feedback: Option<&'static str>,
    pub feedback_tab: Option<FeedbackTab>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedbackTab {
    Character(CharacterTab),
    Items,
    KillCredits,
    Familiars,
    Badges,
    Titles,
}
impl Default for CyclopediaCharacterPanel {
    fn default() -> Self {
        Self {
            protection: Default::default(),
            items: Default::default(),
            inbox_items: Default::default(),
            gallery: Default::default(),
            badges: None,
            badge_filter: Default::default(),
            hidden_badges: Default::default(),
            server_hidden_badges: Default::default(),
            badge_visibility_known: false,
            augments: Default::default(),
            selected: false,
            holdings_selected: false,
            blessings: Default::default(),
            open: false,
            pending: false,
            command_kind: 0,
            tab: CharacterTab::GeneralStats,
            requested_tab: None,
            misc_resources_due: false,
            auxiliary_pending: false,
            misc_general: None,
            achievements: Default::default(),
            achievement_completion: None,
            achievement_requested_completion: None,
            achievement_character: None,
            achievement_profile: None,
            achievement_pending: false,
            profile_generation: 0,
            profile: None,
            profile_pending: false,
            badges_open: false,
            offset: 0,
            displayed_offset: None,
            limit: 20,
            target: None,
            result: None,
            store: None,
            combat: None,
            general: None,
            movement_speed: None,
            movement_speed_selected: false,
            kill_credits: Default::default(),
            history_tab: None,
            history: Vec::new(),
            extensions: TabExtensions::default(),
            vocation_id: None,
            own_vocation_id: None,
            own_statistics: Default::default(),
            kill_filter: None,
            feedback: None,
            feedback_tab: None,
        }
    }
}

/// The active Cyclopedia statistics request and the retained Journal outcome.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OwnStatistics {
    next_request_id: u64,
    pending: Option<StatisticsRequest>,
    refusal: Option<(u64, OwnStatisticsRefusal)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnStatisticsStatus {
    Ready,
    Queued,
    Pending,
    Refused {
        request_id: u64,
        reason: OwnStatisticsRefusal,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnStatisticsRefusal {
    Rejected,
    Expired,
    InvalidVocation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct StatisticsRequest {
    id: u64,
    journal: bool,
}

impl OwnStatistics {
    pub fn pending_id(self) -> Option<u64> {
        self.pending.map(|request| request.id)
    }

    pub fn lookup_pending(self) -> bool {
        self.journal_request_id().is_some()
    }

    pub fn status(self, hud_refreshing: bool) -> OwnStatisticsStatus {
        if self.lookup_pending() {
            OwnStatisticsStatus::Pending
        } else if let Some((request_id, reason)) = self.refusal
            && !hud_refreshing
        {
            OwnStatisticsStatus::Refused { request_id, reason }
        } else {
            OwnStatisticsStatus::Ready
        }
    }

    pub fn cancel_pending(&mut self) {
        self.pending = None;
    }

    /// Starts a self-statistics request in the ordering shared by all client callers.
    pub fn begin_request(&mut self) -> u64 {
        self.next_request_id = self.next_request_id.wrapping_add(1);
        self.refusal = None;
        self.next_request_id
    }

    pub(super) fn begin_cyclopedia(&mut self, journal: bool) {
        let id = self.begin_request();
        self.pending = Some(StatisticsRequest { id, journal });
    }

    pub(super) fn complete_cyclopedia(&mut self, request_id: u64) -> bool {
        if self.pending_id() != Some(request_id) {
            return false;
        }
        self.pending = None;
        true
    }

    pub(super) fn journal_request_id(self) -> Option<u64> {
        self.pending
            .filter(|request| request.journal)
            .map(|request| request.id)
    }

    pub fn refuse(&mut self, request_id: u64, reason: OwnStatisticsRefusal) {
        self.refusal = Some((request_id, reason));
    }
}

impl CyclopediaCharacterPanel {
    pub fn request_pending(&self) -> bool {
        self.pending || self.blessings.pending
    }

    /// Publish a confirmed result after the caller resolves its own request record.
    pub fn confirm_own_statistics(&mut self, vocation: Option<u8>) {
        self.own_statistics.refusal = None;
        self.own_vocation_id = vocation.or(self.own_vocation_id);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryRow {
    pub at: i64,
    pub status: Option<oteryn_client_runtime::cyclopedia_character::KillStatus>,
    pub description: String,
    /// Capability 488: the structured facts of a Recent Deaths row.
    pub death: Option<oteryn_client_runtime::cyclopedia_character::DeathDetails>,
}

/// Which tab reply extensions the session selected (capabilities 487 and 488).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TabExtensions {
    pub vocation: bool,
    pub death_details: bool,
}

impl CyclopediaCharacterPanel {
    /// A new profile must never inherit the previously displayed profile's facts.
    pub fn change_target(&mut self, target: Option<[u8; 16]>) {
        if self.target != target {
            self.target = target;
            self.protection = Default::default();
            self.items = Default::default();
            let owned_selected = self.gallery.owned_selected;
            self.gallery = Default::default();
            self.gallery.owned_selected = owned_selected;
            self.badges = None;
            self.hidden_badges.clear();
            self.server_hidden_badges.clear();
            self.badge_visibility_known = false;
            self.profile_generation = self.profile_generation.saturating_add(1);
            self.achievements = Default::default();
            self.achievement_profile = None;
            self.profile = None;
            self.augments = Default::default();
            self.profile_pending = false;
            self.achievement_pending = false;
            self.achievement_requested_completion = None;
            self.result = None;
            self.general = None;
            self.movement_speed = None;
            self.vocation_id = None;
            self.misc_general = None;
            self.combat = None;
            self.store = None;
            self.history.clear();
            self.history_tab = None;
            self.displayed_offset = None;
            self.misc_resources_due = false;
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BadgeFilter {
    #[default]
    All,
    Earned,
    Locked,
    Hidden,
    Public,
    HiddenPublic,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BadgeRow {
    pub id: u8,
    pub name: &'static str,
    pub earned: bool,
    pub hidden: bool,
}
