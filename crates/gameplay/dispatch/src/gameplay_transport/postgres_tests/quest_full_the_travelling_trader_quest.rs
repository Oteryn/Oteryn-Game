//! Fandom The Travelling Trader Quest/Spoiler, Crystal 201189f8.
//! Prepare Premium, carrying capacity, the external goods and money. Move between
//! towns at server save. Enter the Outlaw Camp store through the actual USE command.
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    fixture::{Harness, debug, id},
    l6_paradox_native_fixtures::at,
    m39_bone_journey_fixtures::carried,
    quest_world_callbacks_fixtures::{self as world, scenario::quest_npc_scenario},
    questpc7_ferumbras_fixtures::value,
    questpc8_trader::{prepare_item, say, teleport, trade_intent, visit},
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::{
    SeamRooms,
    connection::{FreshAdmissionAuthority, UseCommand},
    npc_trade_command::NpcTradeStep,
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_entities::rashid_schedule::{RASHID_DESTINATIONS, RASHID_NPC_KEY};
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Position};
use oteryn_protocol_oteryn::{
    npc_service::NpcTradeSide,
    world_object::{UseDisposition, decode_use_result, encode_use_intent},
};
use std::{sync::Arc, time::Instant};

#[path = "support/questpc8_trader/cargo.rs"]
mod cargo;

#[path = "support/questpc8_trader/bargain.rs"]
mod bargain;

#[derive(PartialEq)]
enum Journey {
    Ordinary,
    Cargo,
    Bargain,
}

#[test]
fn travelling_trader_retries_wrong_sword_prices() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "trader-bargain",
        256 << 20,
        || {
            quest_npc_scenario(schedule()[0], Some(100), true, 16, |owner, a, h| {
                Box::pin(play(owner, a, h, Journey::Bargain))
            })
        },
    )
}

#[test]
fn travelling_trader_refuses_transported_cheese() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "trader-cargo",
        256 << 20,
        || {
            quest_npc_scenario(schedule()[0], Some(100), true, 16, |owner, a, h| {
                Box::pin(play(owner, a, h, Journey::Cargo))
            })
        },
    )
}

const NAME: &str = "travelling_trader_door_journey";

#[test]
fn travelling_trader_door_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            quest_npc_scenario(schedule()[0], Some(100), true, 16, |owner, a, h| {
                Box::pin(play(owner, a, h, Journey::Ordinary))
            })
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn schedule() -> [Position; 7] {
    RASHID_DESTINATIONS.map(|day| {
        let p = day.placement;
        Position {
            x: p.x,
            y: p.y,
            floor: p.floor,
        }
    })
}

async fn install(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    door: &Callback,
    parcel: &Callback,
) -> TestResult {
    let keys = [
        RASHID_NPC_KEY,
        "oteryn:npc.willard",
        "oteryn:npc.snake_eye",
        "oteryn:npc.miraia",
        "oteryn:npc.briasol",
        "oteryn:npc.uzgod",
    ];
    let mut positions = [schedule()[0]; 6];
    for (place, key) in positions[1..].iter_mut().zip(&keys[1..]) {
        let row = super::npc_placement_fixtures::published(key)?.ok_or("trader NPC placement")?;
        let mut p: Position = serde_json::from_value(row["cell"].clone())?;
        p.floor = -p.floor;
        *place = p;
    }
    let source = door.selector.native.as_ref().ok_or("sealed door")?;
    // The B3 placement has no startup AID. Remove it only from the fixture's
    // tile builder input. Dispatch still loads the unmodified production rows.
    let mut tile = door.clone();
    tile.selector.action = None;
    let map = world::world_cells(
        &tile,
        source.position,
        source.appearance,
        source.ordinal,
        &[(
            parcel.selector.position.ok_or("box")?,
            parcel.selector.appearance.ok_or("box appearance")?,
        )],
        &[door.lever.ok_or("door pair")?[1]],
        None,
        &[schedule().as_slice(), &positions[1..], &[cargo::TEMPLE]].concat(),
    )?;
    let start = world::local(Position {
        x: positions[0].x - 1,
        ..positions[0]
    });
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
        .ok_or("trader room")?;
    let temple = world::local(cargo::TEMPLE);
    let pin = ChannelContentPin::from_activation(
        a.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        map.map_revision_digest(),
        (temple.x, temple.y, temple.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        a.world_id,
        a.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        64,
        pin,
    )
    .map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(a.game_session_id)
        .map_err(debug)?;
    let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    assert_eq!(Some(actor), a.runtime_actor);
    runtime
        .initialize_pinned_test_position(actor, start)
        .map_err(debug)?;
    let fence = owner
        .current_quest_fence(a.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("actor fence")?
        .item_fence();
    runtime
        .bind_attacker_lease(
            actor,
            a.game_session_id,
            crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                    .map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    owner.rooms = SeamRooms::owned(Arc::new(room), false);
    owner.movement_cells = Arc::new(cells).into();
    *owner.runtime.lock().await = runtime;
    super::qd_world_fixtures::select_talk_capabilities(owner, a, &[3])?;
    super::classic_quests_fixtures::install_positions(owner, a, keys, positions).await?;
    Ok(())
}

async fn use_object(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    row: &Callback,
) -> TestResult<UseDisposition> {
    // The world takes one use per 200 ms from an actor.
    tokio::time::sleep(std::time::Duration::from_millis(210)).await;
    let p = row.selector.position.ok_or("source cell")?;
    let target = super::questpc8_authored_programmes_fixtures::object_target(
        owner,
        TilePos {
            x: p.x,
            y: p.y,
            floor: p.floor,
        },
        u8::try_from(row.selector.ordinal.ok_or("ordinal")?)?,
    )?;
    let next = a.continuity.next_command_id;
    // Separate consecutive USE commands so a refusal proves the quest guard.
    owner.clock_origin -= std::time::Duration::from_secs(2);
    let bytes = world::wire(
        owner,
        a,
        next,
        2,
        encode_use_intent(&target).map_err(debug)?,
    )
    .await?;
    decode_use_result(&bytes).map_err(debug)
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
    journey: Journey,
) -> TestResult {
    let transport = journey == Journey::Cargo;
    let door = world::callback("outlaw-camp-door")?;
    let parcel = world::callback("authored-trader-package")?;
    let track = &parcel.storage[0].track;
    let mission = &door.storage[0].track;
    install(owner, a, &door, &parcel).await?;
    eprintln!("POSTGRES_DATABASE_STARTED {NAME}");
    for (n, (item, count)) in [(7397, 1), (5880, 3), (5929, 1), (3035, 20), (3364, 1)]
        .into_iter()
        .enumerate()
    {
        prepare_item(owner, a, item, count, 210 + u64::try_from(n)?).await?;
    }
    if transport {
        // Fandom Just in Time. The external Ice Delivery is complete before
        // starting Monday. Neither rejected Wednesday delivery can earn it.
        super::rottin_rewards_fixtures::seed_tracks(
            h,
            owner,
            a,
            &[(
                "oteryn:quest-progress/quest/u7_6/explorer_society/the_ice_delivery",
                8,
            )],
        )
        .await?;
        prepare_item(owner, a, 3035, 2, 219).await?;
    }
    let p = door.selector.position.ok_or("door tile")?;
    let outside = world::local(Position { x: p.x - 1, ..p });
    let mut rashid = None;
    for (day, (word, stage, item)) in [
        ("mission", 1, 7397),
        ("package", 5, 145),
        ("cheese", 7, 169),
        ("vase", 9, 227),
        ("sword", 11, 7385),
        ("goldfish", 12, 5929),
        ("mission", 13, 0),
    ]
    .into_iter()
    .enumerate()
    {
        // January 1970 starts on Thursday. Advance from Monday at the 10:00 CET save.
        let now = (4 + i64::try_from(day)?) * 86_400_000 + 9 * 3_600_000;
        owner
            .states
            .npc_conversations
            .test_rashid_utc_ms
            .store(now, std::sync::atomic::Ordering::Relaxed);
        owner
            .runtime
            .lock()
            .await
            .rotate_rashid_at(now)
            .map_err(debug)?;
        if day == 1 {
            let willard = visit(owner, a, "oteryn:npc.willard").await?;
            let mut next = a.continuity.next_command_id;
            say(owner, a, willard, &mut next, &["package for rashid"]).await?;
            assert_eq!(value(owner, a, track).await?, 2);
            teleport(owner, a, outside).await?;
            assert_ne!(
                use_object(owner, a, &door).await?,
                UseDisposition::Committed
            );
            assert_eq!(value(owner, a, track).await?, 2);
            let snake = visit(owner, a, "oteryn:npc.snake_eye").await?;
            let mut next = a.continuity.next_command_id;
            say(owner, a, snake, &mut next, &["package for rashid"]).await?;
            assert_eq!(value(owner, a, track).await?, 3);
            assert_eq!(value(owner, a, mission).await?, 3);
            teleport(owner, a, outside).await?;
            assert_eq!(
                use_object(owner, a, &door).await?,
                UseDisposition::Committed
            );
            assert_eq!(at(owner, a).await?, p);
            assert_eq!(
                use_object(owner, a, &parcel).await?,
                UseDisposition::Committed
            );
            assert_eq!(value(owner, a, track).await?, 4);
            assert_eq!(value(owner, a, mission).await?, 4);
            assert_ne!(
                use_object(owner, a, &parcel).await?,
                UseDisposition::Committed
            );
        }
        if journey == Journey::Bargain && day == 4 {
            bargain::retry(owner, a, h, track).await?;
        }
        let purchase: Option<(&str, &[&str])> = match day {
            2 => Some(("oteryn:npc.miraia", &["scarab cheese", "yes"])),
            3 => Some(("oteryn:npc.briasol", &["fine vase", "yes"])),
            4 => Some((
                "oteryn:npc.uzgod",
                &["crimson sword", "forge", "no", "no", "no", "yes"],
            )),
            _ => None,
        };
        if let Some((key, words)) = purchase {
            let npc = visit(owner, a, key).await?;
            let mut next = a.continuity.next_command_id;
            say(owner, a, npc, &mut next, words).await?;
            assert_eq!(value(owner, a, track).await?, stage - 1);
        }
        if transport && day == 2 {
            cargo::invalidate(owner, a, h, track).await?;
            assert_eq!(timely_awards(h).await?, 0);
        }
        let spoiled = if transport && day == 2 { 2 } else { 0 };
        let npc = visit(owner, a, RASHID_NPC_KEY).await?;
        rashid = Some(npc);
        if item != 0 {
            assert_eq!(carried(h, item).await?, 1 + spoiled);
        }
        let mut next = a.continuity.next_command_id;
        let words: &[&str] = if day == 0 {
            &["mission", "yes"]
        } else {
            &[word]
        };
        say(owner, a, npc, &mut next, words).await?;
        assert_eq!(value(owner, a, track).await?, stage);
        if item != 0 {
            assert_eq!(carried(h, item).await?, spoiled);
        }
        if day == 1 {
            assert_eq!(value(owner, a, mission).await?, 5);
        }
        if day == 2 {
            assert_eq!(carried(h, 3035).await?, 29);
            super::grizzly_npc_fixtures::wire::talk(owner, a, npc, &[(next - 1, "cheese")]).await?;
            assert_eq!(timely_awards(h).await?, i64::from(transport));
        }
    }
    assert_eq!(carried(h, 5880).await?, 0);
    let fees: Vec<i64> = sqlx::query_scalar(
        "SELECT fee_gold_units FROM game_quest_reward_fees ORDER BY fee_gold_units",
    )
    .fetch_all(&h.pool)
    .await?;
    if transport {
        assert_eq!(fees, [100, 100, 100, 250, 1000]);
    } else if journey == Journey::Bargain {
        assert_eq!(fees, [100, 250, 300, 300, 1000, 1000]);
    } else {
        assert_eq!(fees, [100, 250, 1000]);
    }
    let npc = rashid.ok_or("Sunday")?;
    let next = a.continuity.next_command_id;
    super::grizzly_npc_fixtures::wire::talk(owner, a, npc, &[(next - 1, "mission")]).await?;
    // A new request must be refused even after the wire replay returned its cached result.
    owner.refresh_quest_session(a.game_session_id, false).await;
    let next = a.continuity.next_command_id;
    super::grizzly_npc_fixtures::wire::talk_refused(
        owner,
        a,
        npc,
        &[(next, "hi"), (next + 1, "mission")],
    )
    .await?;
    assert_eq!(value(owner, a, track).await?, 13);
    let completed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts WHERE quest_key=$1 AND completes",
    )
    .bind(&parcel.quest)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(completed, 1);
    let awards: Vec<String> = sqlx::query_scalar(
        "SELECT achievement_key FROM game_account_achievements
         WHERE achievement_key IN ('oteryn:achievement/recognised_trader','oteryn:achievement/just_in_time') ORDER BY achievement_key",
    )
    .fetch_all(&h.pool)
    .await?;
    if transport {
        assert_eq!(
            awards,
            [
                "oteryn:achievement/just_in_time",
                "oteryn:achievement/recognised_trader"
            ]
        );
    } else {
        assert_eq!(awards, ["oteryn:achievement/recognised_trader"]);
    }
    let mut next = a.continuity.next_command_id;
    say(owner, a, npc, &mut next, &["trade"]).await?;
    let intent = trade_intent(
        owner,
        npc,
        RASHID_NPC_KEY,
        "oteryn:item.tibia.i3364",
        NpcTradeSide::Sell,
    )
    .await?;
    assert_eq!(intent.expected_unit_price, 30000);
    let fence = owner
        .current_quest_fence(a.game_session_id)
        .await
        .map_err(|()| "trade fence")?
        .ok_or("trade fence")?;
    let command = UseCommand {
        game_session_id: a.game_session_id,
        command_id: 3_000_000,
        item_fence: Some(fence.item_fence()),
    };
    assert!(matches!(
        owner
            .npc_trade(a.runtime_actor.ok_or("actor")?, command, intent)
            .await,
        NpcTradeStep::Traded
    ));
    assert_eq!(carried(h, 3364).await?, 0);
    assert_eq!(
        carried(h, 3031).await? + 100 * carried(h, 3035).await? + 10000 * carried(h, 3043).await?,
        31650
    );
    Ok(())
}

async fn timely_awards(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/just_in_time'")
        .fetch_one(&h.pool).await?)
}
