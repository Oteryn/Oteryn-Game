//! Prepare a shared World observation in the movement turn and read it under the durable fence.
use super::*;
use crate::durability::{DurabilityError, quest_world_callback::shared_count};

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
        });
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
        self.root
            .read_shared_switch_count(
                permit,
                self.character,
                self.holder,
                fence,
                native,
                shared_count::Request {
                    gate: gate.key.into(),
                    context,
                },
            )
            .await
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
            Ok(Some(observed)) if observed.personal_completion => Some(true),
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
        if let Some(allowed) = decision {
            if let Ok(mut records) = self.states.quest_callbacks.records.lock() {
                records.remove(&session);
            }
            allowed
        } else {
            false
        }
    }
}
