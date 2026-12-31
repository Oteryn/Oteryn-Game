//! Register attempts at their position in the shell command FIFO.
use super::*;
use tokio::sync::mpsc::{UnboundedSender, WeakUnboundedSender};

#[derive(Debug, PartialEq, Eq)]
enum MarkerState {
    Waiting,
    Queued,
    Dequeued,
}

#[derive(Debug)]
pub(super) struct OrderedAttempt {
    pub(super) commands: WeakUnboundedSender<PlayCommand>,
    pub(super) paced: bool,
    marker: MarkerState,
}

impl ExchangeRegistry {
    pub(super) fn register_ordered(
        mailbox: &mut Mailbox,
        commands: &UnboundedSender<PlayCommand>,
        mut request: ExchangeRequest<ExchangeCommand>,
        paced: bool,
    ) -> Option<ExchangeId> {
        let slot = request.projection.slot();
        let blocked = if !paced && slot == Some(ExchangeSlot::ItemMove) {
            // Ordinary inventory gestures can queue while world input is blocked.
            // Dispatch still retires the attempt before its first write.
            Self::ordered_scope_blocked(mailbox)
        } else {
            Self::ordered_dispatch_blocked(mailbox, paced || world_fifo(slot))
        };
        if paced
            && (request.kind != ExchangeKind::ActionContinuation
                || request.recovery.is_some()
                || mailbox.paced_in_flight())
            || blocked
            || !Self::can_register(mailbox, request.kind)
        {
            return None;
        }
        let id = mailbox.exchanges.next_id()?;
        if !request.projection.reserve(mailbox, id) {
            return None;
        }
        let gift = request.projection.slot() == Some(ExchangeSlot::Gift);
        Self::insert_ordered(
            mailbox,
            id,
            request,
            Continuations::Any,
            OrderedAttempt {
                commands: commands.downgrade(),
                paced,
                marker: MarkerState::Waiting,
            },
        )?;
        mailbox.exchanges.gift_registered |= gift;
        Some(id)
    }

    pub(super) fn insert_ordered(
        mailbox: &mut Mailbox,
        id: ExchangeId,
        request: ExchangeRequest<ExchangeCommand>,
        continuations: Continuations,
        mut order: OrderedAttempt,
    ) -> Option<()> {
        order.marker = MarkerState::Waiting;
        let ready = request.command.is_ready();
        let closed = order
            .commands
            .upgrade()
            .is_none_or(|sender| sender.is_closed());
        mailbox.exchanges.entries.insert(
            id,
            Exchange {
                #[cfg(bevy_shell)]
                trace: request.command.diagnostic_trace(),
                request,
                progress: mailbox.exchanges.gate.new_exchange(),
                held: None,
                continuations,
                order: Some(order),
            },
        );
        if closed {
            Self::release_ordered(mailbox, id, Release::QueueClosed);
            return None;
        }
        if ready {
            Self::enqueue_ordered(mailbox, id)?;
        }
        Some(())
    }

    fn enqueue_ordered(mailbox: &mut Mailbox, id: ExchangeId) -> Option<()> {
        let order = mailbox.exchanges.entries.get_mut(&id)?.order.as_mut()?;
        order.marker = MarkerState::Queued;
        if order.commands.upgrade().is_none_or(|commands| {
            commands
                .send(PlayCommand::RegisteredExchange {
                    epoch: id.epoch,
                    serial: id.serial,
                })
                .is_err()
        }) {
            Self::release_ordered(mailbox, id, Release::QueueClosed);
            return None;
        }
        Some(())
    }

    fn release_ordered(mailbox: &mut Mailbox, id: ExchangeId, reason: Release) {
        if let Some(entry) = mailbox.exchanges.entries.remove(&id) {
            Self::release(mailbox, id, entry, reason);
        }
    }

    fn ordered_scope_blocked(mailbox: &Mailbox) -> bool {
        mailbox.scope_pending
            || mailbox.scope_initialize
            || mailbox.activity_reset_commands
            || mailbox.logout_pending()
    }

    fn ordered_dispatch_blocked(mailbox: &Mailbox, world_action: bool) -> bool {
        Self::ordered_scope_blocked(mailbox)
            || mailbox.death_reset_commands
            || world_action && mailbox.world_input_blocked()
    }

    fn enqueue_eligible_ordered(mailbox: &mut Mailbox) {
        // Logout owns retirement while the fence is closed. In particular it may
        // rearm an unsent read, even if the logout drain consumes its old marker.
        if mailbox.logout_pending() {
            return;
        }
        let runnable: Vec<_> = mailbox
            .exchanges
            .entries
            .iter()
            .filter_map(|(&id, entry)| {
                let order = entry.order.as_ref()?;
                if order.marker != MarkerState::Dequeued
                    && Self::ordered_dispatch_blocked(
                        mailbox,
                        order.paced || world_fifo(entry.request.projection.slot()),
                    )
                {
                    Some((id, false))
                } else if order.marker == MarkerState::Waiting && entry.request.command.is_ready() {
                    Some((id, true))
                } else {
                    None
                }
            })
            .collect();
        for (id, ready) in runnable {
            if ready {
                Self::enqueue_ordered(mailbox, id);
            } else {
                Self::release_ordered(mailbox, id, Release::Revoked);
            }
        }
    }

    fn dequeue_ordered(
        mailbox: &mut Mailbox,
        id: ExchangeId,
    ) -> Option<WireExchange<ExchangeCommand>> {
        let entry = mailbox.exchanges.entries.get(&id)?;
        let order = entry.order.as_ref()?;
        if order.marker != MarkerState::Queued {
            return None;
        }
        if mailbox.logout_pending() {
            return None;
        }
        if Self::ordered_dispatch_blocked(
            mailbox,
            order.paced || world_fifo(entry.request.projection.slot()),
        ) || !entry.request.projection.current(mailbox, id)
        {
            Self::release_ordered(mailbox, id, Release::Stale);
            return None;
        }
        let entry = mailbox.exchanges.entries.get_mut(&id)?;
        entry.order.as_mut()?.marker = MarkerState::Dequeued;
        #[cfg(bevy_shell)]
        entry.trace.dispatched();
        entry.request.projection.ordered_dispatch_started();
        Some(WireExchange {
            id,
            command: entry.request.command.clone(),
            stamp: entry.request.stamp,
            progress: entry.progress.clone(),
            decoder: entry.request.projection.reply_decoder(),
        })
    }
}

fn world_fifo(slot: Option<ExchangeSlot>) -> bool {
    matches!(slot, Some(ExchangeSlot::ItemMove | ExchangeSlot::Imbue))
}

impl Mailbox {
    /// A step, a bulk transfer or a managed move is unanswered; the next of them has to wait.
    pub(in crate::play) fn paced_in_flight(&self) -> bool {
        self.exchanges
            .entries
            .values()
            .any(|entry| entry.order.as_ref().is_some_and(|route| route.paced))
    }

    pub(in crate::play) fn discard_blocked_world_exchange(
        &mut self,
        command: &PlayCommand,
    ) -> bool {
        let PlayCommand::RegisteredExchange { epoch, serial } = *command else {
            return false;
        };
        let id = ExchangeId { epoch, serial };
        let Some(entry) = self.exchanges.entries.get(&id) else {
            return true;
        };
        if entry.order.as_ref().is_some_and(|order| order.paced)
            || world_fifo(entry.request.projection.slot())
        {
            ExchangeRegistry::release_ordered(self, id, Release::Revoked);
            return true;
        }
        false
    }

    #[allow(
        dead_code,
        reason = "ordered movement and bulk submitters follow the core"
    )]
    pub(in crate::play) fn register_ordered_exchange(
        &mut self,
        commands: &UnboundedSender<PlayCommand>,
        request: ExchangeRequest<ExchangeCommand>,
    ) -> Option<ExchangeId> {
        ExchangeRegistry::register_ordered(self, commands, request, true)
    }

    #[allow(
        dead_code,
        reason = "shell submitters preserve their FIFO position during migration"
    )]
    pub(in crate::play) fn register_fifo_exchange<C: Into<ExchangeCommand>>(
        &mut self,
        commands: &UnboundedSender<PlayCommand>,
        request: ExchangeRequest<C>,
    ) -> Option<ExchangeId> {
        ExchangeRegistry::register_ordered(self, commands, request.into_registered(), false)
    }
}

impl Outbox {
    pub(in crate::play) fn enqueue_eligible_ordered_exchange(&self) {
        ExchangeRegistry::enqueue_eligible_ordered(&mut lock(&self.0));
    }

    pub(in crate::play) fn take_ordered_exchange(
        &self,
        epoch: u64,
        serial: u64,
    ) -> Option<WireExchange<ExchangeCommand>> {
        ExchangeRegistry::dequeue_ordered(&mut lock(&self.0), ExchangeId { epoch, serial })
    }
}
