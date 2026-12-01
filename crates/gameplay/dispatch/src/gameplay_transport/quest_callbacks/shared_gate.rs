//! Prepare a shared World observation in the movement turn and read it under the durable fence.
use super::*;
use crate::durability::{DurabilityError, quest_world_callback::shared_count};

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static TIMED_GATE_READ: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

impl ComposedFreshAdmission<'_, '_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn prepare_shared_switch_gate(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        map: &BundleMap,
        gate: &oteryn_gameplay_quests::quest::shared_switches::Gate,
        key: u64,
        revision: u64,
        cause: QuestCause,
        expected: MovementPositionSnapshot,
    ) -> Option<QuestWorldContext> {
        let context = QuestWorldContext {
            map_revision: crate::map::overlay::map_revision(map.overlay.base()),
            content_revision: format!(
                "sha256:{}",
                hex(&runtime.content_pin().server_artifact_digest())
            ),
            placement_context: runtime.content_pin().frame_binding_digest().to_vec(),
            reset_epoch: self.reset_epoch,
            actor_placement: actor.placement_identity(),
            movement_revision: expected.revision(),
            party: Vec::new(),
        };
        let mut records = self.states.quest_callbacks.records.lock().ok()?;
        let pending = records.entry(session).or_insert(Pending {
            actor,
            session,
            expected,
            callback: gate.key.into(),
            key,
            revision,
            cause,
            origin: None,
            context: None,
            paid_arrivals: Vec::new(),
            flame: None,
            ingress_settled: false,
            participants: Vec::new(),
            projection_target: None,
            flame_effect_sent: false,
            selected_tool: None,
            fenced_scene: None,
            gate_admitted: false,
            nest_spawn: None,
            tomb: None,
        });
        if pending.actor != actor
            || pending.expected != expected
            || pending.key != key
            || pending.revision != revision
            || pending.cause != cause
            || pending.callback != gate.key
            || pending
                .context
                .as_ref()
                .is_some_and(|original| original != &context)
        {
            return None;
        }
        Some(pending.context.get_or_insert(context).clone())
    }

    pub(super) async fn read_shared_switch_gate(
        &self,
        permit: &SpellLanePermit,
        gate: &oteryn_gameplay_quests::quest::shared_switches::Gate,
        fence: CurrentCharacterGameplayFence,
        native: &crate::content::native_gameplay::NativeGameplayState,
        context: QuestWorldContext,
    ) -> Result<Option<shared_count::Observation>, DurabilityError> {
        let retry_step = self
            .states
            .quest_callbacks
            .records
            .lock()
            .ok()
            .and_then(|records| {
                let pending = records.get(&fence.game_session_id)?;
                match pending.cause {
                    QuestCause::Step(step) if pending.gate_admitted => Some(step),
                    _ => None,
                }
            });
        let observed = self
            .root
            .read_shared_switch_count(
                permit,
                self.character,
                self.holder,
                fence,
                native,
                shared_count::Request {
                    gate: gate.key.into(),
                    retry_step,
                    context,
                },
            )
            .await;
        #[cfg(test)]
        if let Ok(Some(observation)) = &observed
            && observation.count >= gate.required
            && let Ok(barrier) = TIMED_GATE_READ.try_with(std::sync::Arc::clone)
        {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        observed
    }

    pub(super) fn admit_shared_switch_gate(
        &self,
        session: GameSessionId,
        gate: &oteryn_gameplay_quests::quest::shared_switches::Gate,
        started: u64,
        result: Result<Option<shared_count::Observation>, DurabilityError>,
    ) -> bool {
        let decision = match result {
            // The optional flag is a canonical one-way completion fact observed
            // for this actor in the same fenced statement snapshot as the count.
            Ok(Some(observed)) if observed.committed_step || observed.personal_completion => {
                Some(true)
            }
            Ok(Some(observed)) => {
                let elapsed = self.owner_now().get().saturating_sub(started);
                // Anchor the bridge before the RPC, conservatively subtracting all
                // service time. A possibly expired positive read remains pending.
                if observed.count >= gate.required
                    && observed.next_change_unix_ms.is_none_or(|due| {
                        due.saturating_sub(observed.observed_at_unix_ms)
                            .saturating_mul(1000)
                            <= i64::try_from(elapsed).unwrap_or(i64::MAX)
                    })
                {
                    None
                } else {
                    Some(observed.count >= gate.required)
                }
            }
            Ok(None) => Some(false),
            Err(error) => {
                #[cfg(test)]
                eprintln!("SHARED_GATE read error: {error:?}");
                #[cfg(not(test))]
                let _ = error;
                None
            }
        };
        let (Some(allowed), Ok(mut records)) =
            (decision, self.states.quest_callbacks.records.lock())
        else {
            return false;
        };
        if allowed && gate.progress.is_some() {
            let Some(record) = records.get_mut(&session) else {
                return false;
            };
            record.gate_admitted = true;
        } else {
            records.remove(&session);
        }
        allowed
    }
}
