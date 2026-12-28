//! Plain carried Use projections for shared, temporary quest entrances.

use crate::content::item_ref::ItemDefinitionIndex;
use crate::foundation::{GameSessionId, MovementLocalPosition};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::facts::TemporaryQuestPortal;
use crate::map::overlay::TilePos;
use crate::map::view::{EntryFacts, compose_tile};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::native;
use oteryn_protocol_oteryn::world_map::MapDefinition;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_world_bundle::bundle::TerrainKind;

pub struct CarriedPortal {
    pub item: &'static str,
    pub portal: TemporaryQuestPortal,
    pub object: &'static str,
    pub ground: &'static [u16],
    pub opened: &'static str,
    pub occupied: &'static str,
    pub opening_effect: u16,
}

// Crystal 201189f8 and Canary 47dfd51f, the_cursed_crystal/actions_Misc.lua:3–6,42–64
// and movements_StepIn_CursedCrystal.lua:16–24.
pub static CARRIED_PORTALS: std::sync::LazyLock<[CarriedPortal; 1]> =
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
    pub fn open(
        &self,
        owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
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
pub struct PortalContent<'a> {
    pub min: (u16, u16, i8),
    pub max: (u16, u16, i8),
    pub destination: (u16, u16, i8),
    pub item: &'a str,
    pub object: &'a str,
    pub opened: &'a str,
    pub occupied: &'a str,
    pub appearance: u16,
    pub action: u16,
    pub duration_us: u64,
    pub ground: [u16; 11],
    pub arrival_effect: u16,
    pub opening_effect: u16,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static PORTAL_CONTENT: std::sync::LazyLock<PortalContent<'static>> =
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
pub fn loads_portal_content() {
    assert!(CARRIED_PORTALS[0].portal.min.x <= CARRIED_PORTALS[0].portal.max.x);
}
