//! Core part of `gameplay_transport::bank_npc`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

use crate::durability::bank_audit::BANK_DEPOSIT_MAX;
use crate::durability::bank_audit::BANK_TRANSFER_MAX;
use crate::durability::bank_audit::BANK_WITHDRAW_MAX;
pub use oteryn_gameplay_npc::bank_npc::BankDialogueContext;
pub use oteryn_gameplay_npc::bank_npc::BankNpcError;
pub use oteryn_gameplay_npc::bank_npc::BankNpcOperation;

/// One pending invocation. The adapter qualifies the operation's amount before retaining it.
#[derive(Debug)]
pub struct BankConfirmation(oteryn_gameplay_npc::bank_npc::BankConfirmation);

impl BankConfirmation {
    pub fn new(
        operation: BankNpcOperation,
        context: BankDialogueContext,
        now_ms: u64,
    ) -> Result<Self, BankNpcError> {
        if !oteryn_gameplay_npc::bank_npc::valid_amount(
            &operation,
            BANK_DEPOSIT_MAX,
            BANK_WITHDRAW_MAX,
            BANK_TRANSFER_MAX,
        ) {
            return Err(BankNpcError::AmountOutOfRange);
        }
        oteryn_gameplay_npc::bank_npc::BankConfirmation::new(operation, context, now_ms).map(Self)
    }

    pub fn respond(
        self,
        current_context: Option<&BankDialogueContext>,
        text: &str,
        now_ms: u64,
    ) -> Option<BankNpcOperation> {
        self.0.respond(current_context, text, now_ms)
    }
}
