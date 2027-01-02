//! Core part of `gameplay_transport::npc_command::bank_dialogue`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

use super::BankDialogueContext;
use super::GameSessionId;
use super::NpcConversations;
use super::NpcTalkIntent;
use super::NpcTalkOutcome;
use crate::gameplay_transport::npc_command::dialogue::banking::TEXT as LINES;
use oteryn_gameplay_npc::bank_npc::BankAmountKind;

#[derive(Clone, Debug, PartialEq)]
pub struct AmountPrompt {
    pub kind: BankAmountKind,
    pub context: BankDialogueContext,
    pub catalogue_revision: u64,
    pub opened_ms: u64,
}

impl NpcConversations {
    pub fn ask_bank_amount(&self, intent: &NpcTalkIntent, prompt: AmountPrompt) -> NpcTalkOutcome {
        let line = match prompt.kind {
            BankAmountKind::Deposit => LINES.bank_dialogue_deposit,
            BankAmountKind::Withdraw => LINES.bank_dialogue_withdraw,
        };
        let Ok(mut sessions) = self.sessions.lock() else {
            return NpcTalkOutcome::only(super::NpcIntentDisposition::Rejected);
        };
        let session = prompt.context.session;
        sessions.entry(session).or_default().bank_amount = Some(prompt);
        Self::bank_reply(intent, line.into())
    }

    pub fn take_bank_amount(&self, session: GameSessionId) -> Option<AmountPrompt> {
        self.sessions
            .lock()
            .ok()?
            .get_mut(&session)?
            .bank_amount
            .take()
    }
}
