//! A reward door reads the actual once-claim and commits through the native door book.

use crate::foundation::{
    ChannelRuntimeV1, MovementLocalPosition, MovementPositionSnapshot, SourceStepCommitProof,
};
use crate::foundation::{ExactActorRef, GameSessionId};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::boot::BundleMap;
use crate::map::door::DoorUse;
use crate::map::overlay::TilePos;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::underwater_drown::underwater;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::local;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::native;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_object::UseDisposition;

pub fn commit_reward_door_step(
    runtime: &mut ChannelRuntimeV1,
    proof: impl SourceStepCommitProof,
    open: bool,
    toggle: impl FnOnce() -> Option<DoorUse>,
) -> Result<MovementPositionSnapshot, UseDisposition> {
    let mut toggle_result = None;
    runtime
        .commit_source_step_and_project(proof, || {
            toggle_result = toggle();
            matches!(toggle_result, Some(DoorUse::Toggled { open: actual, .. }) if actual == open)
        })
        .map_err(|_| match toggle_result {
            Some(DoorUse::Stale) => UseDisposition::StaleState,
            _ => UseDisposition::Rejected,
        })
}

pub fn destination_of(target: TilePos) -> MovementLocalPosition {
    local(Position {
        x: target.x,
        y: target.y,
        floor: target.floor,
    })
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    #[allow(
        clippy::too_many_arguments,
        reason = "the selected native door and sealed movement share one owner turn"
    )]
    pub fn execute_reward_door(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        map: &BundleMap,
        key: u64,
        expected_revision: u64,
        optional_pvp: Option<bool>,
    ) -> UseDisposition {
        let Some((target, _)) = crate::map::view::placement_of(key) else {
            return UseDisposition::Rejected;
        };
        let doors = map.facts.doors();
        if !doors.contains(key) {
            return UseDisposition::Rejected;
        }
        let Ok(expected) = runtime.read_actor_position(actor) else {
            return UseDisposition::Rejected;
        };
        let Some(origin) = native(expected.position()) else {
            return UseDisposition::Rejected;
        };
        let level = states
            .get(runtime, actor, session)
            .map_or(0, |s| s.character_facts().level);
        let toggle_for_step = || doors.toggle(key, expected_revision, false, level, true);
        if !doors.blocks(target) {
            let Ok(census) = runtime.positioned_actor_census() else {
                return UseDisposition::Rejected;
            };
            let occupants = census
                .iter()
                .filter(|(_, at, _)| at.position() == destination_of(target))
                .collect::<Vec<_>>();
            if occupants.len() > 1 || map.overlay.has_added_item(target) {
                return UseDisposition::Occupied;
            }
            if let Some((who, expected, who_session)) = occupants.first().copied() {
                let blocked = who_session.is_some_and(|s| {
                    oteryn_gameplay_dispatch_core::gameplay_transport::pvp_live::locks::pz_blocked(
                        states,
                        *who,
                        s,
                        self.owner_now(),
                    )
                });
                let access = who_session.map(|session| {
                    oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::PlayerDoorAccess {
                        inner: doors,
                        level: states
                            .get(runtime, *who, session)
                            .map(|state| state.character_facts().level),
                        states: &self.states,
                        session,
                    }
                });
                let Ok(proof) = crate::map::floor::prepare_quest_door_displacement(
                    runtime,
                    &self.movement_cells,
                    doors,
                    key,
                    *who,
                    *expected,
                    crate::map::floor::DoorOccupant {
                        pz_blocked: blocked,
                        player: access
                            .as_ref()
                            .map(|access| access as &dyn crate::map::floor::CellBlocker),
                    },
                ) else {
                    return UseDisposition::NotPossible;
                };
                let snapshot = match commit_reward_door_step(runtime, proof, false, toggle_for_step)
                {
                    Ok(snapshot) => snapshot,
                    Err(disposition) => return disposition,
                };
                if let Some(who_session) = who_session {
                    states.stage_special_movement_step(
                        runtime,
                        map,
                        *who,
                        *who_session,
                        self.owner_now().get(),
                        Some(expected.position()),
                        snapshot.position(),
                        optional_pvp,
                    );
                    states.stage_underwater_step(
                        runtime,
                        *who,
                        *who_session,
                        self.owner_now().get(),
                        underwater(map, expected.position()),
                        underwater(map, snapshot.position()),
                    );
                }
                return UseDisposition::Committed;
            }
            let occupied =
                oteryn_gameplay_dispatch_core::gameplay_transport::map_door::doorway_occupied(
                    runtime, actor, origin, target,
                );
            return match doors.toggle(key, expected_revision, occupied, level, true) {
                Some(DoorUse::Toggled { .. }) => UseDisposition::Committed,
                Some(DoorUse::Occupied) => UseDisposition::Occupied,
                Some(DoorUse::Stale) => UseDisposition::StaleState,
                Some(DoorUse::Locked) => UseDisposition::Locked,
                None => UseDisposition::Rejected,
            };
        }
        let blocked =
            oteryn_gameplay_dispatch_core::gameplay_transport::pvp_live::locks::pz_blocked(
                states,
                actor,
                session,
                self.owner_now(),
            );
        let Ok(proof) = crate::map::floor::prepare_quest_door_opening(
            runtime,
            &self.movement_cells,
            map,
            actor,
            session,
            expected,
            key,
            blocked,
        ) else {
            return UseDisposition::NotPossible;
        };
        let snapshot = match commit_reward_door_step(runtime, proof, true, toggle_for_step) {
            Ok(snapshot) => snapshot,
            Err(disposition) => return disposition,
        };
        states.stage_special_movement_step(
            runtime,
            map,
            actor,
            session,
            self.owner_now().get(),
            Some(expected.position()),
            snapshot.position(),
            optional_pvp,
        );
        states.stage_underwater_step(
            runtime,
            actor,
            session,
            self.owner_now().get(),
            underwater(map, expected.position()),
            underwater(map, snapshot.position()),
        );
        UseDisposition::Committed
    }
}
