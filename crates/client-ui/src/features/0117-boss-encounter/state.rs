use oteryn_client_runtime::boss_encounter::Snapshot;
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BossEncounterPanel {
    pub difficulty_windows:
        std::collections::BTreeMap<String, oteryn_client_runtime::boss_difficulty::Reply>,
    pub pity_windows:
        std::collections::BTreeMap<String, oteryn_client_runtime::boss_difficulty::PityTracker>,
    pub boss_names: std::collections::BTreeMap<String, String>,
    pub catalogue: Option<oteryn_client_runtime::boss_encounter::catalogue::Page>,
    pub catalogue_query: Option<oteryn_client_runtime::boss_encounter::catalogue::Query>,
    pub tracker_target: Option<String>,
    /// The boss a tracker or cooldown row asked for, until the window has turned to it.
    pub focus: Option<String>,
    pub pending_catalogue: Option<oteryn_client_runtime::boss_encounter::catalogue::Query>,
    pub gallery_open: bool,
    pub selected: bool,
    pub open: bool,
    pub cooldowns_open: bool,
    pub cooldown_received_at: Option<std::time::Instant>,
    pub pending: bool,
    /// The cooldown tracker opened while another request waited; its read follows that answer.
    pub refresh_wished: bool,
    /// The same for the reward list of the Boss Rewards window.
    pub rewards_wished: bool,
    pub pending_kind: u32,
    pub slots: Option<oteryn_client_runtime::boss_encounter::bosstiary_slots::BossSlotReply>,
    pub boss_search: String,
    pub fields: [String; 3],
    pub browser_search: String,
    pub browser_category: super::BossCategory,
    pub summary: String,
    pub hazard: Option<(u8, u8)>,
    pub rewards: Option<oteryn_client_runtime::boss_encounter::RewardChest>,
    pub snapshot: Option<Snapshot>,
    pub feedback: Option<&'static str>,
}

impl BossEncounterPanel {
    /// Selects the boss a tracker row asked for when the loaded list holds it.
    pub fn find_target(&mut self) -> bool {
        let Some(target) = &self.tracker_target else {
            return false;
        };
        let Some(key) = self
            .catalogue
            .iter()
            .flat_map(|page| &page.entries)
            .find(|entry| super::catalogue_view::matches_boss_key(&entry.key, target))
            .map(|entry| entry.key.clone())
        else {
            return false;
        };
        self.fields[0].clone_from(&key);
        self.focus = Some(key);
        self.tracker_target = None;
        true
    }
}
