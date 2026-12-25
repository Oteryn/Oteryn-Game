//! Fishing sites whose exact source objects belong to a selected reset layer.
use crate::daily::DailyWorldChanges;
use serde::Deserialize;
use std::sync::OnceLock;

const FLOWING: &str = "river_runs_deep/flowing";
const DRY: &str = "river_runs_deep/dry";

pub(crate) fn river_layer(flowing: bool) -> &'static str {
    if flowing { FLOWING } else { DRY }
}

#[derive(Debug)]
pub struct FishingSite {
    layer: &'static str,
    pub water: u16,
    pub spent: u16,
    pub fish: u16,
    yield_per_100_000: u32,
    pub decay_ms: i64,
    pub quest: &'static str,
    pub track: &'static str,
    pub transition: &'static str,
    pub achievement: &'static str,
}

pub static RIVER: FishingSite = FishingSite {
    layer: FLOWING,
    water: 13989,
    spent: 13988,
    fish: 13992,
    // Crystal fishing.lua:167-172 rolls one percent after a successful cast.
    yield_per_100_000: 1000,
    decay_ms: 1_200_000,
    quest: "oteryn:quest.authored.river_runs_deep_mini_world_change",
    track: "oteryn:quest-progress/world-change-journal/river_runs_deep/caught",
    transition: "oteryn:quest-transition/world-change-fishing/river_runs_deep",
    achievement: "oteryn:achievement/desert_fisher",
};

pub fn site_for_appearance(appearance: u16) -> Option<&'static FishingSite> {
    [&RIVER]
        .into_iter()
        .find(|site| site.water == appearance || site.spent == appearance)
}

#[derive(Deserialize)]
struct Layers {
    layers: Vec<Layer>,
}

#[derive(Deserialize)]
struct Layer {
    key: String,
    tiles: Vec<Tile>,
}

#[derive(Deserialize)]
struct Tile {
    position: (u16, u16, u8),
    entries: Vec<(u16, Option<u16>, Option<u16>)>,
}

impl FishingSite {
    /// Roll the selected site's yield after the rod and bait checks succeed.
    pub fn yield_item(&self, roll: u32) -> Option<u16> {
        (1..=self.yield_per_100_000)
            .contains(&roll)
            .then_some(self.fish)
    }

    pub fn admits_layer(&self, layer: &str) -> bool {
        self.layer == layer
    }

    pub fn admits_placement(&self, placement: u64) -> bool {
        static LAYERS: OnceLock<Option<Layers>> = OnceLock::new();
        if placement >> 48 != 0 {
            return false;
        }
        let position = (
            (placement >> 32) as u16,
            (placement >> 16) as u16,
            (placement >> 8) as u8,
        );
        let ordinal = usize::from(placement as u8);
        LAYERS
            .get_or_init(|| {
                serde_json::from_str(include_str!(
                    "../../../../content/encounters/world-changes/layers.json"
                ))
                .ok()
            })
            .as_ref()
            .is_some_and(|layers| {
                layers
                    .layers
                    .iter()
                    .find(|l| l.key == self.layer)
                    .is_some_and(|layer| {
                        layer.tiles.iter().any(|tile| {
                            tile.position == position
                                && tile.entries.get(ordinal) == Some(&(self.water, None, None))
                        })
                    })
            })
    }

    pub fn admits_day(&self, day: &DailyWorldChanges, placement: u64) -> bool {
        day.reset_epoch != 0
            && day.layers().iter().any(|layer| self.admits_layer(layer))
            && self.admits_placement(placement)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variant_fishing_requires_the_flowing_reset_and_exact_source_object()
    -> Result<(), Box<dyn std::error::Error>> {
        let boundary = u64::try_from((269_u128 << 64).div_ceil(1000))?;
        let wet = DailyWorldChanges::roll(1, 1, 1, |_| boundary - 1);
        let dry = DailyWorldChanges::roll(2, 1, 2, |_| boundary);
        let layers: Layers = serde_json::from_str(include_str!(
            "../../../../content/encounters/world-changes/layers.json"
        ))?;
        let (x, y, z) = layers
            .layers
            .iter()
            .find(|layer| layer.key == FLOWING)
            .and_then(|layer| layer.tiles.first())
            .ok_or("source water")?
            .position;
        let tile = (u64::from(x) << 32) | (u64::from(y) << 16) | (u64::from(z) << 8);
        assert!(RIVER.admits_day(&wet, tile));
        assert!(dry.layers().contains(&DRY));
        assert!(!RIVER.admits_day(&dry, tile));
        assert!(!RIVER.admits_day(&wet, tile | 1));
        assert!(!RIVER.admits_day(&wet, tile | (1 << 48)));
        assert_eq!(RIVER.yield_item(1000), Some(RIVER.fish));
        assert_eq!(RIVER.yield_item(1001), None);
        assert_eq!(RIVER.yield_item(0), None);
        let mut legacy = serde_json::to_value(wet)?;
        legacy
            .as_object_mut()
            .ok_or("day record")?
            .remove("river_flowing");
        let legacy: DailyWorldChanges = serde_json::from_value(legacy)?;
        assert!(!RIVER.admits_day(&legacy, tile));
        assert!(!legacy.layers().contains(&DRY));
        assert!(legacy.map_layers().contains(&DRY));
        Ok(())
    }
}
