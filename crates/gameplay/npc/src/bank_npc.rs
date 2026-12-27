//! Detached BANK-NPC-1 dialogue policy (BANK-0 §4.3, §6; accepted NPC-0 §4).
//!
//! No bank writer, occurrence or authority is created here. The caller must resolve current
//! session/dialogue/range, Bank service, Character/Account/World and junior facts, resolve a
//! transfer recipient in the sender's World, and perform prompt checks before storing a prompt.
//! A matching confirmation is only dialogue data. The future adapter must issue the occurrence
//! bound to the confirming CommandRef and call the existing fenced bank writer. It must keep
//! unknown commit outcomes unsequenced; a storage error is never a BankResult refusal.

use crate::domain::character_name::CharacterName;
use crate::domain::{CharacterId, WorldId};
use oteryn_gameplay_economy::bank::BankResult;
use oteryn_protocol_oteryn::GameSessionId;
use oteryn_protocol_oteryn::npc_service::{
    MAX_TALK_TEXT_BYTES, TRAVEL_CONFIRMATION_TIMEOUT_SECONDS,
};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lines<'a> {
    deposit: &'a str,
    withdraw: &'a str,
    transfer: &'a str,
    deposited: &'a str,
    withdrawn: &'a str,
    transferred: &'a str,
    pub unknown_recipient: &'a str,
    cannot_transfer: &'a str,
    same_account: &'a str,
    pub insufficient_balance: &'a str,
    pub junior_account: &'a str,
    balance_limit: &'a str,
    pub insufficient_coins: &'a str,
    pub no_room: &'a str,
}

#[allow(
    clippy::expect_used,
    reason = "invalid embedded text is a build defect"
)]
pub static LINES: std::sync::LazyLock<Lines<'static>> = std::sync::LazyLock::new(|| {
    let source = include_str!("../../../../content/npcs/bank-dialogue.json");
    assert!(source.trim_start().starts_with('{'));
    let lines: Lines = serde_json::from_str(source).expect("invalid bank-dialogue text");
    assert!(
        [
            lines.deposit,
            lines.withdraw,
            lines.transfer,
            lines.deposited,
            lines.withdrawn,
            lines.transferred
        ]
        .iter()
        .all(|line| line.contains("{amount}"))
    );
    assert!([lines.transfer, lines.transferred].iter().all(|line| {
        line.split_once("{amount}")
            .is_some_and(|(_, tail)| tail.contains("{}"))
    }));
    assert_eq!(source.matches('{').count(), 9);
    assert_eq!(source.matches('}').count(), 9);
    lines
});

#[test]
fn embedded_bank_dialogue_loads() {
    std::sync::LazyLock::force(&LINES);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BankNpcError {
    InvalidInput,
    AmountOutOfRange,
    UnknownRecipient,
    InvalidContext,
    TimeOverflow,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BankNpcIntent {
    Balance,
    AskAmount(BankAmountKind),
    Deposit(u64),
    DepositAll,
    Withdraw(u64),
    Transfer { amount: u64, name: CharacterName },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BankAmountKind {
    Deposit,
    Withdraw,
}

impl BankNpcIntent {
    /// Deposit and withdraw move coin custody and need current backpack coin facts; balance
    /// and transfer read only the Bank account and never resolve item custody.
    pub const fn uses_coin_custody(&self) -> bool {
        matches!(
            self,
            Self::Deposit(_) | Self::DepositAll | Self::Withdraw(_)
        )
    }
}

/// Prompt data after caller-owned resolution. `deposit all` is already an exact amount here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BankNpcOperation {
    Deposit(u64),
    Withdraw(u64),
    Transfer {
        amount: u64,
        recipient: CharacterId,
        name: CharacterName,
    },
}

impl BankNpcOperation {
    pub fn prompt(&self) -> String {
        match self {
            Self::Deposit(amount) => amount_line(LINES.deposit, *amount),
            Self::Withdraw(amount) => amount_line(LINES.withdraw, *amount),
            Self::Transfer { amount, name, .. } => {
                transfer_line(LINES.transfer, *amount, name.as_str())
            }
        }
    }
}

/// Unqualified binding data, not proof of current authority. The owner must independently
/// resolve an open, in-range Bank conversation and retire pending data on reconnect/transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BankDialogueContext {
    pub session: GameSessionId,
    pub character: CharacterId,
    pub world: WorldId,
    pub npc: EntityRef,
    pub conversation_revision: u64,
}

/// One pending invocation. Not Clone: a response consumes it, including cancellation.
#[derive(Debug)]
pub struct BankConfirmation {
    operation: BankNpcOperation,
    context: BankDialogueContext,
    opened_at_ms: u64,
    expires_at_ms: u64,
}

impl BankConfirmation {
    /// The dispatch adapter checks the operation amount cap before retaining this prompt.
    pub fn new(
        operation: BankNpcOperation,
        context: BankDialogueContext,
        now_ms: u64,
    ) -> Result<Self, BankNpcError> {
        if context.npc.generation == 0 || context.conversation_revision == 0 {
            return Err(BankNpcError::InvalidContext);
        }
        let expires_at_ms = now_ms
            .checked_add(u64::from(TRAVEL_CONFIRMATION_TIMEOUT_SECONDS) * 1_000)
            .ok_or(BankNpcError::TimeOverflow)?;
        Ok(Self {
            operation,
            context,
            opened_at_ms: now_ms,
            expires_at_ms,
        })
    }

    /// Only an exact ASCII-folded `yes` before expiry matches. Every other response, missing
    /// or changed context, expired/non-monotonic time cancels. The returned value is data;
    /// it cannot qualify current authority or replace the native writer's rechecks.
    pub fn respond(
        self,
        current_context: Option<&BankDialogueContext>,
        text: &str,
        now_ms: u64,
    ) -> Option<BankNpcOperation> {
        (current_context == Some(&self.context)
            && now_ms >= self.opened_at_ms
            && now_ms < self.expires_at_ms
            && text.len() <= MAX_TALK_TEXT_BYTES
            && !text.chars().any(char::is_control)
            && text.trim_matches(' ').eq_ignore_ascii_case("yes"))
        .then_some(self.operation)
    }
}

fn amount(value: &str, cap: u64) -> Result<u64, BankNpcError> {
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(BankNpcError::InvalidInput);
    }
    value
        .parse::<u64>()
        .ok()
        .filter(|amount| (1..=cap).contains(amount))
        .ok_or(BankNpcError::AmountOutOfRange)
}

/// Exact bounded bank commands; no substring matches, coin exchange or promotion command.
pub fn parse(
    text: &str,
    deposit_max: u64,
    withdraw_max: u64,
    transfer_max: u64,
) -> Result<BankNpcIntent, BankNpcError> {
    if text.len() > MAX_TALK_TEXT_BYTES || text.chars().any(char::is_control) {
        return Err(BankNpcError::InvalidInput);
    }
    let words = text.trim_matches(' ').splitn(5, ' ').collect::<Vec<_>>();
    let is = |word: &str, expected: &str| word.eq_ignore_ascii_case(expected);
    match words.as_slice() {
        [word] if is(word, "balance") => Ok(BankNpcIntent::Balance),
        [word] if is(word, "deposit") => Ok(BankNpcIntent::AskAmount(BankAmountKind::Deposit)),
        [word] if is(word, "withdraw") => Ok(BankNpcIntent::AskAmount(BankAmountKind::Withdraw)),
        [verb, all] if is(verb, "deposit") && is(all, "all") => Ok(BankNpcIntent::DepositAll),
        [verb, value, unit @ ..] if is(verb, "deposit") && gold_unit(unit) => {
            amount(value, deposit_max).map(BankNpcIntent::Deposit)
        }
        [verb, value, unit @ ..] if is(verb, "withdraw") && gold_unit(unit) => {
            amount(value, withdraw_max).map(BankNpcIntent::Withdraw)
        }
        [verb, value, gold, to, name]
            if is(verb, "transfer") && is(gold, "gold") && is(to, "to") =>
        {
            Ok(BankNpcIntent::Transfer {
                amount: amount(value, transfer_max)?,
                name: CharacterName::parse(name).map_err(|_| BankNpcError::UnknownRecipient)?,
            })
        }
        _ => Err(BankNpcError::InvalidInput),
    }
}

fn gold_unit(unit: &[&str]) -> bool {
    matches!(unit, []) || matches!(unit, [word] if word.eq_ignore_ascii_case("gold"))
}

/// Only a terminal BankResult of this operation, returned by the native writer, belongs
/// here. The caller must check the request/record and occurrence binding before replying.
pub fn reply(operation: &BankNpcOperation, result: BankResult) -> String {
    match result {
        BankResult::Ok => match operation {
            BankNpcOperation::Deposit(amount) => amount_line(LINES.deposited, *amount),
            BankNpcOperation::Withdraw(amount) => amount_line(LINES.withdrawn, *amount),
            BankNpcOperation::Transfer { amount, name, .. } => {
                transfer_line(LINES.transferred, *amount, name.as_str())
            }
        },
        BankResult::UnknownRecipient => LINES.unknown_recipient.into(),
        BankResult::RecipientCannotReceiveTransfers => LINES.cannot_transfer.into(),
        BankResult::SameAccount => LINES.same_account.into(),
        BankResult::InsufficientBalance => LINES.insufficient_balance.into(),
        BankResult::JuniorAccount => LINES.junior_account.into(),
        BankResult::BalanceLimit if matches!(operation, BankNpcOperation::Transfer { .. }) => {
            LINES.cannot_transfer.into()
        }
        BankResult::BalanceLimit => LINES.balance_limit.into(),
        BankResult::InsufficientCoins => LINES.insufficient_coins.into(),
        BankResult::NoRoom => LINES.no_room.into(),
    }
}

pub fn valid_amount(
    operation: &BankNpcOperation,
    deposit_max: u64,
    withdraw_max: u64,
    transfer_max: u64,
) -> bool {
    let (amount, cap) = match operation {
        BankNpcOperation::Deposit(amount) => (amount, deposit_max),
        BankNpcOperation::Withdraw(amount) => (amount, withdraw_max),
        BankNpcOperation::Transfer { amount, .. } => (amount, transfer_max),
    };
    (1..=cap).contains(amount)
}

/// Privacy-safe refusals before a transfer prompt; no unresolved recipient identity is made up.
pub fn refusal_reply(result: BankResult) -> &'static str {
    match result {
        BankResult::UnknownRecipient => LINES.unknown_recipient,
        BankResult::SameAccount => LINES.same_account,
        BankResult::JuniorAccount => LINES.junior_account,
        _ => LINES.cannot_transfer,
    }
}

#[allow(clippy::expect_used, reason = "amount markers checked on load")]
fn amount_line(template: &str, amount: u64) -> String {
    let (before, after) = template.split_once("{amount}").expect("bank amount");
    format!("{before}{amount}{after}")
}

#[allow(clippy::expect_used, reason = "transfer markers checked on load")]
fn transfer_line(template: &str, amount: u64, name: &str) -> String {
    let (before, tail) = template.split_once("{amount}").expect("bank amount");
    let (middle, after) = tail.split_once("{}").expect("bank recipient");
    format!("{before}{amount}{middle}{name}{after}")
}
