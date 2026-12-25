//! The Ground that live map polls show, from memory.
//!
//! One loop per Channel keeps the stored Ground read ([`LoopGroundCache::keep`]). A live poll then
//! never reads it: it shows the last picture and, on it, the drops and pickups that are only in
//! memory. All polls share one picture, built once after each change.
//!
//! A read that began before a change does not have that change. What polls have shown of memory
//! since it began is put on it again when it arrives ([`install`]), and a read that is older than
//! the picture is not taken. A read that fails leaves the picture as it is.
use super::*;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::Ordering;
use std::time::Duration;
use tokio::time::Instant;

/// The background looks this often whether the picture is out of date, and rests at least this
/// long, and as long as the last read took, between two reads.
const LOOK_EVERY: Duration = Duration::from_millis(100);
/// So many refused reads in a row are reported once.
const REPORT_AFTER: u32 = 10;

/// The picture that live polls share, with the state of memory it was made from.
#[derive(Debug)]
pub(super) struct MemoryGround {
    epoch: u64,
    drops_lost: u64,
    ground: Arc<LoopGroundOverlay>,
}

/// The drops and pickups of memory that polls have shown.
#[derive(Debug, Default)]
pub(super) struct Unsaved {
    drops: BTreeMap<[u8; 16], Arc<LoopGroundItem>>,
    lifted: BTreeSet<[u8; 16]>,
}

impl Unsaved {
    fn note(&mut self, drops: &[Arc<LoopGroundItem>], lifted: &BTreeSet<[u8; 16]>) {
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

/// `rows` without the `lifted` items and with the `drops`, each on top of what lies there. A drop
/// whose row lies on another cell has moved since that row was read. `None` when `rows` already
/// say all of it.
pub(super) fn with_unsaved(
    rows: &[LoopGroundItem],
    drops: &[Arc<LoopGroundItem>],
    lifted: &BTreeSet<[u8; 16]>,
) -> Option<Vec<LoopGroundItem>> {
    let cells: HashMap<[u8; 16], &[u8]> = drops
        .iter()
        .map(|drop| {
            (
                drop.item.item_instance_id,
                drop.item.ground.spatial_position.as_slice(),
            )
        })
        .filter(|(id, _)| !lifted.contains(id))
        .collect();
    let stays = |row: &&LoopGroundItem| {
        let id = &row.item.item_instance_id;
        !lifted.contains(id)
            && cells
                .get(id)
                .is_none_or(|cell| *cell == row.item.ground.spatial_position.as_slice())
    };
    let mut lying: HashSet<[u8; 16]> = rows
        .iter()
        .filter(stays)
        .map(|row| row.item.item_instance_id)
        .collect();
    if lying.len() == rows.len() && cells.keys().all(|id| lying.contains(id)) {
        return None;
    }
    let mut merged: Vec<_> = rows.iter().filter(stays).cloned().collect();
    let mut top = merged.iter().map(|item| item.stack_ordinal).max();
    for drop in drops {
        let id = drop.item.item_instance_id;
        if lifted.contains(&id) || !lying.insert(id) {
            continue;
        }
        let stack_ordinal = top.map_or(0, |top| top.saturating_add(1));
        top = Some(stack_ordinal);
        merged.push(LoopGroundItem {
            stack_ordinal,
            ..(**drop).clone()
        });
    }
    Some(merged)
}

impl LoopGroundOverlay {
    pub(super) fn belongs_to(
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
pub(in crate::gameplay_transport) struct GroundKept<'a>(&'a LoopGroundCache);

impl Drop for GroundKept<'_> {
    fn drop(&mut self) {
        self.0.kept.store(false, Ordering::Release);
    }
}

impl LoopGroundCache {
    pub(in crate::gameplay_transport) fn keep(&self) -> GroundKept<'_> {
        self.kept.store(true, Ordering::Release);
        GroundKept(self)
    }

    pub(in crate::gameplay_transport) fn is_kept(&self) -> bool {
        self.kept.load(Ordering::Acquire)
    }

    pub(super) fn has_uncertain_origins(&self) -> bool {
        self.state
            .lock()
            .is_ok_and(|state| !state.uncertain_origins.is_empty())
    }

    pub(super) fn begin_refresh(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.since_refresh = Some(Unsaved::default());
        }
    }

    /// Ends the refresh. Also whether no read that began later is the picture already.
    fn take_refresh(&self, epoch: u64) -> Option<(bool, Unsaved)> {
        let mut state = self.state.lock().ok()?;
        let since = state.since_refresh.take().unwrap_or_default();
        Some((state.last_epoch <= epoch, since))
    }

    /// Keep a refreshed picture, unless a later read came first. It is `current` when it is
    /// `complete` and nothing has changed since its read began.
    fn keep_refreshed(&self, epoch: u64, complete: bool, ground: &Arc<LoopGroundOverlay>) {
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

/// `ground` with other rows: the same hidden sources, and the portals of now.
async fn rebuilt(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    ground: &LoopGroundOverlay,
    index: &ItemDefinitionIndex,
    rows: Vec<LoopGroundItem>,
) -> Option<LoopGroundOverlay> {
    let base = ground.overlay.base();
    let mut built = LoopGroundOverlay::build_with_native(
        base.clone(),
        ground.overlay.runtime_scope(),
        index,
        ground.field_pin,
        rows,
        admission
            .active_generation
            .and_then(|generation| generation.native_gameplay()),
    );
    built.seal_reset_at = ground.seal_reset_at;
    built.drops_lost = ground.drops_lost;
    built.taken_sources.clone_from(&ground.taken_sources);
    let roots: Vec<_> = built
        .taken_sources
        .iter()
        .copied()
        .filter(|key| map_sources::is_top_level(base, *key))
        .collect();
    crate::map::overlay::pickup::rehide_taken_origins(&mut built.overlay, &roots).ok()?;
    append_portals(admission, &mut built, index).await;
    Some(built)
}

/// The Ground of this moment for a live poll, from memory. `None` while the background does not
/// keep it, or has not read it for this pin yet.
pub(in crate::gameplay_transport) async fn live_ground(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    base: &Arc<WorldBase>,
    index: &ItemDefinitionIndex,
) -> Option<Arc<LoopGroundOverlay>> {
    let cache = &admission.states.loop_ground;
    if !cache.is_kept() {
        return None;
    }
    let (scope, pin) = ground_pin(admission).await;
    let journal = admission.states.journal.get();
    let drops_lost = journal.map_or(0, |journal| journal.drops_lost());
    if let Some(current) = cache
        .cached()
        .1
        .filter(|current| current.drops_lost == drops_lost && current.belongs_to(scope, pin, base))
    {
        return Some(current);
    }
    let _one = cache.merging.lock().await;
    // The epoch is taken before the lists: a change that comes between them is only seen twice.
    let (epoch, read, from) = {
        let state = cache.state.lock().ok()?;
        let memory = state
            .memory
            .as_ref()
            .filter(|memory| memory.ground.belongs_to(scope, pin, base));
        if let Some(memory) = memory
            && memory.epoch == state.epoch
            && memory.drops_lost == drops_lost
        {
            return Some(Arc::clone(&memory.ground));
        }
        let last = state
            .last
            .as_ref()
            .filter(|last| last.belongs_to(scope, pin, base));
        (
            state.epoch,
            state.last_epoch,
            Arc::clone(memory.map(|memory| &memory.ground).or(last)?),
        )
    };
    let (drops, lifted) = journal.map_or_else(Default::default, |journal| {
        (journal.unsaved_drops(), journal.unsaved_pickups())
    });
    let ground = match with_unsaved(&from.rows, &drops, &lifted) {
        Some(rows) => Arc::new(rebuilt(admission, &from, index, rows).await?),
        None => from,
    };
    let mut state = cache.state.lock().ok()?;
    if let Some(since) = &mut state.since_refresh {
        since.note(&drops, &lifted);
    }
    // A command may have read the rows meanwhile: its picture is newer than this one.
    if state.current.is_none() && state.last_epoch == read {
        state.memory = Some(MemoryGround {
            epoch,
            drops_lost,
            ground: Arc::clone(&ground),
        });
    }
    Some(ground)
}

/// Take what the background has read. `epoch` is from before the read began.
pub(super) async fn install(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    index: &ItemDefinitionIndex,
    epoch: u64,
    complete: bool,
    built: LoopGroundOverlay,
) -> Option<Arc<LoopGroundOverlay>> {
    let cache = &admission.states.loop_ground;
    let _one = cache.merging.lock().await;
    let (newest, since) = cache.take_refresh(epoch)?;
    let drops: Vec<_> = since.drops.into_values().collect();
    let merged = if newest && cache.epoch() != Some(epoch) {
        with_unsaved(&built.rows, &drops, &since.lifted)
    } else {
        None
    };
    let ground = Arc::new(match merged {
        Some(rows) => rebuilt(admission, &built, index, rows).await?,
        None => built,
    });
    cache.keep_refreshed(epoch, complete, &ground);
    Some(ground)
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Keeps the stored Ground of this scope read for the live polls. Never ends.
    pub(in crate::gameplay_transport) async fn keep_ground_read(&self) {
        if self.bundle_map().is_none() {
            return std::future::pending().await;
        }
        let _kept = self.states.loop_ground.keep();
        tokio::select! {
            () = self.keep_ground_fresh() => {}
            () = self.keep_ground_resolved() => {}
        }
    }

    async fn keep_ground_fresh(&self) {
        let mut refused = 0_u32;
        loop {
            let began = Instant::now();
            if Box::pin(self.refresh_ground()).await.is_some() {
                refused = 0;
            } else {
                refused = refused.saturating_add(1);
                if refused == REPORT_AFTER {
                    crate::gameplay_transport::operator_event("event=ground_refresh_unavailable");
                }
            }
            tokio::time::sleep(began.elapsed().max(LOOK_EVERY)).await;
        }
    }

    /// Asks for the end of every write that has none yet, as each poll did for itself. It may
    /// need the write holder, so the reads beside it do not wait for it.
    async fn keep_ground_resolved(&self) {
        loop {
            if self.spell_lane.has_parked() {
                // A refusal leaves the attempt parked, and so to the next turn.
                drop(self.queued_spell_lane().await);
            }
            if self.states.loop_ground.has_uncertain_origins()
                && let Some(map) = self.bundle_map()
            {
                let (scope, _) = ground_pin(self).await;
                // A busy holder leaves the origin uncertain, and so to the next turn.
                let _ = Box::pin(map_pickup::reconcile_ground_origins(
                    self,
                    scope,
                    map.overlay.base().digest(),
                ))
                .await;
            }
            tokio::time::sleep(LOOK_EVERY).await;
        }
    }

    /// Reads the stored Ground if the picture is out of date. `None` when it could not be read:
    /// the picture stays as it is. While a spell commit or the write of an origin has no known
    /// end nothing is read: its owner resolves it first.
    pub(in crate::gameplay_transport) async fn refresh_ground(&self) -> Option<()> {
        let base = self.bundle_map()?.overlay.base();
        if self.spell_lane.has_parked() || self.states.loop_ground.has_uncertain_origins() {
            return None;
        }
        let index = {
            let runtime = self.runtime.lock().await;
            pinned_index(&runtime, self.active_generation)?
        };
        loop_ground_with_policy(self, base, Some(index), GroundRead::Refresh)
            .await
            .map(|_| ())
    }
}

#[cfg(test)]
#[path = "live_ground_tests.rs"]
mod tests;
