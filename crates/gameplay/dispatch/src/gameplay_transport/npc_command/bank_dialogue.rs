use std::fmt::Write as _;

use super::{BankDialogueContext, GameSessionId, NpcConversations, NpcTalkIntent, NpcTalkOutcome};
use crate::gameplay_transport::bank_npc::{self, BankAmountKind, BankNpcError, BankNpcIntent};
use oteryn_protocol_oteryn::npc_service::{
    MAX_TALK_TEXT_BYTES, TRAVEL_CONFIRMATION_TIMEOUT_SECONDS,
};

#[derive(Debug, PartialEq)]
pub(super) struct AmountPrompt {
    pub kind: BankAmountKind,
    pub context: BankDialogueContext,
    pub catalogue_revision: u64,
    pub opened_ms: u64,
}

impl NpcConversations {
    pub(super) fn ask_bank_amount(
        &self,
        intent: &NpcTalkIntent,
        prompt: AmountPrompt,
    ) -> NpcTalkOutcome {
        let line = match prompt.kind {
            BankAmountKind::Deposit => "How much gold would you like to deposit?",
            BankAmountKind::Withdraw => "How much gold would you like to withdraw?",
        };
        let Ok(mut sessions) = self.sessions.lock() else {
            return NpcTalkOutcome::only(super::NpcIntentDisposition::Rejected);
        };
        let session = prompt.context.session;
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

    pub(super) fn bank_balance(
        intent: &NpcTalkIntent,
        balance: u64,
        reserved: u64,
    ) -> NpcTalkOutcome {
        let prefix = if balance > 10_000_000 {
            "That puts you among the wealthiest! "
        } else if balance >= 1_000_000 {
            "You have reached the million-gold mark! "
        } else if balance >= 100_000 {
            "You have saved quite a sum. "
        } else {
            ""
        };
        let mut line = format!("{prefix}Your account balance is {balance} gold.");
        if reserved > 0 {
            let _ = write!(
                line,
                " {reserved} gold is reserved for your house bid and first rent."
            );
        }
        Self::bank_reply(intent, line)
    }
}

// The parser has already identified an amount error. Its verb selects the refusal.
pub(super) fn inline_coin_amount_kind(text: &str) -> Option<BankAmountKind> {
    let (verb, _) = text.trim_start_matches(' ').split_once(' ')?;
    if verb.eq_ignore_ascii_case("deposit") {
        Some(BankAmountKind::Deposit)
    } else if verb.eq_ignore_ascii_case("withdraw") {
        Some(BankAmountKind::Withdraw)
    } else {
        None
    }
}

pub(super) fn input(
    intent: &NpcTalkIntent,
    context: &BankDialogueContext,
    catalogue_revision: u64,
    now_ms: u64,
    amount_prompt: Option<AmountPrompt>,
) -> Result<BankNpcIntent, (BankNpcError, Option<AmountPrompt>)> {
    // An explicit bank command supersedes the amount prompt. Keep its typed error.
    bank_npc::parse(&intent.text).or_else(|error| {
        if error != BankNpcError::InvalidInput {
            return Err((error, None));
        }
        let prompt = amount_prompt.ok_or((error, None))?;
        if prompt.context != *context
            || prompt.catalogue_revision != catalogue_revision
            || !now_ms.checked_sub(prompt.opened_ms).is_some_and(|elapsed| {
                elapsed < u64::from(TRAVEL_CONFIRMATION_TIMEOUT_SECONDS) * 1_000
            })
            || intent.text.len() > MAX_TALK_TEXT_BYTES
        {
            return Err((error, None));
        }
        let verb = match prompt.kind {
            BankAmountKind::Deposit => "deposit",
            BankAmountKind::Withdraw => "withdraw",
        };
        let text = intent.text.trim_matches(' ');
        if text.is_empty() {
            return Err((error, None));
        }
        bank_npc::parse(&format!("{verb} {text}")).map_err(|error| (error, Some(prompt)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{CharacterId, WorldId};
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
    fn bank_dialogue_accepts_shorthand() -> Result<(), &'static str> {
        let context = context()?;
        for (text, parsed) in [
            ("deposit 400", BankNpcIntent::Deposit(400)),
            ("withdraw 100", BankNpcIntent::Withdraw(100)),
        ] {
            let intent = NpcTalkIntent {
                npc_actor: context.npc,
                text: text.into(),
            };
            assert_eq!(input(&intent, &context, 1, 0, None), Ok(parsed));
        }
        Ok(())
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

    #[test]
    fn bank_dialogue_reports_wealth_and_reserve() -> Result<(), &'static str> {
        let intent = NpcTalkIntent {
            npc_actor: context()?.npc,
            text: "balance".into(),
        };
        let outcome = NpcConversations::bank_balance(&intent, 1_000_000, 400);
        assert_eq!(
            outcome.conversation.ok_or("balance reply")?.lines,
            [
                "You have reached the million-gold mark! Your account balance is 1000000 gold. 400 gold is reserved for your house bid and first rent."
            ],
        );
        Ok(())
    }
}
