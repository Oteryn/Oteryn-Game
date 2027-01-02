//! One current shared World observation under the existing frozen movement turn.

use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::quest_state::QuestCause;
use crate::durability::quest_world_callback::QuestWorldContext;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ExactActorRef, GameSessionId, MovementPositionSnapshot};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::Pending;

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static TIMED_GATE_READ: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

pub enum GateObservation {
    Closed,
    Open,
    OpenUntil(u64),
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    #[allow(clippy::too_many_arguments)]
    pub async fn admit_shared_switch_gate(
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
        let (Some(fence), QuestCause::Step(step), Some(native)) = (
            fence,
            cause,
            self.active_generation.and_then(|g| g.native_gameplay()),
        ) else {
            return None;
        };
        let retry_step = {
            let mut records = self.states.quest_callbacks.records.lock().ok()?;
            let pending = records.entry(session).or_insert(Pending {
                actor,
                session,
                expected,
                callback: gate.key.to_owned(),
                key,
                revision,
                cause,
                origin: None,
                context: None,
                paid_arrivals: Vec::new(),
                flame: None,
                gate_admitted: false,
                ingress_settled: false,
                nest_spawn: None,
                participants: Vec::new(),
                projection_target: None,
                ground_actors: None,
                flame_effect_sent: false,
                selected_tool: None,
                fenced_scene: None,
            });
            if pending.actor != actor
                || pending.expected != expected
                || pending.cause != cause
                || pending.key != key
                || pending.revision != revision
                || pending.callback != gate.key
            {
                return None;
            }
            if pending
                .context
                .as_ref()
                .is_some_and(|saved| saved != &context)
            {
                return None;
            }
            pending.context.get_or_insert_with(|| context.clone());
            pending.gate_admitted.then_some(step)
        };
        let result = self
            .root
            .read_shared_switch_count(
                permit,
                self.character,
                self.holder,
                fence,
                native,
                crate::durability::quest_world_callback::shared_count::Request {
                    gate: gate.key.to_owned(),
                    retry_step,
                    context,
                },
            )
            .await;
        match result {
            Ok(Some(observed)) if observed.committed_step || observed.personal_completion => {
                Some(GateObservation::Open)
            }
            Ok(Some(observed)) if observed.count >= gate.required => {
                let remaining = observed
                    .next_change_unix_ms?
                    .checked_sub(observed.observed_at_unix_ms)?;
                let owner_now = self.owner_now().get();
                let remaining = std::time::Duration::from_millis(u64::try_from(remaining).ok()?)
                    .saturating_sub(observed.statement_started.elapsed());
                let due = owner_now.checked_add(u64::try_from(remaining.as_micros()).ok()?)?;
                #[cfg(any(test, feature = "test-support"))]
                if let Ok(barrier) = TIMED_GATE_READ.try_with(std::sync::Arc::clone) {
                    barrier.0.notify_one();
                    barrier.1.notified().await;
                }
                Some(GateObservation::OpenUntil(due))
            }
            Ok(_) => Some(GateObservation::Closed),
            Err(_) => None,
        }
    }
}
