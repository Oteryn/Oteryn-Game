//! Fandom's Opening the gates of hell, Crystal 201189f8 mazarius.lua:86-108.
//! Prepare a Premium character at the entrance and supply purchased essences only.
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    classic_quests_fixtures::{install_positions, talk, talk_expecting},
    fixture::{Harness, debug},
    qengine_outfit_stories_fixtures::{quantity, select_outfit_capabilities},
    quest_world_callbacks_fixtures::{callback, input_item, local, scenario::quest_npc_scenario},
    questpc8_authored_programmes_fixtures::step,
};
use oteryn_gameplay_quests::quest::{
    reward_callbacks,
    world_callbacks::{Offering, Position},
};
use oteryn_protocol_oteryn::{
    npc_service::NpcIntentDisposition::Rejected, world_spatial::StepDirection,
};
use std::time::Instant;

const NAME: &str = "ferumbras_ascension_opening_slice";

#[test]
fn ferumbras_ascension_opening_slice() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            let gate = callback("authored-ferumbras-entrance")?;
            assert_eq!(gate.minimum_level, Some(150));
            let approach = gate.failure_teleport.ok_or("approach")?;
            // The scenario starts one tile west of its trigger.
            quest_npc_scenario(
                Position {
                    x: approach.x + 1,
                    ..approach
                },
                gate.minimum_level,
                true,
                16,
                |owner, a, h| Box::pin(play(owner, a, h)),
            )
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let gate = callback("authored-ferumbras-entrance")?;
    let start = gate.failure_teleport.ok_or("approach")?;
    let rows = reward_callbacks::load()?;
    let row = |suffix: &str| {
        rows.iter()
            .find(|r| r.key == format!("oteryn:quest-reward/ferumbras-mazarius/{suffix}"))
            .ok_or("Mazarius callback")
    };
    let trade = row("exchange")?;
    assert_eq!(trade.quest, gate.quest);
    let [cost] = trade.take.as_slice() else {
        return Err("essence stack".into());
    };
    let rod = trade.give.as_ref().ok_or("rod")?;
    assert_eq!(
        (cost.item.as_str(), cost.count),
        ("oteryn:item.tibia.i6499", 30)
    );
    assert_eq!(
        (rod.item.as_str(), rod.count),
        ("oteryn:item.tibia.i22182", 1)
    );
    let [access] = trade.storage.as_slice() else {
        return Err("gate access".into());
    };
    let progress = || async {
        sqlx::query_scalar::<_, i64>(
            "SELECT value FROM game_character_quest_tracks WHERE quest_key=$1 AND track_key=$2",
        )
        .bind(&trade.quest)
        .bind(&access.track)
        .fetch_optional(&h.pool)
        .await
    };
    let placement = super::npc_placement_fixtures::published_on(
        &trade.npc,
        Some(start.floor.unsigned_abs().into()),
    )?
    .ok_or("Mazarius")?;
    let mut pos: Position = serde_json::from_value(placement["cell"].clone())?;
    pos.floor = -pos.floor;
    let portal = gate.selector.position.ok_or("gate tile")?;
    let dungeon = gate.teleport.ok_or("dungeon")?;
    let back = callback("authored-ferumbras-return")?;
    let exit = back.selector.position.ok_or("return tile")?;
    let bend = Position {
        x: exit.x,
        ..dungeon
    };
    let world = super::quest_world_callbacks_fixtures::world_with_cells(
        &gate,
        start,
        &[portal, dungeon, bend, exit, pos],
    )?;
    owner.movement_cells = std::sync::Arc::new(
        world
            .movement_cells(owner.movement_cells())
            .map_err(debug)?,
    )
    .into();
    let [npc] = install_positions(owner, a, [&trade.npc], [pos]).await?;
    select_outfit_capabilities(owner, a)?;
    assert!(!talk(owner, a, npc, 601, "hi").await?.is_empty());
    for (id, text, key) in [
        (602, "short", "short"),
        (603, "yes", "mission"),
        (604, "demonic essence", "essence"),
    ] {
        let request = row(key)?;
        assert_eq!(request.minimum_level, gate.minimum_level);
        assert!(request.requires_premium);
        assert_eq!(talk(owner, a, npc, id, text).await?, request.reply);
        assert_eq!(
            owner
                .states
                .npc_conversations
                .fixture_quest_topic(a.game_session_id)?,
            request.next_topic
        );
    }
    assert_eq!(
        talk_expecting(owner, a, npc, 605, "yes", Rejected).await?,
        trade.failure_reply
    );
    assert_eq!(
        owner
            .states
            .npc_conversations
            .fixture_quest_topic(a.game_session_id)?,
        0
    );
    assert_eq!(progress().await?.unwrap_or_default(), 0);
    assert_eq!(quantity(h, &rod.item).await?, 0);
    let fence = owner
        .current_quest_fence(a.game_session_id)
        .await
        .map_err(|_| "fence")?
        .ok_or("fence")?;
    input_item(
        owner,
        fence.item_fence(),
        &Offering {
            position: start,
            item: cost.item.clone(),
            count: cost.count,
        },
        80,
        true,
    )
    .await?;
    assert_eq!(quantity(h, &cost.item).await?, 30);
    assert_eq!(
        talk(owner, a, npc, 606, "demonic essence").await?,
        row("essence")?.reply
    );
    assert_eq!(talk(owner, a, npc, 607, "yes").await?, trade.reply);
    assert_eq!(progress().await?, Some(1));
    assert_eq!(quantity(h, &cost.item).await?, 0);
    assert_eq!(quantity(h, &rod.item).await?, 1);
    assert_eq!(
        talk_expecting(owner, a, npc, 608, "demonic essence", Rejected).await?,
        row("essence")?.failure_reply
    );
    assert_eq!(quantity(h, &rod.item).await?, 1);
    assert_eq!(progress().await?, Some(1));
    assert_eq!(start.x, portal.x);
    for _ in 0..start.y.checked_sub(portal.y).ok_or("north gate")? {
        let command = a.continuity.next_command_id;
        step(owner, a, command, StepDirection::North).await?;
    }
    let actual = owner
        .runtime
        .lock()
        .await
        .read_actor_position(a.runtime_actor.ok_or("actor")?)
        .map_err(debug)?
        .position();
    assert_eq!(actual, local(dungeon));
    // With no pieces the return portal must send us back to the original room.
    for _ in exit.x..dungeon.x {
        let command = a.continuity.next_command_id;
        step(owner, a, command, StepDirection::West).await?;
    }
    for _ in exit.y..dungeon.y {
        let command = a.continuity.next_command_id;
        step(owner, a, command, StepDirection::North).await?;
    }
    let returned = owner
        .runtime
        .lock()
        .await
        .read_actor_position(a.runtime_actor.ok_or("actor")?)
        .map_err(debug)?
        .position();
    assert_eq!(returned, local(start));
    assert_ne!(Some(start), back.teleport);
    Ok(())
}
