use super::NpcTalkIntent;
use oteryn_gameplay_durability::durability::bank_audit::{
    BANK_DEPOSIT_MAX, BANK_TRANSFER_MAX, BANK_WITHDRAW_MAX,
};
use oteryn_gameplay_npc::bank_npc::{
    self, BankAmountKind, BankDialogueContext, BankNpcError, BankNpcIntent,
};
use oteryn_protocol_oteryn::npc_service::{
    MAX_TALK_TEXT_BYTES, TRAVEL_CONFIRMATION_TIMEOUT_SECONDS,
};

#[derive(Debug, PartialEq)]
pub struct AmountPrompt {
    pub kind: BankAmountKind,
    pub context: BankDialogueContext,
    pub catalogue_revision: u64,
    pub opened_ms: u64,
}

impl AmountPrompt {
    pub fn reply_line(&self) -> &'static str {
        match self.kind {
            BankAmountKind::Deposit => "How much gold would you like to deposit?",
            BankAmountKind::Withdraw => "How much gold would you like to withdraw?",
        }
    }
}

fn parse(text: &str) -> Result<BankNpcIntent, BankNpcError> {
    bank_npc::parse(text, BANK_DEPOSIT_MAX, BANK_WITHDRAW_MAX, BANK_TRANSFER_MAX)
}

// The parser has already identified an amount error. Its verb selects the refusal.
pub fn inline_coin_amount_kind(text: &str) -> Option<BankAmountKind> {
    let (verb, _) = text.trim_start_matches(' ').split_once(' ')?;
    if verb.eq_ignore_ascii_case("deposit") {
        Some(BankAmountKind::Deposit)
    } else if verb.eq_ignore_ascii_case("withdraw") {
        Some(BankAmountKind::Withdraw)
    } else {
        None
    }
}

pub fn input(
    intent: &NpcTalkIntent,
    context: &BankDialogueContext,
    catalogue_revision: u64,
    now_ms: u64,
    amount_prompt: Option<AmountPrompt>,
) -> Result<BankNpcIntent, (BankNpcError, Option<AmountPrompt>)> {
    // An explicit bank command supersedes the amount prompt. Keep its typed error.
    parse(&intent.text).or_else(|error| {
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
        parse(&format!("{verb} {text}")).map_err(|error| (error, Some(prompt)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_gameplay_dispatch_core::GameSessionId;
    use oteryn_gameplay_domain::domain::{CharacterId, WorldId};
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
    fn bank_dialogue_reports_wealth_and_reserve() -> Result<(), &'static str> {
        let intent = NpcTalkIntent {
            npc_actor: context()?.npc,
            text: "balance".into(),
        };
        let outcome = super::super::bank_balance::reply(&intent, 1_000_000, 400);
        assert_eq!(
            outcome.conversation.ok_or("balance reply")?.lines,
            [
                "You've reached the million-gold mark! Your account balance is 1000000 gold. 400 gold is reserved for your house bid and first rent."
            ],
        );
        Ok(())
    }
}
