//! Core part of `gameplay_transport::monster_profile_cycle::native_callbacks::death_items`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::Digest;
use super::*;
use crate::durability::creature_source_items::W01DeathGroundCallback as Callback;
use crate::foundation::owner_timer::CatchUpPolicy;
use crate::foundation::owner_timer::FamilyPolicy;
use crate::foundation::owner_timer::OwnerClock;
use crate::foundation::owner_timer::OwnerTimerLane;
use crate::foundation::owner_timer::SemanticTimeMicros;
use crate::foundation::owner_timer::TimerFamily;
use crate::gameplay_transport::source_death::PreparedSourceDeathAction;
use crate::gameplay_transport::source_death::SourceDeathPreparation;
use std::sync::Arc;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeathItemsContent {
    #[serde(borrow)]
    pub events: Vec<(&'static str, &'static str)>,
    pub static_items: Vec<u16>,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static DEATH_ITEMS: std::sync::LazyLock<DeathItemsContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../../content/encounters/death-item-events.json"
    ))
    .expect("invalid encounters/death-item-events content")
});

#[test]
fn load_death_items_content() {
    assert!(!DEATH_ITEMS.events.is_empty());
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Family {
    Expiry,
}

impl TimerFamily for Family {
    fn registered_maximum(self) -> usize {
        512
    }
}

pub struct Now(u64);

impl OwnerClock for Now {
    fn now(&self) -> SemanticTimeMicros {
        SemanticTimeMicros::from_micros(self.0)
    }
}

#[derive(Debug)]
pub struct Pending {
    action: PreparedSourceDeathAction,
    pub callback: Arc<Callback>,
    known: bool,
    expiry: Option<Arc<Callback>>,
    published: bool,
}

#[derive(Debug, Default)]
pub struct NativeDeathItems {
    pending: Option<Pending>,
    timers: Option<OwnerTimerLane<Family, [u8; 32]>>,
    work: Vec<Arc<Callback>>,
}

impl NativeDeathItems {
    pub(super) fn next_due(&self) -> Option<u64> {
        self.timers.as_ref()?.earliest_due().map(|at| at.get())
    }
    pub(super) fn prepare(
        &mut self,
        runtime: &ChannelRuntimeV1,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
        action: &PreparedSourceDeathAction,
    ) -> Result<SourceDeathPreparation, ()> {
        if let Some(pending) = &self.pending {
            if pending.action == *action {
                return Ok(SourceDeathPreparation::Ready);
            }
            if !pending.published {
                return Err(());
            }
        }
        if !DEATH_ITEMS
            .events
            .contains(&(action.begin().definition_key(), action.event().name()))
        {
            return Ok(SourceDeathPreparation::Busy);
        }
        use crate::map::boot::BundleCollisionIndexExt;
        let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
            room.movement_cells().index()
        else {
            // A Channel keeps its map form, so these ground Items never have a tile here.
            return Ok(SourceDeathPreparation::Unported);
        };
        let at = runtime
            .read_actor_position(action.begin().actor())
            .map_err(|_| ())?
            .position();
        let tile = super::visual_position(at).ok_or(())?;
        let map = index.map();
        let stack = crate::map::view::compose_tile(&map.overlay, &map.facts, tile)
            .map_err(|_| ())?
            .ok_or(())?;
        // CURRENT durable down-items are read under the same SQL Item lock.
        // A static WorldObject with these IDs needs its own existing transform
        // owner; never silently turn it into a portable Ground Item. The object and
        // the tile of this death do not change, so the callback is passed and logged.
        if stack.entries.iter().any(|entry| {
            matches!(entry.source, crate::map::view::EntrySource::Base { .. })
                && DEATH_ITEMS
                    .static_items
                    .contains(&entry.facts.appearance_id)
        }) {
            return Ok(SourceDeathPreparation::Unported);
        }
        let callback = Callback::from_source_death(
            runtime,
            room,
            native,
            action.begin(),
            action.event(),
            action.now_us(),
        )
        .map_err(|_| ())?
        .ok_or(())?;
        self.work.try_reserve(1).map_err(|_| ())?;
        self.pending = Some(Pending {
            action: action.clone(),
            callback: Arc::new(callback),
            known: false,
            expiry: None,
            published: false,
        });
        Ok(SourceDeathPreparation::Ready)
    }
    pub fn callback(
        &self,
        action: &PreparedSourceDeathAction,
    ) -> Result<Option<Arc<Callback>>, ()> {
        let pending = self
            .pending
            .as_ref()
            .filter(|pending| pending.action == *action)
            .ok_or(())?;
        Ok((!pending.known).then(|| Arc::clone(&pending.callback)))
    }
    pub fn record(
        &mut self,
        action: &PreparedSourceDeathAction,
        expiry: Option<Callback>,
    ) -> Result<(), ()> {
        let pending = self
            .pending
            .as_mut()
            .filter(|pending| pending.action == *action)
            .ok_or(())?;
        if !pending.known {
            pending.known = true;
            pending.expiry = expiry.map(Arc::new);
        }
        Ok(())
    }
    pub(super) fn publish(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        action: &PreparedSourceDeathAction,
    ) -> Result<bool, ()> {
        let pending = self
            .pending
            .as_mut()
            .filter(|pending| pending.action == *action)
            .ok_or(())?;
        if !pending.known {
            return Ok(false);
        }
        if pending.published {
            return Ok(true);
        }
        if let Some(expiry) = &pending.expiry {
            if self.timers.is_none() {
                self.timers = Some(
                    OwnerTimerLane::for_generation(
                        runtime.binding().runtime_scope(),
                        runtime.binding().scope_generation(),
                        [(
                            Family::Expiry,
                            FamilyPolicy {
                                max_pending: 512,
                                catch_up: CatchUpPolicy::DeadlineState,
                            },
                        )],
                    )
                    .map_err(|_| ())?,
                );
            }
            let stamp = runtime.issue_owner_work().map_err(|_| ())?;
            self.timers
                .as_mut()
                .ok_or(())?
                .schedule(
                    runtime.owner_fence().map_err(|_| ())?,
                    stamp,
                    Family::Expiry,
                    expiry.identity(),
                    None,
                    SemanticTimeMicros::from_micros(expiry.due_us()),
                )
                .map_err(|_| ())?;
            self.work.push(Arc::clone(expiry));
        }
        pending.published = true;
        Ok(true)
    }
    pub fn due(&self, runtime: &ChannelRuntimeV1, cutoff: u64, now: u64) -> Option<Arc<Callback>> {
        self.work
            .iter()
            .filter(|callback| callback.current_for(runtime))
            .filter_map(|callback| {
                self.timers
                    .as_ref()?
                    .occurrence_due(Family::Expiry, callback.identity())
                    .filter(|due| due.get() <= cutoff && due.get() <= now)
                    .map(|due| (due, callback))
            })
            .min_by_key(|(due, _)| *due)
            .map(|(_, callback)| Arc::clone(callback))
    }
    pub(super) fn finish_expiry(
        &mut self,
        runtime: &ChannelRuntimeV1,
        callback: &Callback,
        now: u64,
    ) -> Result<(), ()> {
        if !callback.current_for(runtime) {
            return Err(());
        }
        let timers = self.timers.as_mut().ok_or(())?;
        let fired = timers.drain_due_matching(
            &Now(now),
            runtime.owner_fence().map_err(|_| ())?,
            |_| true,
            |_, key| key == callback.identity(),
        );
        if fired.len() != 1 {
            return Err(());
        }
        self.work
            .retain(|entry| entry.identity() != callback.identity());
        Ok(())
    }
}
