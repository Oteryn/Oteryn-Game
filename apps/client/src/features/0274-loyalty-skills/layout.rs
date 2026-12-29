//! Configurable skills projection. Values always come from admitted server replies.
use oteryn_client_ui::{loyalty_skills::LoyaltySkillsPanel, skill_progress::SkillProgressPanel};
use serde::{Deserialize, Serialize};

pub(crate) const FAMILIES: [&str; 8] = [
    "Magic",
    "Fist",
    "Club",
    "Sword",
    "Axe",
    "Distance",
    "Shielding",
    "Fishing",
];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkillsNumbers {
    #[default]
    All,
    Trained,
    Loyalty,
    Current,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SkillsLayout {
    pub order: Vec<u8>,
    pub numbers: SkillsNumbers,
    pub progress: bool,
    pub hidden_bars: u8,
    /// The bars of the level (bit 0) and of the stamina (bit 1).
    pub hidden_base_bars: u8,
    pub combat_groups: u8,
}

impl Default for SkillsLayout {
    fn default() -> Self {
        Self {
            order: (0..8).collect(),
            numbers: SkillsNumbers::All,
            progress: true,
            hidden_bars: 0,
            hidden_base_bars: 0,
            combat_groups: 0,
        }
    }
}

/// The bars the menu shows and hides: a skill family, the level (8) and the stamina (9).
#[cfg(bevy_shell)]
impl SkillsLayout {
    fn hidden(&self) -> u16 {
        u16::from(self.hidden_bars) | (u16::from(self.hidden_base_bars & 3) << 8)
    }
    fn hide(&mut self, bars: u16) {
        self.hidden_bars = (bars & 0xff) as u8;
        self.hidden_base_bars = (bars >> 8) as u8;
        self.progress = true;
    }
    pub fn bar_shown(&self, bar: u8) -> bool {
        self.progress && self.hidden() & (1 << bar) == 0
    }
    pub fn all_bars_shown(&self) -> bool {
        self.progress && self.hidden() == 0
    }
    pub fn toggle_bar(&mut self, bar: u8) {
        // An older client hid all bars at once with `progress`.
        let hidden = if self.progress { self.hidden() } else { 0x3ff };
        self.hide(hidden ^ (1 << bar));
    }
    pub fn toggle_all_bars(&mut self) {
        self.hide(if self.all_bars_shown() { 0x3ff } else { 0 });
    }
}

impl SkillsLayout {
    pub fn valid(&self) -> bool {
        self.order.len() <= 8
            && self
                .order
                .iter()
                .enumerate()
                .all(|(i, family)| *family < 8 && !self.order[..i].contains(family))
    }

    pub fn project(
        &self,
        progress: &SkillProgressPanel,
        loyalty: &LoyaltySkillsPanel,
    ) -> SkillsWidget {
        let complete = progress.complete.as_ref();
        let classic = loyalty.snapshot.as_ref();
        let mut header = complete.map_or_else(
            || if progress.selected || loyalty.selected { "Trained skills".into() } else { tr!("Skills unavailable in this session").into() },
            |full| format!("Level {} — Experience {} — Level progress {}.{:02}%\r\nLoyalty skill bonus: {}%", full.level, full.experience, full.level_percent / 100, full.level_percent % 100, full.loyalty_bonus_percent),
        );
        if let Some(snapshot) = classic {
            header.push_str(&format!(
                "\r\nLoyalty: {} points — {}% {}",
                snapshot.points,
                snapshot.bonus_percent,
                snapshot.title.as_deref().unwrap_or("")
            ));
        }
        if let Some(error) = progress.error.or(loyalty.error) {
            header.push_str(&format!("\r\n{error}"));
        } else if progress.pending || loyalty.pending {
            header.push_str("\r\nUpdating…");
        }
        let rows = self
            .order
            .iter()
            .filter_map(|&family| {
                let index = usize::from(family);
                let trained = progress.snapshot.as_ref().and_then(|s| s.skills.get(index));
                let old = classic.and_then(|s| s.skills.get(index));
                Some(SkillsRow {
                    family,
                    trained: trained.map(|s| s.level).or_else(|| old.map(|s| s.base))?,
                    loyalty: complete
                        .and_then(|s| s.loyalty_levels.get(index))
                        .copied()
                        .or_else(|| old.map(|s| s.with_loyalty)),
                    current: complete
                        .and_then(|s| s.current_levels.as_ref())
                        .and_then(|levels| levels.get(index))
                        .copied(),
                    progress: trained.filter(|s| s.required > 0).map(|s| s.percent),
                    counts: trained.map(|s| (s.progress, s.required)),
                })
            })
            .collect();
        SkillsWidget {
            header,
            level_progress: complete.map(|s| s.level_percent),
            rows,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillsRow {
    pub family: u8,
    pub trained: u16,
    pub loyalty: Option<u16>,
    pub current: Option<u32>,
    pub progress: Option<u16>,
    pub counts: Option<(u64, u64)>,
}

impl SkillsRow {
    pub fn text(&self, layout: &SkillsLayout) -> String {
        let loyalty = self
            .loyalty
            .map_or_else(|| tr!("unavailable").into(), |n| n.to_string());
        let current = self
            .current
            .map_or_else(|| tr!("unavailable").into(), |n| n.to_string());
        let values = match layout.numbers {
            SkillsNumbers::All => format!(
                "trained {} / loyalty {loyalty} / current {current}",
                self.trained
            ),
            SkillsNumbers::Trained => format!("trained {}", self.trained),
            SkillsNumbers::Loyalty => format!("loyalty {loyalty}"),
            SkillsNumbers::Current => format!("current {current}"),
        };
        let label = FAMILIES
            .get(usize::from(self.family))
            .copied()
            .unwrap_or(tr!("Skill"));
        let mut text = format!("{label}: {values}");
        if layout.progress && layout.hidden_bars & (1 << self.family) == 0 {
            if let Some(percent) = self.progress {
                text.push_str(&format!(" — {}.{:02}%", percent / 100, percent % 100));
            }
            if let Some((count, required)) = self.counts {
                if required == 0 {
                    text.push_str(" — No next level");
                } else {
                    text.push_str(&format!(" ({count}/{required})"));
                }
            }
        }
        text
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillsWidget {
    pub header: String,
    pub level_progress: Option<u16>,
    pub rows: Vec<SkillsRow>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SkillsLayoutState {
    pub preferences: SkillsLayout,
    pub dirty: bool,
    pub edit: u64,
    pub active: u8,
}
