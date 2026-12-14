//! Observe the shared World phase on the existing normal-map supervision tick.
use super::*;
use crate::durability::world_event::creature_cycle::{HORSE_STATION, Observation, Projection};

pub(super) async fn observe(
    scheduler: &RaidScheduler<'_, '_, '_>,
    generation: ScopeOwnershipGeneration,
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
    match scheduler
        .root
        .poll_world_creature_cycle(scheduler.character, scheduler.node, HORSE_STATION, observed)
        .await
    {
        Ok(Some(projection)) => {
            if let Ok(mut runtime) = scheduler.runtime.try_lock()
                && runtime.binding().scope_generation() == generation
            {
                publish(scheduler, &mut runtime, projection);
            }
        }
        Ok(None) => {}
        Err(error) => eprintln!("event=world_creature_cycle_poll state=retry error={error}"),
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
