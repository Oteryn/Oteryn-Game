//! The storage credit of every other player near a committed Use, such as the lava pumps
//! of the Dangerous Depths, which open the way for the whole team at once.
use super::script_debts::Payment;
use super::*;
use crate::durability::character_revision_sequencer::RevisionSlot;
use crate::durability::quest_state::SourceStepOccurrence;

fn near(at: MovementLocalPosition, centre: MovementLocalPosition, radius: u8) -> bool {
    at.floor == centre.floor
        && at.x.abs_diff(centre.x) <= u32::from(radius)
        && at.y.abs_diff(centre.y) <= u32::from(radius)
}

/// The other players of the Channel in reach, each once.
fn bystanders(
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

impl ComposedFreshAdmission<'_, '_, '_> {
    /// A player whose current copy already shows every value needs no further receipt.
    pub(super) fn holds_credit(&self, callback: &Callback, session: GameSessionId) -> bool {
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
    pub(super) async fn credit_players_nearby(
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
                super::super::operator_event("event=nearby_quest_credit_skipped reason=fence");
                continue;
            };
            let slot = self.revision_sequencer.acquire(fence.character_id).await;
            self.credit_player(callback, fence, slot, occurrence).await;
        }
    }

    /// Commits the row's storage values for one player and answers whether that player has
    /// them now.
    pub(super) async fn credit_player(
        &self,
        callback: &Callback,
        fence: CurrentCharacterGameplayFence,
        slot: RevisionSlot,
        occurrence: SourceStepOccurrence,
    ) -> bool {
        self.pay_credit(callback, fence, slot, occurrence).await == Payment::Paid
    }

    /// As [`Self::credit_player`], and tells a refusal from a try without an answer.
    pub(super) async fn pay_credit(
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
            .commit_quest_transition(
                self.root,
                self.character,
                self.holder,
                fence,
                QuestTransitionRequest {
                    transition_key: callback.key.clone(),
                    cause: QuestCause::NearbyUse(occurrence),
                },
                std::sync::Arc::clone(catalogue),
            )
            .await;
        drop(slot);
        self.schedule_quest_refresh(session);
        if let Err(error) = &outcome {
            super::super::operator_event(&format!(
                "event=nearby_quest_credit_skipped reason={error:?}"
            ));
        }
        Payment::of_transition(&outcome)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_square_on_the_same_floor_is_credited() {
        let at = |x, y, floor| MovementLocalPosition { x, y, floor };
        let pump = at(34033, 32000, 14);
        assert!(near(at(34028, 32005, 14), pump, 5));
        assert!(!near(at(34027, 32000, 14), pump, 5));
        assert!(!near(at(34033, 32006, 14), pump, 5));
        assert!(!near(at(34033, 32000, 13), pump, 5));
    }
}
