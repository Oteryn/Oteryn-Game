use super::*;

impl ExchangeRegistry {
    pub(super) fn next_id(&mut self) -> Option<ExchangeId> {
        self.serial = self.serial.checked_add(1)?;
        Some(ExchangeId {
            epoch: self.epoch,
            serial: self.serial,
        })
    }

    pub(super) fn queue(
        &mut self,
        id: ExchangeId,
        request: ExchangeRequest<ExchangeCommand>,
        continuations: Continuations,
    ) {
        self.entries.insert(
            id,
            Exchange {
                #[cfg(bevy_shell)]
                trace: request.command.diagnostic_trace(),
                request,
                progress: self.gate.new_exchange(),
                held: None,
                continuations,
                order: None,
            },
        );
        self.queue.push_back(id);
        self.queued.notify_one();
    }

    pub(super) fn request_logout(
        mailbox: &mut Mailbox,
        commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
        #[cfg(bevy_shell)] batch: Vec<crate::character_selection::TrainingSelection>,
    ) {
        #[cfg(bevy_shell)]
        if !batch.is_empty() && mailbox.world_input_blocked() {
            return;
        }
        if !mailbox.scope_pending && !mailbox.logout_pending() {
            mailbox.exchanges.logout_carried = false;
            Self::activate(mailbox);
            if mailbox.terminal_claimed() {
                return;
            }
            if commands.send(PlayCommand::Logout).is_err() {
                mailbox.claim_fault(super::super::PublicClass::SessionUnavailable, None);
                return;
            }
            oteryn_client_ui::target_move::cancel(&mut mailbox.target_walk);
            if let Some(read) = &mut mailbox.bar_actions.item_cooldown_read {
                read.activate = false;
            }
            mailbox.bar_actions.deferred_presses.clear();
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

    /// Closes the fence again for a logout that a handoff overtook.
    pub(super) fn resume_logout(mailbox: &mut Mailbox) -> bool {
        if !std::mem::take(&mut mailbox.exchanges.logout_carried) || mailbox.terminal_claimed() {
            return false;
        }
        Self::activate(mailbox);
        !mailbox.terminal_claimed()
    }

    pub(super) fn activate(mailbox: &mut Mailbox) {
        mailbox.exchanges.close_fence();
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

    pub(super) fn apply(
        mailbox: &mut Mailbox,
        id: ExchangeId,
        mut entry: Exchange,
    ) -> Option<ExchangeReduction> {
        let current = entry.request.projection.current(mailbox, id);
        if !current
            && (entry.request.kind == ExchangeKind::Terminal || !entry.request.kind.durable())
        {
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
        #[cfg(bevy_shell)]
        entry.trace.publish("reduced");
        if let ExchangeOutcome::Terminal(disposition) = outcome
            && !mailbox.terminal_claimed()
        {
            use crate::play::{PlayEnd, feature_0512_channel_switch::view::switch_target};
            let mut report = crate::play::end::TerminalReport::new(PlayEnd::LoggedOut);
            match disposition {
                TerminalDisposition::Switch(target) => {
                    report.switch = Some(switch_target(mailbox, target));
                }
                TerminalDisposition::Training => report.training = true,
                TerminalDisposition::Ended => {}
                TerminalDisposition::Refused | TerminalDisposition::Handoff => return None,
            }
            mailbox.claim_terminal(report, false);
        }
        current.then_some(reduction).filter(|reduction| {
            matches!(
                reduction,
                ExchangeReduction::Continue(_) | ExchangeReduction::ReadContinuations(_)
            )
        })
    }

    pub(super) fn reserve_children(
        mailbox: &mut Mailbox,
        reduction: ExchangeReduction,
        continuations: Continuations,
    ) -> Option<ExchangeId> {
        if mailbox.terminal_claimed() {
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

    pub(super) fn release(
        mailbox: &mut Mailbox,
        id: ExchangeId,
        mut entry: Exchange,
        reason: Release,
    ) {
        #[cfg(bevy_shell)]
        entry.trace.publish("released");
        mailbox.exchanges.gate.revoke_exchanges([&entry.progress]);
        entry.request.projection.resolved(
            mailbox,
            id,
            ExchangeOutcome::Released(reason),
            entry.progress.command_id().is_some(),
        );
    }

    pub(super) fn rearm(
        mailbox: &mut Mailbox,
        id: ExchangeId,
        mut entry: Exchange,
        transfer: bool,
    ) {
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

    pub(super) fn retire(mailbox: &mut Mailbox, transition: Retirement) {
        mailbox.exchanges.queue.clear();
        if !matches!(transition, Retirement::Refusal) {
            // A panel opened while the refused logout was pending still wants its data.
            mailbox.pending_panel_reads.clear();
        }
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
            // A terminal claim can retire the exchange while the worker is still reading
            // the destination snapshot.
            if matches!(transition, Retirement::Acceptance | Retirement::Transport)
                && entry.held.is_none()
                && entry.request.projection.slot() == Some(ExchangeSlot::HouseTransfer)
            {
                entry.held = entry.progress.house_ack().map(ExchangeReply::Feature);
            }
            if entry.held.is_some() && kind.durable() {
                entry.request.projection.settling_retired_reply(true);
                Self::apply(mailbox, id, entry);
                continue;
            }
            let sent = entry.progress.command_id().is_some();
            let current = entry.request.projection.current(mailbox, id);
            let retry = match transition {
                Retirement::Refusal => {
                    current
                        && kind.can_retry()
                        && entry.request.projection.retry_after_refusal(mailbox, sent)
                }
                Retirement::Handoff => {
                    matches!(kind, ExchangeKind::Support | ExchangeKind::ReceiptLookup)
                        && entry.request.projection.transfer_lookup(sent)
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
                entry.request.projection.start_recovery();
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
    }

    pub(super) fn refused(mailbox: &mut Mailbox, result: Option<LogoutResult>) {
        if mailbox.terminal_claimed() {
            return;
        }
        // Hold the gate through the drain. Direct enqueues and deferred reads must
        // never become eligible for dispatch just because the server refused logout.
        let owned = mailbox.exchanges.owned_slots();
        // Apply correlated results while their presentation bindings are still current.
        let held: Vec<_> = mailbox
            .exchanges
            .entries
            .iter()
            .filter_map(|(&id, entry)| entry.held.is_some().then_some(id))
            .collect();
        let mut follow_ups = Vec::new();
        for id in held {
            let Some(mut entry) = mailbox.exchanges.entries.remove(&id) else {
                return;
            };
            mailbox.exchanges.gate.revoke_exchanges([&entry.progress]);
            let read_continuations = entry.continuations.allows(ExchangeKind::ReadContinuation);
            entry.request.projection.settling_retired_reply(false);
            if let Some(reduction) = Self::apply(mailbox, id, entry)
                && read_continuations
            {
                follow_ups.push(reduction);
            }
        }
        if mailbox.terminal_claimed() {
            return;
        }
        crate::play::activity_scope::settle_commands(mailbox);
        super::unsent::drop_waiting_clicks(mailbox);
        mailbox.drop_queued_actions();
        if !owned.contains(&ExchangeSlot::ItemMove) {
            mailbox.item_movement.pending = false;
            mailbox.containers.bulk = Default::default();
        }
        #[cfg(bevy_shell)]
        if !owned.contains(&ExchangeSlot::ManagedMove) {
            mailbox.managed_move.active = None;
        }
        Self::retire(mailbox, Retirement::Refusal);
        for reduction in follow_ups {
            Self::reserve_children(mailbox, reduction, Continuations::ReadOnly);
        }
        if !mailbox.terminal_claimed() {
            mailbox.exchanges.resume_fence();
        }
        #[cfg(bevy_shell)]
        mailbox.exchanges.training_logout_batch.clear();
        if !mailbox.terminal_claimed() {
            mailbox.logout_refused = Some(result);
        }
    }

    #[cfg(bevy_shell)]
    pub(super) fn collect_owned_house_pages(mailbox: &mut Mailbox) -> bool {
        let model = &mut mailbox.properties.house.model;
        let Some(command) = &model.pending else {
            return false;
        };
        let current = mailbox.exchanges.entries.values().any(|entry| {
            entry.request.projection.slot() == Some(ExchangeSlot::House)
                && matches!(&entry.request.command, ExchangeCommand::Feature(active) if active == command)
        });
        if current {
            model.collecting = true;
        }
        current
    }

    pub(super) fn owned_slots(&self) -> BTreeSet<ExchangeSlot> {
        self.entries
            .values()
            .filter_map(|entry| entry.request.projection.slot())
            .collect()
    }

    pub(super) fn register(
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

    pub(super) fn can_register(mailbox: &Mailbox, kind: ExchangeKind) -> bool {
        !mailbox.exchanges.registration_closed
            && !mailbox.terminal_claimed()
            && (!(mailbox.logout_pending() || mailbox.scope_pending || mailbox.scope_initialize)
                || matches!(kind, ExchangeKind::Support | ExchangeKind::AdmissionRead))
    }

    pub(super) fn accepted(mailbox: &mut Mailbox, keep_training_batch: bool) {
        mailbox.exchanges.seal_fence();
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

impl ExchangeRegistry {
    pub(super) fn carry(source: &mut Mailbox, destination: &mut Mailbox) {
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

    pub(super) fn terminate(mailbox: &mut Mailbox) {
        mailbox.exchanges.registration_closed = true;
        Self::retire(mailbox, Retirement::Transport);
    }

    pub(super) fn begin_admission(mailbox: &mut Mailbox) {
        mailbox.scope_initialize = true;
        mailbox.connection.marks_poll = Default::default();
        mailbox.exchanges.handoff_committed = false;
        mailbox.exchanges.gift_registered = false;
    }

    pub(super) fn initialize_store_gift(mailbox: &mut Mailbox) {
        mailbox.store.gift_open = false;
        mailbox.store.gift_fields = Default::default();
        mailbox.store.gift_reviewed = None;
        if mailbox.exchanges.handoff_committed && mailbox.exchanges.gift_registered {
            mailbox.store.gift.quote = None;
        } else {
            mailbox.store.gift = Default::default();
        }
    }

    pub(super) fn present_destination(mailbox: &mut Mailbox, session: Option<[u8; 16]>) {
        if mailbox.exchange_destination_waiting(session) {
            mailbox.exchanges.awaiting_presentation = false;
            mailbox.scope_initialize = true;
        }
    }

    pub(super) fn handoff(mailbox: &mut Mailbox, destination: Option<[u8; 16]>) -> bool {
        if mailbox.terminal_claimed()
            || (destination.is_some() && mailbox.exchanges.destination == destination)
        {
            return false;
        }
        mailbox.exchanges.destination = destination;
        mailbox.exchanges.handoff_committed = true;
        // The source queue is dropped below with its Logout. The player still wants it.
        mailbox.exchanges.logout_carried |= mailbox.logout_pending();
        crate::play::activity_scope::discard_scope_commands(mailbox);
        let owned = mailbox.exchanges.owned_slots();
        Self::retire(mailbox, Retirement::Handoff);
        mailbox.connection.marks_poll.reset_scope();
        mailbox.exchanges.awaiting_presentation = !mailbox.exchanges.queue.is_empty();
        // Legacy cleanup still uses the pending projection to retire old window requests.
        mailbox.cancel_activity_requests_with_owned(&owned);
        #[cfg(bevy_shell)]
        if !mailbox.exchanges.logout_carried {
            mailbox.exchanges.training_logout_batch.clear();
        }
        if !mailbox.terminal_claimed() {
            mailbox.exchanges.resume_fence();
        }
        true
    }
}

impl ExchangeRegistry {
    pub(super) fn next_wire(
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
        // A read would hold the player's next step up until its answer is here.
        let reads = only.is_some() || mailbox.reads_may_go();
        loop {
            let position = mailbox.exchanges.queue.iter().position(|id| {
                only.is_none_or(|only| only == *id)
                    && mailbox.exchanges.entries.get(id).is_none_or(|entry| {
                        entry.request.command.is_ready() && (reads || !entry.request.kind.is_read())
                    })
            })?;
            let id = mailbox.exchanges.queue.remove(position)?;
            let Some(entry) = mailbox.exchanges.entries.get(&id) else {
                continue;
            };
            if (entry.request.projection.slot() == Some(ExchangeSlot::PersonalMapMarks)
                && mailbox.world_input_blocked())
                || !entry.request.projection.current(mailbox, id)
            {
                if let Some(entry) = mailbox.exchanges.entries.remove(&id) {
                    Self::release(mailbox, id, entry, Release::Stale);
                }
                continue;
            }
            if only.is_none() && entry.request.kind.is_read() {
                mailbox.take_quiet_read();
            }
            let entry = mailbox.exchanges.entries.get_mut(&id)?;
            #[cfg(bevy_shell)]
            entry.trace.dispatched();
            entry.request.projection.ordered_dispatch_started();
            return Some(WireExchange {
                id,
                command: entry.request.command.clone(),
                stamp: entry.request.stamp,
                progress: entry.progress.clone(),
                decoder: entry.request.projection.reply_decoder(),
            });
        }
    }

    pub(super) fn hold(
        mailbox: &mut Mailbox,
        id: ExchangeId,
        result: Result<ExchangeReply, SessionError>,
    ) -> Result<(), SessionError> {
        if let Err(SessionError::HouseDestination {
            acknowledgement,
            error,
        }) = result
        {
            if let Some(entry) = mailbox.exchanges.entries.get_mut(&id)
                && entry.request.projection.slot() == Some(ExchangeSlot::HouseTransfer)
                && entry.progress.command_id() == Some(acknowledgement.command_id)
                && entry.held.is_none()
            {
                entry.held = Some(ExchangeReply::Feature(acknowledgement));
                Self::publish(mailbox, id);
            }
            return Err(*error);
        }
        let reply = match result {
            Ok(ExchangeReply::Feature(reply)) if reply.command_id == 0 => {
                if let Some(entry) = mailbox.exchanges.entries.remove(&id) {
                    Self::release(mailbox, id, entry, Release::Revoked);
                }
                return Ok(());
            }
            Ok(ExchangeReply::DecodeFailed { command_id, error })
                if mailbox.exchanges.entries.get(&id).is_some_and(|entry| {
                    // A duplicate after a held reply is ignored like a decoded duplicate.
                    entry.progress.command_id() == Some(command_id)
                        && entry.held.is_none()
                        && !(entry.request.kind == ExchangeKind::ReadContinuation
                            && entry.request.projection.slot() == Some(ExchangeSlot::Stash)
                            && entry
                                .request
                                .projection
                                .recover_stash_reverse_probe_decode())
                }) =>
            {
                if let Some(mut entry) = mailbox.exchanges.entries.remove(&id) {
                    entry.request.projection.fatal_decode_failed(mailbox);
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
            Err(error @ SessionError::LogoutInterrupted { .. }) => {
                // A pending logout settles its entries itself.
                if !mailbox.logout_pending() {
                    Self::unanswered(mailbox, id);
                }
                return Err(error);
            }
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
                    SessionError::ScopeChanged | SessionError::ActivityScopeChanged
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
        if let Some(entry) = mailbox.exchanges.entries.get(&id)
            && entry.progress.command_id() == Some(reply.command_id())
            && entry.held.is_none()
        {
            let terminal = entry.request.kind == ExchangeKind::Terminal
                && entry.request.projection.ends_before_drain(mailbox, &reply);
            if let Some(entry) = mailbox.exchanges.entries.get_mut(&id) {
                #[cfg(bevy_shell)]
                entry.trace.answered();
                entry.held = Some(reply);
            }
            if terminal {
                Self::publish(mailbox, id);
            }
        }
        Ok(())
    }

    /// The session gave up waiting for this answer and plays on. Only a receipt can say what
    /// became of a change; a read is not repeated by itself.
    fn unanswered(mailbox: &mut Mailbox, id: ExchangeId) {
        let Some(mut entry) = mailbox.exchanges.entries.remove(&id) else {
            return;
        };
        if matches!(
            entry.request.kind,
            ExchangeKind::Mutation | ExchangeKind::ActionContinuation
        ) && let Some(recovery) = entry.request.recovery.take()
        {
            entry.request.projection.start_recovery();
            entry.request.kind = ExchangeKind::ReceiptLookup;
            entry.request.command = recovery.into();
            Self::rearm(mailbox, id, entry, false);
            return;
        }
        let reason = if entry.request.kind.durable() {
            Release::Uncertain
        } else {
            Release::Retired
        };
        entry.request.projection.unanswered(mailbox);
        Self::release(mailbox, id, entry, reason);
    }

    pub(super) fn publish(mailbox: &mut Mailbox, id: ExchangeId) -> Option<ExchangeId> {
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
            let mut entry = entry;
            let paced = entry.order.take().filter(|route| route.paced);
            let reduction = Self::apply(mailbox, id, entry)?;
            let reduction = match (paced, reduction) {
                (Some(route), ExchangeReduction::Continue(request))
                    if request.kind == ExchangeKind::ActionContinuation =>
                {
                    if !continuations.allows(request.kind) {
                        return None;
                    }
                    if matches!(
                        request.command,
                        ExchangeCommand::Step {
                            not_before: Some(_),
                            ..
                        }
                    ) {
                        if let Some(commands) = route.commands.upgrade() {
                            Self::register_ordered(mailbox, &commands, request, true);
                        }
                        return None;
                    }
                    // A running bulk owns this FIFO position for every move in the batch.
                    let child = Self::register(mailbox, request, continuations, || true)?;
                    mailbox.exchanges.entries.get_mut(&child)?.order = Some(route);
                    return Some(child);
                }
                (_, reduction) => reduction,
            };
            return Self::reserve_children(mailbox, reduction, continuations);
        }
        None
    }

    #[cfg(bevy_shell)]
    pub(super) fn take_training_logout_batch(
        mailbox: &mut Mailbox,
    ) -> Vec<crate::character_selection::TrainingSelection> {
        std::mem::take(&mut mailbox.exchanges.training_logout_batch)
    }
}
