use crate::play::feature_0023_presentation::state::ui_sound;
use crate::play::mailbox::outcome_notices::Family;
use crate::play::mailbox::{
    Mailbox,
    logout::{
        ExchangeCommand, ExchangeId, ExchangeKind, ExchangeOutcome, ExchangeProjection,
        ExchangeReduction, ExchangeReply, ExchangeRequest, ExchangeSlot, Release,
    },
};
use oteryn_client_runtime::inventory::{self, ItemMoveOutcome, MoveRequest};
use std::collections::VecDeque;

const MOVING: &str = "Moving container contents; stops at the first refusal";

#[derive(Debug, Clone, Copy)]
pub(in crate::play) enum Feedback {
    Container,
    Item,
}

#[derive(Debug)]
pub(in crate::play) struct BulkAttempt {
    move_item: MoveRequest,
    remaining: VecDeque<MoveRequest>,
    moved: usize,
    total: usize,
    feedback: Feedback,
}

impl BulkAttempt {
    pub(in crate::play) fn first(
        requests: Vec<MoveRequest>,
        feedback: Feedback,
    ) -> Option<ExchangeRequest<ExchangeCommand>> {
        let total = requests.len();
        let mut remaining = VecDeque::from(requests);
        Some(
            Self {
                move_item: remaining.pop_front()?,
                remaining,
                moved: 0,
                total,
                feedback,
            }
            .request(),
        )
    }

    fn request(self) -> ExchangeRequest<ExchangeCommand> {
        ExchangeRequest {
            kind: ExchangeKind::ActionContinuation,
            command: ExchangeCommand::ItemMove(self.move_item),
            stamp: None,
            recovery: None,
            projection: Box::new(self),
        }
    }
}

impl ExchangeProjection for BulkAttempt {
    fn slot(&self) -> Option<ExchangeSlot> {
        Some(ExchangeSlot::ItemMove)
    }

    #[cfg(any(test, feature = "test-support"))]
    fn bulk_fixture_requests(&self) -> Option<Vec<MoveRequest>> {
        Some(
            std::iter::once(self.move_item)
                .chain(self.remaining.iter().copied())
                .collect(),
        )
    }

    fn reserve(&mut self, mailbox: &mut Mailbox, _: ExchangeId) -> bool {
        #[cfg(bevy_shell)]
        if mailbox.managed_move.confirming() {
            return false;
        }
        if mailbox.inventory_shutdown
            || mailbox.item_movement.pending
            || mailbox.owns_exchange_slot(ExchangeSlot::ItemMove)
            || mailbox.world_input_blocked()
            || mailbox.server_modal.is_active()
        {
            return false;
        }
        mailbox.item_movement.pending = true;
        mailbox.containers.feedback = None;
        match self.feedback {
            Feedback::Container => {
                mailbox.containers.bulk = oteryn_client_ui::container_tree::BulkMove {
                    pending: true,
                    completed: self.moved,
                    total: self.total,
                    feedback: mailbox.containers.bulk.feedback.filter(|_| self.moved != 0),
                };
            }
            Feedback::Item => {
                mailbox.item_movement.feedback = Some(MOVING);
                oteryn_client_ui::target_move::cancel(&mut mailbox.target_walk);
            }
        }
        true
    }

    fn current(&self, mailbox: &Mailbox, _: ExchangeId) -> bool {
        mailbox.item_movement.pending
            && (matches!(self.feedback, Feedback::Item) || mailbox.containers.bulk.pending)
    }

    fn revoke_action(&mut self, _: &mut Mailbox, _: ExchangeId) {}

    fn reduce(
        &mut self,
        mailbox: &mut Mailbox,
        reply: ExchangeReply,
        current: bool,
    ) -> ExchangeReduction {
        let ExchangeReply::ItemMove { response, .. } = reply else {
            return ExchangeReduction::Applied;
        };
        let feedback = inventory::feedback(Some(response));
        let moved = response.outcome == ItemMoveOutcome::Moved;
        self.moved += usize::from(moved);
        if let Some(sound) = ui_sound::UiSound::moved(self.move_item.destination, response.outcome)
        {
            ui_sound::hear(mailbox, sound);
        }
        let feedback = oteryn_client_ui::localization::tr(feedback);
        if self.moved == 0 {
            mailbox
                .connection
                .notices
                .confirm(ExchangeSlot::ItemMove, feedback);
        } else {
            mailbox.connection.notices.confirm_bulk(
                self.moved,
                self.total,
                (!moved).then_some(feedback),
            );
        }
        if !current {
            return ExchangeReduction::Applied;
        }
        match self.feedback {
            Feedback::Container => {
                mailbox.containers.bulk_result(Some(response));
            }
            Feedback::Item => {
                mailbox.item_movement.feedback = Some(feedback);
            }
        }
        if moved && let Some(move_item) = self.remaining.pop_front() {
            return ExchangeReduction::Continue(
                Self {
                    move_item,
                    remaining: std::mem::take(&mut self.remaining),
                    moved: self.moved,
                    total: self.total,
                    feedback: self.feedback,
                }
                .request(),
            );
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
        if sent && outcome == ExchangeOutcome::Released(Release::Uncertain) {
            mailbox
                .connection
                .notices
                .record(Family::ItemMove, id, Some((self.moved, self.total)));
        }
        mailbox.item_movement.pending = false;
        let failure = match outcome {
            ExchangeOutcome::Released(Release::QueueClosed) => Some(tr!("Session ended")),
            ExchangeOutcome::Released(Release::Unavailable) => Some(
                oteryn_client_ui::localization::tr(inventory::feedback(None)),
            ),
            _ => None,
        };
        match self.feedback {
            Feedback::Container => {
                mailbox.containers.bulk.pending = false;
                if let Some(feedback) = failure {
                    mailbox.containers.bulk.feedback = Some(feedback);
                }
            }
            Feedback::Item if failure.is_some() => {
                mailbox.item_movement.feedback = failure;
            }
            Feedback::Item if mailbox.item_movement.feedback == Some(MOVING) => {
                mailbox.item_movement.feedback = None;
            }
            Feedback::Item => {}
        }
    }
}
