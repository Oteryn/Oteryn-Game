//! Crystal201189 boss_lever.lua:337-338 / teleport.lua:5-27: Ahau's
//! Player-only STEP exit is a shared Instance return, never a Channel teleport.

use crate::durability::activity_handoff::ActivityNativeStepExit;
use crate::foundation::{ExactActorRef, GameSessionId, RuntimeScopeRefV1};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession;
use oteryn_gameplay_dispatch_core::gameplay_transport::native_activity::NativeActivityOutcome;
use oteryn_gameplay_dispatch_core::gameplay_transport::source_boss_exit::SourceBossExitProof;
use oteryn_gameplay_entities::carrier::native_translation_events::CommittedMovementOccurrence;
pub fn portal_tile(trigger: crate::content::LogicalCell) -> Option<crate::map::overlay::TilePos> {
    Some(crate::map::overlay::TilePos {
        x: u16::try_from(trigger.x).ok()?,
        y: u16::try_from(trigger.y).ok()?,
        floor: i8::try_from(trigger.z.checked_neg()?).ok()?,
    })
}

pub fn has_portal(
    map: &crate::map::boot::BundleMap,
    tile: crate::map::overlay::TilePos,
    appearance: u16,
) -> bool {
    use crate::map::view::MapFacts;
    map.facts
        .movement_items(tile)
        .iter()
        .any(|entry| entry.facts.appearance_id == appearance)
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    #[allow(clippy::result_unit_err)]
    pub async fn emit_source_boss_exit_effect(&self, admitted: AdmittedSession) -> Result<u64, ()> {
        let actor = admitted.runtime_actor.ok_or(())?;
        let mut runtime = self.runtime.lock().await;
        runtime.owner_fence().map_err(|_| ())?;
        if !runtime
            .player_control_facts(actor, admitted.game_session_id)
            .is_ok()
        {
            return Err(());
        }
        let at = oteryn_gameplay_dispatch_core::gameplay_transport::bundle_map_position::bundle_map_position(&mut runtime, self.movement_cells(), actor).ok_or(())?;
        let cursor = at
            .map
            .facts
            .movement_effects_since(0)
            .last()
            .map_or(0, |row| row.0);
        let pos = crate::map::overlay::TilePos {
            x: at.at.x.try_into().map_err(|_| ())?,
            y: at.at.y.try_into().map_err(|_| ())?,
            floor: at.at.floor.try_into().map_err(|_| ())?,
        };
        if !at.map.facts.emit_movement_effect(pos, 11) {
            return Err(());
        }
        Ok(cursor)
    }
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// The durable death receipt precedes the Instance-local portal projection.
    pub async fn publish_source_death_portal(&self, creature: &str) -> bool {
        let runtime = self.runtime.lock().await;
        let scope = runtime.binding().runtime_scope();
        let Some(registered) = self
            .host
            .activity_runtime(scope, runtime.binding().scope_generation().get())
        else {
            return false;
        };
        let Some(key) = registered.template.as_ref() else {
            return false;
        };
        let Some(template) = self.host.activity_template(&key.key, &key.revision) else {
            return false;
        };
        if runtime.owner_fence().is_err() || template.creature_key() != creature {
            return false;
        }
        let Some(exit) = template.exit_teleporter() else {
            return false;
        };
        let (Some(appearance), Some(tile), Some(map)) = (
            exit.death_portal(),
            portal_tile(exit.trigger()),
            self.bundle_map(),
        ) else {
            return false;
        };
        if map.overlay.runtime_scope() != scope {
            return false;
        }
        has_portal(map, tile, appearance)
            || map
                .facts
                .create_movement_item(tile, appearance, 11, || true)
    }

    /// Flush the existing position owner's immutable receipt only after the
    /// caller finished its pace bookkeeping and released its movement guards.
    pub async fn source_boss_exit_after_movement(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        moved_to: Option<oteryn_protocol_oteryn::world_spatial::WorldSpatialObservation>,
    ) {
        if !matches!(actor.runtime_scope(), RuntimeScopeRefV1::Instance { .. })
            || moved_to.is_none()
        {
            return;
        }
        let movement = {
            let runtime = self.runtime.lock().await;
            let Ok(Some(movement)) = runtime.committed_movement_occurrence(actor) else {
                return;
            };
            if runtime.read_actor_position(actor) != Ok(movement.after())
                || self.wire_observation(&runtime, movement.after().position()) != moved_to
            {
                return;
            }
            movement
        };
        self.source_boss_exit_movement(actor, session, movement)
            .await;
    }

    /// Observe physical Player movement after all owned movement guards are released.
    pub async fn source_boss_exit_movement(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        movement: CommittedMovementOccurrence,
    ) {
        let Some(admitted) = self.host.activity_connection(session) else {
            return;
        };
        let Some(fence) = admitted.item_fence else {
            return;
        };
        let Some(registered) = self
            .host
            .activity_runtime(fence.runtime_scope, fence.scope_ownership_generation.get())
        else {
            return;
        };
        let Some(key) = registered.template.as_ref() else {
            return;
        };
        let Some(template) = self.host.activity_template(&key.key, &key.revision) else {
            return;
        };
        let Some(exit) = template.exit_teleporter() else {
            return;
        };
        let proof = {
            let runtime = self.runtime.lock().await;
            let Some(native_step) =
                ActivityNativeStepExit::from_current_owner(&runtime, actor, session, movement)
            else {
                return;
            };
            if let Some(appearance) = exit.death_portal()
                && !self
                    .bundle_map()
                    .zip(portal_tile(exit.trigger()))
                    .is_some_and(|(map, tile)| has_portal(map, tile, appearance))
            {
                return;
            }
            SourceBossExitProof {
                native_step,
                actor,
                session,
                exit,
            }
        };
        {
            let runtime = self.runtime.lock().await;
            let pin = runtime.content_pin();
            if !proof.matches(&runtime, admitted)
                || template.room().frame_binding().digest() != pin.frame_binding_digest()
                || template.room().map_revision_digest() != pin.map_revision_digest()
                || template.room().compiled().server_digest() != pin.server_artifact_digest()
                || template.room().compiled().client_digest() != pin.client_artifact_digest()
            {
                return;
            }
        }
        let retry =
            oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(
                self.root,
            );
        let returned = retry
            .retry_unavailable(async || {
                self.host.return_source_boss_exit(admitted, proof.clone())
                    .await
                    .map_err(|()| oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal::Unavailable)
            })
            .await;
        match returned {
            Ok(NativeActivityOutcome::Committed(commit)) => {
                if self.host.publish_activity_commit(&commit).is_err() {
                    oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                        "source_boss_exit_projection_retry",
                    );
                }
            }
            Ok(NativeActivityOutcome::Refused(_)) | Err(_) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                    "source_boss_exit_return_deferred",
                )
            }
        }
    }
}
