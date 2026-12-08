use super::*;
use crate::play::mailbox::logout::{
    ExchangeCommand, ExchangeReduction, ExchangeReply, ExchangeSlot,
};

fn lock_test<T>(state: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[derive(Debug, PartialEq, Eq)]
enum StashObservation {
    Decoded(u64, Option<u32>),
    DecodeFailed(u64),
}

#[derive(Debug)]
struct Consumer {
    owner: Owner,
    child: Option<ExchangeRequest>,
    reads: Vec<ExchangeRequest<ExchangeCommand>>,
    slot: Option<ExchangeSlot>,
    expected_carried: Option<oteryn_session::ItemEntry>,
    reverse_probe: bool,
    refusal: Arc<Mutex<Option<u32>>>,
    stash_observation: Arc<Mutex<Option<StashObservation>>>,
}

impl ExchangeProjection for Consumer {
    fn slot(&self) -> Option<ExchangeSlot> {
        self.slot
    }

    fn recover_stash_reverse_probe_decode(&self) -> bool {
        self.reverse_probe
    }

    fn reserve(&mut self, mailbox: &mut Mailbox, id: ExchangeId) -> bool {
        self.owner.reserve(mailbox, id)
    }

    fn current(&self, mailbox: &Mailbox, id: ExchangeId) -> bool {
        self.owner.current(mailbox, id)
            && (self.slot != Some(ExchangeSlot::ItemMove) || mailbox.item_movement.pending)
    }

    fn revoke_action(&mut self, mailbox: &mut Mailbox, id: ExchangeId) {
        self.owner.revoke_action(mailbox, id);
    }

    fn reduce(
        &mut self,
        mailbox: &mut Mailbox,
        reply: ExchangeReply,
        current: bool,
    ) -> ExchangeReduction {
        match reply {
            ExchangeReply::Feature(reply) => {
                if self.slot != Some(ExchangeSlot::ItemMove) || current {
                    self.owner.apply(mailbox, reply, current);
                }
                if self.slot == Some(ExchangeSlot::Gift) {
                    mailbox.store.gift.receipt = "Gift settled".into();
                }
                if self.slot == Some(ExchangeSlot::HouseTransfer) {
                    mailbox.properties.house_transfer.summary = "House transfer settled".into();
                    return ExchangeReduction::Terminal(TerminalDisposition::Handoff);
                }
            }
            ExchangeReply::CommandRefused { code, .. } => {
                *lock_test(&self.refusal) = Some(code);
            }
            ExchangeReply::Stash {
                command_id,
                response,
            } => {
                let maximum = response
                    .reply
                    .rows
                    .first()
                    .and_then(|row| row.stack_maximum);
                *lock_test(&self.stash_observation) =
                    Some(StashObservation::Decoded(command_id, maximum));
            }
            ExchangeReply::DecodeFailed { command_id, .. } => {
                *lock_test(&self.stash_observation) =
                    Some(StashObservation::DecodeFailed(command_id));
            }
            _ => {}
        }
        if let Some(item) = self.expected_carried {
            assert!(mailbox.stash.carried.contains(&item));
        }
        if !self.reads.is_empty() {
            return ExchangeReduction::ReadContinuations(std::mem::take(&mut self.reads));
        }
        self.child
            .take()
            .map_or(ExchangeReduction::Applied, |request| {
                ExchangeReduction::Continue(request.into())
            })
    }

    fn carry_reservation(
        &mut self,
        source: &mut Mailbox,
        destination: &mut Mailbox,
        _id: ExchangeId,
    ) {
        if self.slot == Some(ExchangeSlot::Proficiency) {
            destination.weapon_proficiency.pending =
                std::mem::take(&mut source.weapon_proficiency.pending);
        }
    }

    fn resolved(
        &mut self,
        mailbox: &mut Mailbox,
        id: ExchangeId,
        outcome: ExchangeOutcome,
        sent: bool,
    ) {
        self.owner.resolved(mailbox, id, outcome, sent);
    }
}

fn request(
    kind: ExchangeKind,
    capability: u32,
    command: u32,
) -> (ExchangeRequest, Arc<Mutex<Projection>>) {
    let state = Arc::new(Mutex::new(Projection::default()));
    let request = ExchangeRequest {
        kind,
        command: FeatureCommand {
            capability,
            kind: command,
            payload: vec![0, 1],
        },
        stamp: None,
        recovery: None,
        projection: Box::new(Owner {
            projection: Arc::clone(&state),
            terminal: None,
        }),
    };
    (request, state)
}

fn consumer(
    state: &Arc<Mutex<Projection>>,
    child: Option<ExchangeRequest>,
    slot: Option<ExchangeSlot>,
) -> Consumer {
    Consumer {
        owner: Owner {
            projection: Arc::clone(state),
            terminal: None,
        },
        child,
        reads: Vec::new(),
        slot,
        expected_carried: None,
        reverse_probe: false,
        refusal: Arc::default(),
        stash_observation: Arc::default(),
    }
}

#[path = "consumer_api/core.rs"]
mod core;
#[path = "consumer_api/lifecycle.rs"]
mod lifecycle;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StashRowCase {
    A0,
    A1,
    A2,
    F,
    E,
    H0,
    H1,
}

#[path = "consumer_api/admission.rs"]
mod admission;
#[path = "consumer_api/legacy.rs"]
mod legacy;
#[path = "consumer_api/proficiency.rs"]
mod proficiency;
#[path = "consumer_api/stash.rs"]
mod stash;
#[path = "consumer_api/terminal.rs"]
mod terminal;

#[path = "consumer_api/party.rs"]
mod registered_party;

#[path = "consumer_api/review_regressions.rs"]
mod review_regressions;
