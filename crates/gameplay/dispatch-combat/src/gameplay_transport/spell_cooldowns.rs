//! Own-actor cooldowns captured at the state installation boundary.
#[cfg(any(test, feature = "test-support"))]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession;
use oteryn_protocol_oteryn::presentation as wire;
use std::collections::{BTreeMap, BTreeSet};
#[cfg(any(test, feature = "test-support"))]
#[allow(unused_imports)]
use std::sync::{Arc, Mutex};

#[cfg(any(test, feature = "test-support"))]
#[allow(unused_imports)]
pub use oteryn_gameplay_dispatch_core::gameplay_transport::spell_cooldowns::PausedTransportViews;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::spell_cooldowns::CooldownCommit;
use oteryn_gameplay_dispatch_core::gameplay_transport::spell_cooldowns::Key;
#[cfg(any(test, feature = "test-support"))]
#[allow(unused_imports)]
pub use oteryn_gameplay_dispatch_core::gameplay_transport::spell_cooldowns::{
    CommittedCooldowns, RecoveringTransportViews,
};
pub use oteryn_gameplay_dispatch_core::gameplay_transport::spell_cooldowns::{
    CooldownFeed, JoinSnapshotFence, Vitals,
};

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static TEST_PUBLICATION_DELAY_US: Arc<std::sync::atomic::AtomicU64>;
}

pub type JoinVitals = (Option<Vitals>, Option<CooldownFeed>);

pub fn payload(
    deadlines: &BTreeMap<Key, u64>,
    now_us: u64,
    complete: bool,
    started: Option<&BTreeSet<Key>>,
) -> Result<Vec<u8>, wire::PresentationWireError> {
    // A legacy delta includes a cooldown started by the commit even if it elapsed
    // before encoding. Its original absolute deadline leaves zero remaining time.
    let server_now_ms = if complete {
        (now_us / 1000).min(wire::MAX_CLOCK_MS)
    } else {
        0
    };
    let entries = deadlines
        .iter()
        .filter_map(|(&(kind, id), &deadline)| {
            if complete
                && deadline <= now_us
                && !started.is_some_and(|keys| keys.contains(&(kind, id)))
            {
                return None;
            }
            Some(wire::ActorCooldown {
                kind,
                id,
                expires_at_ms: (if complete {
                    deadline
                } else {
                    deadline.saturating_sub(now_us)
                })
                .div_ceil(1000)
                .min(wire::MAX_CLOCK_MS),
            })
        })
        .collect();
    wire::encode_actor_cooldowns(&wire::ActorCooldowns {
        server_now_ms,
        rtt_ms: None,
        entries,
    })
}

#[cfg(any(test, feature = "test-support"))]
pub struct TestReceipt {
    recovery: Arc<RecoveringTransportViews>,
    pending: Arc<Mutex<Option<CommittedCooldowns>>>,
    rescued: std::cell::Cell<Option<Vitals>>,
}

#[cfg(any(test, feature = "test-support"))]
impl Default for TestReceipt {
    fn default() -> Self {
        Self {
            recovery: Arc::default(),
            pending: Arc::new(Mutex::new(Some(CommittedCooldowns::default()))),
            rescued: Default::default(),
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl TestReceipt {
    pub fn feed(&self, admitted: AdmittedSession) -> CooldownFeed {
        CooldownFeed {
            snapshot: BTreeMap::new(),
            pending: Arc::clone(&self.pending),
            connection_generation: admitted.continuity.connection_generation,
            game_session_id: admitted.game_session_id,
            recovery: self.recovery.clone(),
        }
    }

    pub fn set_paused(&self, generation: u64, paused: bool) {
        let mut recovery = self.recovery.state();
        recovery.paused.clear();
        if paused {
            recovery
                .paused
                .push(Arc::new(PausedTransportViews(generation)));
        }
        self.recovery.changed.notify_waiters();
    }

    pub fn rescue(&self, vitals: Vitals) -> Option<()> {
        self.rescued.set(Some(vitals));
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        let pending = pending.as_mut()?;
        pending.rescued = Some(vitals);
        pending
            .deadlines
            .get_or_insert_with(BTreeMap::new)
            .insert((wire::ActorCooldownKind::Spell, 1), 30_000_000);
        Some(())
    }

    pub fn rescued(&self) -> Option<Vitals> {
        self.rescued.get()
    }
}
