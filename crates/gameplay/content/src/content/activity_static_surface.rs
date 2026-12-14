//! Closed source-owned static activity geometry. These keys grant no Item identity.
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
#[path = "activity_static_surface_pin.rs"]
mod pin;
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StaticSurfaceFacts {
    pub source_id: u16,
    pub block_solid: bool,
    pub blocks_projectile: bool,
    pub ground: Option<(bool, u16)>,
}
#[derive(Deserialize)]
struct Registry {
    source_revision: String,
    technical_terrain_keys: Vec<String>,
    records: Vec<Record>,
}
#[derive(Deserialize)]
struct Record {
    source_item_id: u16,
    identity: Identity,
    policy: Policy,
}
#[derive(Deserialize)]
struct Identity {
    family: String,
    key: String,
    revision: String,
}
#[derive(Deserialize)]
struct Policy {
    ground: bool,
    ground_speed: u16,
    block_solid: bool,
    block_projectile: bool,
    movable: bool,
    pickupable: bool,
    dynamic_kind: Option<String>,
}
fn parse_records(bytes: &[u8]) -> Option<BTreeMap<String, StaticSurfaceFacts>> {
    if super::digest::sha256(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()
        != pin::REGISTRY_SHA256
    {
        return None;
    }
    let registry: Registry = serde_json::from_slice(bytes).ok()?;
    if registry.source_revision != "201189f871d23597b82caf88fd611454a2ddefb8"
        || registry.records.len() != pin::REGISTRY_RECORDS
    {
        return None;
    }
    let mut result = BTreeMap::new();
    let mut source_ids = BTreeSet::new();
    for record in registry.records {
        let family = if record.policy.ground {
            "Terrain"
        } else {
            "WorldObject"
        };
        let prefix = if record.policy.ground {
            "terrain"
        } else {
            "world-object"
        };
        if record.identity.family != family
            || record.identity.revision != "definition-r1"
            || record.identity.key != format!("oteryn:{prefix}.tibia.i{}", record.source_item_id)
            || record.policy.movable
            || record.policy.pickupable
            || record.policy.dynamic_kind.is_some()
            || !source_ids.insert(record.source_item_id)
        {
            return None;
        }
        let facts = StaticSurfaceFacts {
            source_id: record.source_item_id,
            block_solid: record.policy.block_solid,
            blocks_projectile: record.policy.block_projectile,
            ground: record
                .policy
                .ground
                .then_some((!record.policy.block_solid, record.policy.ground_speed)),
        };
        if result.insert(record.identity.key, facts).is_some() {
            return None;
        }
    }
    Some(result)
}
fn records() -> Option<&'static BTreeMap<String, StaticSurfaceFacts>> {
    static RECORDS: OnceLock<Option<BTreeMap<String, StaticSurfaceFacts>>> = OnceLock::new();
    RECORDS
        .get_or_init(|| {
            parse_records(include_bytes!(
                "../../../../../content/world/source-static-definitions.json"
            ))
        })
        .as_ref()
}

pub fn qualified_static_surface(key: &str) -> Option<StaticSurfaceFacts> {
    records()?.get(key).copied()
}
/// A source-only static binding never substitutes for a native Item reference.
pub fn qualified_static_binding(family: &str, key: &str, revision: &str, source_id: u32) -> bool {
    qualified_static_surface(key).is_some_and(|facts| {
        revision == "definition-r1"
            && u32::from(facts.source_id) == source_id
            && family
                == if facts.ground.is_some() {
                    "Terrain"
                } else {
                    "WorldObject"
                }
    })
}

/// Compact map-only definition id shared with the bundle compiler. Never an ItemRef.
pub fn static_surface_definition_id(key: &str) -> Option<u32> {
    qualified_static_surface(key)?;
    static IDS: OnceLock<Option<BTreeMap<String, u32>>> = OnceLock::new();
    IDS.get_or_init(|| {
        let registry: Registry = serde_json::from_slice(include_bytes!(
            "../../../../../content/world/source-static-definitions.json"
        ))
        .ok()?;
        if !registry
            .technical_terrain_keys
            .windows(2)
            .all(|keys| keys[0] < keys[1])
        {
            return None;
        }
        registry
            .technical_terrain_keys
            .into_iter()
            .enumerate()
            .map(|(index, key)| Some((key, u32::try_from(index).ok()?)))
            .collect()
    })
    .as_ref()?
    .get(key)
    .copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn m25_static_cohort_requires_exact_source_packet_without_item_aliases() -> Result<(), String> {
        let bytes = include_bytes!("../../../../../content/world/source-static-definitions.json");
        let facts = parse_records(bytes).ok_or("qualified complete static source packet")?;
        assert_eq!(facts.len(), 296);
        let cohort: Vec<_> = facts
            .values()
            .filter(|fact| pin::M25_SOURCE_IDS.contains(&fact.source_id))
            .collect();
        assert_eq!(cohort.len(), 76);
        assert_eq!(
            cohort.iter().filter(|fact| fact.ground.is_some()).count(),
            23
        );
        assert_eq!(
            cohort.iter().filter(|fact| fact.ground.is_none()).count(),
            53
        );
        for fact in cohort {
            assert_eq!(
                qualified_static_surface(&format!("oteryn:item.tibia.i{}", fact.source_id)),
                None
            );
        }
        for mutation in 0..3 {
            let mut altered: serde_json::Value =
                serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
            let rows = altered["records"].as_array_mut().ok_or("source records")?;
            let index = rows
                .iter()
                .position(|row| {
                    row["source_item_id"].as_u64().is_some_and(|id| {
                        u16::try_from(id)
                            .ok()
                            .is_some_and(|id| pin::M25_SOURCE_IDS.contains(&id))
                    })
                })
                .ok_or("actual M25 source row")?;
            match mutation {
                0 => rows[index]["policy"]["movable"] = true.into(),
                1 => rows[index]["identity"]["family"] = "Item".into(),
                _ => rows[index] = rows[(index + 1) % rows.len()].clone(),
            }
            assert_eq!(rows.len(), 296);
            let altered = serde_json::to_vec(&altered).map_err(|e| e.to_string())?;
            assert!(parse_records(&altered).is_none());
        }
        Ok(())
    }

    #[test]
    fn thalassara_trial_floor_retains_its_native_walkable_ground_speed() -> Result<(), &'static str>
    {
        let floor = qualified_static_surface("oteryn:terrain.tibia.i53910")
            .ok_or("published Thalassara trial floor")?;
        assert_eq!(floor.source_id, 53910);
        assert_eq!(floor.ground, Some((true, 100)));
        assert!(!floor.block_solid);
        Ok(())
    }

    #[test]
    fn kusumas_native_energy_vein_and_chamber_ornaments_remain_walkable() -> Result<(), &'static str>
    {
        for id in [28952, 28966, 28967, 38078, 38085, 39547] {
            let key = format!("oteryn:world-object.tibia.i{id}");
            let facts = qualified_static_surface(&key).ok_or("published Kusuma chamber object")?;
            assert_eq!(facts.source_id, id);
            assert!(facts.ground.is_none());
            assert!(!facts.block_solid);
            assert!(qualified_static_surface(&format!("oteryn:item.tibia.i{id}")).is_none());
        }
        Ok(())
    }

    #[test]
    fn marapur_research_plants_receive_native_map_definitions_without_item_aliases()
    -> Result<(), &'static str> {
        for id in [53532, 53542] {
            let key = format!("oteryn:world-object.tibia.i{id}");
            let facts = qualified_static_surface(&key).ok_or("published Marapur plant")?;
            assert_eq!(facts.source_id, id);
            assert_eq!(facts.ground, None);
            assert!(qualified_static_binding(
                "WorldObject",
                &key,
                "definition-r1",
                u32::from(id)
            ));
            assert!(static_surface_definition_id(&key).is_some());
            assert_eq!(
                qualified_static_surface(&format!("oteryn:item.tibia.i{id}")),
                None
            );
        }
        Ok(())
    }

    #[test]
    fn the_citadel_stone_door_has_the_native_solid_appearance() -> Result<(), &'static str> {
        const KEY: &str = "oteryn:world-object.tibia.i53380";
        let door = qualified_static_surface(KEY).ok_or("published Asura Citadel stone door")?;
        assert_eq!(door.source_id, 53380);
        assert_eq!(door.ground, None);
        assert!(door.block_solid);
        assert!(door.blocks_projectile);
        assert!(qualified_static_binding(
            "WorldObject",
            KEY,
            "definition-r1",
            53380
        ));
        assert_eq!(qualified_static_surface("oteryn:item.tibia.i53380"), None);
        Ok(())
    }

    #[test]
    fn the_storehouse_web_admits_a_native_step() -> Result<(), &'static str> {
        const KEY: &str = "oteryn:world-object.tibia.i12747";
        let web = qualified_static_surface(KEY).ok_or("published walkable storehouse web")?;
        assert_eq!(web.source_id, 12747);
        assert_eq!(web.ground, None);
        assert!(!web.block_solid);
        assert!(qualified_static_binding(
            "WorldObject",
            KEY,
            "definition-r1",
            12747
        ));
        assert_eq!(qualified_static_surface("oteryn:item.tibia.i12747"), None);
        Ok(())
    }

    #[test]
    fn static_primal_decoration_has_no_item_identity() -> Result<(), &'static str> {
        let facts = qualified_static_surface("oteryn:world-object.tibia.i39095")
            .ok_or("source-qualified Primal decoration policy")?;
        assert_eq!(facts.source_id, 39095);
        assert_eq!(facts.ground, None);
        assert_eq!(qualified_static_surface("oteryn:item.tibia.i39095"), None);
        assert_eq!(
            qualified_static_surface("oteryn:world-object.tibia.i39096"),
            None
        );
        Ok(())
    }
}
