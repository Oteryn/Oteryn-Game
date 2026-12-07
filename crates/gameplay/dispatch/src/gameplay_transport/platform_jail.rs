//! Reconcile the Game Enforcement store through the same Channel actor owner
//! used by admission, ordinary movement and map projection.
use super::*;
use crate::durability::character_last_position::{LastPositionCell, LastVitals};
use crate::durability::platform_streams::enforcement::{
    JailPlacement, JailPlacementResult, JailReconciliation,
};
use crate::foundation::{CharacterId, CharacterLease, MovementLocalPosition};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn sync_jail(&self, admitted: AdmittedSession, joining: bool) -> bool {
        if !self.states.platform_jail_enabled {
            return true;
        }
        let (Some(fence), Some(actor)) = (admitted.item_fence, admitted.runtime_actor) else {
            return false;
        };
        let crate::foundation::RuntimeScopeRefV1::Channel {
            world_id,
            channel_id,
        } = fence.runtime_scope
        else {
            return true;
        };
        if world_id != self.world_id
            || channel_id != self.channel_id
            || fence.game_session_id != admitted.game_session_id
            || fence.connection_generation.get() != admitted.continuity.connection_generation
        {
            return false;
        }
        let Ok(character) = CharacterId::decode(fence.character_id.as_bytes()) else {
            return false;
        };
        let Ok(lease) = CharacterLease::new(character, fence.character_lease_generation) else {
            return false;
        };
        let require_fence = joining
            || self
                .runtime
                .try_lock()
                .map_or(true, |runtime| runtime.jail_cell(actor).is_some());
        let sync = || {
            self.root.reconcile_platform_jail(
                self.character,
                self.holder,
                fence,
                require_fence,
                |placement| {
                    self.place_jail_actor(actor, admitted.game_session_id, lease, placement)
                },
            )
        };
        let outcome = if joining {
            let Ok(retry) = AdmissionRetryBudget::for_foreground_command(self.root) else {
                return false;
            };
            retry
                .retry_unavailable(async || {
                    sync()
                        .await
                        .map_err(|_| connection::AdmissionRefusal::Unavailable)
                })
                .await
                .ok()
        } else {
            sync().await.ok()
        };
        match outcome {
            Some(JailReconciliation::Confined | JailReconciliation::NoWork) => true,
            Some(JailReconciliation::Unrestricted) => {
                let mut runtime = self.runtime.lock().await;
                runtime.jail_cell(actor).is_none()
                    || (runtime.player_slot_matches_lease(actor, admitted.game_session_id, lease)
                        && runtime
                            .finish_jail_release(actor, admitted.game_session_id)
                            .is_ok())
            }
            Some(JailReconciliation::Deferred) | None => false,
        }
    }

    fn place_jail_actor(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        lease: CharacterLease,
        placement: JailPlacement,
    ) -> JailPlacementResult {
        let Ok(mut runtime) = self.runtime.try_lock() else {
            return JailPlacementResult::Deferred;
        };
        if runtime.unfenced_player_lease(actor, session) != Ok(Some(lease)) {
            return JailPlacementResult::Deferred;
        }
        let Ok(expected) = runtime.read_actor_position(actor) else {
            return JailPlacementResult::Deferred;
        };
        let (cell, confined, position_persisted) = match placement {
            JailPlacement::Confine {
                cell,
                position_persisted,
            } => (movement_cell(cell), true, position_persisted),
            JailPlacement::Release(cell) => (movement_cell(cell), false, false),
        };
        if position_persisted
            && runtime.has_jail_confinement(actor, cell)
            && expected.position() == cell
        {
            return JailPlacementResult::Present;
        }
        if self.source_boss_publishing(session)
            || self
                .states
                .quest_callbacks
                .source_boss_reserves_position(cell)
            || crate::map::floor::is_teleport(
                self.movement_cells(),
                crate::content::LogicalCell {
                    x: cell.x,
                    y: cell.y,
                    z: i32::from(cell.floor),
                },
            )
        {
            return JailPlacementResult::Deferred;
        }
        let Ok(states) = self.states.spell_states.try_lock() else {
            return JailPlacementResult::Deferred;
        };
        if states.is_dead(actor) || states.has_pending_spell_commit(actor, session) {
            return JailPlacementResult::Deferred;
        }
        let Some(state) = states.get(&runtime, actor, session) else {
            return JailPlacementResult::Deferred;
        };
        let vitals = state
            .saved_vitals()
            .and_then(|(health, mana)| LastVitals::new(health, mana));
        let rest = state.bed_rest_snapshot(self.owner_now().get());
        let native_doors;
        let closed: &dyn crate::map::floor::CellBlocker = if let Some(map) = self.bundle_map() {
            &map.facts
        } else {
            let Ok(doors) = self.door.try_lock() else {
                return JailPlacementResult::Deferred;
            };
            native_doors = doors;
            native_doors.blocking_cells()
        };
        let Ok(proof) = crate::map::floor::prepare_quest_encounter_member(
            &runtime,
            self.movement_cells(),
            actor,
            session,
            expected,
            cell,
            false,
            closed,
            true,
        ) else {
            return JailPlacementResult::Deferred;
        };
        let Ok(placed) = runtime.commit_jail_placement(actor, session, cell, confined, proof)
        else {
            return JailPlacementResult::Deferred;
        };
        let mut record = self.placed_record(&runtime, placed.position());
        record.record.vitals = vitals;
        record.record.rest = Some(rest);
        JailPlacementResult::Relocated(record)
    }
}

fn movement_cell(cell: LastPositionCell) -> MovementLocalPosition {
    MovementLocalPosition {
        x: cell.x,
        y: cell.y,
        floor: cell.floor,
    }
}
