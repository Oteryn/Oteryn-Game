//! Drift Watch crosses the production quest, NPC, creature and item owners over the wire.
use super::fixture::{Harness, debug, id, run};
use super::m39_bone_journey_fixtures::{carried, stage};
use super::quest_world_callbacks_fixtures::wire;
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::foundation::{
    ChannelRuntimeV1, MovementFacing, NpcPlacement, NpcPlacementTable, NpcPlacements,
};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::quest_log::QuestLogLines;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::{
    authored_bindings::native_dialogue_npcs, loader::load_embedded_quest_state,
    log::loader::load_embedded_quest_log, reward_callbacks::resolved_callbacks,
};
use oteryn_protocol_oteryn::{
    npc_service::{
        NpcIntentDisposition, NpcTalkIntent, decode_npc_intent_result, encode_npc_talk_intent,
    },
    quest_log::{QuestLogQuery, QuestLogView, decode_quest_log, encode_quest_log_query},
    world_object::{UseDisposition, UseIntent, UseTarget, encode_item_use_intent},
    world_spatial_entities::EntityRef,
};
use oteryn_world_bundle_compiler::{bundle, compile, project, source};
use std::{path::Path, sync::Arc};

const QUEST: &str = "oteryn:quest.authored.drift_watch";
const TRACK: &str = "oteryn:quest-progress/drift-watch/phase";
const NPC: &str = "oteryn:npc.neris_vale";
const RAT: &str = "oteryn:creature.rat";
const WHISTLE: u32 = 5786;
const GOLD: u32 = 3031;
const START: TilePos = TilePos {
    x: 32402,
    y: 31053,
    floor: -7,
};
const RAT_CELL: (i32, i32, i16) = (32402, 31054, 7);

#[test]
fn drift_watch_native_journey_and_replay_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("drift-watch", || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "drift_watch", false, false).await?;
            let result = journey(&h, false).await;
            h.cleanup().await?;
            result
        })
    })?;
    eprintln!("DRIFT_WATCH_POSTGRES_CASE_COMPLETED");
    Ok(())
}

#[test]
fn drift_watch_native_full_backpack_refuses_survey_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("drift-watch-full-pack", || {
        run(async |admin| {
            let h =
                Harness::create_with_admission_seed(admin, "drift_watch_full_pack", false, false)
                    .await?;
            let result = journey(&h, true).await;
            h.cleanup().await?;
            result
        })
    })?;
    eprintln!("DRIFT_WATCH_FULL_BACKPACK_POSTGRES_CASE_COMPLETED");
    Ok(())
}

async fn journey(h: &Harness, full: bool) -> TestResult {
    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    let journal = load_embedded_quest_log(&lowered)?;
    let index = u32::try_from(
        journal
            .content
            .active()
            .quests()
            .iter()
            .position(|quest| quest.key == QUEST)
            .ok_or("Drift Watch journal missing")?,
    )?;
    let journal = QuestLogLines::new(journal.content).ok_or("Drift Watch journal line bounds")?;
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            deps.admitted.world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native generation")?;
    let (world, placement) = retained_world(native)?;
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        activated.frame_binding().digest(),
        world.map_revision_digest(),
        (i32::from(START.x), i32::from(START.y), 7),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        4,
        pin,
    )
    .map_err(debug)?;
    native
        .install_companion_policies(&mut runtime)
        .map_err(debug)?;
    let mut sources = world
        .activation_spawns(|key| {
            let policy = runtime.companion_policy(key).ok()?;
            Some((
                u64::try_from(policy.maximum_health).ok()?,
                policy.blocked_by_nearby_players,
            ))
        })
        .ok_or("qualified World spawn policies")?;
    sources.retain(|(points, _)| {
        points
            .iter()
            .any(|point| point.position == RAT_CELL && point.creature == RAT)
    });
    assert_eq!(
        sources.len(),
        1,
        "the compiled World retains the original Rat spawn"
    );
    runtime
        .begin_activation_spawn_sources(sources)
        .map_err(debug)?;
    assert!(
        runtime
            .realize_activation_spawn_window(0)
            .map_err(debug)?
            .realized
            > 0
    );
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_first_entry_position(actor)
        .map_err(debug)?;
    runtime
        .place_npcs(
            &NpcPlacementTable {
                npcs: vec![NpcPlacements {
                    key: NPC.into(),
                    placements: vec![placement],
                }],
            },
            |key| key == NPC,
            true,
        )
        .map_err(debug)?;
    let visible = runtime.visible_entities();
    let neris = visible
        .npcs
        .iter()
        .find(|npc| runtime.npc_key(npc.actor) == Some(NPC))
        .ok_or("live Neris")?;
    let npc = EntityRef {
        identity: neris.actor.placement_identity(),
        generation: neris.generation,
    };
    let rat = visible
        .creatures
        .iter()
        .find(|creature| {
            runtime.matches_live_creature_identity(creature.actor, RAT.as_bytes())
                && runtime
                    .creature_spawn_cell(creature.actor)
                    .is_some_and(|cell| (cell.x, cell.y, cell.floor) == RAT_CELL)
        })
        .ok_or("live Rat from native spawn")?;
    let target = EntityRef {
        identity: rat.actor.placement_identity(),
        generation: rat.generation,
    };
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(deps.admitted.game_session_id)
            .await?
            .0;
    runtime
        .bind_attacker_lease(
            actor,
            deps.admitted.game_session_id,
            current.current_character_lease(),
        )
        .map_err(debug)?;
    deps.actor = actor;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(activated.frame_binding().digest().as_slice()).execute(&h.pool).await?;
    let first = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence,
            generation.identity().server_artifact_digest(),
            first.operation(),
        )
        .await
        .map_err(debug)?;
    // The usual starter path supplies the backpack. Only the quest dialogue can mint the whistle.
    let starter = crate::durability::starter_grant::StarterTemplate {
        definition: TypedDefinitionRef {
            family: "Item".into(),
            production_key: "oteryn:item.tibia.i2854".into(),
            revision_ref: "definition-r1".into(),
        },
        ..crate::durability::starter_grant::StarterTemplate::main()
    };
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence,
            &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
            &starter,
        )
        .await
        .map_err(debug)?;

    let model = crate::content::NpcDataCatalogue::load(
        &repository().join("content"),
        std::ffi::OsStr::new("world"),
        crate::content::npc_catalogue_preproduction_limits(),
    )
    .map_err(debug)?
    .service_model_for_project()
    .map_err(debug)?;
    let dialogue_npcs = native_dialogue_npcs()?;
    assert!(dialogue_npcs.iter().any(|key| key == NPC));
    let talk_book = Arc::new(
        crate::gameplay_transport::npc_talk::NpcTalkBook::from_model_with_native_quests(
            &model,
            &[NPC],
        ),
    );
    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );

    let mut admitted = deps.admitted;
    admitted.runtime_actor = Some(actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence);
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.premium_coordinator = Some(&premium);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(lowered.catalogue().clone()));
    owner.quest_log_content = Some(journal);
    deps.initialize(&owner).await;
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;
    owner.admit_premium(id(40), admitted.game_session_id);
    owner.states.chat.install_npc_talk(talk_book);
    owner.states.chat.admit(
        admitted.game_session_id,
        "Drift Watch witness",
        owner.owner_now(),
    );
    owner.states.chat.set_npc_service(admitted.game_session_id);
    super::qd_world_fixtures::select_talk_capabilities(
        &owner,
        &mut admitted,
        &[3, 4, 6, 11, 12, 14, 15, 16, 18],
    )?;
    if full {
        let facts = crate::gameplay_transport::item_ref_admission::generation_item_facts(
            native,
            &starter.definition,
        )
        .map_err(debug)?;
        let capacity = i64::from(facts.container_capacity.ok_or("backpack capacity")?);
        return refuse_full_backpack(h, &mut owner, &mut admitted, npc, capacity).await;
    }
    exercise(h, &mut owner, &mut admitted, npc, target, index).await
}

async fn refuse_full_backpack(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    capacity: i64,
) -> TestResult {
    let count_entries = || {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_container_entries")
            .fetch_one(&h.pool)
    };
    let occupied = count_entries().await?;
    assert!(occupied < capacity);
    // One light, non-stackable sheet of paper per slot isolates slot capacity.
    let mut ordinal = 4000;
    for _ in occupied..capacity {
        super::qengine_voucher_stories_fixtures::mint(owner, admitted, 2820, 1, &mut ordinal)
            .await?;
    }
    assert_eq!(count_entries().await?, capacity);
    super::qh_authored_cases_fixtures::framed_talk(
        owner,
        admitted,
        npc,
        "survey",
        NpcIntentDisposition::Rejected,
        Some("Make some room in your backpack, then speak to me again."),
    )
    .await?;
    assert_eq!(stage(h, TRACK).await?, None);
    assert_eq!(carried(h, WHISTLE).await?, 0);
    assert_eq!(count_entries().await?, capacity);
    Ok(())
}

fn repository() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn retained_world(
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<(crate::map::boot::BundleWorld, NpcPlacement)> {
    let root = repository();
    let project = source::project_regions(&root, &[(126, 121)])?;
    let (registry, palette) = source::registry(&root, &project)?;
    let identity: bundle::Identity = serde_json::from_slice(&std::fs::read(
        root.join("content/world/pins/oteryn.identity.json"),
    )?)?;
    let mut pins = crate::map::BundlePins {
        digest: [0; 32],
        project_format_version: identity.project_format_version.clone(),
        world_schema_version: identity.world_schema_version.clone(),
        content_revision: identity.content_revision.clone(),
        production: false,
    };
    let compiled = compile::compile(
        &compile::Input {
            regions: &project.regions,
            palette: &palette,
            identity,
            world: source::world_extent(&root)?,
            build_class: bundle::BuildClass::NonProduction,
            draft_areas: project::draft_areas(&project.index)?,
            families: &project.families,
        },
        &registry,
    )?;
    pins.digest = compiled.digest;
    let data = oteryn_world_bundle::bundle::read(&compiled.bytes)?;
    let neris = data
        .npcs
        .npcs
        .iter()
        .find(|npc| npc.key == NPC)
        .ok_or("compiled Neris placement")?;
    let [cell] = neris.placements.as_slice() else {
        return Err("one Neris placement required".into());
    };
    assert_eq!(
        (cell.x, cell.y, cell.floor, cell.direction),
        (32403, 31051, -7, oteryn_world_bundle::npc::Direction::South)
    );
    let placement = NpcPlacement {
        x: cell.x,
        y: cell.y,
        floor: cell.floor,
        direction: MovementFacing::South,
    };
    let base = crate::map::load(&compiled.bytes, &pins).map_err(debug)?;
    let world = crate::map::boot::boot(
        &compiled.bytes,
        &crate::map::boot::BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start: START,
        },
        crate::foundation::WorldId::decode(&id(42)).map_err(debug)?,
        crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?,
        |key| crate::map::boot::native_item_definition(Some(native), key),
    )
    .map_err(debug)?;
    Ok((world, placement))
}

async fn exercise(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    rat: EntityRef,
    index: u32,
) -> TestResult {
    let callbacks = resolved_callbacks(owner.quest_catalogue.as_ref().ok_or("quest catalogue")?)?;
    let talk = |key| {
        callbacks
            .iter()
            .find(|callback| callback.key == key)
            .cloned()
            .ok_or("Drift Watch dialogue binding")
    };
    let start = talk("oteryn:quest-reward/drift-watch-start")?;
    let report = talk("oteryn:quest-reward/drift-watch-report")?;
    let coins = carried(h, GOLD).await?;
    assert_eq!(stage(h, TRACK).await?, None);
    assert_eq!(carried(h, WHISTLE).await?, 0);
    assert_eq!(journal_completion(owner, admitted, index).await?, None);
    let (early, _, _) =
        super::qengine_rewards_fixtures::wire_reward(owner, admitted, npc, &report, false).await?;
    assert_eq!(early, NpcIntentDisposition::Rejected);
    assert_eq!(carried(h, GOLD).await?, coins);
    let (assigned, _, _) =
        super::qengine_rewards_fixtures::wire_reward(owner, admitted, npc, &start, false).await?;
    assert_eq!(assigned, NpcIntentDisposition::Ok);
    assert_eq!(stage(h, TRACK).await?, Some(1));
    assert_eq!(
        carried(h, WHISTLE).await?,
        1,
        "Neris delivers the only whistle through TALK"
    );
    assert_eq!(
        journal_completion(owner, admitted, index).await?,
        Some(false)
    );

    let reference = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|items| items.definition_ref("Item", "oteryn:item.tibia.i5786", "definition-r1"))
        .ok_or("native whistle definition")?;
    let request = encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(reference),
        use_with: Some(rat),
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    let command = admitted.continuity.next_command_id;
    let (next, outcome, _) =
        super::rust_lottery_fixtures::exchange(owner, *admitted, command, &request, None, None)
            .await?;
    *admitted = next;
    assert_eq!(outcome, UseDisposition::Committed);
    assert_eq!(stage(h, TRACK).await?, Some(2));
    assert_eq!(carried(h, WHISTLE).await?, 0);
    assert!(
        owner
            .runtime
            .lock()
            .await
            .visible_entities()
            .creatures
            .iter()
            .any(
                |creature| creature.actor.placement_identity() == rat.identity
                    && creature.generation == rat.generation
            ),
        "sampling leaves the actual Rat alive"
    );

    let (finished, _, report_command) =
        super::qengine_rewards_fixtures::wire_reward(owner, admitted, npc, &report, false).await?;
    assert_eq!(finished, NpcIntentDisposition::Ok);
    assert_eq!(stage(h, TRACK).await?, Some(3));
    assert_eq!(carried(h, GOLD).await?, coins + 12);
    let report_bytes = encode_npc_talk_intent(&NpcTalkIntent {
        npc_actor: npc,
        text: "survey report".into(),
    })
    .map_err(debug)?;
    let replay = wire(owner, admitted, report_command, 7, report_bytes).await?;
    assert_eq!(
        decode_npc_intent_result(&replay).map_err(debug)?,
        NpcIntentDisposition::Ok
    );
    let (repeated, _, _) =
        super::qengine_rewards_fixtures::wire_reward(owner, admitted, npc, &report, false).await?;
    assert_eq!(repeated, NpcIntentDisposition::Rejected);
    assert_eq!(stage(h, TRACK).await?, Some(3));
    assert_eq!(
        carried(h, GOLD).await?,
        coins + 12,
        "replayed and fresh reports cannot pay again"
    );
    let completions: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts WHERE quest_key=$1 AND completes",
    )
    .bind(QUEST)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(completions, 1);
    assert_eq!(
        journal_completion(owner, admitted, index).await?,
        Some(true)
    );
    Ok(())
}

async fn journal_completion(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    index: u32,
) -> TestResult<Option<bool>> {
    let command = admitted.continuity.next_command_id;
    let request = encode_quest_log_query(&QuestLogQuery::ListOnly).map_err(debug)?;
    let reply = wire(owner, admitted, command, 22, request).await?;
    let log = decode_quest_log(&reply).map_err(debug)?;
    let Some(QuestLogView::List(quests)) = log.view else {
        return Err("Drift Watch journal list".into());
    };
    Ok(quests
        .iter()
        .find(|quest| quest.quest_index == index)
        .map(|quest| quest.completed))
}
