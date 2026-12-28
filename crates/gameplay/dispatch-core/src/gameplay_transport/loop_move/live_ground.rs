//! Core part of `gameplay_transport::loop_move::live_ground`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::sync::atomic::Ordering;

/// The picture that live polls share, with the state of memory it was made from.
#[derive(Debug)]
pub struct MemoryGround {
    pub epoch: u64,
    pub drops_lost: u64,
    pub ground: Arc<LoopGroundOverlay>,
}

/// The drops and pickups of memory that polls have shown.
#[derive(Debug, Default)]
pub struct Unsaved {
    pub drops: BTreeMap<[u8; 16], Arc<LoopGroundItem>>,
    pub lifted: BTreeSet<[u8; 16]>,
}

impl Unsaved {
    pub fn note(&mut self, drops: &[Arc<LoopGroundItem>], lifted: &BTreeSet<[u8; 16]>) {
        for drop in drops {
            let id = drop.item.item_instance_id;
            self.lifted.remove(&id);
            self.drops.insert(id, Arc::clone(drop));
        }
        for id in lifted {
            self.drops.remove(id);
            self.lifted.insert(*id);
        }
    }
}

impl LoopGroundOverlay {
    pub fn belongs_to(
        &self,
        scope: crate::foundation::RuntimeScopeRefV1,
        pin: GroundPin,
        base: &WorldBase,
    ) -> bool {
        self.field_pin == pin
            && self.overlay.runtime_scope() == scope
            && self.overlay.base().digest() == base.digest()
    }
}

/// While it lives, live polls leave the stored Ground to the background.
pub struct GroundKept<'a>(&'a LoopGroundCache);

impl Drop for GroundKept<'_> {
    fn drop(&mut self) {
        self.0.kept.store(false, Ordering::Release);
    }
}

impl LoopGroundCache {
    pub fn keep(&self) -> GroundKept<'_> {
        self.kept.store(true, Ordering::Release);
        GroundKept(self)
    }

    pub fn is_kept(&self) -> bool {
        self.kept.load(Ordering::Acquire)
    }

    pub fn has_uncertain_origins(&self) -> bool {
        self.state
            .lock()
            .is_ok_and(|state| !state.uncertain_origins.is_empty())
    }

    pub fn begin_refresh(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.since_refresh = Some(Unsaved::default());
        }
    }

    /// Ends the refresh. Also whether no read that began later is the picture already.
    pub fn take_refresh(&self, epoch: u64) -> Option<(bool, Unsaved)> {
        let mut state = self.state.lock().ok()?;
        let since = state.since_refresh.take().unwrap_or_default();
        Some((state.last_epoch <= epoch, since))
    }

    /// Keep a refreshed picture, unless a later read came first. It is `current` when it is
    /// `complete` and nothing has changed since its read began.
    pub fn keep_refreshed(&self, epoch: u64, complete: bool, ground: &Arc<LoopGroundOverlay>) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        if state.last_epoch > epoch {
            return;
        }
        if complete && state.epoch == epoch {
            state.current = Some(Arc::clone(ground));
            state.synchronize_sculpture = false;
        }
        state.last = Some(Arc::clone(ground));
        state.last_epoch = epoch;
        state.memory = None;
    }
}
