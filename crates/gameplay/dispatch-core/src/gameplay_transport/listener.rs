//! Core part of `gameplay_transport::listener`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use std::cell::RefCell;
use std::collections::HashMap;
use tokio::sync::watch;

pub type LossKey = (GameSessionId, u64);

tokio::task_local! {
    pub static LOSS_SIGNALS: RefCell<HashMap<LossKey, std::sync::Weak<LossSignal>>>;
    pub static CONNECTION_FAILURE: RefCell<ConnectionFailure>;
}

/// A Prepare keeps its exact generation's signal alive across its proof and
/// security reads, including when a loss begins and finishes during those reads.
pub struct LossSignal {
    pub key: LossKey,
    pub state: watch::Sender<LossState>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LossState {
    Idle,
    Publishing,
    Settled,
}

pub fn transport_loss_signal(session: GameSessionId, generation: u64) -> Option<Arc<LossSignal>> {
    let key = (session, generation);
    LOSS_SIGNALS
        .try_with(|signals| {
            let mut signals = signals.borrow_mut();
            if let Some(signal) = signals.get(&key).and_then(std::sync::Weak::upgrade) {
                return signal;
            }
            let signal = Arc::new(LossSignal {
                key,
                state: watch::channel(LossState::Idle).0,
            });
            signals.insert(key, Arc::downgrade(&signal));
            signal
        })
        .ok()
}

impl LossSignal {
    /// A completed publication also invalidates a proof read from before it.
    pub fn publication(&self) -> Option<impl Future<Output = ()> + use<>> {
        let mut state = self.state.subscribe();
        if *state.borrow_and_update() == LossState::Idle {
            return None;
        }
        Some(async move {
            let _ = state
                .wait_for(|state| *state != LossState::Publishing)
                .await;
        })
    }
}

impl Drop for LossSignal {
    fn drop(&mut self) {
        let _ = LOSS_SIGNALS.try_with(|signals| signals.borrow_mut().remove(&self.key));
    }
}

/// Notification only. The existing loss lifecycle owns all durable changes.
pub struct LossPublication(pub Arc<LossSignal>);

impl LossPublication {
    pub fn begin(key: LossKey) -> Option<Self> {
        let signal = transport_loss_signal(key.0, key.1)?;
        if signal.state.send_replace(LossState::Publishing) == LossState::Publishing {
            return None;
        }
        Some(Self(signal))
    }
}

impl Drop for LossPublication {
    fn drop(&mut self) {
        self.0.state.send_replace(LossState::Settled);
    }
}

#[derive(Default)]
pub struct ConnectionFailure {
    owner: Option<LossKey>,
    pub cause: Option<tcp_tls::FrameFailure>,
    pub publication: Option<LossPublication>,
}

pub fn loss_key(session: AdmittedSession) -> LossKey {
    (
        session.game_session_id,
        session.continuity.connection_generation,
    )
}

pub fn transport_owner(session: AdmittedSession) {
    let _ = CONNECTION_FAILURE.try_with(|failure| {
        let mut failure = failure.borrow_mut();
        let owner = loss_key(session);
        if failure.owner != Some(owner) {
            failure.owner = Some(owner);
            if failure.publication.is_some() {
                failure.publication = LossPublication::begin(owner);
            }
        }
    });
}

pub(super) fn record_transport_failure(cause: tcp_tls::FrameFailure) {
    let _ = CONNECTION_FAILURE.try_with(|failure| {
        let mut failure = failure.borrow_mut();
        if failure.cause.is_none() {
            failure.cause = Some(cause);
        }
        if failure.publication.is_none()
            && connection::join_recovery::JOIN_RECOVERY.with(|join| join.published())
            && let Some(owner) = failure.owner
        {
            failure.publication = LossPublication::begin(owner);
        }
    });
}
