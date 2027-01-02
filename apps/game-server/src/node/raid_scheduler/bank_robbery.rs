//! Supervise normal-map projection of the committed World occurrence.
use super::watch::{Watch, reads_first};
use super::*;
use crate::durability::world_event::bank_robbery::{LoadedCities, Projection};
use oteryn_gameplay_world::bank_robbery::project;

pub(super) async fn observe(
    scheduler: &RaidScheduler<'_, '_, '_>,
    generation: ScopeOwnershipGeneration,
    sites: LoadedCities,
    watch: &mut Watch<Projection>,
) {
    let now = std::time::Instant::now();
    if !watch.holds(now, None) && due(scheduler, generation, sites, watch, now).await {
        let Some(projection) = poll(scheduler, generation, sites).await else {
            return;
        };
        watch.polled(projection);
    }
    // A robber that was killed keeps its identity, so this never places it again.
    if let Some(robbery) = watch.shown()
        && let Ok(mut runtime) = scheduler.runtime.try_lock()
        && let Err(error) = project(&mut runtime, scheduler.movement_cells, robbery)
    {
        emit(
            PROCESS,
            &Line::new(Level::Warn, "node", "bank_robbery_projection")
                .field("state", FieldValue::Token("retry"))
                .field("error", FieldValue::Owned(format!("{error:?}"))),
        );
    }
}

/// Whether the poll would write now, from a read without a lock.
async fn due(
    scheduler: &RaidScheduler<'_, '_, '_>,
    generation: ScopeOwnershipGeneration,
    sites: LoadedCities,
    watch: &mut Watch<Projection>,
    now: std::time::Instant,
) -> bool {
    if !reads_first() {
        return true;
    }
    let scope = crate::foundation::RuntimeScopeRefV1::channel(scheduler.world, scheduler.channel);
    let look = scheduler
        .root
        .look_at_bank_robbery(
            scheduler.character,
            scheduler.node,
            scope,
            generation,
            scheduler.reset_epoch,
            sites,
        )
        .await;
    watch.take(now, None, look)
}

/// The poll itself; `None` when it failed.
async fn poll(
    scheduler: &RaidScheduler<'_, '_, '_>,
    generation: ScopeOwnershipGeneration,
    sites: LoadedCities,
) -> Option<Option<Projection>> {
    let scope = crate::foundation::RuntimeScopeRefV1::channel(scheduler.world, scheduler.channel);
    match scheduler
        .root
        .poll_bank_robbery(
            scheduler.character,
            scheduler.node,
            scope,
            generation,
            scheduler.reset_epoch,
            sites,
        )
        .await
    {
        Ok(projection) => Some(projection),
        Err(error) => {
            emit(
                PROCESS,
                &Line::new(Level::Warn, "node", "bank_robbery_poll")
                    .field("state", FieldValue::Token("retry"))
                    .field("error", FieldValue::Owned(error.to_string())),
            );
            None
        }
    }
}
