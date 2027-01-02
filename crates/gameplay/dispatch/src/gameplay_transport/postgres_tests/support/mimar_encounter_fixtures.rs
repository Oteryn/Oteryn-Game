use super::classic_quests_fixtures::travel;
use super::fixture::{Harness, debug};
use super::qengine_outfit_stories_fixtures::seed_quest_prerequisites;
use super::quest_world_callbacks_fixtures::{local, wire};
use super::questpc7_native_deaths_fixtures::{lethal_creature, prepare_native_hunter};
use super::questpc8_authored_programmes_fixtures::{object_target, step, use_target};
use super::shards_research_fixtures::enable_native_views;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::durability::item_loop_move::QuickLootInput;
use crate::foundation::{CommandId, CommandRef, CommandStatus, ExactActorRef, OwnerDamageCommand};
use crate::gameplay_transport::connection::UseCommand;
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::make_believe::{
    LEFT_CANNON, MIMAR, QUEST, RIGHT_CANNON, THALASSARA,
};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::quick_loot::{
    QuickLootAction, QuickLootItemResult, QuickLootRequest, decode_quick_loot_result,
};
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, UseDisposition, UseIntent, UseTarget, decode_use_result,
    encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::{
    COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, StepDisposition, decode_step_result,
    encode_step_intent,
};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

pub(super) const NAME: &str = "authored-make-believe-mimar-cannons";
pub(super) const START: Position = at(34144, 32675, -6);
const LOBBY: Position = at(33805, 32685, -15);
const SWITCH: Position = at(33810, 32690, -15);
const STAND: Position = at(33810, 32689, -15);
const LOWER_SOUTH: Position = at(33872, 32695, -15);
const ASCENT: Position = at(33872, 32696, -15);
const UPPER_SOUTH: Position = at(33871, 32695, -14);
const UPPER_NORTH: Position = at(33871, 32680, -14);
const LOWER_NORTH: Position = at(33871, 32683, -15);
const MINER: &str = "oteryn:creature.moonstone_miner";
const CRYSTAL: &str = "oteryn:item.tibia.i54267";
const SCRAPS: &str = "oteryn:item.tibia.i54640";

const fn at(x: u16, y: u16, floor: i8) -> Position {
    Position { x, y, floor }
}

pub(super) fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    super::qc_pinned_world::crop(
        native,
        START,
        &[LOBBY, LOWER_SOUTH, UPPER_SOUTH, LOWER_NORTH, UPPER_NORTH],
    )
}

/// Production content with only Mimar's scrap roll made certain, so the
/// difficulty gate is always exercised on the native kill.
pub(super) fn generation(
    world: crate::foundation::WorldId,
) -> TestResult<(
    crate::content::ContentActivationController,
    crate::content::NativeEntryContentPin,
)> {
    use sha2::{Digest, Sha256};
    let mut input =
        super::death_ml_loss_composed_fixtures::production_input_with_source("content-1", None)?;
    let section = input
        .loot_tables
        .as_mut()
        .ok_or("production loot section")?;
    let mut loot: serde_json::Value = serde_json::from_slice(&section.bytes)?;
    let identity = loot["creature_loot"]
        .as_array()
        .ok_or("creature loot")?
        .iter()
        .find(|row| row["creature"]["key"] == MIMAR)
        .ok_or("Mimar loot binding")?["loot"]
        .clone();
    let entry = loot["tables"]
        .as_array_mut()
        .ok_or("loot tables")?
        .iter_mut()
        .find(|table| table["identity"] == identity)
        .and_then(|table| table["entries"].as_array_mut())
        .and_then(|entries| {
            entries
                .iter_mut()
                .find(|entry| entry["item"]["key"] == SCRAPS)
        })
        .ok_or("Mimar scrap roll")?;
    entry["probability_ppm"] = 1_000_000.into();
    section.bytes = serde_json::to_vec(&loot)?;
    section.sha256 = Sha256::digest(&section.bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    crate::content::native_gameplay::test_support::try_activate_input(world, &input).map_err(debug)
}

async fn step_to(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    direction: StepDirection,
    destination: Position,
) -> TestResult {
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, direction).await?;
    let position = owner
        .runtime
        .lock()
        .await
        .read_actor_position(admitted.runtime_actor.ok_or("excavation entrant")?)
        .map_err(debug)?;
    assert_eq!(position.position(), local(destination));
    Ok(())
}

async fn creature(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    key: &str,
) -> TestResult<(ExactActorRef, EntityRef)> {
    let runtime = owner.runtime.lock().await;
    let seen = runtime.visible_entities();
    let record = seen
        .creatures
        .iter()
        .find(|entry| runtime.matches_live_creature_identity(entry.actor, key.as_bytes()))
        .ok_or_else(|| format!("live excavation actor {key}"))?;
    Ok((
        record.actor,
        EntityRef {
            identity: record.actor.placement_identity(),
            generation: record.generation,
        },
    ))
}

async fn loot_crystal(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    occurrence: u64,
) -> TestResult {
    use crate::content::{CollisionClass, LogicalCell};
    let (miner, _) = creature(owner, MINER).await?;
    let approach = {
        let runtime = owner.runtime.lock().await;
        let at = runtime
            .read_actor_position(miner)
            .map_err(debug)?
            .position();
        let cells = owner.movement_cells();
        let collision = |cell: crate::foundation::MovementLocalPosition| {
            cells.index().lookup(cells.scope(), LogicalCell {
                x: cell.x,
                y: cell.y,
                z: cell.floor.into(),
            })
        };
        assert_eq!(collision(at), Ok(CollisionClass::Walkable));
        [(0, -1), (-1, 0), (1, 0), (0, 1)]
            .into_iter()
            .map(|(dx, dy)| crate::foundation::MovementLocalPosition {
                x: at.x + dx,
                y: at.y + dy,
                ..at
            })
            .find(|&cell| {
                runtime.native_summon_cell_free(cell)
                    && matches!(collision(cell), Ok(CollisionClass::Walkable))
            })
            .ok_or("walkable Moonstone Miner approach")?
    };
    travel(
        owner,
        admitted,
        at(u16::try_from(approach.x)?, u16::try_from(approach.y)?, -14),
    )
    .await?;
    lethal_creature(owner, admitted, miner, 93_000 + occurrence, MINER).await?;
    let (crystal, corpse): (sqlx::types::Uuid, sqlx::types::Uuid) = sqlx::query_as(
        "SELECT item_instance_id, parent_item_instance_id FROM game_item_corpse_container_entries
         JOIN game_item_instances USING(item_instance_id)
         WHERE definition_production_key=$1 AND lifecycle=1",
    )
    .bind(CRYSTAL)
    .fetch_one(&h.pool)
    .await?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "miners loot fence")?
        .ok_or("miners loot fence")?;
    let (status, response) = owner
        .execute_quick_loot(
            *admitted,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: 94_000 + occurrence,
                item_fence: Some(fence.item_fence()),
            },
            QuickLootInput::Legacy(QuickLootRequest {
                action: QuickLootAction::Click,
                corpse: Some(*corpse.as_bytes()),
                category: None,
                recipient: None,
                recipient_id: None,
                fallback_to_main: false,
                filter_mode: None,
                filter_definition_ref: None,
            }),
        )
        .await
        .ok_or("native crystal loot response")?;
    assert_eq!(status, CommandStatus::Accepted);
    assert_eq!(
        decode_quick_loot_result(&response).map_err(debug)?.items,
        [QuickLootItemResult {
            item: *crystal.as_bytes(),
            accepted: true
        }]
    );
    Ok(())
}

fn crystal_intent(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    target: EntityRef,
) -> TestResult<UseIntent> {
    let crystal = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| index.definition_ref("Item", CRYSTAL, "definition-r1"))
        .ok_or("native Moonsilver Crystal")?;
    Ok(UseIntent {
        target: UseTarget::ItemByDefinition(crystal),
        use_with: Some(target),
        use_with_map_item: None,
        use_with_position: None,
    })
}

/// Drop a Crystal use while its durable commit waits, as the dispatcher timeout does.
async fn lose_timed_out_crystal(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    key: &str,
    from: Position,
) -> TestResult {
    travel(owner, admitted, from).await?;
    let (_, target) = creature(owner, key).await?;
    let intent = crystal_intent(owner, target)?;
    let loader = admitted.runtime_actor.ok_or("Mimar loader")?;
    let command = 96_000_u64;
    let session = admitted.game_session_id.as_bytes().to_vec();
    let mut held = h.pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:consume-transform:' || encode($1,'hex') || ':' || $2,0))")
        .bind(&session)
        .bind(command.to_string())
        .execute(&mut *held)
        .await?;
    let waiting = async {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        loop {
            let waiting: bool = sqlx::query_scalar(
                "WITH k AS (SELECT hashtextextended('oteryn:consume-transform:' || encode($1,'hex') || ':' || $2,0) AS key)
                 SELECT EXISTS (SELECT 1 FROM pg_locks, k
                   WHERE locktype='advisory' AND NOT granted AND objsubid=1
                     AND database=(SELECT oid FROM pg_database WHERE datname=current_database())
                     AND classid::bigint=((key >> 32) & 4294967295)
                     AND objid::bigint=(key & 4294967295))",
            )
            .bind(&session)
            .bind(command.to_string())
            .fetch_one(&h.pool)
            .await?;
            if waiting || std::time::Instant::now() > deadline {
                return Ok::<_, sqlx::Error>(waiting);
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    };
    let use_command = UseCommand {
        game_session_id: admitted.game_session_id,
        command_id: command,
        item_fence: admitted.item_fence,
    };
    let reached = tokio::select! {
        _ = owner.use_mimar_crystal(loader, use_command, &intent, None) => {
            return Err("the held receipt lock did not stop the Crystal commit".into());
        }
        reached = waiting => reached?,
    };
    assert!(reached, "the Crystal commit waits behind the held receipt lock");
    held.rollback().await?;
    Ok(())
}

/// Commit a Crystal durably without the cannon transition: its outcome is lost.
async fn commit_without_transition(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    target: EntityRef,
    command: u64,
    payload: &[u8],
) -> TestResult {
    use crate::durability::consume_transform::{ConsumeTransformFences, ConsumeTransformRequest};
    let unspent: Vec<sqlx::types::Uuid> = sqlx::query_scalar(
        "SELECT item_instance_id FROM game_item_instances WHERE definition_production_key=$1 AND lifecycle=1",
    )
    .bind(CRYSTAL)
    .fetch_all(&h.pool)
    .await?;
    let [source] = unspent.as_slice() else {
        return Err("exactly one unspent Moonsilver Crystal".into());
    };
    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native Mimar source")?;
    let permit = owner
        .optional_spell_lane_permit()
        .await
        .ok_or("Mimar spell lane")?;
    let result = owner
        .root
        .charge_mimar_cannon(
            ConsumeTransformFences {
                permit: &permit,
                recovery: owner.character,
                node: owner.holder,
                item: admitted.item_fence.ok_or("Mimar item fence")?,
            },
            ConsumeTransformRequest {
                command: CommandRef::new(
                    admitted.game_session_id,
                    CommandId::new(command).map_err(debug)?,
                ),
                source: *source.as_bytes(),
                target: None,
                intent: payload.to_vec(),
            },
            target,
            native,
            &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native)
                .for_admission(owner),
        )
        .await
        .map_err(debug)?
        .ok_or("durable Mimar charge")?;
    assert_eq!(result.disposition, UseDisposition::Committed);
    Ok(())
}

/// The Crystal is spent, its answer gets lost and the player does not repeat the use: the
/// Channel's own pass still loads the cannon, and a late repeat loads nothing more.
async fn lose_commit_answer(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    cannon: ExactActorRef,
    target: EntityRef,
    (health, command_id): (u64, u64),
) -> TestResult {
    let intent = crystal_intent(owner, target)?;
    let loader = admitted.runtime_actor.ok_or("Mimar loader")?;
    let use_command = || UseCommand {
        game_session_id: admitted.game_session_id,
        command_id,
        item_fence: admitted.item_fence,
    };
    let lost = crate::gameplay_transport::command_write::with_lost_use_ack(
        owner.use_mimar_crystal(loader, use_command(), &intent, None),
    )
    .await;
    assert!(lost.is_err(), "the answer of the durable write is lost");
    let charge = async || owner.runtime.lock().await.live_creature_health(cannon);
    assert_eq!(charge().await, Some(health - 10));
    // The connection of an unknown commit is closed first, and a pass that finds none yet leaves
    // the use to the next one.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        assert!(owner.reconcile_source_boss(None).await);
        if charge().await == Some(health) || std::time::Instant::now() > deadline {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(charge().await, Some(health), "the spent Crystal counts");
    assert!(owner.reconcile_source_boss(None).await);
    let repeated = owner
        .use_mimar_crystal(loader, use_command(), &intent, None)
        .await
        .map_err(|()| "repeated Crystal use")?
        .ok_or("repeated Crystal outcome")?;
    assert_eq!(repeated.disposition, UseDisposition::Committed);
    assert_eq!(charge().await, Some(health), "it counts once");
    Ok(())
}

async fn fill_cannon(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    key: &str,
    from: Position,
    lose_last: bool,
) -> TestResult {
    travel(owner, admitted, from).await?;
    let (actor, target) = creature(owner, key).await?;
    let payload = encode_item_use_intent(&crystal_intent(owner, target)?).map_err(debug)?;
    for expected in (10..=100).step_by(10) {
        let command = admitted.continuity.next_command_id;
        if !lose_last && expected == 50 {
            // The wire command below repeats this use and must not load the cannon again.
            lose_commit_answer(owner, admitted, actor, target, (expected, command)).await?;
        }
        if lose_last && expected == 100 {
            // The last Crystal is spent but its outcome was lost; the retry
            // must settle the charge from the durable receipt.
            commit_without_transition(owner, admitted, h, target, command, &payload).await?;
            assert_eq!(
                owner.runtime.lock().await.live_creature_health(actor),
                Some(90)
            );
        }
        let reply = wire(
            owner,
            admitted,
            command,
            COMMAND_TYPE_USE_INTENT,
            payload.clone(),
        )
        .await?;
        assert_eq!(
            decode_use_result(&reply).map_err(debug)?,
            UseDisposition::Committed
        );
        assert_eq!(
            owner.runtime.lock().await.live_creature_health(actor),
            Some(expected)
        );
    }
    Ok(())
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    super::fresh_session_fixtures::publish_open_world_policy(h).await?;
    enable_native_views(owner, admitted)?;
    prepare_native_hunter(owner, admitted).await?;
    let pin = owner
        .quest_catalogue
        .as_ref()
        .and_then(|cat| cat.definition_hash(QUEST))
        .ok_or("Mimar quest pin")?;
    seed_quest_prerequisites(h, owner, admitted, &[(THALASSARA.into(), 6)], 129).await?;
    super::qc_pinned_world::seed_unfinished_state(h, QUEST, &oteryn_world_bundle::npc::hex(&pin))
        .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    for y in [32674, 32673] {
        step_to(owner, admitted, StepDirection::North, at(START.x, y, START.floor)).await?;
    }
    step_to(owner, admitted, StepDirection::North, LOBBY).await?;
    travel(owner, admitted, STAND).await?;
    let target = object_target(
        owner,
        TilePos {
            x: SWITCH.x,
            y: SWITCH.y,
            floor: SWITCH.floor,
        },
        1,
    )?;
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        use_target(owner, admitted, command, &target).await?,
        UseDisposition::Committed
    );
    let (boss, _) = creature(owner, MIMAR).await?;
    let attacker = admitted.runtime_actor.ok_or("native Mimar challenger")?;
    let session = admitted.game_session_id;
    let protected = |runtime: &mut crate::foundation::ChannelRuntimeV1, command, now| -> TestResult {
        let before = runtime
            .live_creature_health(boss)
            .ok_or("Mimar health before the shot")?;
        let damage = runtime
            .borrow_exact_actor_commit_at(now)
            .commit_damage_for_bound_attacker(
                boss,
                attacker,
                CommandRef::new(session, CommandId::new(command).map_err(debug)?),
                1,
                OwnerDamageCommand {
                    target: MIMAR.as_bytes(),
                    occurrence: session.as_bytes(),
                    binding: b"mimar-native-cannon-test",
                    damage: i64::try_from(before)?,
                },
            );
        assert_eq!(
            damage.err(),
            Some(crate::foundation::CarrierError::PlanConflict)
        );
        assert_eq!(runtime.live_creature_health(boss), Some(before));
        Ok(())
    };
    let now = owner.owner_now().get() / 1_000;
    protected(&mut *owner.runtime.lock().await, 95_000, now)?;
    {
        use crate::content::{CollisionClass, LogicalCell};

        let map = owner.bundle_map().ok_or("Mimar arena map")?;
        let tile = TilePos { x: ASCENT.x, y: ASCENT.y, floor: ASCENT.floor };
        let key = crate::map::view::placement_key(tile, 1).ok_or("Mimar ascent placement")?;
        let ascent = owner.callback_content().iter()
            .find(|callback| callback.key.ends_with("/mimar-ascend"))
            .ok_or("published Mimar ascent")?;
        assert!(crate::gameplay_transport::quest_callbacks::matches(map, ascent, key));
        let movement = owner.movement_cells();
        assert_eq!(
            movement.index().lookup(movement.scope(), LogicalCell {
                x: i32::from(ASCENT.x), y: i32::from(ASCENT.y), z: -i32::from(ASCENT.floor),
            }),
            Ok(CollisionClass::Walkable),
            "the native holy portal can be stepped onto",
        );
    }
    travel(owner, admitted, LOWER_SOUTH).await?;
    let wall_clock = 1_800_000_000;
    let story_revision = || {
        sqlx::query_scalar::<_, String>(
            "SELECT committed_character_revision::text FROM game_character_quest_tracks WHERE track_key=$1",
        )
        .bind(THALASSARA)
        .fetch_one(&h.pool)
    };
    let fight_revision = story_revision().await?;
    let floor_timestamp = || {
        sqlx::query_scalar::<_, i64>(
            "SELECT value FROM game_character_quest_tracks WHERE track_key=$1",
        )
        .bind("oteryn:quest-progress/make-believe/mimar-floor-at")
        .fetch_one(&h.pool)
    };
    {
        let _clock = h.root.scoped_test_quest_clock(wall_clock)?;
        step_to(owner, admitted, StepDirection::South, UPPER_SOUTH).await?;
        travel(owner, admitted, UPPER_NORTH).await?;
        owner.clock_origin = owner.clock_origin.checked_sub(std::time::Duration::from_secs(2))
            .ok_or("floor step pacing")?;
        let command = admitted.continuity.next_command_id;
        let denied = wire(owner, admitted, command, COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            encode_step_intent(StepDirection::North)).await?;
        assert_eq!(decode_step_result(&denied).map_err(debug)?, StepDisposition::Blocked);
        assert_eq!(
            owner.runtime.lock().await.read_actor_position(attacker).map_err(debug)?.position(),
            local(UPPER_NORTH),
        );
        assert_eq!(floor_timestamp().await?, wall_clock);
    }
    for occurrence in 0..20 {
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(12))
            .ok_or("miner wave clock")?;
        owner.drain_quest_encounter_deadlines().await;
        loot_crystal(owner, admitted, h, occurrence)
            .await
            .map_err(|error| format!("Moonsilver Crystal {}: {error}", occurrence + 1))?;
    }
    travel(owner, admitted, UPPER_NORTH).await?;
    {
        let _clock = h.root.scoped_test_quest_clock(wall_clock + 30)?;
        step_to(owner, admitted, StepDirection::North, LOWER_NORTH).await?;
    }
    assert_eq!(floor_timestamp().await?, wall_clock + 30);
    assert_eq!(story_revision().await?, fight_revision);
    // A timed-out load leaves no state that blocks the next Crystal.
    lose_timed_out_crystal(owner, admitted, h, LEFT_CANNON, at(33865, 32689, -15)).await?;
    fill_cannon(owner, admitted, h, LEFT_CANNON, at(33865, 32689, -15), false).await?;
    let now = owner.owner_now().get() / 1_000;
    protected(&mut *owner.runtime.lock().await, 95_001, now)?;
    fill_cannon(owner, admitted, h, RIGHT_CANNON, at(33877, 32689, -15), true).await?;
    let (mined, unspent): (i64, i64) = sqlx::query_as(
        "SELECT count(*), count(*) FILTER (WHERE lifecycle=1)
           FROM game_item_instances WHERE definition_production_key=$1",
    )
    .bind(CRYSTAL)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!((mined, unspent), (20, 0));
    lethal_creature(owner, admitted, boss, 95_002, MIMAR).await?;
    let finished: i64 =
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
            .bind(THALASSARA)
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(finished, 7);
    // The open-world fight selects no difficulty: the scrap roll is frozen in
    // the settlement, but below difficulty five nothing is granted.
    let intent: Vec<u8> = sqlx::query_scalar("SELECT intent FROM game_boss_reward_deaths")
        .fetch_one(&h.pool)
        .await?;
    let intent: serde_json::Value = serde_json::from_slice(&intent)?;
    assert!(
        intent["boss"]
            .as_str()
            .is_some_and(|boss| boss.ends_with("mimar_haffar"))
    );
    assert!(
        intent["participants"]
            .as_array()
            .ok_or("Mimar reward chests")?
            .iter()
            .flat_map(|chest| chest["items"].as_array().into_iter().flatten())
            .any(|item| item["key"] == SCRAPS),
        "the certain scrap roll reached the settlement"
    );
    let granted: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_boss_reward_items WHERE definition_production_key=$1",
    )
    .bind(SCRAPS)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(granted, 0, "Mimar scraps require difficulty five");
    Ok(())
}
