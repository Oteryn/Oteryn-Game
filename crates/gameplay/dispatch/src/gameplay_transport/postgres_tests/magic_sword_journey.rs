//! Mintwallin's two Demon chambers and the canonical once-only vault claims.
use super::annihilator_combat::{command, prepare_supplies};
use super::annihilator_route_fixtures::{step, use_target};
use super::fixture::{Harness, debug, id, run};
use super::quest_world_callbacks_fixtures::wire;
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::gameplay_transport::last_position::AdmissionPosition;
use crate::gameplay_transport::quest_log::{QuestLogLines, QuestLogObservation};
use crate::map::overlay::TilePos;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state,
    log::{QuestLogContent, loader::load_embedded_quest_log},
    reward_callbacks::{self, RewardCallback},
};
use oteryn_protocol_oteryn::attack::{
    CAPABILITY_ATTACK_V1, COMMAND_TYPE_ATTACK_TARGET_INTENT, COMMAND_TYPE_FIGHT_MODES_INTENT,
    FightMode, FightModes, encode_attack_target_intent, encode_fight_modes_intent,
};
use oteryn_protocol_oteryn::quest_log::{
    CAPABILITY_QUEST_LOG_V1, COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestLogView,
    decode_quest_log, encode_quest_log_query,
};
use oteryn_protocol_oteryn::world_object::{CAPABILITY_WORLD_INTERACTION_V1, UseDisposition};
use oteryn_protocol_oteryn::world_spatial::StepDirection::{self, East, North, South, West};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::{collections::BTreeSet, sync::Arc, time::Duration};

const QUEST: &str = "oteryn:quest.authored.magic_sword_quest";
const UPPER: &str = "oteryn:quest-death/authored-magic-sword-upper";
const LOWER: &str = "oteryn:quest-death/authored-magic-sword-lower";
const START: TilePos = cell(32573, 32197, -14);
const DOOR: TilePos = cell(32578, 32197, -15);
const NORTH_CHEST: TilePos = cell(32577, 32193, -15);
const SOUTH_CHEST: TilePos = cell(32578, 32193, -15);

const fn cell(x: u16, y: u16, floor: i8) -> TilePos {
    TilePos { x, y, floor }
}

#[test]
fn magic_sword_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("magic-sword-full-journey", || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "magic_sword_journey", false, false)
                .await?;
            eprintln!("POSTGRES_CASE_STARTED magic_sword_full_journey");
            let result = play(&h).await;
            h.cleanup().await?;
            result
        })
    })?;
    eprintln!("POSTGRES_CASE_COMPLETED magic_sword_full_journey");
    Ok(())
}

async fn play(h: &Harness) -> TestResult {
    super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            deps.admitted.world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let world = mintwallin(native)?;
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let room = activation
        .qualified_room()
        .bundle_view(
            cells.clone(),
            world.frame_binding_digest(deps.admitted.world_id),
            world.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: START.x.into(),
                y: START.y.into(),
                floor: -i16::from(START.floor),
            },
        )
        .ok_or("Mintwallin's combat room")?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(room.frame_binding().digest().as_slice()).execute(&h.pool).await?;
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        world.map_revision_digest(),
        (
            i32::from(START.x),
            i32::from(START.y),
            -i16::from(START.floor),
        ),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        32,
        pin,
    )
    .map_err(debug)?;
    native
        .install_companion_policies(&mut runtime)
        .map_err(debug)?;
    let mut member = deps.admitted;
    let slot = runtime
        .reserve_fresh_session(member.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(slot).map_err(debug)?;
    runtime
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    deps.combat_room = Some(room);

    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    let journal = load_embedded_quest_log(&lowered)?.content;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.test_step_wait_receipts = Some(true);
    owner.quest_catalogue = Some(Arc::new(lowered.catalogue().clone()));
    owner.quest_log_content = Some(QuestLogLines::new(journal.clone()).ok_or("quest log bounds")?);

    member.runtime_actor = Some(deps.actor);
    member.first_entry = FirstEntryOutcome::Positioned;
    let offered = owner.offered_capabilities();
    let mut pending = vec![
        CAPABILITY_WORLD_INTERACTION_V1,
        oteryn_protocol_oteryn::world_object::CAPABILITY_ITEM_USE_V1,
        oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
        oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
        CAPABILITY_ATTACK_V1,
        CAPABILITY_QUEST_LOG_V1,
    ];
    let mut supported = BTreeSet::new();
    while let Some(id) = pending.pop() {
        if supported.insert(id) {
            pending.extend_from_slice(
                offered
                    .iter()
                    .find(|c| c.id == id)
                    .ok_or("journey capability")?
                    .requires,
            );
        }
    }
    member.continuity.selected_capabilities =
        SelectedCapabilities::select(offered, &supported.into_iter().collect::<Vec<_>>())
            .ok_or("selected capabilities")?;
    let fence = owner
        .current_quest_fence(member.game_session_id)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("session")?;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(
            deps.actor,
            member.game_session_id,
            crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                    .map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    member.item_fence = Some(fence.item_fence());
    let admission = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            native.source_digest(),
            admission.operation(),
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut member).await;
    assert_eq!(member.first_entry, FirstEntryOutcome::Positioned);
    let (facts, build) = super::character_build_fixtures::initialize_build(
        &owner,
        member.game_session_id,
        "knight",
        79,
    )
    .await?;
    prepare_supplies(&owner, &member, &build, false).await?;
    {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        assert!(
            states
                .initialize(
                    &runtime,
                    deps.actor,
                    member.game_session_id,
                    facts,
                    (0, 0),
                    owner.owner_now(),
                )
                .is_some()
        );
        assert!(states.load_owned_build(&runtime, deps.actor, member.game_session_id, &build,));
    }
    owner.admit_quest_session(&member).await;
    assert!(owner.track_restored(
        member.game_session_id,
        deps.actor,
        &AdmissionPosition::FirstLogin,
        fence
    ));

    let raise_level = super::questpc8_magic_sword_fixtures::raise_level;
    raise_level(&owner, &member, 99, 80).await?;
    step(&mut owner, &mut member, East).await?;
    assert!(owner.quest_guardians_for_test(UPPER).await.is_empty());
    assert_eq!(progress(h, "stage").await?, -1);
    raise_level(&owner, &member, 100, 81).await?;
    step(&mut owner, &mut member, West).await?;
    step(&mut owner, &mut member, East).await?;
    assert_eq!(progress(h, "stage").await?, 1);
    let index = u32::try_from(
        journal
            .active()
            .quests()
            .iter()
            .position(|q| q.key == QUEST)
            .ok_or("Magic Sword is missing from the production quest log")?,
    )?;
    check_log(
        &owner,
        &member,
        &journal,
        index,
        &[true, false, false, false],
    )
    .await?;

    // Equip the production knight loadout and use native auto-attacks for the two formations.
    raise_level(&owner, &member, 2000, 82).await?;
    owner.states.level_refresh.mark([fence.character_id]);
    owner
        .refresh_level_up_vitals(deps.actor, member.game_session_id)
        .await;
    {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let state = states
            .get(&runtime, deps.actor, member.game_session_id)
            .ok_or("live knight")?;
        assert_eq!(state.character_facts().level, 2000);
    }
    command(
        &owner,
        &mut member,
        COMMAND_TYPE_FIGHT_MODES_INTENT,
        encode_fight_modes_intent(&FightModes {
            fight_mode: FightMode::Offensive,
            ..FightModes::DEFAULT
        }),
    )
    .await?;
    clear_group(&mut owner, &mut member, UPPER, 2).await?;
    assert_eq!(progress(h, "upper").await?, 2);
    check_log(
        &owner,
        &member,
        &journal,
        index,
        &[true, true, false, false],
    )
    .await?;
    walk(&mut owner, &mut member, 32576, 32197).await?;
    step(&mut owner, &mut member, South).await?;
    assert_eq!(position(&owner, &member).await?.floor, 15);
    walk(&mut owner, &mut member, 32578, 32198).await?;
    let object = super::questpc8_authored_programmes_fixtures::object_target;
    let door = object(&owner, DOOR, 1)?;
    assert_eq!(
        use_target(&mut owner, &mut member, &door).await?,
        UseDisposition::Locked
    );
    let mut sequence = member.continuity.next_command_id;
    super::questpc8_magic_sword_fixtures::use_numbered_key(
        &mut owner,
        &mut member,
        h,
        &mut sequence,
        DOOR,
    )
    .await?;
    let starter_items = backpack_items(h).await?;
    walk(&mut owner, &mut member, 32578, 32196).await?;
    assert_eq!(progress(h, "stage").await?, 2);
    check_log(
        &owner,
        &member,
        &journal,
        index,
        &[true, true, true, false, false, false],
    )
    .await?;

    let north = object(&owner, NORTH_CHEST, 1)?;
    let south = object(&owner, SOUTH_CHEST, 1)?;
    walk(&mut owner, &mut member, 32578, 32194).await?;
    assert_eq!(
        use_target(&mut owner, &mut member, &north).await?,
        UseDisposition::Rejected
    );
    clear_group(&mut owner, &mut member, LOWER, 4).await?;
    assert_eq!(progress(h, "lower").await?, 4);
    check_log(
        &owner,
        &member,
        &journal,
        index,
        &[true, true, true, true, false, false],
    )
    .await?;

    let callbacks = reward_callbacks::load_for(lowered.catalogue())?;
    let north_claim = claim(&callbacks, "north").ok_or("canonical north claim")?;
    let south_claim = claim(&callbacks, "south").ok_or("canonical south claim")?;
    walk(&mut owner, &mut member, 32578, 32194).await?;
    assert_eq!(
        use_target(&mut owner, &mut member, &south).await?,
        UseDisposition::Rejected
    );
    assert_eq!(
        use_target(&mut owner, &mut member, &north).await?,
        UseDisposition::Committed
    );
    check_log(
        &owner,
        &member,
        &journal,
        index,
        &[true, true, true, true, true, false],
    )
    .await?;
    check_rewards(h, &starter_items, &[north_claim]).await?;
    assert_eq!(
        use_target(&mut owner, &mut member, &south).await?,
        UseDisposition::Committed
    );
    check_log(&owner, &member, &journal, index, &[true; 6]).await?;
    check_rewards(h, &starter_items, &[north_claim, south_claim]).await?;

    let now = owner.owner_now();
    let until =
        owner
            .states
            .attack
            .lock()
            .await
            .in_fight_until(deps.actor, member.game_session_id, now);
    if let Some(until) = until {
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(Duration::from_micros(until.get() - now.get() + 1))
            .ok_or("combat deadline")?;
    }
    let mut next = super::serpentine_tower_journey_fixtures::reconnect(&owner, member, h).await?;
    deps.initialize_player(
        &owner,
        next.runtime_actor.ok_or("successor actor")?,
        next.game_session_id,
    )
    .await;
    assert_eq!(
        next.item_fence
            .ok_or("successor fence")?
            .character_lease_generation,
        fence.character_lease_generation + 1
    );
    assert_eq!(
        position(&owner, &next).await?,
        MovementLocalPosition {
            x: 32578,
            y: 32194,
            floor: 15
        }
    );
    assert_eq!(progress(h, "stage").await?, 4);
    check_log(&owner, &next, &journal, index, &[true; 6]).await?;
    // ListOnly is a real wire query and exposes completed status on the fresh transport.
    let sequence = next.continuity.next_command_id;
    let reply = wire(
        &owner,
        &mut next,
        sequence,
        COMMAND_TYPE_QUEST_LOG_QUERY,
        encode_quest_log_query(&QuestLogQuery::ListOnly).map_err(debug)?,
    )
    .await?;
    let Some(QuestLogView::List(entries)) = decode_quest_log(&reply).map_err(debug)?.view else {
        return Err("expected the successor's quest list".into());
    };
    assert!(
        entries
            .iter()
            .any(|q| q.quest_index == index && q.completed)
    );
    check_rewards(h, &starter_items, &[north_claim, south_claim]).await?;
    for chest in [&north, &south] {
        assert_eq!(
            use_target(&mut owner, &mut next, chest).await?,
            UseDisposition::Rejected
        );
    }
    check_rewards(h, &starter_items, &[north_claim, south_claim]).await
}

fn mintwallin(
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    use super::l6_world_pickups_fixtures::{NativeCrop, native_scene_with_appearances};
    native_scene_with_appearances(
        native,
        vec![
            NativeCrop {
                bytes: include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../../content/world/placements/region-z14-x127-y125.b3"
                )),
                region: (14, 127, 125),
                bounds: (32572, 32195, 32581, 32200),
                start: (START.x, START.y),
                expected: Vec::new(),
            },
            NativeCrop {
                bytes: include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../../content/world/placements/region-z15-x127-y125.b3"
                )),
                region: (15, 127, 125),
                bounds: (32576, 32193, 32581, 32200),
                start: (32576, 32198),
                expected: Vec::new(),
            },
        ],
        &[],
        &[1633],
    )
}

async fn position(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    member: &AdmittedSession,
) -> TestResult<MovementLocalPosition> {
    Ok(owner
        .runtime
        .lock()
        .await
        .read_actor_position(member.runtime_actor.ok_or("actor")?)
        .map_err(debug)?
        .position())
}

async fn walk(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    member: &mut AdmittedSession,
    x: i32,
    y: i32,
) -> TestResult {
    for _ in 0..20 {
        let at = position(owner, member).await?;
        let direction: StepDirection = match (at.x.cmp(&x), at.y.cmp(&y)) {
            (std::cmp::Ordering::Less, _) => East,
            (std::cmp::Ordering::Greater, _) => West,
            (_, std::cmp::Ordering::Less) => South,
            (_, std::cmp::Ordering::Greater) => North,
            _ => return Ok(()),
        };
        step(owner, member, direction).await?;
    }
    Err(format!("vault route did not reach ({x}, {y})").into())
}

async fn clear_group(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    member: &mut AdmittedSession,
    group: &str,
    expected: usize,
) -> TestResult {
    let player = member.runtime_actor.ok_or("hunter")?;
    let targets = owner.quest_guardians_for_test(group).await;
    assert_eq!(targets.len(), expected, "{group}");
    for target in targets {
        let (at, entity) = {
            let runtime = owner.runtime.lock().await;
            let at = runtime
                .read_actor_position(target)
                .map_err(debug)?
                .position();
            let entity = runtime
                .visible_entities()
                .creatures
                .into_iter()
                .find(|row| row.actor == target)
                .ok_or("native Demon")?;
            (
                at,
                EntityRef {
                    identity: target.placement_identity(),
                    generation: entity.generation,
                },
            )
        };
        let approach_x = if group == UPPER {
            if at.x < 32575 { at.x + 1 } else { at.x - 1 }
        } else {
            32578
        };
        walk(owner, member, approach_x, at.y).await?;
        command(
            owner,
            member,
            COMMAND_TYPE_ATTACK_TARGET_INTENT,
            encode_attack_target_intent(Some(&entity)).map_err(debug)?,
        )
        .await?;
        assert!(
            owner
                .refresh_source_party_presence(player, member.game_session_id)
                .await
        );
        for _ in 0..256 {
            owner.clock_origin = owner
                .clock_origin
                .checked_sub(Duration::from_secs(2))
                .ok_or("clock")?;
            owner
                .refresh_attack_weapon(player, member.game_session_id)
                .await;
            owner.drain_auto_attacks().await;
            if owner
                .runtime
                .lock()
                .await
                .live_creature_health(target)
                .is_none()
            {
                break;
            }
        }
        assert!(
            owner
                .runtime
                .lock()
                .await
                .live_creature_health(target)
                .is_none(),
            "Demon survived the swing budget"
        );
        super::qengine_kill_stories_fixtures::drain_deaths(owner, member, &[]).await?;
    }
    Ok(())
}

async fn progress(h: &Harness, suffix: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce((SELECT value FROM game_character_quest_tracks
        WHERE character_id=encode($1,'hex')::uuid AND track_key=$2), -1)",
    )
    .bind(id(41).as_slice())
    .bind(format!("oteryn:quest-progress/chosen/magic_sword/{suffix}"))
    .fetch_one(&h.pool)
    .await?)
}

async fn check_log(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    member: &AdmittedSession,
    log: &QuestLogContent,
    index: u32,
    done: &[bool],
) -> TestResult {
    owner
        .refresh_quest_session(member.game_session_id, false)
        .await;
    let QuestLogObservation::Changed(source) = owner
        .quest_log_observation(
            member.runtime_actor.ok_or("actor")?,
            member.game_session_id,
            None,
        )
        .await
    else {
        return Err("quest log unavailable".into());
    };
    let line = log
        .line(source.copy.as_ref(), index)
        .ok_or("quest log line")?;
    assert_eq!(line.completed, done == [true; 6]);
    let actual: Vec<_> = line.missions.iter().map(|mission| mission.done).collect();
    assert_eq!(actual, done);
    Ok(())
}

fn claim<'a>(callbacks: &'a [RewardCallback], suffix: &str) -> Option<&'a RewardCallback> {
    callbacks
        .iter()
        .find(|c| c.quest == QUEST && c.world_claim.is_some() && c.key.ends_with(suffix))
}

async fn check_rewards(
    h: &Harness,
    starter_items: &[(String, i64)],
    callbacks: &[&RewardCallback],
) -> TestResult {
    let mut expected_claims = Vec::new();
    let mut expected_items = starter_items.to_vec();
    for callback in callbacks {
        expected_claims.push(callback.world_claim.as_ref().ok_or("claim")?.key.clone());
        let reward = callback.give.as_ref().ok_or("items")?;
        expected_items.push((reward.item.clone(), i64::from(reward.count)));
        expected_items.extend(
            reward
                .additional
                .iter()
                .map(|item| (item.item.clone(), i64::from(item.count))),
        );
    }
    expected_claims.sort();
    expected_items.sort();
    let actual_claims: Vec<String> = sqlx::query_scalar(
        "SELECT claim_production_key FROM game_reward_claims
        WHERE character_id=encode($1,'hex')::uuid ORDER BY claim_production_key",
    )
    .bind(id(41).as_slice())
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(actual_claims, expected_claims);
    assert_eq!(backpack_items(h).await?, expected_items);
    Ok(())
}

async fn backpack_items(h: &Harness) -> TestResult<Vec<(String, i64)>> {
    Ok(sqlx::query_as(
        "SELECT i.definition_production_key, i.quantity::bigint
        FROM game_item_container_entries e JOIN game_item_instances i USING(item_instance_id)
        WHERE e.character_id=encode($1,'hex')::uuid AND i.lifecycle=1
        ORDER BY i.definition_production_key, i.quantity",
    )
    .bind(id(41).as_slice())
    .fetch_all(&h.pool)
    .await?)
}
