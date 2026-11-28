//! Native areas selected for a carried detector or thermometer.
use super::SelfTarget;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    hash::{BuildHasher, RandomState},
    sync::LazyLock,
};

static SURVEY_DRAW: LazyLock<RandomState> = LazyLock::new(RandomState::new);

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Survey {
    selection: Selection,
    areas: Vec<SelfTarget>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Selection {
    Personal,
    WorldReset,
}

impl Survey {
    pub(super) fn valid(&self) -> bool {
        (1..=16).contains(&self.areas.len()) && self.areas.iter().all(SelfTarget::valid)
    }

    fn uses_world_reset(&self) -> bool {
        self.selection == Selection::WorldReset
    }

    pub fn clue(
        &self,
        character: &[u8; 16],
        _reset_epoch: u64,
        last_report: i64,
        x: i32,
        y: i32,
        floor: i16,
    ) -> Option<String> {
        if self.areas.is_empty() {
            return Some("No reading.".into());
        }
        // The process-wide pool and personal commission both survive world resets.
        let seed = match self.selection {
            Selection::Personal => {
                let mut hash = Sha256::new();
                hash.update(character);
                hash.update(self.areas[0].minimum.floor.to_le_bytes());
                // Preserve the target for characters already on their first commission.
                if last_report != 0 {
                    hash.update(last_report.to_le_bytes());
                }
                let digest = hash.finalize();
                u64::from(u16::from_le_bytes([digest[0], digest[1]]))
            }
            Selection::WorldReset => SURVEY_DRAW.hash_one("hot lava pool"),
        };
        self.clue_for_draw(seed, x, y, floor)
    }

    pub(super) fn clue_for_draw(&self, seed: u64, x: i32, y: i32, floor: i16) -> Option<String> {
        let area = &self.areas[(seed % self.areas.len() as u64) as usize];
        if area.contains(x, y, floor) {
            return None;
        }
        if self.uses_world_reset() {
            return Some("This is not the hot spot!".into());
        }
        let depth = -i16::from(area.minimum.floor);
        let dx = (i64::from(area.minimum.x) + i64::from(area.maximum.x)) / 2 - i64::from(x);
        let dy = (i64::from(area.minimum.y) + i64::from(area.maximum.y)) / 2 - i64::from(y);
        if dx.abs() < 5 && dy.abs() < 5 {
            let direction = match depth.cmp(&floor) {
                std::cmp::Ordering::Greater => "below you",
                std::cmp::Ordering::Less => "above you",
                std::cmp::Ordering::Equal => "next to you",
            };
            return Some(format!("The detector points {direction}."));
        }

        // Crystal's eight compass sectors use slopes 0.4142 and 2.4142.
        let bearing = if dy.abs() * 10_000 < dx.abs() * 4_142 {
            if dx > 0 { "east" } else { "west" }
        } else if dy.abs() * 10_000 >= dx.abs() * 24_142 {
            if dy > 0 { "south" } else { "north" }
        } else {
            match (dx > 0, dy > 0) {
                (true, true) => "south-east",
                (true, false) => "north-east",
                (false, true) => "south-west",
                (false, false) => "north-west",
            }
        };
        let squared = i128::from(dx).pow(2) + i128::from(dy).pow(2);
        let distance = match squared {
            0..10_000 if floor < depth => "on a lower level to the",
            0..10_000 if floor > depth => "on a higher level to the",
            0..10_000 => "to the",
            10_000..75_625 => "far to the",
            _ => "very far to the",
        };
        Some(format!("The detector points {distance} {bearing}."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quest::world_callbacks::Position;

    #[test]
    fn ghost_clue_preserves_bearing_distance_and_depth() {
        let point = Position {
            x: 32197,
            y: 32527,
            floor: -8,
        };
        let survey = Survey {
            selection: Selection::Personal,
            areas: vec![SelfTarget {
                minimum: point,
                maximum: point,
            }],
        };
        assert_eq!(
            survey.clue(&[0; 16], 0, 0, 32197, 32517, 8).as_deref(),
            Some("The detector points to the south.")
        );
        assert_eq!(
            survey.clue(&[0; 16], 0, 0, 32197, 32517, 7).as_deref(),
            Some("The detector points on a lower level to the south.")
        );
        assert_eq!(
            survey.clue(&[0; 16], 0, 0, 32497, 32527, 9).as_deref(),
            Some("The detector points very far to the west.")
        );
    }
}
