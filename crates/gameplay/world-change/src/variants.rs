//! Reset-selected physical variants consumed by the existing daily map owner.
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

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
            let group: VariantGroup = serde_json::from_str(include_str!(
                "../../../../content/encounters/world-changes/nomads-camps.json"
            ))
            .map_err(|_| "invalid Nomad camp source")?;
            if !group
                .variants
                .iter()
                .map(|v| v.key.as_str())
                .eq(NomadCamp::ALL.map(NomadCamp::key))
            {
                return Err("Nomad camp list differs from the reset owner");
            }
            Ok(group)
        })
        .as_ref()
        .map_err(|e| *e)?;
    Ok(Projection {
        group,
        selected: selected.map(|camp| camp as usize),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{daily::DailyWorldChanges, decision::NativeDecision, owner::is_active};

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
