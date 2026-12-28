//! Core part of `gameplay_transport::source_boss_exit`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::connection::AdmittedSession;
use crate::content::bosses::activity_template::QualifiedBossExitTeleporter;
use crate::durability::activity_handoff::ActivityNativeStepExit;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::foundation::RuntimeScopeRefV1;
use oteryn_gameplay_entities::carrier::native_translation_events::CommittedMovementOccurrence;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceBossExitProof {
    pub native_step: ActivityNativeStepExit,
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub exit: QualifiedBossExitTeleporter,
}

impl SourceBossExitProof {
    pub fn matches(&self, runtime: &ChannelRuntimeV1, admitted: AdmittedSession) -> bool {
        let Some(fence) = admitted.item_fence else {
            return false;
        };
        runtime.owner_fence().is_ok()
            && matches!(
                runtime.binding().runtime_scope(),
                RuntimeScopeRefV1::Instance { .. }
            )
            && admitted.runtime_actor == Some(self.actor)
            && admitted.game_session_id == self.session
            && fence.runtime_scope == runtime.binding().runtime_scope()
            && fence.scope_ownership_generation == runtime.binding().scope_generation()
            && fence.game_session_id == self.session
            && fence.connection_generation.get() == admitted.continuity.connection_generation
            && runtime
                .bound_attacker_lease(self.actor, self.session)
                .is_ok_and(|lease| {
                    lease.character_id().as_bytes() == fence.character_id.as_bytes()
                        && lease.generation() == fence.character_lease_generation
                })
            && runtime
                .player_control_facts(self.actor, self.session)
                .is_ok()
            && ActivityNativeStepExit::from_current_owner(
                runtime,
                self.actor,
                self.session,
                self.movement(),
            )
            .as_ref()
                == Some(&self.native_step)
            && runtime.committed_movement_occurrence(self.actor) == Ok(Some(self.movement()))
            && runtime.read_actor_position(self.actor) == Ok(self.movement().after())
            && {
                let at = self.movement().after().position();
                let trigger = self.exit.trigger();
                at.x == trigger.x && at.y == trigger.y && i32::from(at.floor) == trigger.z
            }
    }
    pub fn movement(&self) -> CommittedMovementOccurrence {
        self.native_step.movement()
    }
    pub fn native_step(&self) -> ActivityNativeStepExit {
        self.native_step.clone()
    }
    pub fn destination(&self) -> crate::content::LogicalCell {
        self.exit.destination()
    }
}
