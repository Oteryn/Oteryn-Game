//! Crystal 201189f8 movements_ice_teleport.lua overrides the map destination.
use super::{
    TestResult,
    source_map_walk_fixtures::{Place, tile, walk_premium},
};
use oteryn_protocol_oteryn::world_spatial::StepDirection;

#[test]
fn ice_flame_gates_the_map_teleport_on_machine_access() -> TestResult {
    walk_premium(
        "forgotten-ice",
        Place {
            from: tile(32245, 31028, -13),
            to: tile(32275, 31055, -12),
            start: tile(32247, 31029, -12),
        },
        |w| {
            Box::pin(async move {
                let start = tile(32247, 31029, -12);
                let access =
                    "oteryn:quest-progress/quest/u11_02/forgotten_knowledge/access_machine";
                assert_eq!(w.shows(tile(32247, 31030, -12), 1), Some(1959));
                w.step(StepDirection::South).await?;
                assert!(
                    w.is_at(tile(32248, 31030, -12)).await?,
                    "no access must return east of the flame"
                );
                assert_ne!(w.track(access).await?, Some(1));
                w.remember(&[(access, 1)]).await?;
                for _ in 0..2 {
                    w.stand(start).await?;
                    w.step(StepDirection::South).await?;
                    assert!(w.is_at(tile(32273, 31053, -13)).await?);
                    assert_eq!(w.track(access).await?, Some(1));
                }
                Ok(())
            })
        },
    )
}
