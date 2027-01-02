//! What an NPC conversation remembers between two talks, as one value. A talk that a busy
//! holder ended before it wrote anything puts the conversation back, so the player can say the
//! same words again and get the answer they would have got.
use super::*;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::npc_command::dialogue_snapshot::DialogueSnapshot;

/// The refusal of a talk without a write, which reaches the retained dialogue of this crate.
pub trait UnissuedTalkRefusal {
    /// A talk that only read before the holder refused it changed nothing durable. It ends as a
    /// refusal the player can repeat, from the dialogue as it was, and not as a talk whose
    /// result is unknown, which closes the session.
    fn refuse_unissued_talk(
        &self,
        dialogue: DialogueSnapshot,
        command: super::host::UseCommand,
        intent: &NpcTalkIntent,
        outcome: NpcTalkOutcome,
    ) -> NpcTalkOutcome;
}

impl UnissuedTalkRefusal for NpcConversations {
    /// A talk that only read before the holder refused it changed nothing durable. It ends as a
    /// refusal the player can repeat, from the dialogue as it was, and not as a talk whose
    /// result is unknown, which closes the session.
    fn refuse_unissued_talk(
        &self,
        dialogue: DialogueSnapshot,
        command: super::host::UseCommand,
        intent: &NpcTalkIntent,
        outcome: NpcTalkOutcome,
    ) -> NpcTalkOutcome {
        if !outcome.unknown || !super::host::current_write().is_not_issued() {
            return outcome;
        }
        let Some(busy) = crate::durability::checkout_refusal_ended_attempt(false) else {
            return outcome;
        };
        self.return_to_dialogue(command.game_session_id, dialogue);
        NpcReadRefusal::Durability(crate::durability::DurabilityError::HolderBusy(busy))
            .reply(intent, command, "npc_talk")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C20a and S03: a busy holder after a talk's reads ended the session as unknown.
    #[tokio::test]
    async fn a_talk_refused_after_its_reads_keeps_the_session_and_its_dialogue()
    -> Result<(), String> {
        let session =
            GameSessionId::decode(&[1, 0, 0, 0, 0, 7, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 7])
                .map_err(|error| format!("{error:?}"))?;
        let command = super::super::host::UseCommand {
            game_session_id: session,
            command_id: 7,
            item_fence: None,
        };
        let intent = NpcTalkIntent {
            npc_actor: EntityRef {
                identity: Default::default(),
                generation: 1,
            },
            text: "yes".into(),
        };
        let conversations = NpcConversations::default();
        // The question the talk consumed before its read was refused.
        let question = |value| {
            conversations
                .sessions
                .lock()
                .map(|mut sessions| {
                    std::mem::replace(
                        &mut sessions.entry(session).or_default().healing_command,
                        value,
                    )
                })
                .map_err(|error| error.to_string())
        };
        for refused in [true, false] {
            question(Some(5))?;
            let dialogue = conversations.dialogue_snapshot(session);
            question(None)?;
            let outcome = crate::durability::track_holder_use(async {
                if refused {
                    crate::durability::note_refused_checkout_for_test();
                }
                let unknown = NpcTalkOutcome {
                    unknown: true,
                    ..NpcTalkOutcome::only(NpcIntentDisposition::Rejected)
                };
                conversations.refuse_unissued_talk(dialogue, command, &intent, unknown)
            })
            .await;
            assert_eq!(outcome.unknown, !refused);
            if refused {
                assert_eq!(outcome.disposition, NpcIntentDisposition::RateLimited);
            }
            assert_eq!(question(None)?, refused.then_some(5));
        }
        Ok(())
    }
}
