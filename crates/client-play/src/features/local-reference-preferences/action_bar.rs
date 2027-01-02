//! Local action-bar display choices do not change casting authority.
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ActionBarPreferences {
    pub tooltips: bool,
    pub amounts: bool,
    pub visible: bool,
    pub origin: [u16; 2],
    pub columns: u8,
    pub size: [u16; 2],
    pub gap: u16,
    pub auto_insert: bool,
    pub three_rows: bool,
    pub(crate) three_row_overrides_cleared: [bool; 3],
    pub labels: bool,
    pub cooldowns: bool,
    pub cooldown_numbers: bool,
    pub graphical_cooldown: bool,
    pub show_spell_parameters: bool,
    pub show_hotkey: bool,
    pub cooldown_bar_enabled: bool,
}
impl Default for ActionBarPreferences {
    fn default() -> Self {
        Self {
            tooltips: true,
            amounts: true,
            visible: true,
            origin: [8, 120],
            columns: 4,
            size: [64, 30],
            gap: 6,
            auto_insert: false,
            three_rows: false,
            three_row_overrides_cleared: [false; 3],
            labels: true,
            cooldowns: true,
            cooldown_numbers: true,
            graphical_cooldown: true,
            show_hotkey: true,
            show_spell_parameters: true,
            cooldown_bar_enabled: true,
        }
    }
}
impl ActionBarPreferences {
    pub(super) fn valid(&self) -> bool {
        (1..=4).contains(&self.columns)
            && self.origin.iter().all(|v| *v <= 4096)
            && self.size.iter().all(|v| (24..=160).contains(v))
            && self.gap <= 32
    }
    pub fn rects(&self, viewport: [u32; 2]) -> [[i32; 4]; 4] {
        let columns = u32::from(self.columns).clamp(1, 4);
        let [width, height] = self.size.map(u32::from);
        let gap = u32::from(self.gap);
        let x = u32::from(self.origin[0])
            .min(viewport[0].saturating_sub(columns * (width + gap) - gap));
        let y = u32::from(self.origin[1])
            .min(viewport[1].saturating_sub(4_u32.div_ceil(columns) * (height + gap) - gap));
        std::array::from_fn(|slot| {
            [
                (x + slot as u32 % columns * (width + gap)) as i32,
                (y + slot as u32 / columns * (height + gap)) as i32,
                width as i32,
                height as i32,
            ]
        })
    }

    pub fn row_enabled(self, index: usize, enabled: bool) -> bool {
        if self.three_rows {
            self.three_row_overrides_cleared
                .get(index)
                .is_some_and(|cleared| !cleared || enabled)
        } else {
            enabled
        }
    }

    pub fn clear_row_override(&mut self, index: usize) {
        if self.three_rows
            && let Some(cleared) = self.three_row_overrides_cleared.get_mut(index)
        {
            *cleared = true;
        }
    }

    pub fn grid(self) -> (usize, usize) {
        if self.three_rows { (4, 3) } else { (12, 1) }
    }
    pub fn project(self, labels: &mut [String]) {
        for label in labels {
            *label = label
                .lines()
                .enumerate()
                .filter_map(|(i, line)| {
                    let cooldown = line == "Ready"
                        || line == "Empty"
                        || line == "Cooldown ?"
                        || line
                            .strip_suffix(" ms")
                            .is_some_and(|value| value.parse::<u64>().is_ok());
                    ((i != 0 || self.labels)
                        && (!cooldown || self.cooldowns && self.cooldown_numbers))
                        .then_some(line)
                })
                .collect::<Vec<_>>()
                .join("\n");
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
mod tests {
    use super::*;
    #[test]
    fn hiding_cooldowns_retains_amounts_and_custom_binding_hints() {
        let preferences = ActionBarPreferences {
            cooldowns: false,
            ..Default::default()
        };
        let mut labels = vec!["1: Heal\n500 ms\nVisible: 8\nAlt+H".into()];
        preferences.project(&mut labels);
        assert_eq!(labels, ["1: Heal\nVisible: 8\nAlt+H"]);
    }
}
