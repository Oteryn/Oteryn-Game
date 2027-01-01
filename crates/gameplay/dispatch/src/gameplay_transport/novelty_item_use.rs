//! Ordinary USE -> the shared consume/transform receipt -> existing condition and chat owners.
use super::ComposedFreshAdmission;
use super::connection::{UseCommand, UseOutcome};
use super::item_view::ItemKey;
use crate::durability::consume_transform::{ConsumeTransformRequest, ConsumeTransformResult};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::ExactActorRef;
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent};

use oteryn_gameplay_dispatch_items::gameplay_transport::novelty_item_use::outcome;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::novelty_item_use::{
    BEFORE_NOVELTY_WRITE, NOVELTY_PROBE_COMMIT_LOSS,
};

#[path = "novelty_ground_use.rs"]
mod ground;
#[path = "novelty_item_pending.rs"]
mod pending;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn publish_watch_time(&self, command: UseCommand) -> Result<(), ()> {
        let now = super::connection::FreshAdmissionAuthority::world_clock_utc_ms(self).ok_or(())?;
        let minute = crate::world_clock::WorldClockSource::new(
            crate::world_clock::DEFAULT_WORLD_CLOCK_EPOCH_UTC_MS,
        )
        .tibian_minute(now)
        .ok_or(())?;
        self.states.chat.push_quest_feedback(
            command.game_session_id,
            &format!("The time is {}:{:02}.", minute / 60, minute % 60),
        );
        Ok(())
    }

    pub(super) fn use_channel_watch(
        &self,
        runtime: &crate::foundation::ChannelRuntimeV1,
        actor: ExactActorRef,
        command: UseCommand,
        fence: CurrentCharacterItemFence,
        intent: &UseIntent,
    ) -> Result<Option<UseOutcome>, ()> {
        if intent.use_with.is_some()
            || intent.use_with_map_item.is_some()
            || intent.use_with_position.is_some()
        {
            return Ok(None);
        }
        if !runtime
            .player_control_facts(actor, command.game_session_id)
            .is_ok_and(|facts| facts.control_loss.is_none())
            || !runtime
                .bound_attacker_lease(actor, command.game_session_id)
                .is_ok_and(|lease| {
                    lease.character_id().as_bytes() == fence.character_id.as_bytes()
                        && lease.generation() == fence.character_lease_generation
                })
            || runtime.binding().runtime_scope() != fence.runtime_scope
            || runtime.binding().scope_generation() != fence.scope_ownership_generation
        {
            return Ok(Some(outcome(UseDisposition::Rejected)));
        }
        self.publish_watch_time(command)?;
        Ok(Some(outcome(UseDisposition::Committed)))
    }

    pub(super) async fn use_event_item_impl(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: UseIntent,
        source: Option<ItemKey>,
        visible_target: bool,
    ) -> Result<Option<UseOutcome>, ()> {
        if matches!(source, Some(ItemKey::MapBase { .. }))
            && let Some(result) = self
                .use_map_consumable(actor, command, &intent, source)
                .await?
        {
            return Ok(Some(result));
        }
        self.items()
            .use_event_item_impl(actor, command, intent, source, visible_target)
            .await
    }

    pub(in crate::gameplay_transport) async fn finish_novelty_item(
        &self,
        actor: ExactActorRef,
        request: &ConsumeTransformRequest,
        receipt: ConsumeTransformResult,
    ) -> Result<UseOutcome, ()> {
        if receipt.disposition != UseDisposition::Committed
            && let Some(text) = receipt
                .effects
                .get("refusal")
                .and_then(serde_json::Value::as_str)
        {
            self.states
                .chat
                .push_quest_feedback(request.command.game_session_id(), text);
        }
        let (runtime, mut states) =
            super::lock_runtime_and_spell_states(&self.runtime, &self.states.spell_states).await;
        let clue = states.pending_item_effects.iter().find_map(|memo| {
            (memo.actor == actor && memo.request.command == request.command)
                .then_some(memo.lantern_clue)
                .flatten()
        });
        if let Some((effects, position)) =
            states.settle_novelty_effect(&runtime, actor, request, &receipt)?
        {
            if effects.ground.is_some() {
                self.states.loop_ground.invalidate();
            }
            if let Some(oteryn_gameplay_items::novelty_items::PersonalChange::Food(seconds)) =
                effects
                    .personal
                    .as_ref()
                    .and_then(|personal| personal.change)
            {
                use oteryn_gameplay_dispatch_items::gameplay_transport::item_use::cues;
                let cue = cues::of_use(
                    &oteryn_gameplay_dispatch_core::gameplay_transport::item_use::Effect::Food {
                        seconds,
                        speech: None, // publish_item_speech below owns the words.
                    },
                );
                cues::publish(
                    &self.states.chat,
                    &runtime,
                    &mut states,
                    actor,
                    request.command.game_session_id(),
                    cue,
                );
            }
            states.publish_novelty_visuals(&runtime, actor, position, &effects);
            self.light_firework(&effects);
            self.states.chat.publish_item_speech(
                &runtime,
                actor,
                request.command.game_session_id(),
                &effects,
            );
            if let Some(notice) = effects
                .personal
                .as_ref()
                .and_then(|personal| personal.notice.as_deref())
            {
                self.states
                    .chat
                    .push_quest_feedback(request.command.game_session_id(), notice);
            }
            if let Some(clue) = clue {
                self.states
                    .chat
                    .push_quest_feedback(request.command.game_session_id(), clue);
            }
        }
        Ok(outcome(receipt.disposition))
    }
}
