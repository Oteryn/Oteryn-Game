//! Fandom Grimvale Quest/Spoiler, Get pardon for Domizian. The personal
//! investigation earns the pardon. Both Sanctum shortcuts must respect it.
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    fixture::{Harness, debug, id},
    m39_bone_journey_fixtures::carried,
    quest_world_callbacks_fixtures::{self as world, scenario::quest_npc_scenario},
    questpc7_ferumbras_fixtures::{use_at, value},
    questpc7_grimvale_story_fixtures as story,
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::SeamRooms;
use oteryn_gameplay_quests::quest::{
    reward_callbacks,
    world_callbacks::{Callback, Position},
};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::{sync::Arc, time::Instant};

#[test]
fn investigation_pardon_shortcuts_and_reward_reclaim() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "grimvale-pardon",
        256 << 20,
        || {
            let entry = world::callback("questpc7-grimvale-entry")?;
            quest_npc_scenario(
                entry.selector.position.ok_or("entry")?,
                None,
                true,
                9,
                |owner, a, h| Box::pin(play(owner, a, h)),
            )
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED grimvale-pardon duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

// Use the NPC harness for Premium and the same terrain and actor capacity
// as the shared investigation. No quest progress or rewards are prepared.
async fn story_world(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
) -> TestResult {
    let callback = world::callback("questpc7-grimvale-entry")?;
    let trigger = callback.selector.position.ok_or("Grimvale entry")?;
    let start = world::local(Position {
        x: trigger.x - 1,
        ..trigger
    });
    let map = world::world_with_objects(&callback, trigger, &story::objects()?, &[])?;
    let (_, activated) = super::death_ml_loss_composed_fixtures::production_generation_with_pin(
        a.world_id,
        "content-1",
    )?;
    let generation = owner.active_generation.ok_or("generation")?;
    assert_eq!(
        generation.identity().server_artifact_digest(),
        activated.identity().server_artifact_digest()
    );
    let cells = map
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = activated.frame_binding().digest();
    let room = activated
        .qualified_room()
        .bundle_view(
            cells.clone(),
            frame,
            map.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: start.x,
                y: start.y,
                floor: start.floor,
            },
        )
        .ok_or("Grimvale room")?;
    let pin = ChannelContentPin::from_activation(
        a.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        map.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        a.world_id,
        a.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        9,
        pin,
    )
    .map_err(debug)?;
    runtime.use_classic_creature_deaths().map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(a.game_session_id)
        .map_err(debug)?;
    let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    assert_eq!(Some(actor), a.runtime_actor);
    runtime
        .initialize_pinned_test_position(actor, start)
        .map_err(debug)?;
    owner.rooms = SeamRooms::owned(Arc::new(room), false);
    owner.movement_cells = Arc::new(cells).into();
    *owner.runtime.lock().await = runtime;
    Ok(())
}

async fn use_from(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    from: Position,
    row: &Callback,
    expected: UseDisposition,
) -> TestResult {
    let actor = a.runtime_actor.ok_or("actor")?;
    owner
        .runtime
        .lock()
        .await
        .place_admitted_respawn(actor, a.game_session_id, Some(world::local(from)), |_| true)
        .map_err(debug)?;
    let result = use_at(
        owner,
        a,
        row.selector.position.ok_or("position")?,
        row.selector.appearance.ok_or("appearance")?,
    )
    .await?;
    assert_eq!(result, expected, "{}", row.key);
    let destination = if expected == UseDisposition::Committed {
        row.teleport.ok_or("shortcut destination")?
    } else {
        from
    };
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        world::local(destination)
    );
    Ok(())
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    story_world(owner, a).await?;
    let contacts = reward_callbacks::load()?;
    let pardon = contacts
        .iter()
        .find(|c| c.key.ends_with("/questpc7-grimvale-domizian"))
        .ok_or("pardon")?;
    let stage = pardon.storage.first().ok_or("pardon stage")?;
    let routes = (1..=4)
        .map(|i| world::callback(&format!("questpc7-grimvale-ancient-feud-shortcut-{i}")))
        .collect::<TestResult<Vec<_>>>()?;
    for route in &routes {
        assert_eq!(route.quest, pardon.quest);
        let [gate] = route.storage.as_slice() else {
            return Err("expected one shortcut gate".into());
        };
        assert!(gate.read_only);
        assert_eq!(gate.track, stage.track);
        assert_eq!(gate.minimum, stage.set, "shortcut opens only at pardon");
    }
    // The return leg lands beside the outbound object and vice versa.
    let approach = |i: usize| routes[i ^ 1].teleport.ok_or("approach");
    use_from(owner, a, approach(0)?, &routes[0], UseDisposition::Rejected).await?;
    let entry = world::callback("questpc7-grimvale-entry")?
        .selector
        .position
        .ok_or("entry")?;
    owner
        .runtime
        .lock()
        .await
        .place_admitted_respawn(
            a.runtime_actor.ok_or("actor")?,
            a.game_session_id,
            Some(world::local(Position {
                x: entry.x - 1,
                ..entry
            })),
            |_| true,
        )
        .map_err(debug)?;
    Box::pin(story::exercise(owner, a, h)).await?;

    // The shared exercise retries a receipt. A new command must refuse a second grant.
    let reward = world::callback("questpc7-grimvale-ritual")?;
    let approach_ritual = world::callback("questpc7-grimvale-oskayaat_moon")?
        .teleport
        .ok_or("ritual approach")?;
    let finished = value(owner, a, &stage.track).await?;
    let activation = reward.activation.as_ref().ok_or("ritual activation")?;
    assert_eq!(activation.track, stage.track);
    assert!(
        finished > activation.maximum,
        "completed ritual must be inactive"
    );
    use_from(
        owner,
        a,
        approach_ritual,
        &reward,
        UseDisposition::NothingToUse,
    )
    .await?;
    assert_eq!(value(owner, a, &stage.track).await?, finished);
    assert_eq!(carried(h, 27565).await?, 1);
    for (i, route) in routes.iter().enumerate() {
        use_from(owner, a, approach(i)?, route, UseDisposition::Committed).await?;
        assert_eq!(value(owner, a, &stage.track).await?, finished);
    }
    Ok(())
}
