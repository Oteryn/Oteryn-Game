//! One current shared World observation under the existing frozen movement turn.
use super::*;
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::shared_gate::TIMED_GATE_READ;
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::shared_gate::{GateObservation};

impl ComposedFreshAdmission<'_, '_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn admit_shared_switch_gate(
        &self,
        permit: &SpellLanePermit,
        context: QuestWorldContext,
        actor: ExactActorRef,
        session: GameSessionId,
        gate: &oteryn_gameplay_quests::quest::shared_switches::Gate,
        key: u64,
        revision: u64,
        cause: QuestCause,
        fence: Option<CurrentCharacterGameplayFence>,
        expected: MovementPositionSnapshot,
    ) -> Option<GateObservation> {
        self.quests()
            .admit_shared_switch_gate(
                permit, context, actor, session, gate, key, revision, cause, fence, expected,
            )
            .await
    }
}
