//! Source Soulpit entrances and USE-only arena exit.
//! Crystal 201189f871d23597b82caf88fd611454a2ddefb8:
//! data-global/scripts/actions/soulpit/soulpit_entrance.lua:1-57;
//! data-global/scripts/actions/soulpit/soulpit_arena_exit.lua:8-16.
use super::super::ComposedFreshAdmission;
use super::super::connection::{UseCommand, UseOutcome};
use super::handoff_owner::NativeSoulpitOwner as _;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ExactActorRef, GameSessionId, MovementPositionSnapshot};
use crate::map::view::MapFacts;
use oteryn_gameplay_dispatch_activities::gameplay_transport::soulpit::passages::native;
use oteryn_gameplay_domain::domain::soulpit::{PassageTrigger, SoulpitPassage, soulpit_passage};
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn soulpit_lobby_step(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        entered: MovementPositionSnapshot,
    ) -> MovementPositionSnapshot {
        self.activities()
            .soulpit_lobby_step(permit, actor, session, entered)
            .await
    }

    /// Resolve the authenticated map target before invoking the existing Instance return
    /// owner. A source coordinate alone never proves actor, session, scope or membership.
    pub(in crate::gameplay_transport) async fn use_soulpit_exit(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        target: &WorldObjectTarget,
    ) -> Option<UseOutcome> {
        let map = self.bundle_map()?;
        let generation = self.active_generation?;
        let source = super::super::world_map::MapViewSource {
            overlay: &map.overlay,
            facts: &map.facts,
            content_generation: generation.identity().client_artifact_digest(),
            reset_epoch: self.reset_epoch,
        };
        let resolved =
            super::super::world_map::resolve_map_target(&source, target, |_| None::<()>).ok()?;
        if soulpit_passage(PassageTrigger::Use, resolved.pos) != Some(SoulpitPassage::ArenaExit) {
            return None;
        }
        let Some(permit) = self.optional_spell_lane_permit().await else {
            return Some(UseOutcome::rejected());
        };
        {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            let binding = runtime.binding();
            if runtime.owner_fence().is_err()
                || runtime.content_pin().client_artifact_digest()
                    != generation.identity().client_artifact_digest()
                || runtime.content_pin().server_artifact_digest()
                    != generation.identity().server_artifact_digest()
                || !command.item_fence.is_some_and(|fence| {
                    fence.game_session_id == command.game_session_id
                        && fence.runtime_scope == binding.runtime_scope()
                        && fence.scope_ownership_generation == binding.scope_generation()
                })
                || !runtime
                    .player_control_facts(actor, command.game_session_id)
                    .is_ok_and(|facts| facts.control_loss.is_none())
                || states.is_dead(actor)
                || !states.spell_idle(&runtime, actor, command.game_session_id)
                // Acquiring the lane may have awaited while the map target was
                // removed or hidden. Re-prove the complete target under the owner lock.
                || super::super::world_map::resolve_map_target(&source, target, |_| None::<()>).is_err()
                || map.facts.object_revision(resolved.placement_key) != target.expected_revision
            {
                return Some(UseOutcome::rejected());
            }
            let Some(position) = runtime
                .read_actor_position(actor)
                .ok()
                .and_then(|p| native(p.position()))
            else {
                return Some(UseOutcome::rejected());
            };
            if !super::super::map_door::reachable(position, resolved.pos) {
                return Some(super::outcome(UseDisposition::TooFar));
            }
            if !self
                .states
                .world_gate
                .lock()
                .is_ok_and(|mut gate| gate.admit(actor, self.clock_origin.elapsed()))
            {
                return Some(super::outcome(UseDisposition::Exhausted));
            }
        }
        // The handoff owner takes its complete admission lane and revalidates the
        // current Instance membership/session. Never retain this lane across it.
        drop(permit);
        let Some(owner) = self.states.boss_activity_handoff.get() else {
            return Some(UseOutcome::rejected());
        };
        Some(
            match owner
                .return_from_soulpit(self, actor, command.game_session_id, command.command_id)
                .await
            {
                Ok(()) => super::outcome(UseDisposition::Committed),
                Err(()) => UseOutcome::rejected(),
            },
        )
    }
}
