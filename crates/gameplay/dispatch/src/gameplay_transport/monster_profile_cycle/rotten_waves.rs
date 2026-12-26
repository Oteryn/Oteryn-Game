//! M26 current native think -> source wave -> native spawn/cleanup/AI registration.
use super::*;
use crate::foundation::MovementLocalPosition;
use crate::movement::monster_map::CurrentMonsterMap;

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::rotten_waves::WAVE_TEST_SEED;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::rotten_waves::supports;

#[cfg(test)]
pub(in crate::gameplay_transport) async fn with_wave_seed_for_test<T>(
    seed: [u8; 32],
    wave: impl std::future::Future<Output = T>,
) -> T {
    WAVE_TEST_SEED.scope(seed, wave).await
}

pub(super) fn has_boss(runtime: &ChannelRuntimeV1) -> bool {
    runtime.positioned_melee_census().is_ok_and(|rows| {
        rows.iter().any(|(actor, _, _)| {
            runtime
                .companion_snapshot(*actor)
                .is_ok_and(|row| supports(&row.state.policy.definition_key))
        })
    })
}

/// Warm all source candidates before the synchronous native owner consumes any result.
pub(super) async fn warm(runtime: &ChannelRuntimeV1, map: &mut CurrentMonsterMap<'_, '_>) {
    let Ok(rows) = runtime.positioned_melee_census() else {
        return;
    };
    for (actor, position, _) in rows {
        if !runtime
            .companion_snapshot(actor)
            .is_ok_and(|row| supports(&row.state.policy.definition_key))
        {
            continue;
        }
        let centre = position.position();
        let offset = if runtime.matches_live_creature_identity(actor, b"oteryn:creature.vemiath")
            || runtime.matches_live_creature_identity(actor, b"oteryn:creature.bakragore")
        {
            1
        } else {
            2
        };
        for dy in -offset..=offset {
            for dx in -offset..=offset {
                let (Some(x), Some(y)) = (centre.x.checked_add(dx), centre.y.checked_add(dy))
                else {
                    continue;
                };
                let _ = map
                    .read(
                        runtime,
                        MovementLocalPosition {
                            x,
                            y,
                            floor: centre.floor,
                        },
                    )
                    .await;
            }
        }
    }
}
