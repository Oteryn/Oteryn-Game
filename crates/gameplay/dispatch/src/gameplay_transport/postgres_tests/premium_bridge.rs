//! Crystal 201189f8 startup/tables/item.lua:3378-3384 and rookgaard/premium_bridge.lua.
//! Continue into the existing Goblin Temple journey from the public bank.
use super::{
    TestResult,
    classic_quest_native_fixtures::{expect_step, p, reward, walk_to},
    fixture::{debug, id},
    full_world_support::{FreshAdmissionAuthority, SelectedCapabilities},
    quest_journey_document_fixtures::{Action, load},
    source_map_walk_fixtures::{Place, Walk, tile, walk, walk_premium},
};
use crate::foundation::{GameSessionId, MovementLocalPosition};
use oteryn_protocol_oteryn::{
    world_object::UseDisposition,
    world_spatial::{
        CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1,
        StepDirection::{North, South, West},
        StepDisposition,
    },
};

const BANK: Place = Place {
    from: tile(31960, 32184, -13),
    to: tile(32068, 32242, -7),
    start: tile(32066, 32192, -7),
};

#[test]
fn premium_bridge_both_lanes_return_free_players_on_repeat() -> TestResult {
    walk("premium_bridge_return", BANK, |w| {
        Box::pin(async move {
            for (visits, south) in [false, true, false].into_iter().enumerate() {
                if south {
                    w.step(South).await?;
                }
                for step in 0..3 {
                    if visits == 2 && step == 2 {
                        // A second player on the landing must not open the bridge.
                        let mut runtime = w.owner.runtime.lock().await;
                        let session = GameSessionId::decode(&id(87)).map_err(debug)?;
                        let slot = runtime.reserve_fresh_session(session).map_err(debug)?;
                        let other = runtime.commit_fresh_session(slot).map_err(debug)?;
                        runtime
                            .initialize_pinned_test_position(
                                other,
                                MovementLocalPosition {
                                    x: i32::from(BANK.start.x),
                                    y: i32::from(BANK.start.y),
                                    floor: -i16::from(BANK.start.floor),
                                },
                            )
                            .map_err(debug)?;
                    }
                    w.step(West).await?;
                }
                assert!(w.is_at(BANK.start).await?, "back on the public bank");
                let effects = w.owner.observe_movement_effects(0);
                assert_eq!(
                    effects
                        .iter()
                        .filter(|(_, pos, effect)| *pos == BANK.start && *effect == 13)
                        .count(),
                    visits + 1,
                );
            }
            eprintln!("POSTGRES_CASE_COMPLETED premium_bridge_return");
            Ok(())
        })
    })
}

#[test]
fn premium_bridge_to_goblin_temple() -> TestResult {
    walk_premium("premium_bridge_to_goblin_temple", BANK, |w| {
        Box::pin(approach(w))
    })
}

async fn approach(w: &mut Walk<'_, '_, '_, '_>) -> TestResult {
    for _ in 0..3 {
        w.step(West).await?;
    }
    assert!(w.is_at(tile(32063, 32192, -7)).await?);
    w.step(South).await?;
    assert!(w.is_at(tile(32063, 32193, -7)).await?);
    w.step(West).await?;
    w.admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        w.owner.offered_capabilities(),
        &[
            4,
            6,
            11,
            CAPABILITY_PACED_MOVEMENT_V1,
            15,
            18,
            CAPABILITY_DIAGONAL_MOVEMENT_V1,
        ],
    )
    .ok_or("walking capabilities")?;
    // Fandom Goblin Temple Quest/Spoiler, the Premium troll cave shovel hole.
    let hole = tile(32002, 32212, -7);
    let shovel = "oteryn:item.tibia.i3457";
    let rope = "oteryn:item.tibia.i3003";
    w.give(shovel, BANK.start).await?;
    w.give(rope, BANK.start).await?;
    walk_to(w.owner, w.admitted, p(hole.x + 1, hole.y, 7), 0).await?;
    assert_eq!(
        w.use_tool(shovel, hole, 0).await?,
        UseDisposition::Committed
    );
    expect_step(w.owner, w.admitted, West, StepDisposition::Moved).await?;
    assert!(w.is_at(tile(hole.x, hole.y, -8)).await?);
    // The troll cave ends below the next tunnel. Climb through the rope spot.
    let spot = tile(32000, 32208, -10);
    walk_to(w.owner, w.admitted, p(spot.x, spot.y, 10), 0).await?;
    assert_eq!(w.use_tool(rope, spot, 0).await?, UseDisposition::Committed);
    assert!(w.is_at(tile(spot.x, spot.y + 1, -9)).await?);
    let journey = load("goblin_temple_quest")?;
    walk_to(w.owner, w.admitted, journey.start, 0).await?;
    for step in journey.steps {
        match step.action {
            Action::Step(North, expected) => {
                expect_step(w.owner, w.admitted, North, expected).await?
            }
            Action::Walk(target, reach) => {
                walk_to(w.owner, w.admitted, target, reach).await?;
            }
            Action::Claim(target, ordinal) => reward(w.owner, w.admitted, target, ordinal).await?,
            _ => return Err("unexpected Goblin Temple action".into()),
        }
    }
    eprintln!("POSTGRES_CASE_COMPLETED premium_bridge_to_goblin_temple");
    Ok(())
}
