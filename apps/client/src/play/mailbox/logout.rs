//! Logout requests and receipts, including the offline-training batch handoff.
use super::{Mailbox, Outbox, PlayEvent, PlayLink, lock};
use crate::combat_input::PlayCommand;
use oteryn_session::LogoutResult;

use std::collections::{BTreeMap, BTreeSet, VecDeque};

mod initialize;
mod ordered;

#[cfg(test)]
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
    ChannelSwitch,
    CharacterAchievements,
    CyclopediaMap,
    Gift,
    House,
    HouseTransfer,
    Highscores,
    ItemMove,
    Modal,
    Party,
    PersonalMapMarks,
    Proficiency,
    Returner,
    ServerInfo,
    Spellbook,
    Stash,
    Subarea,
    Training,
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
        match self.slot() {
            Some(ExchangeSlot::Stash) => Some(decode_stash_exchange),
            _ => None,
        }
    }

    /// The reverse-page probe may fail after a committed stash mutation. The
    /// legacy path retains that mutation's receipt at features/0062-stash/reverse.rs:143 in the legacy implementation.
    fn recover_stash_reverse_probe_decode(&self) -> bool {
        false
    }

    #[cfg(all(test, bevy_shell))]
    fn stash_fixture_request(&self) -> Option<oteryn_client_runtime::stash::StashCommand> {
        None
    }

    fn reserve(&mut self, mailbox: &mut Mailbox, id: ExchangeId) -> bool;
    fn current(&self, mailbox: &Mailbox, id: ExchangeId) -> bool;
    fn observe_reply_position(&mut self, _: u64, _: &ExchangeReply) {}

    fn revoke_action(&mut self, mailbox: &mut Mailbox, id: ExchangeId);
    fn apply(
        &mut self,
        _mailbox: &mut Mailbox,
        _reply: GatedCommandResult,
        _current: bool,
    ) -> Option<TerminalDisposition> {
        None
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
    terminal_end: bool,
    registration_closed: bool,
    #[cfg(bevy_shell)]
    logout_generation: u64,
    #[cfg(bevy_shell)]
    training_logout_batch: Vec<crate::character_selection::TrainingSelection>,
    queue: VecDeque<ExchangeId>,
    entries: BTreeMap<ExchangeId, Exchange>,
}

impl ExchangeRegistry {
    fn next_id(&mut self) -> Option<ExchangeId> {
        self.serial = self.serial.checked_add(1)?;
        Some(ExchangeId {
            epoch: self.epoch,
            serial: self.serial,
        })
    }

    fn queue(
        &mut self,
        id: ExchangeId,
        request: ExchangeRequest<ExchangeCommand>,
        continuations: Continuations,
    ) {
        self.entries.insert(
            id,
            Exchange {
                request,
                progress: self.gate.new_exchange(),
                held: None,
                continuations,
                order: None,
            },
        );
        self.queue.push_back(id);
    }

    fn request_logout(
        mailbox: &mut Mailbox,
        commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
        #[cfg(bevy_shell)] batch: Vec<crate::character_selection::TrainingSelection>,
    ) {
        #[cfg(bevy_shell)]
        if !batch.is_empty() && mailbox.world_input_blocked() {
            return;
        }
        if !mailbox.scope_pending && !mailbox.logout_pending() {
            Self::activate(mailbox);
            if mailbox.exchanges.terminal_end {
                return;
            }
            if commands.send(PlayCommand::Logout).is_err() {
                Self::accepted(mailbox, true);
                return;
            }
            oteryn_client_ui::target_move::cancel(&mut mailbox.target_walk);
            if let Some(read) = &mut mailbox.bar_actions.item_cooldown_read {
                read.activate = false;
            }
            mailbox.bar_actions.deferred_item_read = None;
            mailbox.world_context.clear_targeting();
            mailbox.world_context.rune_targeting = false;
            mailbox.item_movement.dragged = None;
            mailbox.item_movement.prompt = None;
            #[cfg(bevy_shell)]
            {
                mailbox.exchanges.logout_generation =
                    mailbox.exchanges.logout_generation.wrapping_add(1);
                mailbox.exchanges.training_logout_batch = batch;
            }
        }
    }

    fn activate(mailbox: &mut Mailbox) {
        mailbox
            .exchanges
            .gate
            .activate_logout_fence(std::time::Instant::now());
        mailbox.exchanges.queue.clear();
        for (id, mut entry) in std::mem::take(&mut mailbox.exchanges.entries) {
            let kind = entry.request.kind;
            if kind == ExchangeKind::ActionContinuation {
                entry.request.projection.revoke_action(mailbox, id);
            }
            if entry.held.is_some() && kind == ExchangeKind::Terminal {
                Self::apply(mailbox, id, entry);
            } else if entry.progress.command_id().is_none() && !kind.can_retry() {
                Self::release(mailbox, id, entry, Release::Revoked);
            } else {
                mailbox.exchanges.entries.insert(id, entry);
            }
        }
    }

    fn apply(
        mailbox: &mut Mailbox,
        id: ExchangeId,
        mut entry: Exchange,
    ) -> Option<ExchangeReduction> {
        let current = entry.request.projection.current(mailbox, id);
        if !current && !entry.request.kind.durable() {
            Self::release(mailbox, id, entry, Release::Stale);
            return None;
        }
        let reply = entry.held.take()?;
        let reduction = entry.request.projection.reduce(mailbox, reply, current);
        let outcome = match &reduction {
            ExchangeReduction::Terminal(disposition) => ExchangeOutcome::Terminal(*disposition),
            ExchangeReduction::Applied
            | ExchangeReduction::Continue(_)
            | ExchangeReduction::ReadContinuations(_) => ExchangeOutcome::Applied,
        };
        entry.request.projection.resolved(
            mailbox,
            id,
            outcome,
            entry.progress.command_id().is_some(),
        );
        if outcome == ExchangeOutcome::Terminal(TerminalDisposition::Ended) {
            mailbox.exchanges.gate.finish_logout_fence();
            #[cfg(bevy_shell)]
            mailbox.exchanges.training_logout_batch.clear();
            mailbox.exchanges.terminal_end = true;
        }
        current.then_some(reduction).filter(|reduction| {
            matches!(
                reduction,
                ExchangeReduction::Continue(_) | ExchangeReduction::ReadContinuations(_)
            )
        })
    }

    fn reserve_children(
        mailbox: &mut Mailbox,
        reduction: ExchangeReduction,
        continuations: Continuations,
    ) -> Option<ExchangeId> {
        if mailbox.exchanges.terminal_end {
            return None;
        }
        match reduction {
            ExchangeReduction::Continue(child) if continuations.allows(child.kind) => {
                Self::register(mailbox, child, continuations, || true)
            }
            ExchangeReduction::ReadContinuations(children)
                if continuations.allows(ExchangeKind::ReadContinuation) =>
            {
                for child in children {
                    if child.kind == ExchangeKind::ReadContinuation {
                        Self::register(mailbox, child, continuations, || true);
                    }
                }
                None
            }
            _ => None,
        }
    }

    fn release(mailbox: &mut Mailbox, id: ExchangeId, mut entry: Exchange, reason: Release) {
        mailbox.exchanges.gate.revoke_exchanges([&entry.progress]);
        entry.request.projection.resolved(
            mailbox,
            id,
            ExchangeOutcome::Released(reason),
            entry.progress.command_id().is_some(),
        );
    }

    fn rearm(mailbox: &mut Mailbox, id: ExchangeId, mut entry: Exchange, transfer: bool) {
        let Some(new_id) = mailbox.exchanges.next_id() else {
            Self::release(mailbox, id, entry, Release::QueueClosed);
            return;
        };
        let outcome = if transfer {
            ExchangeOutcome::Transferred(new_id)
        } else {
            ExchangeOutcome::Rearmed(new_id)
        };
        entry.request.projection.resolved(
            mailbox,
            id,
            outcome,
            entry.progress.command_id().is_some(),
        );
        let continuations = if transfer {
            Continuations::None
        } else if matches!(entry.continuations, Continuations::None) {
            entry.continuations
        } else {
            Continuations::ReadOnly
        };
        if !transfer && let Some(order) = entry.order.take() {
            Self::insert_ordered(mailbox, new_id, entry.request, continuations, order);
        } else {
            mailbox
                .exchanges
                .queue(new_id, entry.request, continuations);
        }
    }

    fn retire(mailbox: &mut Mailbox, transition: Retirement) {
        mailbox.exchanges.queue.clear();
        let entries = std::mem::take(&mut mailbox.exchanges.entries);
        mailbox
            .exchanges
            .gate
            .revoke_exchanges(entries.values().map(|entry| &entry.progress));
        if matches!(transition, Retirement::Handoff) {
            mailbox.exchanges.epoch = mailbox.exchanges.epoch.wrapping_add(1);
        }
        let mut follow_ups = Vec::new();
        for (id, mut entry) in entries {
            let kind = entry.request.kind;
            if entry.held.is_some() && (kind.durable() || matches!(transition, Retirement::Refusal))
            {
                let continuations = match (transition, entry.continuations) {
                    (Retirement::Refusal, Continuations::Any | Continuations::ReadOnly) => {
                        Continuations::ReadOnly
                    }
                    _ => Continuations::None,
                };
                if let Some(reduction) = Self::apply(mailbox, id, entry)
                    && continuations.allows(ExchangeKind::ReadContinuation)
                {
                    follow_ups.push(reduction);
                }
                continue;
            }
            let sent = entry.progress.command_id().is_some();
            let current = entry.request.projection.current(mailbox, id);
            let retry = match transition {
                Retirement::Refusal => current && kind.can_retry(),
                Retirement::Handoff => {
                    matches!(kind, ExchangeKind::Support | ExchangeKind::ReceiptLookup)
                }
                Retirement::Acceptance | Retirement::Transport => false,
            };
            if retry {
                Self::rearm(
                    mailbox,
                    id,
                    entry,
                    matches!(transition, Retirement::Handoff),
                );
            } else if matches!(
                kind,
                ExchangeKind::Mutation | ExchangeKind::ActionContinuation
            ) && sent
                && matches!(transition, Retirement::Refusal | Retirement::Handoff)
                && let Some(recovery) = entry.request.recovery.take()
            {
                entry.request.kind = ExchangeKind::ReceiptLookup;
                entry.request.command = recovery.into();
                Self::rearm(
                    mailbox,
                    id,
                    entry,
                    matches!(transition, Retirement::Handoff),
                );
            } else {
                let reason = if sent && kind.durable() && entry.held.is_none() {
                    Release::Uncertain
                } else if matches!(transition, Retirement::Refusal) && !current {
                    Release::Stale
                } else {
                    Release::Retired
                };
                Self::release(mailbox, id, entry, reason);
            }
        }
        for reduction in follow_ups {
            Self::reserve_children(mailbox, reduction, Continuations::ReadOnly);
        }
    }

    fn refused(mailbox: &mut Mailbox, result: Option<LogoutResult>) {
        // Hold the gate through the drain. Direct enqueues and deferred reads must
        // never become eligible for dispatch just because the server refused logout.
        crate::play::activity_scope::discard_commands(mailbox);
        let owned = mailbox.exchanges.owned_slots();
        mailbox.cancel_queued_requests(&owned);
        mailbox.cancel_world_gameplay_requests();
        mailbox.use_with_pending = false;
        Self::retire(mailbox, Retirement::Refusal);
        if !mailbox.exchanges.terminal_end {
            mailbox.exchanges.gate.reopen_logout_fence();
        }
        #[cfg(bevy_shell)]
        mailbox.exchanges.training_logout_batch.clear();
        if !mailbox.exchanges.terminal_end {
            mailbox.logout_refused = Some(result);
        }
    }

    fn owned_slots(&self) -> BTreeSet<ExchangeSlot> {
        self.entries
            .values()
            .filter_map(|entry| entry.request.projection.slot())
            .collect()
    }

    fn register(
        mailbox: &mut Mailbox,
        mut request: ExchangeRequest<ExchangeCommand>,
        continuations: Continuations,
        queue_open: impl FnOnce() -> bool,
    ) -> Option<ExchangeId> {
        let id = mailbox.exchanges.next_id()?;
        if !request.projection.reserve(mailbox, id) {
            return None;
        }
        if !queue_open() {
            request.projection.resolved(
                mailbox,
                id,
                ExchangeOutcome::Released(Release::QueueClosed),
                false,
            );
            return None;
        }
        mailbox.exchanges.gift_registered |= request.projection.slot() == Some(ExchangeSlot::Gift);
        mailbox.exchanges.queue(id, request, continuations);
        Some(id)
    }

    fn can_register(mailbox: &Mailbox, kind: ExchangeKind) -> bool {
        !mailbox.exchanges.registration_closed
            && !mailbox.exchanges.terminal_end
            && mailbox.ended.is_none()
            && (!(mailbox.logout_pending() || mailbox.scope_pending || mailbox.scope_initialize)
                || matches!(kind, ExchangeKind::Support | ExchangeKind::AdmissionRead))
    }

    fn accepted(mailbox: &mut Mailbox, keep_training_batch: bool) {
        mailbox.exchanges.gate.finish_logout_fence();
        mailbox.exchanges.registration_closed = true;
        Self::retire(mailbox, Retirement::Acceptance);
        #[cfg(bevy_shell)]
        if !keep_training_batch {
            mailbox.exchanges.training_logout_batch.clear();
        }
        #[cfg(not(bevy_shell))]
        let _ = keep_training_batch;
    }
}

impl Mailbox {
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

    pub(in crate::play) fn owns_exchange_slot(&self, slot: ExchangeSlot) -> bool {
        self.exchanges
            .entries
            .values()
            .any(|entry| entry.request.projection.slot() == Some(slot))
    }

    #[cfg(test)]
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

    pub(super) fn terminate_exchanges(&mut self) {
        ExchangeRegistry::terminate(self);
    }
}

impl ExchangeRegistry {
    fn carry(source: &mut Mailbox, destination: &mut Mailbox) {
        let mut entries = std::mem::take(&mut source.exchanges.entries);
        for (&id, entry) in &mut entries {
            entry
                .request
                .projection
                .carry_reservation(source, destination, id);
        }
        if source.exchanges.gift_registered {
            destination.store.gift = std::mem::take(&mut source.store.gift);
        }
        destination.exchanges = std::mem::take(&mut source.exchanges);
        destination.exchanges.entries = entries;
    }

    fn terminate(mailbox: &mut Mailbox) {
        mailbox.exchanges.registration_closed = true;
        Self::retire(mailbox, Retirement::Transport);
    }

    fn begin_admission(mailbox: &mut Mailbox) {
        mailbox.scope_initialize = true;
        mailbox.connection.personal_map_marks_next = None;
        if mailbox.exchanges.registration_closed {
            mailbox.ended = None;
            mailbox.exchanges.terminal_end = false;
            mailbox.exchanges.gate.reopen_logout_fence();
            mailbox.exchanges.registration_closed = false;
        }
        mailbox.exchanges.handoff_committed = false;
        mailbox.exchanges.gift_registered = false;
    }

    fn initialize_store_gift(mailbox: &mut Mailbox) {
        mailbox.store.gift_open = false;
        mailbox.store.gift_fields = Default::default();
        mailbox.store.gift_reviewed = None;
        if mailbox.exchanges.handoff_committed && mailbox.exchanges.gift_registered {
            mailbox.store.gift.quote = None;
        } else {
            mailbox.store.gift = Default::default();
        }
    }

    fn present_destination(mailbox: &mut Mailbox, session: Option<[u8; 16]>) {
        if mailbox.exchange_destination_waiting(session) {
            mailbox.exchanges.awaiting_presentation = false;
            mailbox.scope_initialize = true;
        }
    }

    fn handoff(mailbox: &mut Mailbox, destination: Option<[u8; 16]>) -> bool {
        if destination.is_some() && mailbox.exchanges.destination == destination {
            return false;
        }
        mailbox.exchanges.destination = destination;
        mailbox.exchanges.handoff_committed = true;
        crate::play::activity_scope::discard_scope_commands(mailbox);
        let owned = mailbox.exchanges.owned_slots();
        Self::retire(mailbox, Retirement::Handoff);
        mailbox.exchanges.awaiting_presentation = !mailbox.exchanges.queue.is_empty();
        // Legacy cleanup still uses the pending projection to retire old window requests.
        mailbox.cancel_activity_requests_with_owned(&owned);
        #[cfg(bevy_shell)]
        mailbox.exchanges.training_logout_batch.clear();
        if !mailbox.exchanges.terminal_end {
            mailbox.exchanges.gate.reopen_logout_fence();
        }
        true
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

impl ExchangeRegistry {
    fn next_wire(
        mailbox: &mut Mailbox,
        only: Option<ExchangeId>,
    ) -> Option<WireExchange<ExchangeCommand>> {
        if mailbox.logout_pending()
            || mailbox.scope_pending
            || mailbox.scope_initialize
            || mailbox.exchanges.awaiting_presentation
        {
            return None;
        }
        loop {
            let position = mailbox.exchanges.queue.iter().position(|id| {
                only.is_none_or(|only| only == *id)
                    && mailbox
                        .exchanges
                        .entries
                        .get(id)
                        .is_none_or(|entry| entry.request.command.is_ready())
            })?;
            let id = mailbox.exchanges.queue.remove(position)?;
            let Some(entry) = mailbox.exchanges.entries.get(&id) else {
                continue;
            };
            if !entry.request.projection.current(mailbox, id) {
                if let Some(entry) = mailbox.exchanges.entries.remove(&id) {
                    Self::release(mailbox, id, entry, Release::Stale);
                }
                continue;
            }
            return Some(WireExchange {
                id,
                command: entry.request.command.clone(),
                stamp: entry.request.stamp,
                progress: entry.progress.clone(),
                decoder: entry.request.projection.reply_decoder(),
            });
        }
    }

    fn hold(
        mailbox: &mut Mailbox,
        id: ExchangeId,
        result: Result<ExchangeReply, SessionError>,
    ) -> Result<(), SessionError> {
        let reply = match result {
            Ok(ExchangeReply::Feature(reply)) if reply.command_id == 0 => {
                if let Some(entry) = mailbox.exchanges.entries.remove(&id) {
                    Self::release(mailbox, id, entry, Release::Revoked);
                }
                return Ok(());
            }
            Ok(ExchangeReply::DecodeFailed { command_id, error })
                if mailbox.exchanges.entries.get(&id).is_some_and(|entry| {
                    entry.progress.command_id() == Some(command_id)
                        && !(entry.request.kind == ExchangeKind::ReadContinuation
                            && entry.request.projection.slot() == Some(ExchangeSlot::Stash)
                            && entry
                                .request
                                .projection
                                .recover_stash_reverse_probe_decode())
                }) =>
            {
                if let Some(entry) = mailbox.exchanges.entries.remove(&id) {
                    let reason =
                        if entry.request.kind.durable() && entry.progress.command_id().is_some() {
                            Release::Uncertain
                        } else {
                            Release::Retired
                        };
                    Self::release(mailbox, id, entry, reason);
                }
                return Err(error);
            }
            Ok(reply) => reply,
            Err(SessionError::CommandRefused { code }) => {
                let Some(command_id) = mailbox
                    .exchanges
                    .entries
                    .get(&id)
                    .and_then(|entry| entry.progress.command_id())
                else {
                    return Ok(());
                };
                ExchangeReply::CommandRefused { command_id, code }
            }
            Err(SessionError::LogoutInterrupted { sent: false }) => return Ok(()),
            Err(SessionError::CapabilityNotSelected { .. })
                if mailbox
                    .exchanges
                    .entries
                    .get(&id)
                    .is_none_or(|entry| entry.progress.command_id().is_none()) =>
            {
                if let Some(entry) = mailbox.exchanges.entries.remove(&id) {
                    Self::release(mailbox, id, entry, Release::Unavailable);
                }
                return Ok(());
            }
            Err(error) => {
                if !matches!(
                    error,
                    SessionError::ScopeChanged
                        | SessionError::ActivityScopeChanged
                        | SessionError::LogoutInterrupted { .. }
                ) && let Some(entry) = mailbox.exchanges.entries.remove(&id)
                {
                    let reason =
                        if entry.request.kind.durable() && entry.progress.command_id().is_some() {
                            Release::Uncertain
                        } else {
                            Release::Retired
                        };
                    Self::release(mailbox, id, entry, reason);
                }
                return Err(error);
            }
        };
        if let Some(entry) = mailbox.exchanges.entries.get_mut(&id)
            && entry.progress.command_id() == Some(reply.command_id())
            && entry.held.is_none()
        {
            entry.held = Some(reply);
        }
        Ok(())
    }

    fn publish(mailbox: &mut Mailbox, id: ExchangeId) -> Option<ExchangeId> {
        let position = mailbox.wire.revision();
        if let Some(entry) = mailbox.exchanges.entries.get_mut(&id)
            && let Some(reply) = &entry.held
        {
            entry
                .request
                .projection
                .observe_reply_position(position, reply);
        }
        let closed = mailbox.logout_pending();
        if mailbox.exchanges.entries.get(&id).is_some_and(|entry| {
            entry.held.is_some() && (!closed || entry.request.kind == ExchangeKind::Terminal)
        }) && let Some(entry) = mailbox.exchanges.entries.remove(&id)
        {
            let continuations = if closed || mailbox.scope_pending || mailbox.scope_initialize {
                Continuations::None
            } else {
                entry.continuations
            };
            let paced = entry
                .order
                .as_ref()
                .filter(|route| route.paced)
                .map(|route| route.commands.clone());
            let reduction = Self::apply(mailbox, id, entry)?;
            if let Some(commands) = paced
                && let ExchangeReduction::Continue(request) = &reduction
                && request.kind == ExchangeKind::ActionContinuation
            {
                if continuations.allows(request.kind)
                    && let ExchangeReduction::Continue(request) = reduction
                    && let Some(commands) = commands.upgrade()
                {
                    Self::register_ordered(mailbox, &commands, request, true);
                }
                return None;
            }
            return Self::reserve_children(mailbox, reduction, continuations);
        }
        None
    }

    #[cfg(bevy_shell)]
    fn take_training_logout_batch(
        mailbox: &mut Mailbox,
    ) -> Vec<crate::character_selection::TrainingSelection> {
        std::mem::take(&mut mailbox.exchanges.training_logout_batch)
    }
}

impl Outbox {
    pub(in crate::play) fn begin_exchange_admission(&self) {
        ExchangeRegistry::begin_admission(&mut lock(&self.0));
    }

    /// Worker-owned registration for admission reads and receipt recovery.
    #[allow(
        dead_code,
        reason = "worker registration is used by the consumer lanes"
    )]
    pub(in crate::play) fn register_worker_exchange<C: Into<ExchangeCommand>>(
        &self,
        request: ExchangeRequest<C>,
    ) -> Option<ExchangeId> {
        let mut mailbox = lock(&self.0);
        let receiver = mailbox.command_receiver.upgrade();
        mailbox.register_exchange_if(
            || {
                receiver.is_none_or(|receiver| {
                    !receiver
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .is_closed()
                })
            },
            request,
        )
    }

    pub(in crate::play) fn owns_exchange_slot(&self, slot: ExchangeSlot) -> bool {
        lock(&self.0).owns_exchange_slot(slot)
    }

    pub(in crate::play) fn next_registered_exchange(
        &self,
    ) -> Option<WireExchange<ExchangeCommand>> {
        ExchangeRegistry::next_wire(&mut lock(&self.0), None)
    }

    pub(in crate::play) fn take_worker_exchange(
        &self,
        id: ExchangeId,
    ) -> Option<WireExchange<ExchangeCommand>> {
        ExchangeRegistry::next_wire(&mut lock(&self.0), Some(id))
    }

    #[cfg(all(test, bevy_shell))]
    pub(crate) fn stash_fixture_request(
        &self,
        marker: PlayCommand,
    ) -> Option<oteryn_client_runtime::stash::StashCommand> {
        let PlayCommand::RegisteredExchange { epoch, serial } = marker else {
            return None;
        };
        lock(&self.0)
            .exchanges
            .entries
            .get(&ExchangeId { epoch, serial })?
            .request
            .projection
            .stash_fixture_request()
    }

    #[cfg(test)]
    pub(crate) fn fixture_feature_command(&self, marker: PlayCommand) -> Option<FeatureCommand> {
        self.take_fifo_feature(marker).map(|wire| wire.command)
    }

    #[cfg(test)]
    pub(crate) fn fixture_next_feature(&self) -> Option<FeatureCommand> {
        self.next_exchange().map(|wire| wire.command)
    }

    #[cfg(test)]
    pub(in crate::play) fn settle_fixture_feature(
        &self,
        route: impl Fn(&FeatureCommand) -> bool,
        result: &GatedCommandResult,
    ) -> bool {
        let mut mailbox = lock(&self.0);
        let Some((&id, entry)) = mailbox.exchanges.entries.iter_mut().find(|(_, entry)| {
            matches!(&entry.request.command, ExchangeCommand::Feature(command) if route(command))
        }) else {
            return false;
        };
        entry.held = Some(ExchangeReply::Feature(result.clone()));
        ExchangeRegistry::publish(&mut mailbox, id);
        true
    }

    #[cfg(test)]
    pub(in crate::play) fn next_exchange(&self) -> Option<WireExchange> {
        Self::feature_for_test(self.next_registered_exchange()?)
    }

    #[cfg(test)]
    pub(in crate::play) fn take_fifo_feature(&self, marker: PlayCommand) -> Option<WireExchange> {
        let PlayCommand::RegisteredExchange { epoch, serial } = marker else {
            return None;
        };
        Self::feature_for_test(self.take_ordered_exchange(epoch, serial)?)
    }

    #[cfg(test)]
    fn feature_for_test(wire: WireExchange<ExchangeCommand>) -> Option<WireExchange> {
        let ExchangeCommand::Feature(command) = wire.command else {
            return None;
        };
        Some(WireExchange {
            id: wire.id,
            command,
            stamp: wire.stamp,
            progress: wire.progress,
            decoder: wire.decoder,
        })
    }

    #[cfg(test)]
    pub(in crate::play) fn hold_exchange_reply(
        &self,
        id: ExchangeId,
        result: Result<GatedCommandResult, SessionError>,
    ) -> Result<(), SessionError> {
        self.hold_registered_reply(id, result.map(ExchangeReply::Feature))
    }

    pub(in crate::play) fn hold_registered_reply(
        &self,
        id: ExchangeId,
        result: Result<ExchangeReply, SessionError>,
    ) -> Result<(), SessionError> {
        ExchangeRegistry::hold(&mut lock(&self.0), id, result)
    }

    #[cfg(test)]
    pub(in crate::play) fn publish_exchange_reply(&self, id: ExchangeId) -> bool {
        let mut mailbox = lock(&self.0);
        ExchangeRegistry::publish(&mut mailbox, id);
        mailbox.exchanges.terminal_end
    }

    /// Reduce, reserve and take an eligible child in one transaction. The caller then
    /// dispatches the returned attempt before issuing any other session command.
    pub(in crate::play) fn publish_exchange_reply_and_next(
        &self,
        id: ExchangeId,
    ) -> (bool, Option<WireExchange<ExchangeCommand>>) {
        let mut mailbox = lock(&self.0);
        let child = ExchangeRegistry::publish(&mut mailbox, id)
            .and_then(|id| ExchangeRegistry::next_wire(&mut mailbox, Some(id)));
        (mailbox.exchanges.terminal_end, child)
    }
}

impl Mailbox {
    pub(in crate::play) fn logout_pending(&self) -> bool {
        self.exchanges.gate.fence().is_closed()
    }

    pub(in crate::play) fn receive_logout(
        &self,
        commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    ) -> Result<PlayCommand, tokio::sync::mpsc::error::TryRecvError> {
        loop {
            if matches!(commands.try_recv()?, PlayCommand::Logout) {
                return Ok(PlayCommand::Logout);
            }
        }
    }
}

impl Outbox {
    pub(in crate::play) fn logout_pending(&self) -> bool {
        lock(&self.0).logout_pending()
    }

    pub(in crate::play) fn logout_refused(&self, result: Option<LogoutResult>) {
        ExchangeRegistry::refused(&mut lock(&self.0), result);
        self.flush_support_settlements();
    }

    pub(in crate::play) fn logged_out(&self) {
        self.finish_logout(false);
    }

    pub(in crate::play) fn accepted_logout_request(&self) {
        self.finish_logout(true);
    }

    fn finish_logout(&self, requested: bool) {
        self.market_details_end();
        self.performance_reset();
        {
            let mut mailbox = lock(&self.0);
            ExchangeRegistry::accepted(&mut mailbox, requested);
            crate::play::activity_scope::discard_commands(&mut mailbox);
        }
        self.flush_support_settlements();
        self.inventory_end();
        self.container_end();
        let mut mailbox = lock(&self.0);
        mailbox.end_custom_hotkeys();
        if let Some(launcher) = &mailbox.connection.coin_shop {
            launcher.end();
        }
        mailbox.arena.end();
        mailbox.properties.end();
        mailbox.task_board = Default::default();
        mailbox.premium_game = Default::default();
        mailbox.end_wheel_visuals();
        mailbox.item_forge.resource_dialog.reset();
        mailbox.weapon_proficiency = Default::default();
        mailbox.imbue = Default::default();
        mailbox.analyser = Default::default();
        mailbox.capture_player_hits = Default::default();
        mailbox.combat_capture = Default::default();
        mailbox.cast_chat = Default::default();
        mailbox.cast_control = Default::default();
        mailbox.spellbook_details = Default::default();
        mailbox.server_info = Default::default();
        mailbox.quest_info_revision = None;
        mailbox.spell_catalog = Default::default();
        mailbox.hud_resource = Default::default();
        mailbox.spell_bar = Default::default();
        mailbox.bar_actions = Default::default();
        mailbox.boss_encounter_end();
        mailbox.player_trade = Default::default();
        mailbox.battle_end();
        mailbox.actor_live_state = Default::default();
        mailbox.player_status = Default::default();
        mailbox.stash_end();
        mailbox.depot = Default::default();
        mailbox.depot_shutdown = true;
        mailbox.imbue_shutdown = true;
        #[cfg(bevy_shell)]
        mailbox.achievement_banners.clear();
        mailbox.achievement_notices = Default::default();
        mailbox.achievements = Default::default();
        mailbox.highscores = Default::default();
        mailbox.highscores_shutdown = true;
        mailbox.sanctions = Default::default();
        mailbox.tutorial_vocation = Default::default();
        mailbox.chat.guild = Default::default();
        mailbox.chat.guild_selected = false;
        mailbox.chat.guild_open = false;
        mailbox.npc_shop = Default::default();
        mailbox.dialogue = Default::default();
        mailbox.dialogue_shutdown = true;
        mailbox.chat_public.speech_selected = false;
        mailbox.chat_public.pending = false;
        mailbox.animus = Default::default();
        mailbox.loyalty_skills = Default::default();
        mailbox.condition_status = Default::default();
        mailbox.mechanics_status = Default::default();
        mailbox.rest_status = Default::default();
        mailbox.battle_instinct_status = Default::default();
        mailbox.skill_progress = Default::default();
        mailbox.party_effects = Default::default();
        mailbox.potion_durations = Default::default();
        mailbox.ended.get_or_insert(PlayEvent::LoggedOut);
    }
}

impl PlayLink {
    pub(in crate::play) fn logout_pending(&self) -> bool {
        lock(&self.mailbox).logout_pending()
    }

    #[cfg(bevy_shell)]
    pub(crate) fn logout_generation(&self) -> u64 {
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
        ExchangeRegistry::request_logout(
            &mut lock(&self.mailbox),
            &self.commands,
            #[cfg(bevy_shell)]
            batch,
        );
    }

    #[cfg(bevy_shell)]
    pub(crate) fn request_training_logout(
        &self,
        batch: Vec<crate::character_selection::TrainingSelection>,
    ) {
        self.send_logout_with(batch);
    }

    #[cfg(bevy_shell)]
    pub(crate) fn take_training_logout_batch(
        &self,
    ) -> Vec<crate::character_selection::TrainingSelection> {
        ExchangeRegistry::take_training_logout_batch(&mut lock(&self.mailbox))
    }

    #[cfg(any(bevy_shell, test))]
    pub(crate) fn take_multi_training_offer(&self) -> bool {
        let mut mailbox = lock(&self.mailbox);
        std::mem::take(&mut mailbox.multi_training_offered) && !mailbox.world_input_blocked()
    }
}
