use super::*;

impl Outbox {
    pub(crate) fn begin_exchange_admission(&self) {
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
    pub(in crate::play) fn fixture_take_ordered_slot(
        &self,
        slot: ExchangeSlot,
    ) -> Option<WireExchange> {
        let id = {
            let mailbox = lock(&self.0);
            mailbox.exchanges.entries.iter().find_map(|(&id, entry)| {
                (entry.order.is_some() && entry.request.projection.slot() == Some(slot))
                    .then_some(id)
            })?
        };
        Self::feature_for_test(self.take_ordered_exchange(id.epoch, id.serial)?)
    }

    #[cfg(all(test, bevy_shell))]
    pub(crate) fn fixture_admission_open(&self) -> bool {
        !lock(&self.0).scope_initialize
    }

    #[cfg(all(test, bevy_shell))]
    pub(crate) fn fixture_peek_ordered_feature(
        &self,
        marker: &PlayCommand,
    ) -> Option<FeatureCommand> {
        let PlayCommand::RegisteredExchange { epoch, serial } = *marker else {
            return None;
        };
        let mailbox = lock(&self.0);
        let entry = mailbox
            .exchanges
            .entries
            .get(&ExchangeId { epoch, serial })?;
        let ExchangeCommand::Feature(command) = &entry.request.command else {
            return None;
        };
        Some(command.clone())
    }

    #[cfg(test)]
    pub(crate) fn fixture_bulk_requests(
        &self,
        marker: PlayCommand,
    ) -> Option<Vec<oteryn_session::item_movement::MoveRequest>> {
        let PlayCommand::RegisteredExchange { epoch, serial } = marker else {
            return None;
        };
        let mailbox = lock(&self.0);
        let entry = mailbox
            .exchanges
            .entries
            .get(&ExchangeId { epoch, serial })?;
        entry.request.projection.bulk_fixture_requests()
    }

    #[cfg(test)]
    pub(crate) fn fixture_step_command(
        &self,
        marker: PlayCommand,
    ) -> Option<crate::input::StepDir> {
        use crate::input::StepDir as Native;
        use oteryn_session::StepDirection as Wire;
        let PlayCommand::RegisteredExchange { epoch, serial } = marker else {
            return None;
        };
        let mailbox = lock(&self.0);
        let entry = mailbox
            .exchanges
            .entries
            .get(&ExchangeId { epoch, serial })?;
        let ExchangeCommand::Step { direction, .. } = entry.request.command else {
            return None;
        };
        Some(match direction {
            Wire::North => Native::North,
            Wire::East => Native::East,
            Wire::South => Native::South,
            Wire::West => Native::West,
            Wire::NorthEast => Native::NorthEast,
            Wire::SouthEast => Native::SouthEast,
            Wire::SouthWest => Native::SouthWest,
            Wire::NorthWest => Native::NorthWest,
        })
    }

    #[cfg(test)]
    pub(in crate::play) fn fixture_step_result(&self, outcome: oteryn_session::StepOutcome) {
        let mut mailbox = lock(&self.0);
        let pending = mailbox
            .exchanges
            .entries
            .iter_mut()
            .find(|(_, entry)| matches!(entry.request.command, ExchangeCommand::Step { .. }));
        if let Some((&id, entry)) = pending {
            entry.held = Some(ExchangeReply::Step {
                outcome,
                detail: None,
            });
            ExchangeRegistry::publish(&mut mailbox, id);
        } else {
            mailbox.apply_step_outcome(outcome);
        }
    }

    #[cfg(test)]
    pub(crate) fn fixture_feature_command(&self, marker: PlayCommand) -> Option<FeatureCommand> {
        self.take_fifo_feature(marker).map(|wire| wire.command)
    }

    #[cfg(test)]
    pub(crate) fn fixture_item_move(
        &self,
        marker: &PlayCommand,
    ) -> Option<oteryn_session::item_movement::MoveRequest> {
        let PlayCommand::RegisteredExchange { epoch, serial } = *marker else {
            return None;
        };
        let mailbox = lock(&self.0);
        match &mailbox
            .exchanges
            .entries
            .get(&ExchangeId { epoch, serial })?
            .request
            .command
        {
            ExchangeCommand::ItemMove(request) => Some(*request),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(crate) fn fixture_imbue_request(
        &self,
        marker: PlayCommand,
    ) -> Option<oteryn_session::imbuement::ImbuementRequest> {
        let command = self.fixture_feature_command(marker)?;
        if command.kind != oteryn_session::imbuement::COMMAND_TYPE_IMBUEMENT {
            return None;
        }
        oteryn_session::imbuement::decode_imbuement_request(&command.payload).ok()
    }

    #[cfg(test)]
    pub(in crate::play) fn fixture_settle_slot(
        &self,
        slot: ExchangeSlot,
        reply: ExchangeReply,
    ) -> bool {
        let mut mailbox = lock(&self.0);
        let Some((&id, entry)) = mailbox
            .exchanges
            .entries
            .iter_mut()
            .find(|(_, entry)| entry.request.projection.slot() == Some(slot))
        else {
            return false;
        };
        entry.held = Some(reply);
        ExchangeRegistry::publish(&mut mailbox, id);
        true
    }

    #[cfg(test)]
    pub(crate) fn fixture_next_feature(&self) -> Option<FeatureCommand> {
        self.next_exchange().map(|wire| wire.command)
    }

    #[cfg(test)]
    pub(crate) fn settle_fixture_feature(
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
        self.hold_registered_reply_and_observe(id, result, |_, _| {})
    }

    pub(in crate::play) fn hold_registered_reply_and_observe(
        &self,
        id: ExchangeId,
        result: Result<ExchangeReply, SessionError>,
        observe: impl FnOnce(&mut Mailbox, &ExchangeReply),
    ) -> Result<(), SessionError> {
        let committed = {
            let mut mailbox = lock(&self.0);
            let open = !mailbox.terminal_claimed();
            if open
                && let Ok(reply) = &result
                && mailbox.exchanges.entries.get(&id).is_some_and(|entry| {
                    entry.progress.command_id() == Some(reply.command_id()) && entry.held.is_none()
                })
            {
                observe(&mut mailbox, reply);
                #[cfg(all(test, bevy_shell))]
                if let Some(run) =
                    crate::play::session_loop::SLEEP_ACK_BOUNDARY.with(|hook| hook.take())
                {
                    // Expose the observed reply to Force Disconnect before terminal publication.
                    drop(mailbox);
                    run();
                    mailbox = lock(&self.0);
                }
            }
            ExchangeRegistry::hold(&mut mailbox, id, result)?;
            open && mailbox.terminal_claimed()
        };
        if committed {
            self.clear_end_panels();
        }
        Ok(())
    }

    #[cfg(test)]
    pub(in crate::play) fn publish_exchange_reply(&self, id: ExchangeId) -> bool {
        let mut mailbox = lock(&self.0);
        let open = !mailbox.terminal_claimed();
        ExchangeRegistry::publish(&mut mailbox, id);
        open && mailbox.terminal_claimed()
    }

    pub(in crate::play) fn terminal_claimed(&self) -> bool {
        lock(&self.0).terminal_claimed()
    }

    /// Reduce, reserve and take an eligible child in one transaction. The caller then
    /// dispatches the returned attempt before issuing any other session command.
    pub(in crate::play) fn publish_exchange_reply_and_next(
        &self,
        id: ExchangeId,
    ) -> (bool, Option<WireExchange<ExchangeCommand>>) {
        let (ended, child, committed) = {
            let mut mailbox = lock(&self.0);
            let open = !mailbox.terminal_claimed();
            let child = ExchangeRegistry::publish(&mut mailbox, id)
                .and_then(|id| ExchangeRegistry::next_wire(&mut mailbox, Some(id)));
            let ended = mailbox.terminal_claimed();
            (ended, child, open && ended)
        };
        if committed {
            self.clear_end_panels();
        }
        (ended, child)
    }
}

#[cfg(test)]
impl PlayLink {
    #[cfg(bevy_shell)]
    pub(crate) fn fixture_item_move(
        &self,
        marker: &PlayCommand,
    ) -> Option<oteryn_session::item_movement::MoveRequest> {
        Outbox(self.mailbox.clone()).fixture_item_move(marker)
    }

    pub(crate) fn fixture_step_command(
        &self,
        marker: PlayCommand,
    ) -> Option<crate::input::StepDir> {
        Outbox(self.mailbox.clone()).fixture_step_command(marker)
    }
}

#[cfg(test)]
impl Outbox {
    pub(crate) fn fixture_party_command(
        &self,
        marker: PlayCommand,
    ) -> Option<oteryn_client_runtime::party::PartyCommand> {
        use oteryn_client_runtime::party::{PartyCommand, party};
        let PlayCommand::RegisteredExchange { epoch, serial } = marker else {
            return None;
        };
        let mailbox = lock(&self.0);
        let entry = mailbox
            .exchanges
            .entries
            .get(&ExchangeId { epoch, serial })?;
        if entry.request.projection.slot() != Some(ExchangeSlot::Party) {
            return None;
        }
        match &entry.request.command {
            ExchangeCommand::Feature(command)
            | ExchangeCommand::FeatureRequiring { command, .. }
                if command.capability == party::CAPABILITY_PARTY_V1 =>
            {
                Some(PartyCommand {
                    kind: command.kind,
                    payload: command.payload.clone(),
                })
            }
            ExchangeCommand::Chat(intent) => Some(PartyCommand {
                kind: oteryn_session::COMMAND_TYPE_CHAT_INTENT,
                payload: oteryn_session::encode_chat_intent(intent).ok()?,
            }),
            _ => None,
        }
    }

    pub(in crate::play) fn fixture_hold_party_reply(
        &self,
        reply: ExchangeReply,
    ) -> Option<ExchangeId> {
        let mut mailbox = lock(&self.0);
        let (&id, entry) = mailbox.exchanges.entries.iter_mut().find(|(_, entry)| {
            entry.request.projection.slot() == Some(ExchangeSlot::Party)
                && !matches!(entry.request.command, ExchangeCommand::FeatureRequiring { ref command, .. }
                    if command.capability == oteryn_client_runtime::party_skull::CAPABILITY_PARTY_SKULL_V1)
        })?;
        entry.held = Some(reply);
        Some(id)
    }
}
