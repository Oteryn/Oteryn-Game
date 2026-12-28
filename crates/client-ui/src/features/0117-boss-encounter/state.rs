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
    pub pending_catalogue: Option<oteryn_client_runtime::boss_encounter::catalogue::Query>,
    pub gallery_open: bool,
    pub selected: bool,
    pub open: bool,
    pub cooldowns_open: bool,
    pub cooldown_received_at: Option<std::time::Instant>,
    pub pending: bool,
    pub pending_kind: u32,
    pub slots: Option<oteryn_client_runtime::boss_encounter::bosstiary_slots::BossSlotReply>,
    pub boss_search: String,
    pub fields: [String; 3],
    pub catalogue_history: Vec<u32>,
    /// Remember the preferred card while filters force a temporary selection.
    pub filtered_selection: Option<String>,
    pub hidden_stages: u8,
    pub hidden_rarities: u8,
    pub browser_search: String,
    pub browser_category: super::BossCategory,
    pub summary: String,
    pub hazard: Option<(u8, u8)>,
    pub rewards: Option<oteryn_client_runtime::boss_encounter::RewardChest>,
    pub snapshot: Option<Snapshot>,
    pub feedback: Option<&'static str>,
}

impl BossEncounterPanel {
    /// Returns true only when the active boss changed and needs new difficulty data.
    pub fn toggle_visibility(&mut self, rarity: bool, bit: u8) -> bool {
        if self.pending
            || !self.selected
            || (if rarity {
                !(1..=3).contains(&bit)
            } else {
                bit > 4
            })
        {
            return false;
        }
        if rarity {
            self.hidden_rarities ^= 1 << bit;
        } else {
            self.hidden_stages ^= 1 << bit;
        }
        let visible = super::catalogue_cards(self);
        let contains = |key: &str| visible.iter().any(|e| e.key == key);
        if let Some(key) = self
            .filtered_selection
            .as_deref()
            .filter(|key| contains(key))
        {
            let restored = key.to_owned();
            self.filtered_selection = None;
            self.fields[0] = restored;
            return true;
        }
        if contains(&self.fields[0]) {
            return false;
        }
        let fallback = visible.first().map(|e| e.key.clone()).unwrap_or_default();
        if self.filtered_selection.is_none()
            && self
                .catalogue
                .iter()
                .flat_map(|page| &page.entries)
                .any(|e| e.key == self.fields[0])
        {
            self.filtered_selection = Some(self.fields[0].clone());
        }
        if self.fields[0] == fallback {
            return false;
        }
        self.fields[0] = fallback;
        true
    }

    pub fn select_boss(&mut self, previous: bool) {
        if self.pending {
            return;
        }
        self.filtered_selection = None;
        let cards = super::boss_records(self);
        if cards.is_empty() {
            self.fields[0].clear();
            return;
        }
        let index = cards.iter().position(|key| *key == self.fields[0]);
        let index = index.map_or(0, |i| {
            if previous {
                (i + cards.len() - 1) % cards.len()
            } else {
                (i + 1) % cards.len()
            }
        });
        self.fields[0] = cards[index].to_owned();
    }
}

impl BossEncounterPanel {
    pub fn select_slot(&mut self) {
        if self.pending {
            return;
        }
        let Some(slots) = &self.slots else {
            return;
        };
        let current = self.fields[1].parse::<u8>().unwrap_or(0);
        let order = if current == 1 { [2, 1] } else { [1, 2] };
        self.fields[1] = order
            .into_iter()
            .find(|slot| slots.unlocked & (1 << (slot - 1)) != 0)
            .map_or_else(String::new, |slot| slot.to_string());
    }
}
