//! A saved gate permits repeat visits, but only one scouting completion.
use super::fixture::{Harness, debug, id};
use super::full_world_support::{journey_log, position};
use super::scenario_thread;
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::gameplay_transport::quest_log::QuestLogLines;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state, log::loader::load_embedded_quest_log,
};
use oteryn_gameplay_world_change::{daily::DailyWorldChanges, rotating_passage::Position};
use oteryn_protocol_oteryn::attack::{
    COMMAND_TYPE_FIGHT_MODES_INTENT, FightMode, FightModes, encode_fight_modes_intent,
};
use oteryn_protocol_oteryn::quest_log::{QuestLogQuery, QuestLogView};
use oteryn_protocol_oteryn::world_spatial::StepDirection::{self, East, North, South, West};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

const PHASE: &str = "oteryn:quest-progress/world-change-journal/spirit_grounds/phase";
const KILLS: &str = "oteryn:quest-progress/world-change-journal/spirit_grounds/kills";
const COMBAT_LEVEL: u32 = 500;
const ENABLED: &str = "oteryn:quest-progress/world-change-journal/spirit_grounds/enabled";

#[test]
fn spirit_grounds_scouting_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    scenario_thread::run_async_with_stack(256 << 20, async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "spirit_scouting", false, false).await?;
        scenario_thread::with_fixture(h, play).await?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED spirit_grounds_scouting_journey duration={:?}",
            started.elapsed()
        );
        Ok(())
    })
}

async fn play(h: &Harness) -> TestResult {
    let callbacks = oteryn_gameplay_quests::quest::world_callbacks::load()?;
    let quest = callbacks
        .iter()
        .find(|c| c.key == "oteryn:quest-callback/worldchg-m31/spirit_grounds/arrival")
        .ok_or("arrival")?
        .quest
        .as_str();
    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    let goal = lowered
        .catalogue()
        .track(KILLS)
        .ok_or("Spirit Grounds counter")?
        .max;
    let log = load_embedded_quest_log(&lowered)?.content;
    let journal_index = u32::try_from(
        log.active()
            .quests()
            .iter()
            .position(|entry| entry.key == quest)
            .ok_or("Spirit Grounds journal")?,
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
    let epoch = 1;
    let wid = deps.admitted.world_id;
    super::world_journey_day::publish(h, wid, epoch).await?;
    let day = h.root.world_changes(wid, epoch).await?.ok_or("saved day")?;
    let (passage, gate, creature) = day.spirit_grounds_binding().ok_or("open gate")?;
    eprintln!(
        "Spirit Grounds epoch={epoch} gate={} population={creature}",
        gate.layer
    );
    let world = source_world(native, &day)?;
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
    let sources = world
        .activation_spawns(|key| {
            let policy = runtime.companion_policy(key).ok()?;
            Some((
                u64::try_from(policy.maximum_health).ok()?,
                policy.blocked_by_nearby_players,
            ))
        })
        .ok_or("Spirit Grounds spawn policies")?;
    assert_eq!(sources.len(), passage.homes.len());
    runtime
        .begin_activation_spawn_sources(sources)
        .map_err(debug)?;
    assert_eq!(
        runtime
            .realize_activation_spawn_window(0)
            .map_err(debug)?
            .realized,
        passage.homes.len()
    );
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
    owner.reset_epoch = epoch;
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(lowered.catalogue().clone()));
    owner.quest_log_content = Some(QuestLogLines::new(log).ok_or("quest log bounds")?);
    let mut admitted = deps.admitted;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 13, 15, 16, 17])
            .ok_or("Spirit Grounds capabilities")?;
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
    // The day was published before the room existed. Its reset epoch now records the same content.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE game_world_reset_epochs SET server_digest=$1,client_digest=$2,frame_digest=$3",
    )
    .bind(generation.identity().server_artifact_digest().as_slice())
    .bind(generation.identity().client_artifact_digest().as_slice())
    .bind(frame.as_slice())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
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

    // Prepare a Knight with starter equipment for the actual population's armour.
    super::qengine_outfit_stories_fixtures::earn_level(&owner, &admitted, &authority, COMBAT_LEVEL)
        .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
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
            .ok_or("Spirit Grounds combat state")?;
        assert!(states.load_owned_build(&runtime, deps.actor, admitted.game_session_id, &build));
        states
            .get_mut(&runtime, deps.actor, admitted.game_session_id)
            .ok_or("admitted Spirit Grounds combat state")?
            .enable_owned_training(&build, native.training_formula().ok_or("training formula")?)
            .map_err(debug)?;
    }
    let journal = Journal {
        quest,
        journal_index,
        goal,
    };
    journal.check(&owner, &mut admitted, 0, 0).await?;
    // Without Premium the gate must send the player back to the approach.
    step(&mut owner, &mut admitted, West, gate.return_to).await?;
    journal.check(&owner, &mut admitted, 0, 0).await?;
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), admitted.game_session_id);
    step(&mut owner, &mut admitted, West, passage.arrival).await?;
    journal.check(&owner, &mut admitted, 1, 0).await?;
    step(&mut owner, &mut admitted, South, gate.return_to).await?;
    journal.check(&owner, &mut admitted, 1, 0).await?;
    assert_eq!(ledger(h, quest).await?.0, 0);
    step(&mut owner, &mut admitted, West, passage.arrival).await?;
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
        let home = *passage
            .homes
            .get(usize::try_from(credited - 1)?)
            .ok_or("missing spawn home")?;
        let (toward, back) = match (
            home.0.cmp(&passage.arrival.0),
            home.1.cmp(&passage.arrival.1),
        ) {
            (std::cmp::Ordering::Less, _) => (West, East),
            (std::cmp::Ordering::Greater, _) => (East, West),
            (_, std::cmp::Ordering::Less) => (North, South),
            _ => return Err("no approach to spawn".into()),
        };
        let serial = admitted.continuity.next_command_id;
        super::questpc8_authored_programmes_fixtures::step(
            &mut owner,
            &mut admitted,
            serial,
            toward,
        )
        .await?;
        ComposedFreshAdmission::with_fixture_attack_turns(Box::pin(defeat(
            &mut owner,
            &mut admitted,
            creature,
            home,
        )))
        .await?;
        journal.check(&owner, &mut admitted, 1, credited).await?;
        step(&mut owner, &mut admitted, back, passage.arrival).await?;
    }
    let before = ledger(h, quest).await?;
    assert_eq!((before.0, before.1), (0, 0));
    step(&mut owner, &mut admitted, South, gate.return_to).await?;
    journal.check(&owner, &mut admitted, 4, goal).await?;
    let settled = ledger(h, quest).await?;
    assert_eq!(settled, (1, 0, before.2, before.3));
    step(&mut owner, &mut admitted, West, passage.arrival).await?;
    step(&mut owner, &mut admitted, South, gate.return_to).await?;
    journal.check(&owner, &mut admitted, 4, goal).await?;
    assert_eq!(ledger(h, quest).await?, settled);
    Ok(())
}

fn local((x, y, z): Position) -> MovementLocalPosition {
    MovementLocalPosition {
        x: x.into(),
        y: y.into(),
        floor: z.into(),
    }
}

async fn step(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    direction: StepDirection,
    expected: Position,
) -> TestResult {
    let serial = admitted.continuity.next_command_id;
    super::questpc8_authored_programmes_fixtures::step(owner, admitted, serial, direction).await?;
    assert_eq!(
        position(owner, admitted.runtime_actor.ok_or("actor")?).await?,
        local(expected)
    );
    Ok(())
}

async fn defeat(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    creature: &str,
    home: Position,
) -> TestResult {
    use oteryn_protocol_oteryn::attack::{
        COMMAND_TYPE_ATTACK_TARGET_INTENT, encode_attack_target_intent,
    };
    use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
    let player = admitted.runtime_actor.ok_or("player")?;
    let session = admitted.game_session_id;
    let (enemy, target) = {
        let runtime = owner.runtime.lock().await;
        let spawn = local(home);
        let visible = runtime
            .visible_entities()
            .creatures
            .into_iter()
            .find(|entry| {
                runtime.matches_live_creature_identity(entry.actor, creature.as_bytes())
                    && runtime.creature_spawn_cell(entry.actor) == Some(spawn)
            })
            .ok_or("saved population at authored home")?;
        let enemy = visible.actor;
        (
            enemy,
            EntityRef {
                identity: enemy.placement_identity(),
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
            .live_creature_health(enemy)
            .is_none()
        {
            return super::qengine_kill_stories_fixtures::drain_deaths(owner, admitted, &[enemy])
                .await;
        }
    }
    let remaining = owner.runtime.lock().await.live_creature_health(enemy);
    Err(format!("{creature} survived the admitted attack loop with health {remaining:?}").into())
}

struct Journal<'a> {
    quest: &'a str,
    journal_index: u32,
    goal: i64,
}
impl Journal<'_> {
    async fn check(
        &self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        admitted: &mut AdmittedSession,
        phase: i64,
        kills: i64,
    ) -> TestResult {
        let Self {
            quest,
            journal_index,
            goal,
        } = *self;
        let completed = phase == 4;
        owner
            .refresh_quest_session(admitted.game_session_id, false)
            .await;
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(debug)?
            .ok_or("Spirit Grounds fence")?;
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
            i64::from(phase == 1)
        );
        assert_eq!(
            state.states().get(quest).is_some_and(|row| row.completed),
            completed
        );

        let QuestLogView::List(list) =
            journey_log(owner, admitted, QuestLogQuery::ListOnly).await?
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
                return Err("expected Spirit Grounds quest line".into());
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
}
async fn ledger(h: &Harness, quest: &str) -> TestResult<(i64, i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_character_quest_receipts WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2 AND completes),
                (SELECT count(*) FROM game_reward_claims WHERE character_id=encode($1,'hex')::uuid),
                (SELECT total_experience::bigint FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid),
                (SELECT count(*) FROM game_item_container_entries WHERE character_id=encode($1,'hex')::uuid)"
    ).bind(id(41).as_slice()).bind(quest).fetch_one(&h.pool).await?)
}

// Compile the actual replacement stacks, including the teleport markers and landing ground.
fn source_world(
    native: &crate::content::native_gameplay::NativeGameplayState,
    day: &DailyWorldChanges,
) -> TestResult<crate::map::boot::BundleWorld> {
    use crate::map::{boot, overlay::TilePos};
    use oteryn_world_bundle::bundle;
    use oteryn_world_bundle_compiler::{compile, source};
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let mut project = source::Project {
        index: serde_json::from_slice(&std::fs::read(
            root.join("content/world/placements/index.json"),
        )?)?,
        regions: Vec::new(),
        families: Default::default(),
    };
    project.families.layers = compile::layers::Source::load(&root)?;
    let (registry, palette) = source::registry(&root, &project)?;
    let (passage, gate, creature) = day.spirit_grounds_binding().ok_or("passage")?;
    let regions = passage
        .gates
        .iter()
        .map(|g| g.entry)
        .chain([passage.arrival])
        .map(|(x, y, z)| bundle::Sector {
            sx: x / 32,
            sy: y / 32,
            floor: -z,
            tiles: Vec::new(),
        })
        .collect::<Vec<_>>();
    let input = compile::Input {
        regions: &[],
        palette: &palette,
        identity: Default::default(),
        world: source::world_extent(&root)?,
        build_class: bundle::BuildClass::Production,
        draft_areas: Vec::new(),
        families: &project.families,
    };
    let layers = compile::layers::realize(&input, &registry, &regions)?;
    let closed = layers
        .iter()
        .find(|l| l.key == passage.closed_layer)
        .ok_or("closed layer")?;
    let active = layers
        .iter()
        .find(|l| l.key == gate.layer)
        .ok_or("active layer")?;
    let (bytes, mut pins) = boot::tests::bundle();
    let mut manifest = bundle::read(&bytes)?.manifest;
    manifest.palette = closed.palette.clone();
    manifest.world = input.world;
    let bytes = oteryn_world_bundle::writer::write_with_layers(
        &manifest,
        &closed.sectors,
        &Default::default(),
        &Default::default(),
        std::slice::from_ref(active),
    )?;
    pins.digest = bundle::read(&bytes)?.digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    let (x, y, z) = gate.return_to;
    let checked = boot::check(
        bytes,
        boot::BootPins {
            bundle: pins,
            map_revision: crate::map::overlay::map_revision(&base),
            start: TilePos { x, y, floor: -z },
        },
    )
    .map_err(debug)?;
    checked
        .compose_epoch_admitted_layers(day.reset_epoch, &day.layers(), &day.exit_layers())
        .map_err(debug)?
        .with_daily_map(crate::map::daily::DailyMap {
            recipes: day.recipes,
            unavailable_variants: oteryn_gameplay_world_change::recipes::definitions()?
                .iter()
                .map(|d| d.key.as_str())
                .collect(),
            seed: [0; 32],
            fungus: false,
            lumberjack: false,
            thornfire_stage: 0,
            grimvale_full_moon: false,
            items: Vec::new(),
            seasonal_items: Vec::new(),
            trader: None,
            variants: None,
            lake_state: None,
            rotating_spawns: Some(crate::map::daily::RotatingSpawns {
                layer: &gate.layer,
                creature,
                homes: &passage.homes,
                respawn_ms: passage.respawn_ms,
            }),
        })
        .boot(
            crate::foundation::WorldId::decode(&id(42)).map_err(debug)?,
            crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?,
            |key| crate::map::boot::native_item_definition(Some(native), key),
        )
        .map_err(debug)
}
