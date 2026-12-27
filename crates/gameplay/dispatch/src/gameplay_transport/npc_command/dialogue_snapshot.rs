//! What an NPC conversation remembers between two talks, as one value. A talk that a busy
//! holder ended before it wrote anything puts the conversation back, so the player can say the
//! same words again and get the answer they would have got.
use super::*;

/// The dialogue of one session before a talk. The shown shop, the replies still owed and the
/// confirmation a bank talk consumes are not part of it.
#[derive(Default)]
pub(in crate::gameplay_transport) struct DialogueSnapshot {
    healing_command: Option<u64>,
    vocation: Option<super::super::vocation_choice::NpcVocationConversation>,
    guild_bank: Option<guild_bank::Pending>,
    bank_amount: Option<bank_dialogue::AmountPrompt>,
    exchange: Option<coin_exchange::Pending>,
    benevola: Option<benevola::Pending>,
    yeo: Option<yeo::Pending>,
    grizzly: grizzly::Conversation,
    premium: Option<premium_purchase::PendingPurchase>,
    marriage: Option<marriage::Pending>,
    monk: Option<monk::Pending>,
    viola: Option<viola::Pending>,
    seasonal: Option<seasonal::Pending>,
    world_contribution: Option<world_contributions::Pending>,
    carried_demand: Option<carried_demand::Pending>,
    catalogue: Option<catalogue::Pending>,
    delayed_end: Option<catalogue::DelayedEnd>,
    endgame: Option<endgame::Pending>,
    classic: Option<classic_quests::Pending>,
    liquid_black: Option<liquid_black::State>,
    threatened_dreams: Option<threatened_dreams::Pending>,
    hireling: Option<hireling_services::State>,
    quest_dialogue: quest_dialogue::Progress,
}

impl NpcConversations {
    pub(in crate::gameplay_transport) fn dialogue_snapshot(
        &self,
        session: GameSessionId,
    ) -> DialogueSnapshot {
        let Ok(sessions) = self.sessions.lock() else {
            return DialogueSnapshot::default();
        };
        let Some(state) = sessions.get(&session) else {
            return DialogueSnapshot::default();
        };
        DialogueSnapshot {
            healing_command: state.healing_command,
            vocation: state.vocation.clone(),
            guild_bank: state.guild_bank.clone(),
            bank_amount: state.bank_amount.clone(),
            exchange: state.exchange.clone(),
            benevola: state.benevola.clone(),
            yeo: state.yeo.clone(),
            grizzly: state.grizzly.clone(),
            premium: state.premium.clone(),
            marriage: state.marriage.clone(),
            monk: state.monk.clone(),
            viola: state.viola.clone(),
            seasonal: state.seasonal.clone(),
            world_contribution: state.world_contribution.clone(),
            carried_demand: state.carried_demand.clone(),
            catalogue: state.catalogue.clone(),
            delayed_end: state.delayed_end.clone(),
            endgame: state.endgame.clone(),
            classic: state.classic.clone(),
            liquid_black: state.liquid_black.clone(),
            threatened_dreams: state.threatened_dreams.clone(),
            hireling: state.hireling.clone(),
            quest_dialogue: state.quest_dialogue.progress(),
        }
    }

    pub(in crate::gameplay_transport) fn return_to_dialogue(
        &self,
        session: GameSessionId,
        dialogue: DialogueSnapshot,
    ) {
        let Ok(mut sessions) = self.sessions.lock() else {
            return;
        };
        let Some(state) = sessions.get_mut(&session) else {
            return;
        };
        state.healing_command = dialogue.healing_command;
        state.vocation = dialogue.vocation;
        state.guild_bank = dialogue.guild_bank;
        state.bank_amount = dialogue.bank_amount;
        state.exchange = dialogue.exchange;
        state.benevola = dialogue.benevola;
        state.yeo = dialogue.yeo;
        state.grizzly = dialogue.grizzly;
        state.premium = dialogue.premium;
        state.marriage = dialogue.marriage;
        state.monk = dialogue.monk;
        state.viola = dialogue.viola;
        state.seasonal = dialogue.seasonal;
        state.world_contribution = dialogue.world_contribution;
        state.carried_demand = dialogue.carried_demand;
        state.catalogue = dialogue.catalogue;
        state.delayed_end = dialogue.delayed_end;
        state.endgame = dialogue.endgame;
        state.classic = dialogue.classic;
        state.liquid_black = dialogue.liquid_black;
        state.threatened_dreams = dialogue.threatened_dreams;
        state.hireling = dialogue.hireling;
        state.quest_dialogue.return_to(dialogue.quest_dialogue);
    }

    /// A talk that only read before the holder refused it changed nothing durable. It ends as a
    /// refusal the player can repeat, from the dialogue as it was, and not as a talk whose
    /// result is unknown, which closes the session.
    pub(in crate::gameplay_transport) fn refuse_unissued_talk(
        &self,
        dialogue: DialogueSnapshot,
        command: super::super::connection::UseCommand,
        intent: &NpcTalkIntent,
        outcome: NpcTalkOutcome,
    ) -> NpcTalkOutcome {
        if !outcome.unknown || !super::super::command_write::current_write().is_not_issued() {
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
        let command = super::super::super::connection::UseCommand {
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
