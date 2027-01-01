//! Core part of `gameplay_transport::composed_admission::objects`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod dropdown;

use super::*;
use crate::gameplay_transport::connection::UseCommand;
use crate::gameplay_transport::item_view::ItemKey;
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::world_object::UseDisposition;

impl AdmissionOwners<'_, '_, '_> {
    /// Whether a quest stage waits for this key in this door.
    pub fn quest_observes_key(
        &self,
        target: &oteryn_protocol_oteryn::world_object::WorldObjectTarget,
        action: u16,
    ) -> bool {
        use oteryn_gameplay_quests::quest::authored_bindings::Trigger;
        self.quest_catalogue
            .as_ref()
            .and_then(|catalogue| catalogue.authored_bindings())
            .is_some_and(|bindings| {
                bindings
                    .quests
                    .iter()
                    .flat_map(|quest| &quest.stages)
                    .any(|stage| {
                        matches!(&stage.trigger, Trigger::DoorUse { usage }
                            if usage.matches_opening(&target.placement, action))
                    })
            })
    }

    /// The door under a proven key, in one turn of the Channel. The caller holds the lane.
    pub async fn turn_key(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        map: &crate::map::boot::BundleMap,
        target: &oteryn_protocol_oteryn::world_object::WorldObjectTarget,
        action: u16,
        before_open: impl FnOnce(
            crate::map::door::KeyDoorOpening,
        ) -> crate::map::door::KeyDoorOpeningDecision,
    ) -> Result<(UseOutcome, Option<crate::map::door::KeyDoorOpening>), Option<Box<UseOutcome>>>
    {
        let mut runtime = self.runtime.lock().await;
        let Ok(mut states) = self.states.spell_states.try_lock() else {
            return Err(Some(Box::new(UseOutcome::rejected())));
        };
        if states.is_dead(actor)
            || !runtime
                .player_control_facts(actor, command.game_session_id)
                .is_ok_and(|facts| facts.control_loss.is_none())
        {
            return Err(Some(Box::new(UseOutcome::rejected())));
        }
        let position = runtime
            .borrow_movement_position()
            .read(actor)
            .map_err(|_| None)?
            .position();
        let actor_tile = (|| {
            Some(TilePos {
                x: u16::try_from(position.x).ok()?,
                y: u16::try_from(position.y).ok()?,
                floor: i8::try_from(position.floor).ok()?.checked_neg()?,
            })
        })()
        .ok_or(None)?;
        let mut door = None;
        let turned = map_door::use_key_checked(
            &map.overlay,
            &map.facts,
            runtime.content_pin().client_artifact_digest(),
            actor_tile,
            action,
            target,
            (
                |pos| {
                    door = Some(pos);
                    map_door::doorway_occupied(&runtime, actor, actor_tile, pos)
                },
                || {
                    self.states.world_gate.lock().is_ok_and(|mut gate| {
                        gate.admit_use_with(actor, self.clock_origin.elapsed())
                    })
                },
                before_open,
            ),
        );
        match (turned.0.disposition, turned.1.is_some(), door) {
            (UseDisposition::Committed, true, Some(door)) => {
                map_door::play_door_sound(&mut states, &runtime, actor, door, true);
            }
            // key_door.lua:46.
            (UseDisposition::KeyMismatch, ..) => self
                .states
                .chat
                .push_system_feedback(command.game_session_id, "The key does not match."),
            _ => {}
        }
        Ok(turned)
    }

    /// USE-WIRE-V1 reach (#162 5868482467): same floor, Chebyshev distance <=1 from any of the
    /// target's own collision cells, no line-of-sight check. A pure function so it is directly
    /// unit-testable independent of any Channel runtime: the qualified native entry room is too
    /// small (#935/#937: every accepted walkable cell is already within one step of the door) to
    /// exercise a genuine TOO_FAR case through real movement.
    pub fn use_object_reachable(
        actor_x: i32,
        actor_y: i32,
        actor_floor: i32,
        target_cells: &std::collections::BTreeSet<crate::content::LogicalCell>,
    ) -> bool {
        target_cells.iter().any(|cell| {
            oteryn_gameplay_items::reach::within_reach(
                (actor_x, actor_y, actor_floor),
                (cell.x, cell.y, cell.z),
            )
        })
    }

    /// C2 routing: the chest placement of `chest` that `placement` names, if any. The client
    /// names only the placement; the chest, its claim and its reward come from Content.
    pub fn chest_target<'c>(
        chest: &'c crate::content::CanonicalReferencePlayableContent,
        placement: &[u8],
    ) -> Option<&'c crate::content::PlacementRef> {
        chest
            .placements
            .iter()
            .find(|candidate| candidate.key.as_str().as_bytes() == placement)
    }
}

impl AdmissionOwners<'_, '_, '_> {
    pub async fn observe_object_overlay(
        &self,
    ) -> Option<oteryn_protocol_oteryn::world_object::WorldObjectOverlayEntry> {
        if self
            .rooms()
            .gate_source_world()
            .is_some_and(|room| room.source_world().is_some())
            || self.bundle_map().is_some()
        {
            return None;
        }
        let runtime = self.runtime.lock().await;
        let door = self.door.lock().await;
        Some(
            oteryn_protocol_oteryn::world_object::WorldObjectOverlayEntry {
                content_generation: runtime.content_pin().client_artifact_digest(),
                placement: door.placement_key().as_str().as_bytes().to_vec(),
                state: door.state_key().as_str().as_bytes().to_vec(),
                revision: door.revision(),
            },
        )
    }
}
