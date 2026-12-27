//! Detached consumption of the actual MonsterMap commit's original33949 cohort.
//! The world queue survives every SQL cancellation and owns the same reserved
//! Creature slot; no Player session or fresh movement census participates.

use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::movement::monster_map::{SourceCreatureStepParent, SourceCreatureStepQueue};
use oteryn_protocol_oteryn::zones_nologout::ServerMessage;
use std::sync::Arc;

pub enum Selection {
    Through(u64),
    Parent(SourceCreatureStepParent),
}

impl Selection {
    #[allow(clippy::result_unit_err)]
    pub fn accepts(
        &self,
        queue: &SourceCreatureStepQueue,
        runtime: &ChannelRuntimeV1,
    ) -> Result<bool, ()> {
        match self {
            Self::Through(through) => queue
                .next_due_us(runtime)
                .map_err(|_| ())
                .map(|due| due.is_some_and(|due| due <= *through)),
            Self::Parent(parent) => queue.continues_same_pass(runtime, parent).map_err(|_| ()),
        }
    }
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn drain_source_creature_ground_steps(
        &self,
        permit: &SpellLanePermit,
        through_us: u64,
    ) -> Result<(), oteryn_gameplay_dispatch_core::gameplay_transport::source_death::KillDrainError>
    {
        self.drain_selected_source_creature_ground_steps(permit, Selection::Through(through_us))
            .await
    }

    pub async fn drain_source_creature_ground_steps_for_pass<P: std::any::Any + Send + Sync>(
        &self,
        permit: &SpellLanePermit,
        parent: &Arc<P>,
    ) -> Result<(), oteryn_gameplay_dispatch_core::gameplay_transport::source_death::KillDrainError>
    {
        let parent: SourceCreatureStepParent = parent.clone();
        self.drain_selected_source_creature_ground_steps(permit, Selection::Parent(parent))
            .await
    }

    pub async fn drain_selected_source_creature_ground_steps(
        &self,
        permit: &SpellLanePermit,
        selection: Selection,
    ) -> Result<(), oteryn_gameplay_dispatch_core::gameplay_transport::source_death::KillDrainError>
    {
        let queue = Arc::clone(&self.states.spell_states.lock().await.spite_steps.creatures);
        let bound = queue.pending_items().map_err(|_| ())?;
        for _ in 0..bound {
            let selected = {
                let runtime = self.runtime.lock().await;
                selection.accepts(&queue, &runtime)?
            };
            if !selected {
                return Ok(());
            }
            let pending = queue.front().map_err(|_| ())?.ok_or(())?;
            if let Some(step) = pending.escort() {
                let catalogue = self.quest_catalogue.as_deref().ok_or(())?;
                let mut fences = Vec::with_capacity(step.recipients().len());
                for recipient in step.recipients() {
                    if let Some(fence) = self.current_quest_fence(recipient.session).await? {
                        fences.push(fence);
                    }
                }
                let mut slots = Vec::with_capacity(fences.len());
                for fence in &fences {
                    slots.push(
                        self.revision_sequencer
                            .try_acquire(fence.character_id)
                            .ok_or(())?,
                    );
                }
                let credited = self
                    .root
                    .commit_escort_step(
                        permit,
                        self.character,
                        self.holder,
                        step,
                        &fences,
                        catalogue,
                    )
                    .await;
                for mut slot in slots {
                    slot.observe_endgame_progression();
                }
                let credited = credited.map_err(|_| ())?;
                {
                    let mut runtime = self.runtime.lock().await;
                    queue
                        .publish_known_escort_outcome(&mut runtime, &pending)
                        .map_err(|_| ())?;
                }
                for session in credited {
                    self.states
                        .server_messages
                        .send_current(session, ServerMessage::Advance(step.rule().notice.clone()));
                    self.host.refresh_quest_session(session, false).await;
                }
                continue;
            }
            let input = pending.input().ok_or(())?;
            let removed = match self
                .root
                .commit_source_ground_step(permit, self.character, self.holder, input)
                .await
            {
                Ok(outcome) => outcome.removed,
                Err(error) => {
                    if !oteryn_gameplay_dispatch_core::gameplay_transport::source_callback_ended(
                        "creature_step",
                        &error,
                    ) {
                        return Err(error.into());
                    }
                    // The refused removal changed no Item: publish it as the source's miss.
                    false
                }
            };
            let mut runtime = self.runtime.lock().await;
            queue
                .publish_known_item_outcome(&mut runtime, &pending, removed)
                .map_err(|_| ())?;
            if removed {
                self.states.loop_ground.invalidate();
            }
        }
        let runtime = self.runtime.lock().await;
        if selection.accepts(&queue, &runtime)? {
            return Err(oteryn_gameplay_dispatch_core::gameplay_transport::source_death::KillDrainError::local(()));
        }
        Ok(())
    }
}
