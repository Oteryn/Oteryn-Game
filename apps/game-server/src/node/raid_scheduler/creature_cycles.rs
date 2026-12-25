//! Observe the shared World phase on the existing normal-map supervision tick.
use super::watch::{Watch, reads_first};
use super::*;
use crate::durability::world_event::creature_cycle::{HORSE_STATION, Observation, Projection};

pub(super) async fn observe(
    scheduler: &RaidScheduler<'_, '_, '_>,
    generation: ScopeOwnershipGeneration,
    watch: &mut Watch<Projection>,
) {
    let scope = crate::foundation::RuntimeScopeRefV1::channel(scheduler.world, scheduler.channel);
    let qualifying_return = {
        let Ok(mut runtime) = scheduler.runtime.try_lock() else {
            return;
        };
        if runtime.owner_fence().is_err() || runtime.binding().scope_generation() != generation {
            return;
        }
        if scheduler.reset_epoch == 0 {
            // Initial boot can realize the donor startup herds before the first
            // committed server save. Paid services require a committed World.
            publish(
                scheduler,
                &mut runtime,
                Projection {
                    cycle_generation: 0,
                    wave: None,
                },
            );
            return;
        }
        runtime
            .creature_cycle(HORSE_STATION.key)
            .filter(|cursor| cursor.qualifying_return)
            .map(|cursor| cursor.generation)
    };
    let observed = Observation {
        scope,
        generation,
        reset_epoch: scheduler.reset_epoch,
        qualifying_return,
    };
    let now = std::time::Instant::now();
    let due = if watch.holds(now, qualifying_return) {
        false
    } else if reads_first() {
        let look = scheduler
            .root
            .look_at_world_creature_cycle(
                scheduler.character,
                scheduler.node,
                HORSE_STATION,
                observed,
            )
            .await;
        watch.take(now, qualifying_return, look)
    } else {
        true
    };
    if due {
        match scheduler
            .root
            .poll_world_creature_cycle(scheduler.character, scheduler.node, HORSE_STATION, observed)
            .await
        {
            Ok(projection) => watch.polled(projection),
            Err(error) => {
                eprintln!("event=world_creature_cycle_poll state=retry error={error}");
                return;
            }
        }
    }
    // Every tick, because a blocked position is tried again while its wave is current.
    if let Some(projection) = watch.shown()
        && let Ok(mut runtime) = scheduler.runtime.try_lock()
        && runtime.binding().scope_generation() == generation
    {
        publish(scheduler, &mut runtime, projection);
    }
}

fn publish(
    scheduler: &RaidScheduler<'_, '_, '_>,
    runtime: &mut ChannelRuntimeV1,
    projection: Projection,
) {
    if let Err(error) = oteryn_gameplay_world::creature_cycle::project(
        runtime,
        scheduler.movement_cells,
        HORSE_STATION,
        projection,
    ) {
        eprintln!("event=world_creature_cycle_projection state=retry error={error:?}");
    }
}
