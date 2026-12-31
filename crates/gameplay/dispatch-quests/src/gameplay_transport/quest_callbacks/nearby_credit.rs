//! The storage credit of every other player near a committed Use, such as the lava pumps
//! of the Dangerous Depths, which open the way for the whole team at once.

use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::character_revision_sequencer::RevisionSlot;
use crate::durability::quest_state::{
    QuestCause, QuestTransitionOutcome, QuestTransitionRequest, SourceStepOccurrence,
};
use crate::foundation::{
    ChannelRuntimeV1, CommandId, CommandRef, ExactActorRef, GameSessionId, MovementLocalPosition,
};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::overlay::TilePos;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::local;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::script_debts::Payment;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Position};

pub fn near(at: MovementLocalPosition, centre: MovementLocalPosition, radius: u8) -> bool {
    at.floor == centre.floor
        && at.x.abs_diff(centre.x) <= u32::from(radius)
        && at.y.abs_diff(centre.y) <= u32::from(radius)
}

/// The other players of the Channel in reach, each once.
pub fn bystanders(
    runtime: &ChannelRuntimeV1,
    user: ExactActorRef,
    centre: MovementLocalPosition,
    radius: u8,
) -> Vec<GameSessionId> {
    runtime
        .positioned_melee_census_near([centre], u16::from(radius), [])
        .map(|rows| {
            rows.into_iter()
                .filter(|(actor, at, _)| *actor != user && near(at.position(), centre, radius))
                .filter_map(|(_, _, session)| session)
                .collect()
        })
        .unwrap_or_default()
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// A player whose current copy already shows every value needs no further receipt.
    pub fn holds_credit(&self, callback: &Callback, session: GameSessionId) -> bool {
        self.states.quest_sessions.lock().is_ok_and(|sessions| {
            sessions
                .get(&session)
                .and_then(|state| state.copy.as_ref())
                .is_some_and(|copy| {
                    callback.storage.iter().all(|state| {
                        copy.tracks()
                            .get(&state.track)
                            .is_some_and(|value| *value >= state.set)
                    })
                })
        })
    }

    /// Runs after the Use released its lane, slot and guards. Every credit is that
    /// Character's own fenced transaction, bound to the Use, so a repeat writes nothing.
    pub async fn credit_players_nearby(
        &self,
        callback: &Callback,
        source: TilePos,
        user: ExactActorRef,
        command: UseCommand,
    ) {
        let Some(radius) = callback.effects.credit_radius else {
            return;
        };
        let Ok(id) = CommandId::new(command.command_id) else {
            return;
        };
        let centre = local(Position {
            x: source.x,
            y: source.y,
            floor: source.floor,
        });
        let sessions = {
            let runtime = self.runtime.lock().await;
            bystanders(&runtime, user, centre, radius)
        };
        let occurrence = SourceStepOccurrence::nearby_use(
            CommandRef::new(command.game_session_id, id),
            &callback.key,
        );
        for session in sessions {
            if self.holds_credit(callback, session) {
                continue;
            }
            let Ok(Some(fence)) = self.current_quest_fence_durable(session).await else {
                oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                    "event=nearby_quest_credit_skipped reason=fence",
                );
                continue;
            };
            let slot = self.revision_sequencer.acquire(fence.character_id).await;
            self.credit_player(callback, fence, slot, occurrence).await;
        }
    }

    /// Commits the row's storage values for one player and answers whether that player has
    /// them now.
    pub async fn credit_player(
        &self,
        callback: &Callback,
        fence: CurrentCharacterGameplayFence,
        slot: RevisionSlot,
        occurrence: SourceStepOccurrence,
    ) -> bool {
        self.pay_credit(callback, fence, slot, occurrence).await == Payment::Paid
    }

    /// As [`Self::credit_player`], and tells a refusal from a try without an answer.
    pub async fn pay_credit(
        &self,
        callback: &Callback,
        fence: CurrentCharacterGameplayFence,
        mut slot: RevisionSlot,
        occurrence: SourceStepOccurrence,
    ) -> Payment {
        let Some(catalogue) = self.quest_catalogue.as_ref() else {
            return Payment::Refused;
        };
        let session = fence.game_session_id;
        let outcome = slot
            .commit_quest_transition_with_admission(
                self.root,
                self.character,
                self.holder,
                fence,
                QuestTransitionRequest {
                    transition_key: callback.key.clone(),
                    cause: QuestCause::NearbyUse(occurrence),
                },
                std::sync::Arc::clone(catalogue),
                &self.premium_coordinator,
            )
            .await;
        // Later script steps check the session copy before the periodic refresh.
        match &outcome {
            Ok(QuestTransitionOutcome::Committed(receipt)) => {
                self.apply_committed_quest_copy(session, true, receipt);
            }
            Ok(QuestTransitionOutcome::AlreadyCommitted(receipt)) => {
                self.apply_committed_quest_copy(session, false, receipt);
            }
            _ => {}
        }
        drop(slot);
        // The next talk or step of the player asks the copy: it may not miss the credit for long.
        self.schedule_unread_refresh(session);
        if let Err(error) = &outcome {
            oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                "event=nearby_quest_credit_skipped reason={error:?}"
            ));
        }
        Payment::of_transition(&outcome)
    }
}
