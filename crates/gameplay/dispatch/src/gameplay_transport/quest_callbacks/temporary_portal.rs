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
pub(in crate::gameplay_transport) const CARRIED_PORTALS: &[CarriedPortal] = &[CarriedPortal {
    item: "oteryn:item.tibia.i21554",
    portal: TemporaryQuestPortal {
        min: TilePos {
            x: 31957,
            y: 32935,
            floor: -9,
        },
        max: TilePos {
            x: 31966,
            y: 32942,
            floor: -9,
        },
        appearance: 7804,
        action: 35001,
        destination: TilePos {
            x: 31961,
            y: 32938,
            floor: -10,
        },
        duration_us: 10_000_000,
        arrival_effect: 11,
    },
    object: "oteryn:item.tibia.i7804",
    // The retained B3 lake uses the other shallow-water appearances (629–634).
    ground: &[629, 630, 631, 632, 633, 634, 4809, 4810, 4811, 4812, 4813],
    opened: "As you ring the bell, an unearthly sound rises and the lake begins to whirl.",
    occupied: "A vortex already exists in this area.",
    opening_effect: 24,
}];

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
