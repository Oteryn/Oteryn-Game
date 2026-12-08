//! Logout requests and receipts, including the offline-training batch handoff.
use super::{Mailbox, Outbox, PlayEvent, PlayLink, lock};
use crate::combat_input::PlayCommand;
use oteryn_session::LogoutResult;

use std::collections::{BTreeMap, VecDeque};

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

/// Owns the pending slot, intent revision, exact cursor and any durable identity.
/// Hooks run synchronously under the mailbox lock. The typed decoder and reducer can
/// settle durable evidence even when the presentation which started the work is stale.
pub(in crate::play) trait ExchangeProjection: std::fmt::Debug + Send {
    fn reserve(&mut self, mailbox: &mut Mailbox, id: ExchangeId) -> bool;
    fn current(&self, mailbox: &Mailbox, id: ExchangeId) -> bool;
    fn revoke_action(&mut self, mailbox: &mut Mailbox, id: ExchangeId);
    fn apply(
        &mut self,
        mailbox: &mut Mailbox,
        reply: GatedCommandResult,
        current: bool,
    ) -> Option<TerminalDisposition>;
    fn resolved(&mut self, mailbox: &mut Mailbox, id: ExchangeId, outcome: ExchangeOutcome);
}

#[derive(Debug)]
pub(in crate::play) struct ExchangeRequest {
    pub kind: ExchangeKind,
    pub command: FeatureCommand,
    pub stamp: Option<SubmissionStamp>,
    pub recovery: Option<FeatureCommand>,
    pub projection: Box<dyn ExchangeProjection>,
}

#[derive(Debug)]
struct Exchange {
    request: ExchangeRequest,
    progress: ExchangeProgress,
    held: Option<GatedCommandResult>,
}

pub(in crate::play) struct WireExchange {
    pub id: ExchangeId,
    pub command: FeatureCommand,
    pub stamp: Option<SubmissionStamp>,
    pub progress: ExchangeProgress,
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
    terminal_end: bool,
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

    fn queue(&mut self, id: ExchangeId, request: ExchangeRequest) {
        self.entries.insert(
            id,
            Exchange {
                request,
                progress: self.gate.new_exchange(),
                held: None,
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
                Self::accepted(mailbox);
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

    fn apply(mailbox: &mut Mailbox, id: ExchangeId, mut entry: Exchange) {
        let current = entry.request.projection.current(mailbox, id);
        if !current && !entry.request.kind.durable() {
            Self::release(mailbox, id, entry, Release::Stale);
            return;
        }
        let Some(reply) = entry.held.take() else {
            return;
        };
        let outcome = entry
            .request
            .projection
            .apply(mailbox, reply, current)
            .map_or(ExchangeOutcome::Applied, ExchangeOutcome::Terminal);
        entry.request.projection.resolved(mailbox, id, outcome);
        if outcome == ExchangeOutcome::Terminal(TerminalDisposition::Ended) {
            mailbox.exchanges.gate.finish_logout_fence();
            #[cfg(bevy_shell)]
            mailbox.exchanges.training_logout_batch.clear();
            mailbox.exchanges.terminal_end = true;
        }
    }

    fn release(mailbox: &mut Mailbox, id: ExchangeId, mut entry: Exchange, reason: Release) {
        mailbox.exchanges.gate.revoke_exchanges([&entry.progress]);
        entry
            .request
            .projection
            .resolved(mailbox, id, ExchangeOutcome::Released(reason));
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
        entry.request.projection.resolved(mailbox, id, outcome);
        mailbox.exchanges.queue(new_id, entry.request);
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
        for (id, mut entry) in entries {
            let kind = entry.request.kind;
            if entry.held.is_some() && (kind.durable() || matches!(transition, Retirement::Refusal))
            {
                Self::apply(mailbox, id, entry);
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
                entry.request.command = recovery;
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
    }

    fn refused(mailbox: &mut Mailbox, result: Option<LogoutResult>) {
        // Hold the gate through the drain. Direct enqueues and deferred reads must
        // never become eligible for dispatch just because the server refused logout.
        crate::play::activity_scope::discard_commands(mailbox);
        mailbox.cancel_queued_requests();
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

    fn accepted(mailbox: &mut Mailbox) {
        mailbox.exchanges.gate.finish_logout_fence();
        Self::retire(mailbox, Retirement::Acceptance);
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
        if self.exchange_destination_waiting(session) {
            self.exchanges.awaiting_presentation = false;
            self.scope_initialize = true;
        }
    }

    pub(super) fn terminate_exchanges(&mut self) {
        ExchangeRegistry::retire(self, Retirement::Transport);
    }
}

impl ExchangeRegistry {
    fn handoff(mailbox: &mut Mailbox, destination: Option<[u8; 16]>) -> bool {
        if destination.is_some() && mailbox.exchanges.destination == destination {
            return false;
        }
        mailbox.exchanges.destination = destination;
        crate::play::activity_scope::discard_scope_commands(mailbox);
        Self::retire(mailbox, Retirement::Handoff);
        mailbox.exchanges.awaiting_presentation = !mailbox.exchanges.queue.is_empty();
        // Legacy cleanup still uses the pending projection to retire old window requests.
        mailbox.cancel_activity_requests();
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
    pub(in crate::play) fn register_exchange(
        &self,
        mut request: ExchangeRequest,
    ) -> Option<ExchangeId> {
        let mut mailbox = lock(&self.mailbox);
        if (mailbox.logout_pending() || mailbox.scope_pending)
            && !matches!(
                request.kind,
                ExchangeKind::Support | ExchangeKind::AdmissionRead
            )
        {
            return None;
        }
        let id = mailbox.exchanges.next_id()?;
        if !request.projection.reserve(&mut mailbox, id) {
            return None;
        }
        if self.commands.is_closed() {
            request.projection.resolved(
                &mut mailbox,
                id,
                ExchangeOutcome::Released(Release::QueueClosed),
            );
            return None;
        }
        mailbox.exchanges.queue(id, request);
        Some(id)
    }
}

impl Outbox {
    pub(in crate::play) fn next_exchange(&self) -> Option<WireExchange> {
        let mut mailbox = lock(&self.0);
        if mailbox.logout_pending()
            || mailbox.scope_pending
            || mailbox.scope_initialize
            || mailbox.exchanges.awaiting_presentation
        {
            return None;
        }
        while let Some(id) = mailbox.exchanges.queue.pop_front() {
            let Some(entry) = mailbox.exchanges.entries.get(&id) else {
                continue;
            };
            if !entry.request.projection.current(&mailbox, id) {
                if let Some(entry) = mailbox.exchanges.entries.remove(&id) {
                    ExchangeRegistry::release(&mut mailbox, id, entry, Release::Stale);
                }
                continue;
            }
            return Some(WireExchange {
                id,
                command: entry.request.command.clone(),
                stamp: entry.request.stamp,
                progress: entry.progress.clone(),
            });
        }
        None
    }

    pub(in crate::play) fn hold_exchange_reply(
        &self,
        id: ExchangeId,
        result: Result<GatedCommandResult, SessionError>,
    ) -> Result<(), SessionError> {
        let mut mailbox = lock(&self.0);
        match result {
            Ok(reply) if reply.command_id == 0 => {
                if let Some(entry) = mailbox.exchanges.entries.remove(&id) {
                    ExchangeRegistry::release(&mut mailbox, id, entry, Release::Revoked);
                }
                Ok(())
            }
            Ok(reply) => {
                if let Some(entry) = mailbox.exchanges.entries.get_mut(&id)
                    && entry.progress.command_id() == Some(reply.command_id)
                    && entry.held.is_none()
                {
                    entry.held = Some(reply);
                }
                Ok(())
            }
            Err(SessionError::LogoutInterrupted { sent: false }) => Ok(()),
            Err(SessionError::CapabilityNotSelected { .. }) => {
                if let Some(entry) = mailbox.exchanges.entries.remove(&id) {
                    ExchangeRegistry::release(&mut mailbox, id, entry, Release::Unavailable);
                }
                Ok(())
            }
            Err(error) => Err(error),
        }
    }

    /// Returns whether the terminal reducer committed the native end disposition.
    pub(in crate::play) fn publish_exchange_reply(&self, id: ExchangeId) -> bool {
        let mut mailbox = lock(&self.0);
        let closed = mailbox.logout_pending();
        if mailbox.exchanges.entries.get(&id).is_some_and(|entry| {
            entry.held.is_some() && (!closed || entry.request.kind == ExchangeKind::Terminal)
        }) && let Some(entry) = mailbox.exchanges.entries.remove(&id)
        {
            ExchangeRegistry::apply(&mut mailbox, id, entry);
        }
        mailbox.exchanges.terminal_end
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
        let mut mailbox = lock(&self.0);
        ExchangeRegistry::refused(&mut mailbox, result);
    }

    pub(in crate::play) fn logged_out(&self) {
        self.finish_logout(false);
    }

    pub(in crate::play) fn accepted_logout_request(&self) {
        self.finish_logout(true);
    }

    fn finish_logout(&self, _requested: bool) {
        self.market_details_end();
        self.performance_reset();
        self.inventory_end();
        self.container_end();
        let mut mailbox = lock(&self.0);
        ExchangeRegistry::accepted(&mut mailbox);
        crate::play::activity_scope::discard_commands(&mut mailbox);
        #[cfg(bevy_shell)]
        if !_requested {
            mailbox.exchanges.training_logout_batch.clear();
        }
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
        std::mem::take(&mut lock(&self.mailbox).exchanges.training_logout_batch)
    }

    #[cfg(any(bevy_shell, test))]
    pub(crate) fn take_multi_training_offer(&self) -> bool {
        let mut mailbox = lock(&self.mailbox);
        std::mem::take(&mut mailbox.multi_training_offered) && !mailbox.world_input_blocked()
    }
}
