//! A step onto a tile without anything to meet asks the database nothing, so it is answered while
//! another owner has the write connection. A step onto a listed tile still asks the store.
use super::TestResult;
use super::fixture::{Harness, debug};
use super::two_player_world_fixtures::{STEP_FIELD, run_two_players_with_reads};
use crate::durability::observe_passes;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::{AdmittedSession, FreshAdmissionAuthority};
use crate::map::overlay::TilePos;
use oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::step_ground::StepGround;
use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};
use std::time::Duration;

const FREE: TilePos = TilePos {
    x: 8,
    y: 0,
    floor: -7,
};
/// A step that waited for the write connection would take longer.
const AT_ONCE: Duration = Duration::from_millis(500);
/// Longer than one step of these players takes.
const PACE: Duration = Duration::from_secs(2);

#[test]
fn an_ordinary_step_and_a_view_refresh_ask_the_database_nothing_postgres() -> TestResult {
    run_two_players_with_reads(STEP_FIELD, 1, exercise)
}

/// What the store holds for the owner, as the one-second proof of a Channel reads it.
async fn prove(owner: &ComposedFreshAdmission<'_, '_, '_>) -> TestResult {
    let (scope, generation) = {
        let runtime = owner.runtime.lock().await;
        let binding = runtime.binding();
        (binding.runtime_scope(), binding.scope_generation())
    };
    if owner.prove_owner(scope, generation).await.map_err(debug)? {
        return Err("the scope has another owner".into());
    }
    owner
        .refresh_timer_facts(scope.world_id())
        .await
        .map_err(debug)?;
    Ok(())
}

async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    [player, _]: [AdmittedSession; 2],
) -> TestResult {
    let actor = player.runtime_actor.ok_or("actor")?;
    let session = player.game_session_id;
    let step = async |direction| {
        tokio::time::sleep(PACE).await;
        let (step, passes) = observe_passes(tokio::time::timeout(
            AT_ONCE,
            owner.ordinary_paced_step(actor, session, direction, None, None),
        ))
        .await;
        (step.map(|(step, _)| step.disposition), passes)
    };
    let ground = &owner.states.loop_ground;
    // A World names its field policy before play. Without one every step asks for it again.
    let world = owner.runtime.lock().await.binding().runtime_scope();
    super::full_world_support::publish_pvp_field_policy(harness, world).await?;
    // A Channel proves its owner before it plays; the copies fill at the next read.
    prove(owner).await?;
    let _ = owner.states.owner_copies.note(session);
    prove(owner).await?;

    // The first step of a Channel reads the casks retired before its start, once. The steps
    // measured below come after it.
    // The other player stands on the start tile, so every measured step stays east of it.
    for direction in [
        StepDirection::East,
        StepDirection::East,
        StepDirection::West,
    ] {
        tokio::time::sleep(PACE).await;
        let (step, _) = owner
            .ordinary_paced_step(actor, session, direction, None, None)
            .await;
        assert_eq!(step.disposition, StepDisposition::Moved, "{direction:?}");
    }

    owner
        .movement()
        .refresh_step_ground()
        .await
        .ok_or("the list of the cells to ask")?;
    prove(owner).await?;
    let held =
        crate::gameplay_transport::fixture_checkout(owner.root.checkout_ready()).map_err(debug)?;
    for direction in [StepDirection::East, StepDirection::West] {
        let (step, passes) = step(direction).await;
        assert_eq!(step?, StepDisposition::Moved, "{direction:?}");
        assert_eq!(passes, 0, "a step onto an empty tile asks nothing");
    }
    let (_, passes) = observe_passes(tokio::time::timeout(
        AT_ONCE,
        owner.observe_current_actor_movement_effects(actor, session, 0),
    ))
    .await;
    assert_eq!(passes, 0, "no effect, so nothing is proven");

    // An item that no step meets keeps the list. Anything else ends it until the next read.
    ground.invalidate_items();
    let (kept, passes) = step(StepDirection::East).await;
    assert_eq!((kept?, passes), (StepDisposition::Moved, 0));
    ground.invalidate();
    // This World requires no field capability, so no player field can lie on a tile and the step
    // needs no list. The `field_runes` cases cover a World with fields.
    let (unlisted, passes) = step(StepDirection::West).await;
    assert_eq!((unlisted?, passes), (StepDisposition::Moved, 0));
    drop(held);
    // The steps above took longer than the proof of the owner lasts.
    prove(owner).await?;

    // The next tile to the east is on the list: the step reads it, and with nothing there it commits.
    let (scope, pin, base) = {
        let runtime = owner.runtime.lock().await;
        let pin = runtime.content_pin();
        (
            runtime.binding().runtime_scope(),
            (
                pin.server_artifact_digest(),
                pin.frame_binding_digest(),
                runtime.binding().scope_generation().get(),
            ),
            owner
                .bundle_map()
                .ok_or("bundle map")?
                .overlay
                .base()
                .digest(),
        )
    };
    ground.keep_step_ground(StepGround {
        scope,
        pin,
        base,
        epoch: ground.hazard_epoch().ok_or("epoch")?,
        cells: [(
            FREE.x.into(),
            FREE.y.into(),
            i16::from(FREE.floor).saturating_abs(),
        )]
        .into_iter()
        .collect(),
    });
    { let runtime = owner.runtime.lock().await; eprintln!("DIAG step {} epoch={:?} list={} at={:?} free={FREE:?}", "before", ground.hazard_epoch(), owner.movement().step_ground_now(&runtime).is_some(), runtime.read_actor_position(actor)); }
    let (listed, passes) = step(StepDirection::East).await;
    { let runtime = owner.runtime.lock().await; eprintln!("DIAG step {} epoch={:?} list={} at={:?} free={FREE:?}", "after", ground.hazard_epoch(), owner.movement().step_ground_now(&runtime).is_some(), runtime.read_actor_position(actor)); }
    eprintln!("DIAG step passes={passes} {listed:?}");
    assert_eq!(listed?, StepDisposition::Moved);
    assert!(passes > 0, "a listed tile is read from the store");
    Ok(())
}
