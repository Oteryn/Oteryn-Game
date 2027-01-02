use super::*;
use crate::play::mailbox::logout::{
    ExchangeId, ExchangeKind, ExchangeOutcome, ExchangeProjection, ExchangeReduction,
    ExchangeReply, ExchangeRequest, ExchangeSlot, Release,
};
use crate::play::mailbox::outcome_notices::Family;
use oteryn_client_runtime::{
    house::{self as house_wire, house_sale},
    raw_feature::{CommandStatus, FeatureCommand, GatedCommandResult},
};
use oteryn_session::property_services::house::{
    COMMAND_TYPE_HOUSE_GUILD_ACL, COMMAND_TYPE_HOUSE_INTENT,
};

#[derive(Debug)]
pub(in crate::play) enum Reservation {
    Catalogue(Box<Panel>),
    Ownership(Box<super::super::state::ownership::Ownership>),
}

#[derive(Debug)]
struct HouseExchange {
    revision: u64,
    command: FeatureCommand,
    reservation: Option<Reservation>,
    rollback: Option<Reservation>,
    ownership: bool,
    mutation: bool,
}

pub(in crate::play) fn enqueue(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    command: FeatureCommand,
    reservation: Reservation,
    mutation: bool,
) -> bool {
    let projection = HouseExchange {
        revision: mailbox.properties.house.activity_revision,
        command: command.clone(),
        ownership: matches!(reservation, Reservation::Ownership(_)),
        mutation,
        reservation: Some(reservation),
        rollback: None,
    };
    let kind = if mutation {
        ExchangeKind::Mutation
    } else {
        ExchangeKind::Read
    };
    mailbox
        .register_fifo_exchange(
            commands,
            ExchangeRequest {
                kind,
                command,
                stamp: None,
                recovery: None,
                projection: Box::new(projection),
            },
        )
        .is_some()
}

impl HouseExchange {
    fn terminal_feedback(&self, reply: &GatedCommandResult) -> &'static str {
        if !matches!(
            reply.status,
            CommandStatus::Accepted | CommandStatus::DuplicateReplay
        ) {
            return tr!("The server refused the request");
        }
        if self.ownership {
            return tr!("House updated");
        }
        match house_wire::result_with_refusal(&reply.payload) {
            Ok((_, _, Some(detail))) => {
                oteryn_client_ui::localization::tr(detail.reference_message())
            }
            Ok((1, _, None)) => tr!("House updated"),
            Ok((11, _, None)) => "No changes were made to your guildhall bid",
            _ => tr!("The server refused the action"),
        }
    }
}

impl ExchangeProjection for HouseExchange {
    fn slot(&self) -> Option<ExchangeSlot> {
        Some(ExchangeSlot::House)
    }

    fn reserve(&mut self, mailbox: &mut Mailbox, _: ExchangeId) -> bool {
        let house = &mut mailbox.properties.house;
        if house.activity_revision != self.revision {
            return false;
        }
        match self.reservation.take() {
            Some(Reservation::Catalogue(mut prepared)) if house.model.pending.is_none() => {
                // Ownership can reserve independently of catalogue and ACL.
                std::mem::swap(&mut prepared.ownership, &mut house.ownership);
                let before = std::mem::replace(house, *prepared);
                self.rollback = Some(Reservation::Catalogue(Box::new(before)));
            }
            Some(Reservation::Ownership(prepared)) if !house.ownership.model.pending() => {
                self.rollback = Some(Reservation::Ownership(Box::new(std::mem::replace(
                    &mut house.ownership,
                    *prepared,
                ))));
            }
            _ => return false,
        }
        true
    }

    fn current(&self, mailbox: &Mailbox, _: ExchangeId) -> bool {
        let house = &mailbox.properties.house;
        house.activity_revision == self.revision
            && if self.ownership {
                house.ownership.model.pending()
            } else {
                house.model.pending.as_ref() == Some(&self.command)
            }
    }

    fn revoke_action(&mut self, _: &mut Mailbox, _: ExchangeId) {}

    fn reduce(
        &mut self,
        mailbox: &mut Mailbox,
        reply: ExchangeReply,
        current: bool,
    ) -> ExchangeReduction {
        let ExchangeReply::Feature(reply) = reply else {
            return ExchangeReduction::Applied;
        };
        let house = &mut mailbox.properties.house;
        if current {
            house.apply(&self.command, &reply);
        }
        if self.mutation {
            let house = &mailbox.properties.house;
            let feedback = if current && self.ownership {
                house.ownership.model.feedback.as_str()
            } else if current {
                house.model.feedback.as_str()
            } else {
                self.terminal_feedback(&reply)
            };
            mailbox
                .connection
                .notices
                .confirm(ExchangeSlot::House, feedback);
        }
        ExchangeReduction::Applied
    }

    fn resolved(
        &mut self,
        mailbox: &mut Mailbox,
        id: ExchangeId,
        outcome: ExchangeOutcome,
        sent: bool,
    ) {
        if self.mutation
            && sent
            && outcome == ExchangeOutcome::Released(Release::Uncertain)
            && matches!(
                self.command.kind,
                COMMAND_TYPE_HOUSE_INTENT | COMMAND_TYPE_HOUSE_GUILD_ACL | house_sale::COMMAND
            )
        {
            mailbox.connection.notices.record(Family::House, id, None);
        }
        let house = &mut mailbox.properties.house;
        let reason = match outcome {
            ExchangeOutcome::Released(reason) => reason,
            // A typed refusal can settle without a feature body for Panel::apply.
            ExchangeOutcome::Applied
                if !self.ownership && house.model.pending.as_ref() == Some(&self.command) =>
            {
                Release::Retired
            }
            _ => return,
        };
        if house.activity_revision != self.revision
            || (!self.ownership && house.model.pending.as_ref() != Some(&self.command))
        {
            return;
        }
        if reason == Release::QueueClosed {
            match self.rollback.take() {
                Some(Reservation::Catalogue(mut before)) => {
                    std::mem::swap(&mut before.ownership, &mut house.ownership);
                    *house = *before;
                    house.model.bid_refresh = None;
                    house.model.feedback = tr!("The session has ended").into();
                    return;
                }
                Some(Reservation::Ownership(before)) => {
                    house.ownership = *before;
                    house.ownership.model.feedback = tr!("The session has ended").into();
                    return;
                }
                None => {}
            }
        }
        let feedback = match reason {
            Release::QueueClosed => Some(tr!("The session has ended")),
            Release::Unavailable => Some(tr!("Unavailable in this session")),
            Release::Uncertain => Some(Family::House.advice()),
            _ => None,
        };
        if self.ownership {
            if reason == Release::Unavailable {
                house.ownership.model.ended();
            } else {
                house.ownership.model.request_dropped();
            }
            house.ownership.navigation = None;
            if let Some(feedback) = feedback {
                house.ownership.model.feedback = feedback.into();
            }
        } else {
            house.model.pending = None;
            house.model.bid_refresh = None;
            house.model.pending_after = None;
            house.model.pending_acl = false;
            house.model.pending_acl_read = false;
            house.model.pending_index = 0;
            house.model.collecting = false;
            if let Some(feedback) = feedback {
                house.model.feedback = feedback.into();
            }
        }
    }
}
