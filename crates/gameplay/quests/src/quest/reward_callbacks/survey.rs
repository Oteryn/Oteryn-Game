//! Native areas selected for a carried detector or thermometer.
use super::SelfTarget;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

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

    /// The report timestamp identifies the commission across reconnects. Each floor
    /// draws its own coordinates from the detector rectangle. The first
    /// commission keeps any existing in-bounds target.
    pub fn presence(&self, character: &[u8; 16], reported_at: i64) -> Option<(i32, i32, i16)> {
        if self.selection != Selection::Personal {
            return None;
        }
        let floor = self.areas.first()?.minimum.floor;
        let mut hash = Sha256::new();
        hash.update(character);
        hash.update(floor.to_le_bytes());
        if reported_at == 0 {
            let digest = hash.clone().finalize();
            let index = usize::from(u16::from_le_bytes([digest[0], digest[1]])) % self.areas.len();
            let area = &self.areas[index];
            let x = (i32::from(area.minimum.x) + i32::from(area.maximum.x)) / 2;
            let y = (i32::from(area.minimum.y) + i32::from(area.maximum.y)) / 2;
            if (32171..=32352).contains(&x) && (32512..=32671).contains(&y) {
                return Some((x, y, -i16::from(floor)));
            }
        }
        hash.update(reported_at.to_le_bytes());
        let digest = hash.finalize();
        // Draw inside an authored native site clipped to the donor rectangle.
        let mut sites = self.areas.iter().filter_map(|area| {
            let x_min = i32::from(area.minimum.x).max(32171);
            let x_max = i32::from(area.maximum.x).min(32352);
            let y_min = i32::from(area.minimum.y).max(32512);
            let y_max = i32::from(area.maximum.y).min(32671);
            (x_min <= x_max && y_min <= y_max).then_some((x_min, x_max, y_min, y_max))
        });
        let count = sites.clone().count();
        let index = usize::from(digest[0]).checked_rem(count)?;
        let (x_min, x_max, y_min, y_max) = sites.nth(index)?;
        Some((
            x_min + i32::from(digest[1]) % (x_max - x_min + 1),
            y_min + i32::from(digest[2]) % (y_max - y_min + 1),
            -i16::from(floor),
        ))
    }

    pub fn clue(
        &self,
        character: &[u8; 16],
        reported_at: i64,
        pool_draw: u64,
        x: i32,
        y: i32,
        floor: i16,
    ) -> Option<String> {
        if self.areas.is_empty() {
            return Some("No reading.".into());
        }
        let Some((tx, ty, depth)) = self.presence(character, reported_at) else {
            let pool = &self.areas[(pool_draw % self.areas.len() as u64) as usize];
            return (!pool.contains(x, y, floor)).then(|| "This is not the hot spot!".into());
        };
        let dx = f64::from(tx) - f64::from(x);
        let dy = f64::from(ty) - f64::from(y);
        if dx.abs() < 5.0 && dy.abs() < 5.0 {
            return match floor.cmp(&depth) {
                std::cmp::Ordering::Less => Some("The detector points below you.".into()),
                std::cmp::Ordering::Greater => Some("The detector points above you.".into()),
                std::cmp::Ordering::Equal => None,
            };
        }
        let horizontal = if dx > 0.0 { "east" } else { "west" };
        let vertical = if dy > 0.0 { "south" } else { "north" };
        let direction = if dy.abs() < dx.abs() * 0.4142 {
            horizontal.to_owned()
        } else if dy.abs() < dx.abs() * 2.4142 {
            format!("{vertical}-{horizontal}")
        } else {
            vertical.to_owned()
        };
        let squared = dx * dx + dy * dy;
        let distance = if squared >= 75625.0 {
            "very far to the"
        } else if squared >= 10000.0 {
            "far to the"
        } else if floor < depth {
            "on a lower level to the"
        } else if floor > depth {
            "on a higher level to the"
        } else {
            "to the"
        };
        Some(format!("The detector points {distance} {direction}."))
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

#[cfg(test)]
mod tests {
    #[test]
    fn renewed_spike_commission_can_be_reported_from_a_native_site() -> Result<(), String> {
        let survey = super::super::load()?
            .into_iter()
            .find(|row| row.key == "oteryn:quest-reward/l12-spike-tracking-survey-1")
            .and_then(|row| row.survey)
            .ok_or("presence detector")?;
        let character = 0x00000000_0000_4000_8000_000000000031_u128.to_be_bytes();
        let reported_at = 1_800_000_000;
        assert!(
            [(32197, 32527), (32327, 32572), (32217, 32661)]
                .into_iter()
                .any(|(x, y)| survey.clue(&character, reported_at, 0, x, y, 8).is_none())
        );
        Ok(())
    }
}
