use crate::play::mailbox::{
    Mailbox,
    logout::{
        ExchangeId, ExchangeKind, ExchangeOutcome, ExchangeProjection, ExchangeRequest,
        ExchangeSlot, Release,
    },
};
use oteryn_client_runtime::raw_feature::{FeatureCommand, GatedCommandResult};
use oteryn_session::daily_reward::returner::{CLAIM, QUERY};

#[derive(Debug)]
pub(in crate::play) struct ReturnerExchange {
    kind: u32,
    offer: Option<[u8; 16]>,
}

impl ReturnerExchange {
    pub(in crate::play) fn prepare(
        mailbox: &mut Mailbox,
        claim: bool,
        initial: bool,
    ) -> Option<ExchangeRequest> {
        let panel = &mut mailbox.daily_reward;
        if !panel.selected || panel.returner_pending.is_some() {
            return None;
        }
        let offer = if claim {
            let Some(offer) = panel.returner.claim_identity(0) else {
                panel.returner.feedback = Some(tr!("No unclaimed returner reward is available."));
                return None;
            };
            Some(offer)
        } else {
            None
        };
        let kind = if claim { CLAIM } else { QUERY };
        Some(ExchangeRequest {
            kind: if claim {
                ExchangeKind::Mutation
            } else if initial {
                ExchangeKind::AdmissionRead
            } else {
                ExchangeKind::Read
            },
            command: FeatureCommand {
                capability: 182,
                kind,
                payload: offer.map_or_else(Vec::new, |id| id.to_vec()),
            },
            stamp: None,
            recovery: None,
            projection: Box::new(Self { kind, offer }),
        })
    }
}

impl ExchangeProjection for ReturnerExchange {
    fn slot(&self) -> Option<ExchangeSlot> {
        Some(ExchangeSlot::Returner)
    }

    fn reserve(&mut self, mailbox: &mut Mailbox, _: ExchangeId) -> bool {
        oteryn_client_ui::daily_reward::request_returner(
            &mut mailbox.daily_reward,
            self.kind == CLAIM,
        )
        .is_some()
    }

    fn current(&self, mailbox: &Mailbox, _: ExchangeId) -> bool {
        mailbox.daily_reward.returner_pending == Some(self.kind)
    }

    fn revoke_action(&mut self, _: &mut Mailbox, _: ExchangeId) {}

    fn apply(
        &mut self,
        mailbox: &mut Mailbox,
        reply: GatedCommandResult,
        current: bool,
    ) -> Option<crate::play::mailbox::logout::TerminalDisposition> {
        if current {
            mailbox.apply_returner_reply(self.kind, &reply);
            if self.kind == CLAIM && mailbox.daily_reward.returner.is_claimed() {
                mailbox.connection.notices.confirm(ExchangeSlot::Returner, tr!("Returner reward claimed."));
            }
        }
        None
    }

    fn resolved(
        &mut self,
        mailbox: &mut Mailbox,
        id: ExchangeId,
        outcome: ExchangeOutcome,
        _: bool,
    ) {
        if matches!(
            outcome,
            ExchangeOutcome::Rearmed(_) | ExchangeOutcome::Transferred(_)
        ) || !self.current(mailbox, id)
        {
            return;
        }
        let panel = &mut mailbox.daily_reward;
        panel.returner_pending = None;
        if let Some(offer) = self.offer {
            panel.returner.finish(offer, false);
        } else {
            panel.returner.pending = false;
        }
        if outcome == ExchangeOutcome::Released(Release::QueueClosed) {
            panel.returner.feedback = Some(tr!("The session has ended"));
        }
    }
}
