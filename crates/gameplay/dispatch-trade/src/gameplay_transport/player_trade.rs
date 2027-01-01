//! Channel-owned PLAYER-TRADE0 book. All issuance runs under lane -> runtime;
//! the leaf book lock is never held over an await. Frozen swaps survive cancellation.
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::player_trade::{
    PlayerTradeContent, PlayerTradeRequest, TradeLeaf, TradeParticipant, TradeReceipt,
};
use crate::foundation::{ChannelRuntimeV1, CommandId, CommandRef, ExactActorRef, GameSessionId};
use host::{AdmittedSession, Hosted, ItemKey};
pub use host::{TradeHost, TradeSpellStates};
#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::player_trade::{
    COMMANDS_PER_SECOND, MAX_TRADES,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::player_trade::{
    Live, Rate, Record, has_capacity, identity, result,
};
pub use oteryn_gameplay_dispatch_core::gameplay_transport::player_trade::{TradeBook, entity};
use oteryn_gameplay_economy::player_trade::{Accept, Phase, Refusal, Trade};
use oteryn_gameplay_entities::carrier::ChannelRuntimeAssignmentBinding;
use oteryn_protocol_oteryn::player_trade::{self as wire, Intent, ResultCode, State};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

#[cfg(test)]
#[path = "player_trade/classification_tests.rs"]
mod classification_tests;
#[path = "player_trade/command.rs"]
mod command;
#[path = "player_trade/host.rs"]
mod host;
#[path = "player_trade/interruption.rs"]
mod interruption;
#[path = "player_trade/observation.rs"]
mod observation;
#[path = "player_trade/ports.rs"]
mod ports;
#[cfg(any(test, feature = "test-support"))]
#[path = "player_trade/preflight.rs"]
pub mod preflight;

// A busy durability holder proves neither a stale session nor a trade refusal.
// This conversion is used only for read-only preflight/observation passes.
// Commit outcomes bypass CheckError and retain reconciliation semantics.
// Commands still fail closed; observations retain the last projection until a read succeeds.
pub enum CheckError {
    Refused(ResultCode),
    Unavailable,
    Caused(CommandOutcome),
}
impl From<ResultCode> for CheckError {
    fn from(code: ResultCode) -> Self {
        Self::Refused(code)
    }
}
impl From<crate::durability::DurabilityError> for CheckError {
    fn from(error: crate::durability::DurabilityError) -> Self {
        match error {
            // A semantic pass deadline (DB_PASS_DEADLINE) outlasts the foreground
            // command window, so a timed-out read cannot be retried in budget: it keeps
            // its own named cause instead of reading as retry_budget_exhausted.
            error if error.is_holder_unavailable() => Self::Unavailable,
            crate::durability::DurabilityError::Database(
                crate::durability::SqlxFailureClass::RetryableStatement,
            ) => Self::Unavailable,
            error => Self::Caused(CommandOutcome {
                code: ResultCode::Rejected,
                cause: format!("durability_{error}").replace(' ', "_"),
                holder_unavailable: false,
            }),
        }
    }
}
impl From<CheckError> for ResultCode {
    fn from(error: CheckError) -> Self {
        match error {
            CheckError::Refused(code) => code,
            CheckError::Unavailable => Self::Rejected,
            CheckError::Caused(outcome) => outcome.code,
        }
    }
}

// Internal only: retain the originating refusal until the command boundary logs it.
pub struct CommandOutcome {
    code: ResultCode,
    cause: String,
    holder_unavailable: bool,
}
impl CommandOutcome {
    fn rejected(cause: &str) -> Self {
        Self {
            code: ResultCode::Rejected,
            cause: cause.to_owned(),
            holder_unavailable: false,
        }
    }
    fn budget_exhausted() -> Self {
        Self {
            holder_unavailable: true,
            ..Self::rejected("retry_budget_exhausted")
        }
    }
}
/// The cause of a refused offer of more than 100 items.
const TOO_MANY_ITEMS: &str = "too_many_items";
/// The cause of an offer to a partner near enough but out of sight.
const SIGHT_BLOCKED: &str = "sight_blocked";

/// The trade text of a refused offer (reference `game.cpp:5229-5237,5328-5331`).
fn offer_refusal_text(outcome: &CommandOutcome, partner: &str) -> Option<String> {
    match outcome.cause.as_str() {
        TOO_MANY_ITEMS => Some("You can not trade more than 100 items.".to_owned()),
        SIGHT_BLOCKED => Some("Creature is not reachable.".to_owned()),
        _ if outcome.code == ResultCode::TooFar => {
            Some(format!("{partner} tells you to move closer."))
        }
        _ => None,
    }
}
impl From<ResultCode> for CommandOutcome {
    fn from(code: ResultCode) -> Self {
        Self {
            code,
            cause: "other".to_owned(),
            holder_unavailable: false,
        }
    }
}
impl From<Refusal> for CommandOutcome {
    fn from(reason: Refusal) -> Self {
        Self {
            code: result(reason),
            cause: match reason {
                Refusal::Rejected => "refusal_rejected",
                Refusal::UnknownWeight => "refusal_unknown_weight",
                Refusal::TooManyItems => TOO_MANY_ITEMS,
                _ => "other",
            }
            .to_owned(),
            holder_unavailable: false,
        }
    }
}
impl From<CheckError> for CommandOutcome {
    fn from(error: CheckError) -> Self {
        match error {
            CheckError::Refused(code) => code.into(),
            CheckError::Caused(outcome) => outcome,
            CheckError::Unavailable => Self::budget_exhausted(),
        }
    }
}
impl From<Refusal> for CheckError {
    fn from(reason: Refusal) -> Self {
        Self::Caused(reason.into())
    }
}

/// The owners of one admission as the trade uses them.
pub struct TradeOwner<'o, 'a, 'f, 's, H>(pub Hosted<'o, 'a, 'f, 's, H>);

impl<'o, 'a, 'f, 's, H> std::ops::Deref for TradeOwner<'o, 'a, 'f, 's, H> {
    type Target = Hosted<'o, 'a, 'f, 's, H>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// Both traders of one accept command stand still while this lives. A command that ends while its
/// request has no result, cancelled or not, leaves the freeze to the record: the resolver commits
/// the stored items that the request names, so nothing may be recorded about them before it.
struct SettledTraders<'a> {
    trades: &'a TradeBook,
    journal: &'a std::sync::Arc<host::ChannelJournal>,
    session: GameSessionId,
    ready: Option<host::CommitFirst<'a>>,
}

impl Drop for SettledTraders<'_> {
    fn drop(&mut self) {
        let Some(ready) = self.ready.take() else {
            return;
        };
        // A record is closed under the same lock, so it is still open when it takes the freeze.
        if let Ok(mut book) = self.trades.0.lock()
            && let Some(first) = book
                .record_ref(self.session)
                .filter(|record| record.request.is_some())
                .map(|record| record.sessions[0])
        {
            book.kept.insert(first, ready.keep(self.journal));
        }
    }
}

impl<H: TradeHost> TradeOwner<'_, '_, '_, '_, H> {
    pub fn trade_delivered(&self, session: GameSessionId, revision: u64) {
        if let Ok(mut book) = self.host.trades().0.lock()
            && let Some(live) = book.live.get_mut(&session)
            && live.revision == revision
        {
            live.inventory_changed = false;
        }
    }
}

#[cfg(test)]
#[path = "player_trade/tests.rs"]
mod tests;
