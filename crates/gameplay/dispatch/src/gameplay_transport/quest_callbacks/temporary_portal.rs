//! Plain carried Use projections for shared, temporary quest entrances.
use super::*;
use crate::content::item_ref::ItemDefinitionIndex;
use crate::map::{
    facts::TemporaryQuestPortal,
    view::{EntryFacts, compose_tile},
};
use oteryn_protocol_oteryn::world_map::MapDefinition;
use oteryn_world_bundle::bundle::TerrainKind;

pub(in crate::gameplay_transport) struct CarriedPortal {
    pub item: &'static str,
    pub(in crate::gameplay_transport) portal: TemporaryQuestPortal,
    object: &'static str,
    ground: &'static [u16],
    opened: &'static str,
    occupied: &'static str,
    opening_effect: u16,
}

// Crystal 201189f8 and Canary 47dfd51f, the_cursed_crystal/actions_Misc.lua:3–6,42–64
// and movements_StepIn_CursedCrystal.lua:16–24.
pub(in crate::gameplay_transport) static CARRIED_PORTALS: std::sync::LazyLock<[CarriedPortal; 1]> =
    std::sync::LazyLock::new(|| {
        [CarriedPortal {
            item: PORTAL_CONTENT.item,
            portal: TemporaryQuestPortal {
                min: TilePos {
                    x: PORTAL_CONTENT.min.0,
                    y: PORTAL_CONTENT.min.1,
                    floor: PORTAL_CONTENT.min.2,
                },
                max: TilePos {
                    x: PORTAL_CONTENT.max.0,
                    y: PORTAL_CONTENT.max.1,
                    floor: PORTAL_CONTENT.max.2,
                },
                appearance: PORTAL_CONTENT.appearance,
                action: PORTAL_CONTENT.action,
                destination: TilePos {
                    x: PORTAL_CONTENT.destination.0,
                    y: PORTAL_CONTENT.destination.1,
                    floor: PORTAL_CONTENT.destination.2,
                },
                duration_us: PORTAL_CONTENT.duration_us,
                arrival_effect: PORTAL_CONTENT.arrival_effect,
            },
            object: PORTAL_CONTENT.object,
            // The retained B3 lake uses the other shallow-water appearances (629–634).
            ground: &PORTAL_CONTENT.ground,
            opened: PORTAL_CONTENT.opened,
            occupied: PORTAL_CONTENT.occupied,
            opening_effect: PORTAL_CONTENT.opening_effect,
        }]
    });

impl CarriedPortal {
    pub(in crate::gameplay_transport) fn open(
        &self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        index: &ItemDefinitionIndex,
        session: GameSessionId,
        at: MovementLocalPosition,
    ) -> UseDisposition {
        let Some(pos) = native(at).filter(|pos| self.portal.contains(*pos)) else {
            return UseDisposition::NothingToUse;
        };
        let Some(map) = owner.bundle_map() else {
            return UseDisposition::Rejected;
        };
        let now = owner.owner_now().get();
        if map
            .facts
            .next_movement_decay_time()
            .is_some_and(|due| due <= now)
        {
            map.facts.expire_movement_items(now);
        }
        let facts = map.facts.pinned();
        let Ok(Some(current)) = compose_tile(&map.overlay, &facts, pos) else {
            return UseDisposition::Rejected;
        };
        if !current.entries.iter().any(|entry| {
            entry.facts.terrain_kind == Some(TerrainKind::Ground)
                && self.ground.contains(&entry.facts.appearance_id)
        }) {
            return UseDisposition::NothingToUse;
        }
        for x in self.portal.min.x..=self.portal.max.x {
            for y in self.portal.min.y..=self.portal.max.y {
                match compose_tile(
                    &map.overlay,
                    &facts,
                    TilePos {
                        x,
                        y,
                        floor: pos.floor,
                    },
                ) {
                    Ok(Some(tile))
                        if tile
                            .entries
                            .iter()
                            .any(|entry| entry.facts.appearance_id == self.portal.appearance) =>
                    {
                        owner
                            .states
                            .chat
                            .push_quest_feedback(session, self.occupied);
                        return UseDisposition::NotPossible;
                    }
                    Err(_) => return UseDisposition::Rejected,
                    _ => {}
                }
            }
        }
        let Some(reference) = index
            .revision(self.object)
            .and_then(|revision| index.definition_ref("Item", self.object, revision))
        else {
            return UseDisposition::Rejected;
        };
        let entry = EntryFacts {
            definition: MapDefinition::Item(reference),
            appearance_id: self.portal.appearance,
            terrain_kind: None,
            blocks_projectile: false,
            pickupable: false,
            bound: true,
            count: 1,
            sub_type: 0,
        };
        drop(facts);
        if !map
            .facts
            .create_temporary_quest_portal(&self.portal, pos, entry, now)
        {
            return UseDisposition::Rejected;
        }
        map.facts.emit_movement_effect(pos, self.opening_effect);
        owner.states.chat.push_quest_feedback(session, self.opened);
        UseDisposition::Committed
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PortalContent<'a> {
    min: (u16, u16, i8),
    max: (u16, u16, i8),
    destination: (u16, u16, i8),
    item: &'a str,
    object: &'a str,
    opened: &'a str,
    occupied: &'a str,
    appearance: u16,
    action: u16,
    duration_us: u64,
    ground: [u16; 11],
    arrival_effect: u16,
    opening_effect: u16,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static PORTAL_CONTENT: std::sync::LazyLock<PortalContent<'static>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../content/quests/carried-portal.json"
        ))
        .expect("invalid carried-portal content")
    });
#[test]
fn embedded_portal_content_loads() {
    std::sync::LazyLock::force(&PORTAL_CONTENT);
}

#[test]
fn loads_portal_content() {
    assert!(CARRIED_PORTALS[0].portal.min.x <= CARRIED_PORTALS[0].portal.max.x);
}
