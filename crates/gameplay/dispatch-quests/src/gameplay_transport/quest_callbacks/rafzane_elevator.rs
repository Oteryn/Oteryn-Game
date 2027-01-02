//! Native USE consumer for the Goblin Merchant elevator's retained winches.

use crate::foundation::{ExactActorRef, GameSessionId};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::boot::BundleMap;
use crate::map::overlay::TilePos;
use crate::map::view::MapFacts;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{UseCommand, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::lock_runtime_and_spell_states;
use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::underwater_drown::underwater;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::{local, native};
use oteryn_gameplay_quests::quest::goblin_merchant as elevator;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

/// The winches of the elevator.
pub fn is_winch(position: TilePos) -> bool {
    position.x == elevator::WINCH_X
        && position.y == elevator::UPPER.y
        && [elevator::UPPER.floor, elevator::LOWER.floor].contains(&position.floor)
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn use_rafzane_elevator(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        map: &BundleMap,
        target: &WorldObjectTarget,
    ) -> Option<UseOutcome> {
        let source = oteryn_gameplay_dispatch_core::gameplay_transport::world_map::MapViewSource {
            overlay: &map.overlay,
            facts: &map.facts,
            content_generation: self.active_generation?.identity().client_artifact_digest(),
            reset_epoch: self.reset_epoch,
        };
        let resolved =
            oteryn_gameplay_dispatch_core::gameplay_transport::world_map::resolve_map_target(
                &source,
                target,
                |_| None::<()>,
            )
            .ok()?;
        if !is_winch(resolved.pos) {
            return None;
        }
        let result = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            let Some((_permit, optional_pvp)) = self
                .host.command_special_movement_policy(actor, command.game_session_id, false)
                .await
            else {
                return UseDisposition::Rejected;
            };
            let (mut runtime, mut states) =
                lock_runtime_and_spell_states(&self.runtime, &self.states.spell_states).await;
            if !runtime
                .player_control_facts(actor, command.game_session_id)
                .is_ok_and(|f| f.control_loss.is_none())
                || states.is_dead(actor)
                || !states.spell_idle(&runtime, actor, command.game_session_id)
                || oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index(&runtime, self.active_generation)
                    .is_none()
                || map.facts.object_revision(resolved.placement_key) != target.expected_revision
            {
                return UseDisposition::Rejected;
            }
            let Ok(expected) = runtime.read_actor_position(actor) else {
                return UseDisposition::Rejected;
            };
            let Some(at) = native(expected.position()) else {
                return UseDisposition::Rejected;
            };
            if !oteryn_gameplay_dispatch_core::gameplay_transport::map_door::reachable(at, resolved.pos) {
                return UseDisposition::TooFar;
            }
            if !self
                .states
                .world_gate
                .lock()
                .is_ok_and(|mut gate| gate.admit(actor, self.clock_origin.elapsed()))
            {
                return UseDisposition::Exhausted;
            }
            let Some(base) =
                map.overlay
                    .base()
                    .tile(resolved.pos.x, resolved.pos.y, resolved.pos.floor)
            else {
                return UseDisposition::Rejected;
            };
            let Some(id) = base
                .ids()
                .iter()
                .zip(base.depths())
                .filter(|(_, d)| **d == 0)
                .nth(usize::from(resolved.ordinal))
                .map(|(id, _)| *id)
            else {
                return UseDisposition::Rejected;
            };
            let Some(winch) = map.facts.base_entry(resolved.pos, resolved.ordinal, id) else {
                return UseDisposition::Rejected;
            };
            let Some(plan) = map.facts.prepare_rafzane_elevator(
                map.overlay.base(),
                resolved.pos,
                winch.appearance_id,
            ) else {
                return UseDisposition::Rejected;
            };
            // The carrier has no same-tile stack order; as with native spell
            // targeting, only a sole occupant proves the source top creature.
            if !plan.calling
                && (at != plan.from
                    || !runtime
                        .is_sole_current_actor_on_cell(actor)
                        .unwrap_or(false))
            {
                self.states
                    .chat
                    .push_quest_feedback(command.game_session_id, elevator::REFUSAL);
                return UseDisposition::Rejected;
            }
            let from = local(Position {
                x: plan.from.x,
                y: plan.from.y,
                floor: plan.from.floor,
            });
            let landing = if plan.calling {
                plan.evacuation
            } else {
                plan.to
            };
            let to = local(Position {
                x: landing.x,
                y: landing.y,
                floor: landing.floor,
            });
            let closed = crate::map::floor::BundleDoors(map.facts.doors());
            let admits = |actor, session: Option<GameSessionId>, destination| {
                let blocked = session.is_some_and(|session| {
                    oteryn_gameplay_dispatch_core::gameplay_transport::pvp_live::locks::pz_blocked(&states, actor, session, self.owner_now())
                });
                crate::map::floor::quest_platform_landable(
                    &self.movement_cells,
                    destination,
                    blocked,
                    &closed,
                    plan.landing_walkable(&map.facts, map.overlay.base(), landing),
                )
            };
            let project = || plan.project(&map.facts, map.overlay.base());
            let moved = if plan.calling {
                runtime.commit_quest_platform_displacement(from, to, admits, project)
            } else {
                runtime.commit_quest_platform_ride(from, to, actor, admits, project)
            };
            let Ok(moved) = moved else {
                return UseDisposition::Rejected;
            };
            for movement in moved {
                if let Some(session) = movement.session {
                    states.stage_special_movement_step(
                        &runtime,
                        map,
                        movement.actor,
                        session,
                        self.owner_now().get(),
                        Some(movement.before.position()),
                        movement.after.position(),
                        optional_pvp,
                    );
                    states.stage_underwater_step(
                        &runtime,
                        movement.actor,
                        session,
                        self.owner_now().get(),
                        underwater(map, movement.before.position()),
                        underwater(map, movement.after.position()),
                    );
                }
            }
            let _ = map
                .facts
                .emit_movement_speech(crate::map::facts::MovementSpeech {
                    speaker: actor,
                    position: TilePos {
                        x: elevator::WINCH_X,
                        ..plan.from
                    },
                    talk_type: 36,
                    text: plan.sound.to_owned(),
                    captured_name: None,
                });
            UseDisposition::Committed
        })
        .await
        .unwrap_or(UseDisposition::Rejected);
        Some(UseOutcome {
            disposition: result,
            ..UseOutcome::rejected()
        })
    }
}

#[test]
#[allow(
    clippy::assertions_on_constants,
    reason = "the embedded content is a constant"
)]
pub fn loads_winch() {
    assert!(elevator::UPPER.floor != elevator::LOWER.floor);
}
