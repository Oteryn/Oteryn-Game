//! The Herald's source attack runs on the private Instance AI clock.

use crate::content::bosses::activity_template::herald::{HERALD_AREA, HeraldRedFloors};
use crate::durability::creature_source_items::HeraldFieldClear;
use crate::gameplay_transport::host::{CombatHost, CombatOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::herald_fire_fields::HeraldFloorReset;
use oteryn_gameplay_dispatch_core::gameplay_transport::herald_fire_fields::Plate;
use std::sync::Arc;

pub fn red_floors(map: &crate::map::boot::BundleMap) -> Option<[Plate; 3]> {
    use crate::map::overlay::TilePos;
    use crate::map::view;
    use crate::map::view::EntrySource;
    let plate = |(x, y)| {
        let tile = view::compose_tile(
            &map.overlay,
            &map.facts,
            TilePos {
                x,
                y,
                floor: -HERALD_AREA.z,
            },
        )
        .ok()??;
        tile.entries.into_iter().find_map(|entry| {
            let EntrySource::Base { placement_key, .. } = entry.source else {
                return None;
            };
            matches!(
                entry.facts.appearance_id,
                HeraldRedFloors::UNSTEPPED | HeraldRedFloors::STEPPED
            )
            .then_some((placement_key, entry.facts))
        })
    };
    let [first, second, third] = HeraldRedFloors::PLATES.map(plate);
    Some([first?, second?, third?])
}

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    pub fn stage_herald_red_floor_step(
        &self,
        runtime: &crate::foundation::ChannelRuntimeV1,
        states: &mut oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates,
        source: HeraldRedFloors,
        actor: crate::foundation::ExactActorRef,
        session: crate::foundation::GameSessionId,
        step: crate::foundation::MovementPositionSnapshot,
    ) -> bool {
        use crate::map::facts::MovementSpeech;
        use crate::map::view::MapFacts;
        let at = step.position();
        let Some(pos) = crate::content::bundle_spell_tiles::tile_pos(crate::content::LogicalCell {
            x: at.x,
            y: at.y,
            z: i32::from(at.floor),
        }) else {
            return false;
        };
        let Some(index) = HeraldRedFloors::PLATES
            .iter()
            .position(|cell| pos.floor == -HERALD_AREA.z && *cell == (pos.x, pos.y))
        else {
            return false;
        };
        let Some(map) = self.host.bundle_map() else {
            return false;
        };
        let Some(plates) = red_floors(map) else {
            return false;
        };
        let (key, mut floor) = plates[index];
        if floor.appearance_id != HeraldRedFloors::UNSTEPPED {
            return false;
        }
        let Ok(clear) =
            HeraldFieldClear::from_committed_step(runtime, source, actor, session, step)
        else {
            return false;
        };
        floor.appearance_id = HeraldRedFloors::STEPPED;
        if !map.facts.apply_quest_callback(
            key,
            map.facts.object_revision(key),
            floor,
            &[],
            &[],
            false,
            None,
        ) {
            return false;
        }
        map.facts.emit_movement_speech(MovementSpeech {
            speaker: actor,
            position: pos,
            talk_type: 36,
            text: HERALD_AREA.speech.into(),
            captured_name: self.states.chat.speaker_name(session).and_then(|name| {
                oteryn_protocol_oteryn::entity_names::EntityDisplayName::new(&name).ok()
            }),
        });
        let mut plates = plates;
        plates[index].1 = floor;
        if plates
            .iter()
            .all(|(_, facts)| facts.appearance_id == HeraldRedFloors::STEPPED)
        {
            states.herald_field_schedule.floor_reset =
                Some(Arc::new(HeraldFloorReset { clear, plates }));
            return true;
        }
        false
    }
}
