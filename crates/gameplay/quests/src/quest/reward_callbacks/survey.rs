//! Native areas selected for a carried detector or thermometer.
use super::SelfTarget;
use crate::quest::rule_bindings::REWARDS;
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
    CelestialChart,
}

impl Survey {
    pub(super) fn valid(&self) -> bool {
        (1..=16).contains(&self.areas.len())
            && self.areas.iter().all(SelfTarget::valid)
            && (self.selection != Selection::CelestialChart || self.constellation_site().is_some())
    }

    pub fn constellation_site(&self) -> Option<&SelfTarget> {
        match self.areas.as_slice() {
            [site]
                if self.selection == Selection::CelestialChart && site.minimum == site.maximum =>
            {
                Some(site)
            }
            _ => None,
        }
    }

    pub(super) fn valid_constellation(&self, callback: &super::RewardCallback) -> bool {
        let Some(site) = self.constellation_site() else {
            return self.selection != Selection::CelestialChart;
        };
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Site {
            key: &'static str,
            position: crate::quest::world_callbacks::Position,
        }
        static SITES: std::sync::LazyLock<Option<[Site; 3]>> = std::sync::LazyLock::new(|| {
            let rows: [Site; 3] = serde_json::from_str(include_str!(
                "../../../../../../content/quests/constellation-sites.json"
            ))
            .ok()?;
            let mut keys = std::collections::BTreeSet::new();
            let mut positions = std::collections::BTreeSet::new();
            rows.iter()
                .all(|row| {
                    !row.key.is_empty() && keys.insert(row.key) && positions.insert(row.position)
                })
                .then_some(rows)
        });
        callback.quest == REWARDS.tides
            && callback.carried_item.as_deref() == Some(REWARDS.chart)
            && SITES.as_ref().is_some_and(|rows| {
                rows.iter()
                    .any(|row| row.key == callback.key && row.position == site.minimum)
            })
    }

    /// The report timestamp identifies the commission across reconnects. Each floor
    /// selects a reachable authored site inside the detector rectangle. The first
    /// commission keeps any existing in-bounds target.
    pub fn presence(&self, character: &[u8; 16], reported_at: i64) -> Option<(i32, i32, i16)> {
        if self.selection != Selection::Personal {
            return None;
        }
        let floor = self.areas.first()?.minimum.floor;
        let mut hash = Sha256::new();
        hash.update(character);
        hash.update(floor.to_le_bytes());
        if reported_at != 0 {
            hash.update(reported_at.to_le_bytes());
        }
        let digest = hash.finalize();
        let draw = usize::from(u16::from_le_bytes([digest[0], digest[1]]));
        let center = |area: &SelfTarget| {
            let x = (i32::from(area.minimum.x) + i32::from(area.maximum.x)) / 2;
            let y = (i32::from(area.minimum.y) + i32::from(area.maximum.y)) / 2;
            ((REWARDS.min_x..=REWARDS.max_x).contains(&x)
                && (REWARDS.min_y..=REWARDS.max_y).contains(&y))
            .then_some((x, y, -i16::from(floor)))
        };
        let sites = self.areas.len();
        (0..sites).find_map(|offset| center(&self.areas[(draw + offset) % sites]))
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
        if dx.abs() < f64::from(REWARDS.near) && dy.abs() < f64::from(REWARDS.near) {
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
        let distance = if squared >= f64::from(REWARDS.very_far_squared) {
            "very far to the"
        } else if squared >= f64::from(REWARDS.far_squared) {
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
#[path = "survey_tests.rs"]
mod tests;
