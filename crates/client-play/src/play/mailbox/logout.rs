//! Logout requests and receipts, including the offline-training batch handoff.
use super::{Mailbox, Outbox, PlayLink, lock};
use crate::combat_input::PlayCommand;
use oteryn_session::LogoutResult;

use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub(in crate::play) mod feature_decoders;
mod initialize;
mod ordered;
mod registry;
pub(in crate::play) mod unsent;
mod worker;

#[cfg(any(test, feature = "test-support"))]
mod ordered_tests;

use ordered::OrderedAttempt;

use oteryn_client_runtime::raw_feature::{FeatureCommand, GatedCommandResult};
use oteryn_session::{ExchangeProgress, LogoutGate, LogoutGateOwner, SessionError};

use crate::play::feature_0195_weapon_proficiency::protocol::receipt::SubmissionStamp;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::play) struct ExchangeId {
    epoch: u64,
    serial: u64,
}

/// Policy of the current stage. A safe child is independently registered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::play) enum ExchangeKind {
    #[allow(dead_code, reason = "adapter policy for the consumer lanes")]
    Read,
    #[allow(dead_code, reason = "adapter policy for the consumer lanes")]
    Mutation,
    ReceiptLookup,
    Terminal,
    #[allow(dead_code, reason = "adapter policy for the consumer lanes")]
    ReadContinuation,
    ActionContinuation,
    #[allow(dead_code, reason = "adapter policy for the consumer lanes")]
    AdmissionRead,
    #[allow(dead_code, reason = "adapter policy for the consumer lanes")]
    Support,
}

impl ExchangeKind {
    /// Asks for state and changes none, so it can wait for a gap in the player's walk.
    fn is_read(self) -> bool {
        matches!(
            self,
            Self::Read | Self::ReadContinuation | Self::AdmissionRead
        )
    }

    fn can_retry(self) -> bool {
        matches!(
            self,
            Self::Read
                | Self::ReadContinuation
                | Self::AdmissionRead
                | Self::ReceiptLookup
                | Self::Support
        )
    }

    fn durable(self) -> bool {
        matches!(
            self,
            Self::Mutation
                | Self::ReceiptLookup
                | Self::Terminal
                | Self::ActionContinuation
                | Self::Support
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::play) enum Release {
    QueueClosed,
    Revoked,
    Stale,
    Unavailable,
    Uncertain,
    Retired,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::play) enum TerminalDisposition {
    Switch([u8; 16]),
    Training,
    #[allow(dead_code, reason = "adapter policy for the consumer lanes")]
    Refused,
    Ended,
    #[allow(dead_code, reason = "adapter policy for the consumer lanes")]
    Handoff,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::play) enum ExchangeOutcome {
    Applied,
    Released(Release),
    Rearmed(ExchangeId),
    Transferred(ExchangeId),
    Terminal(TerminalDisposition),
}

/// Legacy cleanup groups whose registered fields are owned by projection hooks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[allow(
    dead_code,
    reason = "the consumer lanes opt into ownership of these slots"
)]
pub(in crate::play) enum ExchangeSlot {
    AccountAchievements,
    CastConsent,
    ChannelSwitch,
    CharacterAchievements,
    CyclopediaMap,
    Gift,
    Guild,
    HirelingCheckout,
    House,
    HouseFurnitureWrap,
    HouseTransfer,
    Highscores,
    Imbue,
    ItemMove,
    #[cfg(bevy_shell)]
    ManagedMove,
    Modal,
    Party,
    PersonalMapMarks,
    Proficiency,
    Returner,
    ServerInfo,
    Spellbook,
    Stash,
    Subarea,
    Support,
    TaskBoard,
    Training,
    Vip,
}

#[derive(Debug)]
pub(in crate::play) enum ExchangeReply {
    Feature(GatedCommandResult),
    Chat(oteryn_session::ChatOutcome),
    CommandRefused {
        command_id: u64,
        code: u32,
    },
    Step {
        outcome: oteryn_session::StepOutcome,
        detail: Option<oteryn_session::refusal_detail::RefusalDetail>,
    },
    ItemMove {
        command_id: u64,
        response: oteryn_session::item_movement::MoveResponse,
    },
    AccountAchievements {
        command_id: u64,
        response: oteryn_session::account_achievements::Response,
    },
    Stash {
        command_id: u64,
        response: oteryn_client_runtime::stash::StashResponse,
    },
    #[allow(
        dead_code,
        reason = "consumer reply decoders can supply their own typed data"
    )]
    Decoded {
        command_id: u64,
        response: Box<dyn std::any::Any + Send>,
    },
    DecodeFailed {
        command_id: u64,
        error: SessionError,
    },
}

impl ExchangeReply {
    fn command_id(&self) -> u64 {
        match self {
            Self::Feature(reply) => reply.command_id,
            Self::Chat(reply) => reply.command_id,
            Self::Step { outcome, .. } => outcome.command_id,
            Self::CommandRefused { command_id, .. }
            | Self::ItemMove { command_id, .. }
            | Self::AccountAchievements { command_id, .. }
            | Self::Stash { command_id, .. }
            | Self::Decoded { command_id, .. }
            | Self::DecodeFailed { command_id, .. } => *command_id,
        }
    }
}

#[must_use]
pub(in crate::play) enum ExchangeReduction {
    Applied,
    Terminal(TerminalDisposition),
    #[allow(
        dead_code,
        reason = "consumer reducers propose registered continuations"
    )]
    Continue(ExchangeRequest<ExchangeCommand>),
    #[allow(
        dead_code,
        reason = "independent enrichment is wired by the consumer lanes"
    )]
    ReadContinuations(Vec<ExchangeRequest<ExchangeCommand>>),
}

/// Decodes one correlated feature result with the connection's capability predicate.
pub(in crate::play) type ExchangeReplyDecoder = fn(
    &FeatureCommand,
    GatedCommandResult,
    &dyn Fn(u32) -> bool,
) -> Result<ExchangeReply, SessionError>;

fn decode_stash_exchange(
    command: &FeatureCommand,
    result: GatedCommandResult,
    selected: &dyn Fn(u32) -> bool,
) -> Result<ExchangeReply, SessionError> {
    use oteryn_client_runtime::stash::{StashResponse, stash};
    use oteryn_session::{CommandStatus, FoundationProtocolError};
    if (command.capability, command.kind)
        != (stash::CAPABILITY_STASH_V1, stash::COMMAND_TYPE_STASH_INTENT)
    {
        return Ok(ExchangeReply::Feature(result));
    }
    let reply = if result.status == CommandStatus::Rejected && result.payload.is_empty() {
        let (intent, _) = stash::decode_stash_query(&command.payload)
            .map_err(|_| SessionError::Protocol(FoundationProtocolError::MalformedFrame))?;
        stash::StashReply {
            outcome: stash::StashOutcome::Rejected,
            page: intent.page,
            has_more: false,
            rows: Vec::new(),
            stowed_quantity: 0,
            transaction: None,
        }
    } else {
        oteryn_session::decode_stash_reply_with_stack_maximum(
            &result.payload,
            selected(stash::CAPABILITY_STASH_STACK_MAXIMUM_V1),
        )?
    };
    Ok(ExchangeReply::Stash {
        command_id: result.command_id,
        response: StashResponse {
            status: result.status,
            reply,
        },
    })
}

/// Owns the pending slot, intent revision, exact cursor and any durable identity.
/// Hooks run synchronously under the mailbox lock. The typed decoder and reducer can
/// settle durable evidence even when the presentation which started the work is stale.
pub(in crate::play) trait ExchangeProjection: std::fmt::Debug + Send {
    fn slot(&self) -> Option<ExchangeSlot> {
        None
    }
    /// The registry copies this function into the wire attempt. The worker runs it
    /// outside the mailbox lock and returns decode failures through the held-reply path.
    fn reply_decoder(&self) -> Option<ExchangeReplyDecoder> {
        self.slot().and_then(feature_decoders::for_slot)
    }

    /// Mirrors features/0062-stash/reverse.rs:143 in the legacy implementation.
    /// A failed reverse-page probe preserves the already committed receipt.
    fn recover_stash_reverse_probe_decode(&self) -> bool {
        false
    }

    /// Records durable evidence from a correlated failure before the entry is retired.
    fn fatal_decode_failed(&mut self, _: &mut Mailbox) {}

    #[cfg(all(any(test, feature = "test-support"), bevy_shell))]
    fn stash_fixture_request(&self) -> Option<oteryn_client_runtime::stash::StashCommand> {
        None
    }

    fn reserve(&mut self, mailbox: &mut Mailbox, id: ExchangeId) -> bool;
    fn current(&self, mailbox: &Mailbox, id: ExchangeId) -> bool;
    fn observe_reply_position(&mut self, _: u64, _: &ExchangeReply) {}

    fn retry_after_refusal(&self, _: &Mailbox, _: bool) -> bool {
        true
    }

    fn start_recovery(&mut self) {}

    fn transfer_lookup(&self, _: bool) -> bool {
        true
    }

    fn settling_retired_reply(&mut self, _: bool) {}

    /// The server left the request without an answer and play goes on: tell the player, and keep
    /// the window from repeating it by itself.
    fn unanswered(&mut self, _: &mut Mailbox) {}

    fn revoke_action(&mut self, mailbox: &mut Mailbox, id: ExchangeId);
    fn apply(
        &mut self,
        _mailbox: &mut Mailbox,
        _reply: GatedCommandResult,
        _current: bool,
    ) -> Option<TerminalDisposition> {
        None
    }
    #[cfg(any(test, feature = "test-support"))]
    fn bulk_fixture_requests(&self) -> Option<Vec<oteryn_session::item_movement::MoveRequest>> {
        None
    }

    fn ordered_dispatch_started(&mut self) {}

    /// Some terminal receipts release the connection immediately.
    fn ends_before_drain(&self, _: &Mailbox, _: &ExchangeReply) -> bool {
        false
    }

    /// Reduce a held reply and optionally propose a child. Only reserve the child in its hook.
    fn reduce(
        &mut self,
        mailbox: &mut Mailbox,
        reply: ExchangeReply,
        current: bool,
    ) -> ExchangeReduction {
        // Typed reducers opt in by overriding this method.
        #[allow(
            unused_variables,
            reason = "typed reply fields are consumed by the consumer lanes"
        )]
        match reply {
            ExchangeReply::Feature(reply) => self
                .apply(mailbox, reply, current)
                .map_or(ExchangeReduction::Applied, ExchangeReduction::Terminal),
            ExchangeReply::CommandRefused { code, .. } => ExchangeReduction::Applied,
            ExchangeReply::AccountAchievements { response, .. } => ExchangeReduction::Applied,
            ExchangeReply::ItemMove { response, .. } => ExchangeReduction::Applied,
            ExchangeReply::Step { detail, .. } => ExchangeReduction::Applied,
            ExchangeReply::Stash { response, .. } => ExchangeReduction::Applied,
            ExchangeReply::Chat(_) => ExchangeReduction::Applied,
            ExchangeReply::Decoded { response, .. } => ExchangeReduction::Applied,
            ExchangeReply::DecodeFailed { error, .. } => ExchangeReduction::Applied,
        }
    }
    /// Move the reservation of a transferred attempt when a bound handoff replaces the mailbox.
    fn carry_reservation(
        &mut self,
        _source: &mut Mailbox,
        _destination: &mut Mailbox,
        _id: ExchangeId,
    ) {
    }
    fn resolved(
        &mut self,
        mailbox: &mut Mailbox,
        id: ExchangeId,
        outcome: ExchangeOutcome,
        sent: bool,
    );
}

#[derive(Clone, Debug)]
#[allow(
    dead_code,
    reason = "typed transport constructors are used by the consumer lanes"
)]
pub(in crate::play) enum ExchangeCommand {
    Feature(FeatureCommand),
    FeatureRequiring {
        command: FeatureCommand,
        requires: u32,
    },
    AccountAchievements {
        page: u32,
        completion: Option<oteryn_session::account_achievements::AchievementCompletion>,
    },
    Step {
        direction: oteryn_session::StepDirection,
        not_before: Option<tokio::time::Instant>,
    },
    ItemMove(oteryn_session::item_movement::MoveRequest),
    Chat(oteryn_session::ChatIntent),
}

impl ExchangeCommand {
    #[cfg(bevy_shell)]
    fn diagnostic_trace(&self) -> crate::play_trace::actions::Trace {
        use crate::play_trace::actions::Trace;
        match self {
            Self::Step { .. } => Trace::queued("step", 0, 0),
            Self::Chat(_) => Trace::queued("chat", 0, 0),
            Self::ItemMove(_) => Trace::queued("item_move", 0, 0),
            Self::AccountAchievements { .. } => Trace::queued("achievements", 0, 0),
            Self::Feature(c) | Self::FeatureRequiring { command: c, .. } => {
                Trace::queued("registered_feature", c.capability as u64, c.kind as u64)
            }
        }
    }
    fn is_ready(&self) -> bool {
        match self {
            Self::Step {
                not_before: Some(at),
                ..
            } => tokio::time::Instant::now() >= *at,
            _ => true,
        }
    }
}

impl From<FeatureCommand> for ExchangeCommand {
    fn from(command: FeatureCommand) -> Self {
        Self::Feature(command)
    }
}

#[derive(Debug)]
pub(in crate::play) struct ExchangeRequest<C = FeatureCommand> {
    pub kind: ExchangeKind,
    pub command: C,
    pub stamp: Option<SubmissionStamp>,
    pub recovery: Option<FeatureCommand>,
    pub projection: Box<dyn ExchangeProjection>,
}

impl<C> ExchangeRequest<C> {
    #[allow(dead_code, reason = "consumer lanes use typed request commands")]
    pub(in crate::play) fn with_command<T>(self, command: T) -> ExchangeRequest<T> {
        ExchangeRequest {
            kind: self.kind,
            command,
            stamp: self.stamp,
            recovery: self.recovery,
            projection: self.projection,
        }
    }

    fn into_registered(self) -> ExchangeRequest<ExchangeCommand>
    where
        C: Into<ExchangeCommand>,
    {
        ExchangeRequest {
            kind: self.kind,
            command: self.command.into(),
            stamp: self.stamp,
            recovery: self.recovery,
            projection: self.projection,
        }
    }
}

impl From<ExchangeRequest> for ExchangeRequest<ExchangeCommand> {
    fn from(request: ExchangeRequest) -> Self {
        request.into_registered()
    }
}

#[derive(Debug)]
struct Exchange {
    #[cfg(bevy_shell)]
    trace: crate::play_trace::actions::Trace,
    request: ExchangeRequest<ExchangeCommand>,
    progress: ExchangeProgress,
    held: Option<ExchangeReply>,
    continuations: Continuations,
    order: Option<OrderedAttempt>,
}

pub(in crate::play) struct WireExchange<C = FeatureCommand> {
    pub id: ExchangeId,
    pub command: C,
    pub stamp: Option<SubmissionStamp>,
    pub progress: ExchangeProgress,
    decoder: Option<ExchangeReplyDecoder>,
}

impl WireExchange<ExchangeCommand> {
    pub(in crate::play) fn decode_feature_reply(
        &self,
        command: &FeatureCommand,
        reply: GatedCommandResult,
        selected: &dyn Fn(u32) -> bool,
    ) -> ExchangeReply {
        let command_id = reply.command_id;
        let Some(decoder) = self
            .decoder
            .filter(|_| self.progress.command_id() == Some(command_id))
        else {
            return ExchangeReply::Feature(reply);
        };
        match decoder(command, reply, selected) {
            Ok(decoded) if decoded.command_id() == command_id => decoded,
            Ok(decoded) => ExchangeReply::DecodeFailed {
                command_id,
                error: SessionError::CommandIdMismatch {
                    expected: command_id,
                    actual: decoded.command_id(),
                },
            },
            Err(error) => ExchangeReply::DecodeFailed { command_id, error },
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Continuations {
    Any,
    ReadOnly,
    None,
}

impl Continuations {
    fn allows(self, kind: ExchangeKind) -> bool {
        matches!(
            (self, kind),
            (Self::Any | Self::ReadOnly, ExchangeKind::ReadContinuation)
                | (
                    Self::Any,
                    ExchangeKind::ActionContinuation | ExchangeKind::Mutation
                )
        )
    }
}

#[derive(Clone, Copy)]
enum Retirement {
    Refusal,
    Acceptance,
    Handoff,
    Transport,
}

#[derive(Debug, Default)]
pub(super) struct ExchangeRegistry {
    gate: LogoutGateOwner,
    epoch: u64,
    serial: u64,
    destination: Option<[u8; 16]>,
    awaiting_presentation: bool,
    handoff_committed: bool,
    gift_registered: bool,
    registration_closed: bool,
    /// A scope handoff dropped the queued logout, which the destination still owes the player.
    logout_carried: bool,
    /// Ends the idle wait of the session task when an exchange is queued.
    queued: std::sync::Arc<tokio::sync::Notify>,
    #[cfg(bevy_shell)]
    logout_generation: u64,
    #[cfg(bevy_shell)]
    training_logout_batch: Vec<crate::character_selection::TrainingSelection>,
    queue: VecDeque<ExchangeId>,
    entries: BTreeMap<ExchangeId, Exchange>,
}

impl ExchangeRegistry {
    fn close_fence(&mut self) {
        self.gate.activate_logout_fence(std::time::Instant::now());
    }

    fn resume_fence(&mut self) {
        self.gate.reopen_logout_fence();
    }

    fn seal_fence(&mut self) {
        self.gate.finish_logout_fence();
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl crate::play::PlayLink {
    /// Moves the start of a pending logout into the past.
    pub fn age_logout(&self, age: std::time::Duration) {
        if let Some(at) = std::time::Instant::now().checked_sub(age) {
            let mailbox = lock(&self.mailbox);
            mailbox.exchanges.gate.activate_logout_fence(at);
        }
    }
}

impl Mailbox {
    pub(in crate::play) fn receipt_progress(&self) -> ExchangeProgress {
        self.exchanges.gate.new_exchange()
    }

    pub(in crate::play) fn logout_gate(&self) -> LogoutGate {
        self.exchanges.gate.fence().clone()
    }

    pub(in crate::play) fn commit_exchange_handoff(
        &mut self,
        destination: Option<[u8; 16]>,
    ) -> bool {
        ExchangeRegistry::handoff(self, destination)
    }

    pub(in crate::play) fn exchange_destination_waiting(&self, session: Option<[u8; 16]>) -> bool {
        self.exchanges.awaiting_presentation && self.exchanges.destination == session
    }

    pub(in crate::play) fn present_exchange_destination(&mut self, session: Option<[u8; 16]>) {
        ExchangeRegistry::present_destination(self, session);
    }

    #[cfg(bevy_shell)]
    pub(in crate::play) fn collect_owned_house_pages(&mut self) -> bool {
        ExchangeRegistry::collect_owned_house_pages(self)
    }

    pub(in crate::play) fn owns_exchange_slot(&self, slot: ExchangeSlot) -> bool {
        self.exchanges
            .entries
            .values()
            .any(|entry| entry.request.projection.slot() == Some(slot))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn owned_exchange_slots(&self) -> BTreeSet<ExchangeSlot> {
        self.exchanges.owned_slots()
    }

    /// Store admission clears Gift. A destination keeps the registered receipt and lookup.
    #[allow(
        dead_code,
        reason = "the Store Gift lane calls this from its initializer"
    )]
    pub(in crate::play) fn initialize_store_gift(&mut self) {
        ExchangeRegistry::initialize_store_gift(self);
    }

    pub(super) fn carry_exchanges_to(&mut self, destination: &mut Self) {
        ExchangeRegistry::carry(self, destination);
    }

    /// Register while the caller holds the mailbox lock.
    #[allow(dead_code, reason = "locked consumer entry point")]
    pub(in crate::play) fn register_exchange<C: Into<ExchangeCommand>>(
        &mut self,
        commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
        request: ExchangeRequest<C>,
    ) -> Option<ExchangeId> {
        self.register_exchange_if(|| !commands.is_closed(), request)
    }

    #[allow(
        dead_code,
        reason = "consumer callers may already have checked their queue"
    )]
    pub(in crate::play) fn register_exchange_locked<C: Into<ExchangeCommand>>(
        &mut self,
        queue_open: bool,
        request: ExchangeRequest<C>,
    ) -> Option<ExchangeId> {
        self.register_exchange_if(|| queue_open, request)
    }

    fn register_exchange_if<C: Into<ExchangeCommand>>(
        &mut self,
        queue_open: impl FnOnce() -> bool,
        request: ExchangeRequest<C>,
    ) -> Option<ExchangeId> {
        if !ExchangeRegistry::can_register(self, request.kind) {
            return None;
        }
        ExchangeRegistry::register(
            self,
            request.into_registered(),
            Continuations::Any,
            queue_open,
        )
    }

    pub(super) fn retire_terminal_exchanges(&mut self, keep_training_batch: bool) {
        ExchangeRegistry::accepted(self, keep_training_batch);
    }

    pub(super) fn terminate_exchanges(&mut self) {
        ExchangeRegistry::terminate(self);
    }
}

impl PlayLink {
    /// Reserves the panel slot and publishes the wire attempt in one mailbox transaction.
    #[allow(
        dead_code,
        reason = "panel adapters opt into registration in the consumer lanes"
    )]
    pub(in crate::play) fn register_exchange<C: Into<ExchangeCommand>>(
        &self,
        request: ExchangeRequest<C>,
    ) -> Option<ExchangeId> {
        lock(&self.mailbox).register_exchange(&self.commands, request)
    }
}

impl Mailbox {
    pub(in crate::play) fn logout_pending(&self) -> bool {
        self.exchanges.gate.fence().is_closed()
    }

    /// The player asked to leave and the server has not confirmed it, also while the logout waits
    /// for the destination of a scope handoff.
    pub(super) fn logout_owed(&self) -> bool {
        self.logout_pending() || self.exchanges.logout_carried
    }

    pub(in crate::play) fn exchange_queued(&self) -> std::sync::Arc<tokio::sync::Notify> {
        std::sync::Arc::clone(&self.exchanges.queued)
    }

    /// The logout that a scope handoff overtook, to be sent now on the destination.
    pub(in crate::play) fn receive_carried_logout(&mut self) -> Option<PlayCommand> {
        ExchangeRegistry::resume_logout(self).then_some(PlayCommand::Logout)
    }

    pub(in crate::play) fn receive_logout(
        &mut self,
        commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    ) -> Result<PlayCommand, tokio::sync::mpsc::error::TryRecvError> {
        loop {
            match self.next_command(commands)? {
                PlayCommand::Logout => return Ok(PlayCommand::Logout),
                command => self.settle_unsent(command, unsent::Fate::NotSent),
            }
        }
    }
}

impl Outbox {
    pub(in crate::play) fn logout_pending(&self) -> bool {
        lock(&self.0).logout_pending()
    }

    /// A logout that a scope handoff overtook goes out next, now that the destination shows.
    pub(in crate::play) fn logout_carried(&self) -> bool {
        let mailbox = lock(&self.0);
        mailbox.exchanges.logout_carried && !mailbox.scope_pending && !mailbox.scope_initialize
    }

    /// The player is leaving: no read of the client's own goes out before the logout.
    pub(in crate::play) fn logout_waits(&self) -> bool {
        self.logout_pending() || self.logout_carried()
    }

    pub(in crate::play) fn logout_refused(&self, result: Option<LogoutResult>) {
        ExchangeRegistry::refused(&mut lock(&self.0), result);
        self.flush_support_settlements();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::play) fn logged_out(&self) {
        self.finish_logout(false);
    }

    pub(in crate::play) fn accepted_logout_request(&self) {
        self.finish_logout(true);
    }

    fn finish_logout(&self, requested: bool) {
        use crate::play::end::TerminalReport;
        let committed = {
            let mut mailbox = lock(&self.0);
            let mut report = TerminalReport::new(crate::play::PlayEnd::LoggedOut);
            report.training = !requested && mailbox.properties.training.offline_confirmed;
            mailbox.claim_terminal(report, requested)
        };
        if committed {
            self.clear_end_panels();
        }
    }
}

impl PlayLink {
    pub(in crate::play) fn logout_pending(&self) -> bool {
        lock(&self.mailbox).logout_pending()
    }

    #[cfg(bevy_shell)]
    pub fn proficiency_draft_generation(&self) -> (u64, u64) {
        let mailbox = lock(&self.mailbox);
        (mailbox.exchanges.epoch, mailbox.exchanges.logout_generation)
    }

    #[cfg(bevy_shell)]
    pub fn logout_generation(&self) -> u64 {
        lock(&self.mailbox).exchanges.logout_generation
    }

    pub fn request_logout(&self) {
        self.send_logout_with(
            #[cfg(bevy_shell)]
            Vec::new(),
        );
    }

    fn send_logout_with(
        &self,
        #[cfg(bevy_shell)] batch: Vec<crate::character_selection::TrainingSelection>,
    ) {
        let committed = {
            let mut mailbox = lock(&self.mailbox);
            let open = !mailbox.terminal_claimed();
            ExchangeRegistry::request_logout(
                &mut mailbox,
                &self.commands,
                #[cfg(bevy_shell)]
                batch,
            );
            open && mailbox.terminal_claimed()
        };
        if committed {
            Outbox(self.mailbox.clone()).clear_end_panels();
        }
    }

    #[cfg(bevy_shell)]
    pub fn request_training_logout(
        &self,
        batch: Vec<crate::character_selection::TrainingSelection>,
    ) {
        self.send_logout_with(batch);
    }

    #[cfg(bevy_shell)]
    pub fn take_training_logout_batch(&self) -> Vec<crate::character_selection::TrainingSelection> {
        ExchangeRegistry::take_training_logout_batch(&mut lock(&self.mailbox))
    }

    #[cfg(any(bevy_shell, test, feature = "test-support"))]
    pub fn take_multi_training_offer(&self) -> bool {
        let mut mailbox = lock(&self.mailbox);
        std::mem::take(&mut mailbox.multi_training_offered) && !mailbox.world_input_blocked()
    }
}
