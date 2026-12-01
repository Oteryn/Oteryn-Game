//! Reset-selected physical variants consumed by the existing daily map owner.
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::sync::OnceLock;

pub(crate) fn valid_position((_, _, floor): (u16, u16, i8)) -> bool {
    (0..=15).contains(&floor)
}

pub(crate) fn valid_spawn(creature: &str, respawn_ms: u64) -> bool {
    (1_000..=86_400_000).contains(&respawn_ms)
        && creature.starts_with("oteryn:creature.")
        && (17..=512).contains(&creature.len())
}

pub(crate) fn distinct_positions(positions: impl IntoIterator<Item = (u16, u16, i8)>) -> bool {
    let mut seen = BTreeSet::new();
    positions
        .into_iter()
        .all(|at| valid_position(at) && seen.insert(at))
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NomadCamp {
    NortheastShadowTomb,
    NortheastAncientRuinsTomb,
    SouthTarpitTomb,
    SouthAncientRuinsTomb,
}

impl NomadCamp {
    pub const ALL: [Self; 4] = [
        Self::NortheastShadowTomb,
        Self::NortheastAncientRuinsTomb,
        Self::SouthTarpitTomb,
        Self::SouthAncientRuinsTomb,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::NortheastShadowTomb => "northeast_shadow_tomb",
            Self::NortheastAncientRuinsTomb => "northeast_ancient_ruins_tomb",
            Self::SouthTarpitTomb => "south_tarpit_tomb",
            Self::SouthAncientRuinsTomb => "south_ancient_ruins_tomb",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Projection {
    pub group: &'static VariantGroup,
    pub selected: Option<usize>,
}

impl Projection {
    pub fn active(&self) -> Option<&Variant> {
        self.selected.and_then(|i| self.group.variants.get(i))
    }
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
pub struct VariantGroup {
    pub inactive_tiles: Vec<Tile>,
    pub replaced_spawns: Vec<Spawn>,
    pub variants: Vec<Variant>,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
pub struct Variant {
    pub key: String,
    pub tiles: Vec<Tile>,
    pub spawns: Vec<Spawn>,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Tile {
    pub position: (u16, u16, i8),
    pub flags: Option<u32>,
    pub entries: Vec<(u16, Option<u16>, Option<u16>)>,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
pub struct Spawn {
    pub position: (u16, u16, i8),
    pub creature: String,
    pub respawn_ms: u32,
}

pub fn nomads(selected: Option<NomadCamp>) -> Result<Projection, &'static str> {
    static GROUP: OnceLock<Result<VariantGroup, &'static str>> = OnceLock::new();
    let group = GROUP
        .get_or_init(|| {
            decode_nomads(include_str!(
                "../../../../content/encounters/world-changes/nomads-camps.json"
            ))
        })
        .as_ref()
        .map_err(|e| *e)?;
    Ok(Projection {
        group,
        selected: selected.map(|camp| camp as usize),
    })
}

fn decode_nomads(json: &str) -> Result<VariantGroup, &'static str> {
    let group: VariantGroup =
        serde_json::from_str(json).map_err(|_| "invalid Nomad camp source")?;
    if !group
        .variants
        .iter()
        .map(|v| v.key.as_str())
        .eq(NomadCamp::ALL.map(NomadCamp::key))
    {
        return Err("Nomad camp list differs from the reset owner");
    }
    let tiles = |rows: &[Tile]| {
        (1..=256).contains(&rows.len())
            && distinct_positions(rows.iter().map(|row| row.position))
            && rows.iter().all(|row| (1..=64).contains(&row.entries.len()))
    };
    let spawns = |rows: &[Spawn]| {
        (1..=256).contains(&rows.len())
            && distinct_positions(rows.iter().map(|row| row.position))
            && rows
                .iter()
                .all(|row| valid_spawn(&row.creature, u64::from(row.respawn_ms)))
    };
    if !tiles(&group.inactive_tiles)
        || !spawns(&group.replaced_spawns)
        || !group
            .variants
            .iter()
            .all(|v| tiles(&v.tiles) && spawns(&v.spawns))
    {
        return Err("invalid Nomad camp placements");
    }
    Ok(group)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{daily::DailyWorldChanges, decision::NativeDecision, owner::is_active};

    #[test]
    fn nomads_reject_invalid_home_floors_respawns_and_duplicates_at_decode()
    -> Result<(), serde_json::Error> {
        let source: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../content/encounters/world-changes/nomads-camps.json"
        ))?;
        let mut invalid = source.clone();
        invalid["variants"][0]["spawns"][0]["position"][2] = serde_json::json!(-128);
        assert!(decode_nomads(&invalid.to_string()).is_err());
        let mut invalid = source.clone();
        invalid["replaced_spawns"][0]["respawn_ms"] = serde_json::json!(0);
        assert!(decode_nomads(&invalid.to_string()).is_err());
        let mut invalid = source;
        invalid["variants"][0]["spawns"][1] = invalid["variants"][0]["spawns"][0].clone();
        assert!(decode_nomads(&invalid.to_string()).is_err());
        Ok(())
    }

    #[test]
    fn nomads_reset_draw_projects_one_camp_and_round_trips()
    -> Result<(), Box<dyn std::error::Error>> {
        let draw = |bucket: u128, count: u128| ((bucket << 64).div_ceil(count)) as u64;
        for (i, camp) in NomadCamp::ALL.into_iter().enumerate() {
            let day = DailyWorldChanges::roll(1, 1, 1, |purpose| match purpose {
                "nomads-active" => draw(798, 1000),
                "nomads-camp" => draw(i as u128, NomadCamp::ALL.len() as u128),
                _ => 0,
            });
            assert_eq!(day.nomads, Some(camp));
            let wire = serde_json::to_string(&NativeDecision::capture(&day))?;
            let stored: NativeDecision = serde_json::from_str(&wire)?;
            let restored = stored.restore().map_err(|e| format!("{e:?}"))?;
            let map = nomads(restored.nomads)?;
            assert_eq!(
                map.active().map(|variant| variant.key.as_str()),
                Some(camp.key())
            );
            for candidate in NomadCamp::ALL {
                assert_eq!(
                    is_active(&restored, &format!("nomads/{}", candidate.key())),
                    candidate == camp
                );
            }
        }
        let day = DailyWorldChanges::roll(1, 1, 1, |_| draw(799, 1000));
        assert!(nomads(day.nomads)?.active().is_none());
        let old = serde_json::to_string(&NativeDecision::capture(&day))?;
        assert!(!old.contains("nomads"));
        let old: NativeDecision = serde_json::from_str(&old)?;
        assert_eq!(old.restore().map_err(|e| format!("{e:?}"))?.nomads, None);
        Ok(())
    }
}
