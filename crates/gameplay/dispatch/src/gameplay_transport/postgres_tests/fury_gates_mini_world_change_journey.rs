//! The personal Fury Gates programme earns repeatable dungeon access with a one-time seal.
use super::fixture::{Harness, debug, id, run};
use super::full_world_support::{journey_log, position, reopen_journey_session};
use super::quest_world_callbacks_fixtures::local;
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::gameplay_transport::quest_log::QuestLogLines;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state,
    log::loader::load_embedded_quest_log,
    world_callbacks::{Callback, Position},
};
use oteryn_protocol_oteryn::attack::{
    COMMAND_TYPE_FIGHT_MODES_INTENT, FightMode, FightModes, encode_fight_modes_intent,
};
use oteryn_protocol_oteryn::quest_log::{QuestLogQuery, QuestLogView};
use oteryn_protocol_oteryn::world_object::{UseDisposition, decode_use_intent};
use oteryn_protocol_oteryn::world_spatial::StepDirection::{North, South};
use std::{sync::Arc, time::Duration};

const QUEST: &str = "oteryn:quest.fury_gates_mini_world_change";
const PHASE: &str = "oteryn:quest-progress/world-change-journal/fury_gates/phase";
const KILLS: &str = "oteryn:quest-progress/world-change-journal/fury_gates/kills";
const COMBAT_LEVEL: u32 = 500;
const ENABLED: &str = "oteryn:quest-progress/world-change-journal/fury_gates/enabled";

#[test]
fn fury_gates_mini_world_change_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("fury-gates-journey", || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "fury_gates_journey", false, false)
                .await?;
            let result = play(&h).await;
            h.cleanup().await?;
            result?;
            eprintln!("POSTGRES_CASE_COMPLETED fury_gates_mini_world_change_full_journey");
            Ok(())
        })
    })
}

async fn play(h: &Harness) -> TestResult {
    let callbacks = oteryn_gameplay_quests::quest::world_callbacks::load()?;
    let callback = |suffix| {
        let key = format!("oteryn:quest-callback/worldchg-m31/fury_gates/{suffix}");
        callbacks
            .iter()
            .find(|c| c.key == key)
            .ok_or("Fury callback")
    };
    let (entry, dungeon, seal, egress) = (
        callback("entry")?,
        callback("dungeon")?,
        callback("seal")?,
        callback("egress")?,
    );
    let entrance = entry.selector.position.ok_or("Thais entrance")?;
    let landing = entry.teleport.ok_or("dungeon landing")?;
    assert_eq!(entry.minimum_level, Some(60));
    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    let goal = lowered.catalogue().track(KILLS).ok_or("Fury counter")?.max;
    let log = load_embedded_quest_log(&lowered)?.content;
    let journal_index = u32::try_from(
        log.active()
            .quests()
            .iter()
            .position(|quest| quest.key == QUEST)
            .ok_or("Fury journal")?,
    )?;

    let fresh = super::prepare_current_session(h).await?;
    let recovery = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&recovery)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            deps.admitted.world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("production generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let world = source_world(native, entrance, landing)?;
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let room = super::rust_lottery_fixtures::bundle_action_room(
        activation.qualified_room(),
        &world,
        deps.admitted.world_id,
        &cells,
    )?;
    let frame = room.frame_binding().digest();
    let start = world.start();
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        room.map_revision_digest(),
        (
            i32::from(start.x),
            i32::from(start.y),
            -i16::from(start.floor),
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
        64,
        pin,
    )
    .map_err(debug)?;
    runtime.use_classic_creature_deaths().map_err(debug)?;
    native
        .install_companion_policies(&mut runtime)
        .map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    deps.combat_room = Some(room);

    use crate::gameplay_transport::spell_premium_coordinator::{
        SpellPremiumCoordinator, purchase_fixture,
    };
    let (consumer, clock, premium_activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &premium_activation.activation_id,
            premium_activation.switch_over_us,
            premium_activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(premium_activation),
        Some(h.root.clone()),
    );
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(lowered.catalogue().clone()));
    owner.quest_log_content = Some(QuestLogLines::new(log).ok_or("quest log bounds")?);
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 13, 15, 16, 17])
            .ok_or("Fury capabilities")?;
    assert!(admitted.continuity.selected_capabilities.contains(17));
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("initial session fence")?;
    admitted.item_fence = Some(fence.item_fence());
    let store = FreshAdmissionStore::from_root(h.root.clone());
    let current = store.current_session(admitted.game_session_id).await?;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(
            deps.actor,
            admitted.game_session_id,
            current.current_character_lease(),
        )
        .map_err(debug)?;
    assert!(owner.track_restored(
        admitted.game_session_id,
        deps.actor,
        &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
        fence
    ));

    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;

    assert_progress(&owner, &mut admitted, journal_index, 0, 0, goal, false).await?;
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), admitted.game_session_id);
    use_callback(&mut owner, &mut admitted, entry, UseDisposition::Rejected).await?;
    // Use a normal high-level Knight build to beat the source Fury's armor with starter gear.
    super::qengine_outfit_stories_fixtures::earn_level(&owner, &admitted, &authority, COMBAT_LEVEL)
        .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    owner.premium_coordinator = None;
    use_callback(&mut owner, &mut admitted, entry, UseDisposition::Rejected).await?;
    assert_progress(&owner, &mut admitted, journal_index, 0, 0, goal, false).await?;
    owner.premium_coordinator = Some(&premium);
    let (facts, build) = super::character_build_fixtures::initialize_build(
        &owner,
        admitted.game_session_id,
        "knight",
        220,
    )
    .await?;
    assert_eq!(facts.level, COMBAT_LEVEL);
    super::annihilator_combat::prepare_supplies(&owner, &admitted, &build, false).await?;
    let monk = owner
        .load_monk_state(fence.character_id)
        .await
        .ok_or("durable combat build")?;
    {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        states
            .initialize(
                &runtime,
                deps.actor,
                admitted.game_session_id,
                facts,
                monk,
                owner.owner_now(),
            )
            .ok_or("Fury combat state")?;
        assert!(states.load_owned_build(&runtime, deps.actor, admitted.game_session_id, &build));
        states
            .get_mut(&runtime, deps.actor, admitted.game_session_id)
            .ok_or("admitted Fury combat state")?
            .enable_owned_training(&build, native.training_formula().ok_or("training formula")?)
            .map_err(debug)?;
    }
    use_callback(&mut owner, &mut admitted, entry, UseDisposition::Committed).await?;
    assert_eq!(position(&owner, deps.actor).await?, local(landing));
    assert_progress(&owner, &mut admitted, journal_index, 1, 0, goal, false).await?;
    cross_dungeon(&mut owner, &mut admitted, dungeon).await?;
    assert_progress(&owner, &mut admitted, journal_index, 2, 0, goal, false).await?;
    use_callback(&mut owner, &mut admitted, seal, UseDisposition::Rejected).await?;

    super::annihilator_combat::command(
        &owner,
        &mut admitted,
        COMMAND_TYPE_FIGHT_MODES_INTENT,
        encode_fight_modes_intent(&FightModes {
            fight_mode: FightMode::Offensive,
            ..FightModes::DEFAULT
        }),
    )
    .await?;
    for credited in 1..=goal {
        ComposedFreshAdmission::with_fixture_attack_turns(Box::pin(defeat_fury(
            &mut owner,
            &mut admitted,
        )))
        .await?;
        assert_progress(
            &owner,
            &mut admitted,
            journal_index,
            2,
            credited,
            goal,
            false,
        )
        .await?;
    }
    let before_seal = ledger(h).await?;
    assert_eq!((before_seal.0, before_seal.1), (0, 0));
    use_callback(&mut owner, &mut admitted, seal, UseDisposition::Committed).await?;
    assert_eq!(position(&owner, deps.actor).await?, local(entrance));
    assert_progress(&owner, &mut admitted, journal_index, 5, goal, goal, true).await?;
    let settled = ledger(h).await?;
    assert_eq!(settled, (1, 0, before_seal.2, before_seal.3));

    reopen_journey_session(&mut owner, &mut admitted, &h.pool, false).await?;
    let actor = admitted.runtime_actor.ok_or("successor actor")?;
    deps.initialize_player(&owner, actor, admitted.game_session_id)
        .await;
    assert_eq!(position(&owner, actor).await?, local(entrance));
    assert_progress(&owner, &mut admitted, journal_index, 5, goal, goal, true).await?;
    assert_eq!(ledger(h).await?, settled);
    // Access is reusable. The seal is the one-time claim and must refuse a fresh USE.
    use_callback(&mut owner, &mut admitted, entry, UseDisposition::Committed).await?;
    assert_eq!(position(&owner, actor).await?, local(landing));
    use_callback(&mut owner, &mut admitted, seal, UseDisposition::Rejected).await?;
    use_callback(&mut owner, &mut admitted, egress, UseDisposition::Committed).await?;
    assert_eq!(position(&owner, actor).await?, local(entrance));
    assert_progress(&owner, &mut admitted, journal_index, 5, goal, goal, true).await?;
    assert_eq!(ledger(h).await?, settled);
    Ok(())
}

fn source_world(
    native: &crate::content::native_gameplay::NativeGameplayState,
    entrance: Position,
    landing: Position,
) -> TestResult<crate::map::boot::BundleWorld> {
    use super::l6_world_pickups_fixtures::{NativeCrop, native_scene};
    native_scene(
        native,
        vec![
            NativeCrop {
                bytes: include_bytes!(
                    "../../../../../../content/world/placements/region-z07-x126-y125.b3"
                ),
                region: (7, entrance.x / 256, entrance.y / 256),
                bounds: (entrance.x, entrance.y, entrance.x + 2, entrance.y + 1),
                start: (entrance.x + 1, entrance.y),
                expected: Vec::new(),
            },
            NativeCrop {
                bytes: include_bytes!(
                    "../../../../../../content/world/placements/region-z13-x130-y124.b3"
                ),
                region: (13, landing.x / 256, landing.y / 256),
                bounds: (landing.x, landing.y - 1, landing.x + 2, landing.y + 2),
                start: (landing.x, landing.y),
                expected: Vec::new(),
            },
        ],
        &[],
    )
}

async fn use_callback(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    callback: &Callback,
    expected: UseDisposition,
) -> TestResult {
    let payload = super::questpc7_hoist_story_fixtures::target(
        owner,
        callback.selector.position.ok_or("Fury position")?,
        callback.selector.appearance.ok_or("Fury appearance")?,
    )?;
    let target = decode_use_intent(&payload).map_err(debug)?;
    let serial = admitted.continuity.next_command_id;
    let result =
        super::questpc8_authored_programmes_fixtures::use_target(owner, admitted, serial, &target)
            .await?;
    assert_eq!(result, expected, "{}", callback.key);
    Ok(())
}

async fn cross_dungeon(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    dungeon: &Callback,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let serial = admitted.continuity.next_command_id;
    super::questpc8_authored_programmes_fixtures::step(owner, admitted, serial, South).await?;
    let serial = admitted.continuity.next_command_id;
    super::questpc8_authored_programmes_fixtures::step(owner, admitted, serial, North).await?;
    assert_eq!(
        position(owner, actor).await?,
        local(dungeon.selector.position.ok_or("dungeon")?)
    );
    Ok(())
}

async fn defeat_fury(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    use oteryn_protocol_oteryn::attack::{
        COMMAND_TYPE_ATTACK_TARGET_INTENT, encode_attack_target_intent,
    };
    use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
    let player = admitted.runtime_actor.ok_or("player")?;
    let session = admitted.game_session_id;
    let (fury, target) = {
        let mut runtime = owner.runtime.lock().await;
        let at = runtime
            .read_actor_position(player)
            .map_err(debug)?
            .position();
        // The approach just traversed this cell before entering the dungeon.
        let spawn = crate::foundation::MovementLocalPosition { y: at.y + 1, ..at };
        let creature = "oteryn:creature.fury";
        let health = runtime
            .companion_policy(creature)
            .map_err(debug)?
            .maximum_health;
        let fury = runtime
            .admit_encounter_actor(creature, health, spawn)
            .map_err(debug)?;
        runtime
            .install_creature_policy(fury, creature)
            .map_err(debug)?;
        let visible = runtime
            .visible_entities()
            .creatures
            .into_iter()
            .find(|entry| entry.actor == fury)
            .ok_or("visible Fury")?;
        (
            fury,
            EntityRef {
                identity: fury.placement_identity(),
                generation: visible.generation,
            },
        )
    };
    super::annihilator_combat::command(
        owner,
        admitted,
        COMMAND_TYPE_ATTACK_TARGET_INTENT,
        encode_attack_target_intent(Some(&target)).map_err(debug)?,
    )
    .await?;
    assert!(owner.refresh_source_party_presence(player, session).await);
    for _ in 0..256 {
        owner.clock_origin -= Duration::from_secs(2);
        owner.refresh_attack_weapon(player, session).await;
        owner.drain_auto_attacks().await;
        if owner
            .runtime
            .lock()
            .await
            .live_creature_health(fury)
            .is_none()
        {
            return super::qengine_kill_stories_fixtures::drain_deaths(owner, admitted, &[fury])
                .await;
        }
    }
    let remaining = owner.runtime.lock().await.live_creature_health(fury);
    Err(format!("Fury survived the admitted attack loop with health {remaining:?}").into())
}

async fn assert_progress(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    journal_index: u32,
    phase: i64,
    kills: i64,
    goal: i64,
    completed: bool,
) -> TestResult {
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("Fury fence")?;
    let state = owner
        .root
        .read_character_quest_state(owner.character, fence.character_id)
        .await
        .map_err(debug)?;
    assert_eq!(
        state.tracks().get(PHASE).copied(),
        (phase != 0).then_some(phase)
    );
    assert_eq!(
        state.tracks().get(KILLS).copied().unwrap_or_default(),
        kills
    );
    assert_eq!(
        state.tracks().get(ENABLED).copied().unwrap_or_default(),
        i64::from(phase == 2)
    );
    assert_eq!(
        state.states().get(QUEST).is_some_and(|row| row.completed),
        completed
    );

    let QuestLogView::List(list) = journey_log(owner, admitted, QuestLogQuery::ListOnly).await?
    else {
        return Err("expected quest log list".into());
    };
    assert_eq!(
        list.iter()
            .find(|row| row.quest_index == journal_index)
            .map(|row| row.completed),
        (phase != 0).then_some(completed)
    );
    if phase != 0 {
        let QuestLogView::Line(line) = journey_log(
            owner,
            admitted,
            QuestLogQuery::Quest {
                quest_index: journal_index,
            },
        )
        .await?
        else {
            return Err("expected Fury quest line".into());
        };
        assert_eq!(line.quest_index, journal_index);
        assert_eq!(line.completed, completed);
        assert_eq!(line.missions.len(), 1);
        assert_eq!(line.missions[0].done, completed);
        assert!(
            line.missions[0]
                .text
                .ends_with(&format!(" Progress: {kills}/{goal}."))
        );
    }
    Ok(())
}

async fn ledger(h: &Harness) -> TestResult<(i64, i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_character_quest_receipts WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2 AND completes),
                (SELECT count(*) FROM game_reward_claims WHERE character_id=encode($1,'hex')::uuid),
                (SELECT total_experience::bigint FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid),
                (SELECT count(*) FROM game_item_container_entries WHERE character_id=encode($1,'hex')::uuid)"
    ).bind(id(41).as_slice()).bind(QUEST).fetch_one(&h.pool).await?)
}
