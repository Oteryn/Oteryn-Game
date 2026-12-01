use super::{GameSessionId, NpcConversations, NpcTalkIntent, NpcTalkOutcome};

pub(super) use oteryn_gameplay_dispatch_npccmd::bank_dialogue::{
    AmountPrompt, inline_coin_amount_kind, input,
};

impl NpcConversations {
    pub(super) fn ask_bank_amount(
        &self,
        intent: &NpcTalkIntent,
        prompt: AmountPrompt,
    ) -> NpcTalkOutcome {
        let Ok(mut sessions) = self.sessions.lock() else {
            return NpcTalkOutcome::only(super::NpcIntentDisposition::Rejected);
        };
        let session = prompt.context.session;
        let line = prompt.reply_line();
        sessions.entry(session).or_default().bank_amount = Some(prompt);
        Self::bank_reply(intent, line.into())
    }

    pub(super) fn take_bank_amount(&self, session: GameSessionId) -> Option<AmountPrompt> {
        self.sessions
            .lock()
            .ok()?
            .get_mut(&session)?
            .bank_amount
            .take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{CharacterId, WorldId};
    use oteryn_gameplay_npc::bank_npc::{BankAmountKind, BankDialogueContext, BankNpcIntent};
    use oteryn_protocol_oteryn::npc_service::TRAVEL_CONFIRMATION_TIMEOUT_SECONDS;
    use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

    fn context() -> Result<BankDialogueContext, &'static str> {
        let mut id = [1; 16];
        id[6] = 0x71;
        id[8] = 0x81;
        Ok(BankDialogueContext {
            session: GameSessionId::decode(&id).map_err(|_| "session")?,
            character: CharacterId::from_bytes(id).map_err(|_| "character")?,
            world: WorldId::from_bytes(id).map_err(|_| "world")?,
            npc: EntityRef {
                identity: id,
                generation: 1,
            },
            conversation_revision: 1,
        })
    }

    #[test]
    fn bank_dialogue_binds_amount_followups() -> Result<(), &'static str> {
        let context = context()?;
        let conversations = NpcConversations::default();
        let intent = NpcTalkIntent {
            npc_actor: context.npc,
            text: "400".into(),
        };
        let prompt = || AmountPrompt {
            kind: BankAmountKind::Deposit,
            context,
            catalogue_revision: 1,
            opened_ms: 0,
        };
        let request = NpcTalkIntent {
            npc_actor: context.npc,
            text: "deposit".into(),
        };
        assert_eq!(
            input(&request, &context, 1, 0, None),
            Ok(BankNpcIntent::AskAmount(BankAmountKind::Deposit))
        );
        let asked = conversations.ask_bank_amount(&request, prompt());
        assert_eq!(
            asked.conversation.ok_or("amount prompt")?.lines,
            ["How much gold would you like to deposit?"],
        );
        let pending = conversations.take_bank_amount(context.session);
        assert_eq!(
            input(&intent, &context, 1, 0, pending),
            Ok(BankNpcIntent::Deposit(400))
        );
        assert!(conversations.take_bank_amount(context.session).is_none());

        let mut next_conversation = context;
        next_conversation.conversation_revision += 1;
        assert!(input(&intent, &next_conversation, 1, 0, Some(prompt())).is_err());
        assert!(input(&intent, &context, 2, 0, Some(prompt())).is_err());
        let timeout = u64::from(TRAVEL_CONFIRMATION_TIMEOUT_SECONDS) * 1_000;
        assert!(input(&intent, &context, 1, timeout, Some(prompt())).is_err());
        Ok(())
    }
}
