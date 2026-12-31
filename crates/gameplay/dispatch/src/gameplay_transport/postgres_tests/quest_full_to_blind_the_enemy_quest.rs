//! A level 30 knight with field-contact state, a rope, shovel and Destroy Field rune.
//! Stage only the long trip between Eroth and the moat. Walk the fortress on the source map.
use super::explorer_society_journey_fixtures::relocate;
use super::fixture::{Harness, debug, id};
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::content::NativeEntryStart;
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{
    ChannelRuntimeV1, MovementFacing, NodeId, NpcPlacement, NpcPlacementTable, NpcPlacements,
};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority, SessionContinuity,
};
use crate::gameplay_transport::last_position::AdmissionPosition;
use crate::map::overlay::TilePos;
use crate::map::view::MapFacts;
use oteryn_gameplay_quests::quest::{
    loader, log,
    world_callbacks::{Offering, Position},
};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::quest_log::{QuestLogQuery, QuestLogView};
use oteryn_protocol_oteryn::world_object::{
    self, MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget,
};
use oteryn_protocol_oteryn::world_spatial::StepDirection;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::collections::BTreeMap;
use std::sync::Arc;

fn binding() -> TestResult<serde_json::Value> {
    let doc: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/authored-bindings/to-blind-the-enemy.json"
    )))?;
    Ok(doc["quests"][0].clone())
}
const NPC: &str = "oteryn:npc.eroth";
const MIRROR: u16 = 3463;
const PLATINUM: u16 = 3035;
const AMULET: u16 = 3082;
const TOOLS: [u16; 3] = [3003, 3457, 3148];
const MOAT_HOLE: Position = at(32579, 31679, 7);
const MOAT_TUNNEL: Position = at(32579, 31679, 8);
const fn at(x: u16, y: u16, z: i8) -> Position {
    Position { x, y, floor: -z }
}

#[test]
fn eroth_mirror_chests_and_fresh_report() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_async(scenario);
    eprintln!(
        "POSTGRES_CASE_COMPLETED eroth_mirror_chests_and_fresh_report duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

async fn scenario(admin: String) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, "eroth_field", false, false).await?;
    let result = play(&h).await;
    h.cleanup().await?;
    result
}

async fn play(h: &Harness) -> TestResult {
    let mut deps = Dependencies::new()?;
    let (controller, pin) = super::death_ml_loss_composed_fixtures::production_generation_with_pin(
        deps.admitted.world_id,
        "content-1",
    )?;
    let generation = controller.active().ok_or("active production generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let lowered = loader::load_embedded_quest_state("content-1").map_err(debug)?;
    let data = binding()?;
    let quest = data["quest"].as_str().ok_or("quest")?;
    let tower: Position = serde_json::from_value(
        data["stages"][2]["trigger"]["callback"]["selector"]["position"].clone(),
    )?;
    let journal = log::loader::load_embedded_quest_log(&lowered)?;
    let quest_index = u32::try_from(
        journal
            .content
            .active()
            .quests()
            .iter()
            .position(|entry| entry.key == quest)
            .ok_or("quest journal")?,
    )?;

    let (world, npcs) = super::annihilator_route_fixtures::source_world(native, tower, false)?;
    let npc = npcs
        .npcs
        .iter()
        .find(|npc| npc.key == NPC)
        .ok_or("compiled Eroth placement")?;
    let [placement] = npc.placements.as_slice() else {
        return Err("expected exactly one compiled Eroth placement".into());
    };
    let start = Position {
        x: placement.x + 2,
        y: placement.y,
        floor: placement.floor,
    };
    let cells = world
        .movement_cells(pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = world.frame_binding_digest(deps.admitted.world_id);
    let room = pin
        .qualified_room()
        .bundle_view(
            cells.clone(),
            frame,
            world.map_revision_digest(),
            NativeEntryStart {
                x: start.x.into(),
                y: start.y.into(),
                floor: i16::from(-start.floor),
            },
        )
        .ok_or("source journey room")?;
    deps.combat_room = Some(room);
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
    let request = super::prepare_current_session(h).await?;
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(deps.admitted.game_session_id)
        .await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        16,
        ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            generation.identity().server_artifact_digest(),
            generation.identity().client_artifact_digest(),
            frame,
            world.map_revision_digest(),
            (start.x.into(), start.y.into(), i16::from(-start.floor)),
        ),
    )
    .map_err(debug)?;
    let session = current.current_game_session_id();
    let reserved = runtime.reserve_fresh_session(session).map_err(debug)?;
    let actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
    runtime
        .bind_attacker_lease(actor, session, current.current_character_lease())
        .map_err(debug)?;
    runtime
        .initialize_first_entry_position(actor)
        .map_err(debug)?;
    runtime
        .place_npcs(
            &NpcPlacementTable {
                npcs: vec![NpcPlacements {
                    key: NPC.into(),
                    placements: vec![NpcPlacement {
                        x: placement.x,
                        y: placement.y,
                        floor: placement.floor,
                        direction: MovementFacing::North,
                    }],
                }],
            },
            |_| true,
            true,
        )
        .map_err(debug)?;
    let npc = runtime
        .visible_entities()
        .npcs
        .into_iter()
        .find(|npc| runtime.npc_key(npc.actor) == Some(NPC))
        .map(|npc| EntityRef {
            identity: npc.actor.placement_identity(),
            generation: npc.generation,
        })
        .ok_or("live Eroth")?;
    deps.actor = actor;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    let mut member = AdmittedSession {
        game_session_id: session,
        world_id: deps.admitted.world_id,
        channel_id: deps.admitted.channel_id,
        runtime_actor: Some(actor),
        first_entry: FirstEntryOutcome::Positioned,
        controller: Some(ControllerBinding {
            transport: current.current_transport().ok_or("fresh transport")?,
            account_id: id(40),
        }),
        continuity: SessionContinuity::FRESH,
        item_fence: None,
    };
    deps.admitted = member;
    let mut owner = deps.owner_from(&h.root, &h.node, &authority);
    owner.active_generation = Some(generation);
    owner.test_step_wait_receipts = Some(true);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(lowered.catalogue().clone()));
    owner.quest_log_content = Some(
        crate::gameplay_transport::quest_log::QuestLogLines::new(journal.content)
            .ok_or("journal line bounds")?,
    );
    owner.states.chat.install_npc_talk(Arc::new(
        crate::gameplay_transport::npc_talk::NpcTalkBook::from_model_with_native_quests(
            &crate::content::NpcDataCatalogue::load(
                std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
                std::ffi::OsStr::new("world"),
                crate::content::npc_catalogue_preproduction_limits(),
            )
            .map_err(debug)?
            .service_model_for_project()
            .map_err(debug)?,
            &oteryn_gameplay_quests::quest::authored_bindings::native_dialogue_npcs()?
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
        ),
    ));
    owner
        .states
        .chat
        .admit(session, "Quest witness", owner.owner_now());
    owner.states.chat.set_npc_service(session);
    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        owner.appearance_available(),
    );
    let mut pending = vec![3, 11, 13, 15, 16];
    let mut selected = std::collections::BTreeSet::new();
    while let Some(id) = pending.pop() {
        if selected.insert(id)
            && let Some(capability) = offered.iter().find(|capability| capability.id == id)
        {
            pending.extend_from_slice(capability.requires);
        }
    }
    member.continuity.selected_capabilities =
        SelectedCapabilities::select(&offered, &selected.into_iter().collect::<Vec<_>>())
            .ok_or("quest capabilities")?;
    owner.admit_progression_session(&mut member).await;
    super::annihilator_route_fixtures::level(&owner, member, 30, 180).await?;
    let (facts, build) =
        super::character_build_fixtures::initialize_build(&owner, session, "knight", 220).await?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("fresh quest fence")?;
    member.item_fence = Some(fence.item_fence());
    assert!(owner.track_restored(session, actor, &AdmissionPosition::FirstLogin, fence));
    owner
        .root
        .initialize_admission_equipment(
            owner.character,
            owner.holder,
            &fence.item_fence(),
            native.source_digest(),
            request.operation(),
        )
        .await
        .map_err(debug)?;
    owner
        .root
        .grant_starter_items(
            owner.character,
            owner.holder,
            &fence.item_fence(),
            &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
            &crate::durability::starter_grant::StarterTemplate::main(),
        )
        .await
        .map_err(debug)?;
    {
        let monk = owner
            .load_monk_state(fence.character_id)
            .await
            .ok_or("monk state")?;
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        states
            .initialize(&runtime, actor, session, facts, monk, owner.owner_now())
            .ok_or("spell state")?;
        assert!(states.load_owned_build(&runtime, actor, session, &build));
    }
    owner.admit_quest_session(&member).await;
    for (sequence, tool) in TOOLS.into_iter().enumerate() {
        super::quest_world_callbacks_fixtures::input_item(
            &owner,
            fence.item_fence(),
            &Offering {
                position: start,
                item: item_key(tool),
                count: 1,
            },
            53000 + u64::try_from(sequence)?,
            true,
        )
        .await?;
    }
    journey(&mut owner, &mut member, h, npc, quest_index, start).await
}

fn item_key(item: u16) -> String {
    format!("oteryn:item.tibia.i{item}")
}

async fn checkpoint(
    pool: &sqlx::PgPool,
    character: [u8; 16],
    phase: i64,
    expected: &BTreeMap<u16, i64>,
) -> TestResult {
    let data = binding()?;
    let actual: Option<i64> = sqlx::query_scalar(
        "SELECT value FROM game_character_quest_tracks WHERE quest_key=$1 AND track_key=$2 AND character_id=encode($3,'hex')::uuid",
    )
    .bind(data["quest"].as_str().ok_or("quest")?)
    .bind(data["tracks"][0]["key"].as_str().ok_or("phase")?)
    .bind(character.as_slice())
    .fetch_optional(pool)
    .await?;
    assert_eq!(actual.unwrap_or(0), phase);
    let completed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts WHERE quest_key=$1 AND completes AND character_id=encode($2,'hex')::uuid",
    )
    .bind(data["quest"].as_str().ok_or("quest")?)
    .bind(character.as_slice())
    .fetch_one(pool)
    .await?;
    assert_eq!(completed, i64::from(phase == 4));
    let actual: Vec<(String, i64)> = sqlx::query_as(
        "WITH RECURSIVE owned(item_instance_id) AS (
             SELECT item_instance_id FROM game_item_container_entries WHERE character_id=encode($1,'hex')::uuid
             UNION
             SELECT e.item_instance_id FROM game_item_nested_entries e
             JOIN owned ON e.parent_item_instance_id=owned.item_instance_id
         ) SELECT definition_production_key, sum(quantity)::bigint FROM owned JOIN game_item_instances USING (item_instance_id)
         WHERE lifecycle=1 AND definition_production_key=ANY($2::text[]) GROUP BY definition_production_key",
    ).bind(character.as_slice()).bind(expected.keys().map(|item| item_key(*item)).collect::<Vec<_>>())
        .fetch_all(pool).await?;
    let actual = actual.into_iter().collect::<BTreeMap<_, _>>();
    for (&item, &quantity) in expected {
        assert_eq!(
            actual.get(&item_key(item)).copied().unwrap_or(0),
            quantity,
            "item {item} at mission phase {phase}"
        );
    }
    Ok(())
}

async fn journey(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    member: &mut AdmittedSession,
    h: &Harness,
    npc: EntityRef,
    quest_index: u32,
    start: Position,
) -> TestResult {
    use super::annihilator_route_fixtures::use_target;
    use super::qengine_rewards_fixtures::wire_conversation;

    use NpcIntentDisposition::{Ok as Spoken, Rejected};
    let data = binding()?;
    let location = |stage: usize| {
        serde_json::from_value::<Position>(
            data["stages"][stage]["trigger"]["callback"]["selector"]["position"].clone(),
        )
    };
    let tower = location(2)?;
    let crystal = location(3)?;
    let callbacks = oteryn_gameplay_quests::quest::reward_callbacks::load_for(
        owner.quest_catalogue.as_ref().ok_or("quest catalogue")?,
    )
    .map_err(debug)?;
    let callback = |key| {
        callbacks
            .iter()
            .find(|callback| callback.key == key)
            .ok_or("Eroth callback")
    };
    let offer = callback("oteryn:quest-reward/to-blind-the-enemy/offer")?;
    let accept = callback("oteryn:quest-reward/to-blind-the-enemy/accept")?;
    let report = callback("oteryn:quest-reward/to-blind-the-enemy/report")?;
    assert_eq!(report.required_claims.len(), 4);
    let mut claims = report.required_claims.clone();
    claims.extend([accept.key.clone(), report.key.clone()]);
    let first_fence = member.item_fence.ok_or("first item fence")?;
    let character = *first_fence.character_id.as_bytes();
    let pool = &h.pool;
    let mut bag = BTreeMap::from([
        (MIRROR, 0),
        (PLATINUM, 0),
        (AMULET, 0),
        (TOOLS[0], 1),
        (TOOLS[1], 1),
        (TOOLS[2], 1),
        (2853, 0),
        (3425, 0),
        (3282, 0),
        (237, 0),
        (3147, 0),
        (3059, 0),
        (3028, 0),
        (3031, 0),
    ]);
    checkpoint(pool, character, 0, &bag).await?;
    assert_eq!(
        wire_conversation(owner, member, npc, offer, false, vec!["hi", "mission"])
            .await?
            .0,
        Spoken
    );
    checkpoint(pool, character, 0, &bag).await?;
    assert_eq!(
        wire_conversation(
            owner,
            member,
            npc,
            accept,
            false,
            vec!["hi", "mission", "yes"]
        )
        .await?
        .0,
        Spoken
    );
    bag.insert(MIRROR, 1);
    checkpoint(pool, character, 1, &bag).await?;
    journal(owner, member, quest_index, false, 1).await?;
    assert_eq!(
        wire_conversation(owner, member, npc, report, false, vec!["hi", "mission"])
            .await?
            .0,
        Rejected
    );
    checkpoint(pool, character, 1, &bag).await?;

    // Cross under the moat through the donor's shovel hole and rope spot.
    relocate(
        owner,
        member,
        Position {
            x: MOAT_HOLE.x + 1,
            ..MOAT_HOLE
        },
    )
    .await?;
    assert_eq!(
        tool_use(owner, member, TOOLS[1], target(owner, MOAT_HOLE, 0)?).await?,
        UseDisposition::Committed,
        "open the Elvenbane moat entrance"
    );
    super::desert_earned_route_fixtures::step(owner, member, StepDirection::West).await?;
    assert_eq!(
        position(owner, member).await?,
        super::quest_world_callbacks_fixtures::local(MOAT_TUNNEL)
    );
    walk(owner, member, at(32593, 31644, 5)).await?;
    assert_eq!(
        use_target(owner, member, &target(owner, at(32593, 31643, 5), 1)?).await?,
        UseDisposition::Committed
    );
    checkpoint(pool, character, 1, &bag).await?;
    walk(owner, member, tower).await?;
    checkpoint(pool, character, 2, &bag).await?;
    journal(owner, member, quest_index, false, 2).await?;
    let ball = target(owner, crystal, 2)?;
    assert_ne!(
        use_target(owner, member, &ball).await?,
        UseDisposition::Committed
    );
    checkpoint(pool, character, 2, &bag).await?;
    assert_eq!(
        tool_use(owner, member, TOOLS[1], ball.clone()).await?,
        UseDisposition::NothingToUse
    );
    checkpoint(pool, character, 2, &bag).await?;
    let key = crate::map::view::placement_key(
        TilePos {
            x: crystal.x,
            y: crystal.y,
            floor: crystal.floor,
        },
        2,
    )
    .ok_or("scrying ball placement")?;
    assert_eq!(
        tool_use(owner, member, MIRROR, ball).await?,
        UseDisposition::Committed
    );
    let published = owner.owner_now().get();
    let map = owner.bundle_map().ok_or("map")?;
    assert!(map.facts.base_hidden(key));
    map.facts.expire_movement_items(published + 59_000_000);
    assert!(map.facts.base_hidden(key));
    map.facts.expire_movement_items(published + 60_000_000);
    assert!(!map.facts.base_hidden(key));
    bag.insert(MIRROR, 0);
    checkpoint(pool, character, 3, &bag).await?;
    journal(owner, member, quest_index, false, 3).await?;

    for (chest, approach, additions) in [
        (
            at(32588, 31645, 3),
            at(32589, 31645, 3),
            &[(2853, 1), (237, 1), (3147, 1), (3059, 1)][..],
        ),
        (
            at(32588, 31644, 3),
            at(32589, 31644, 3),
            &[(2853, 1), (3028, 2), (3031, 100)][..],
        ),
        (at(32591, 31647, 3), at(32591, 31646, 3), &[(3425, 1)][..]),
        (at(32590, 31647, 3), at(32590, 31646, 3), &[(3282, 1)][..]),
    ] {
        walk(owner, member, approach).await?;
        assert_eq!(
            use_target(owner, member, &target(owner, chest, 1)?).await?,
            UseDisposition::Committed
        );
        for &(item, count) in additions {
            *bag.entry(item).or_default() += count;
        }
        checkpoint(pool, character, 3, &bag).await?;
        journal(owner, member, quest_index, false, 3).await?;
    }
    walk(owner, member, MOAT_TUNNEL).await?;
    assert_eq!(
        tool_use(owner, member, TOOLS[0], target(owner, MOAT_TUNNEL, 0)?).await?,
        UseDisposition::Committed,
        "rope out of the moat tunnel"
    );
    relocate(owner, member, start).await?;
    let (outcome, _, _) =
        wire_conversation(owner, member, npc, report, false, vec!["hi", "mission"]).await?;
    assert_eq!(outcome, Spoken);
    bag.insert(PLATINUM, 10);
    bag.insert(AMULET, 1);
    checkpoint(pool, character, 4, &bag).await?;

    journal(owner, member, quest_index, true, 4).await?;
    *member = reconnect(owner, *member, h).await?;
    checkpoint(pool, character, 4, &bag).await?;
    assert_claims(pool, character, &claims).await?;
    journal(owner, member, quest_index, true, 4).await?;
    assert_eq!(
        wire_conversation(owner, member, npc, report, false, vec!["hi", "mission"])
            .await?
            .0,
        Rejected
    );
    checkpoint(pool, character, 4, &bag).await?;
    assert_claims(pool, character, &claims).await?;
    journal(owner, member, quest_index, true, 4).await
}

async fn assert_claims(pool: &sqlx::PgPool, character: [u8; 16], claims: &[String]) -> TestResult {
    let actual: Vec<(String, bool)> = sqlx::query_as(
        "SELECT claim_production_key, claimed_transaction_id IS NOT NULL AND next_allowed_at IS NULL
         FROM game_reward_claims WHERE character_id=encode($1,'hex')::uuid
         ORDER BY claim_production_key",
    )
    .bind(character.as_slice())
    .fetch_all(pool)
    .await?;
    let mut expected: Vec<_> = claims.iter().cloned().map(|key| (key, true)).collect();
    expected.sort_unstable();
    assert_eq!(
        actual, expected,
        "exactly the consumed tower and Eroth claims"
    );
    Ok(())
}

async fn reconnect(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    old: AdmittedSession,
    h: &Harness,
) -> TestResult<AdmittedSession> {
    let last_position = position(owner, &old).await?;
    let successor = super::serpentine_tower_journey_fixtures::reconnect(owner, old, h).await?;
    assert_eq!(position(owner, &successor).await?, last_position);
    let session = successor.game_session_id;
    owner
        .states
        .chat
        .admit(session, "Quest witness", owner.owner_now());
    owner.states.chat.set_npc_service(session);
    Ok(successor)
}

fn target(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    position: Position,
    ordinal: u8,
) -> TestResult<WorldObjectTarget> {
    super::questpc8_authored_programmes_fixtures::object_target(
        owner,
        TilePos {
            x: position.x,
            y: position.y,
            floor: position.floor,
        },
        ordinal,
    )
}

async fn tool_use(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    member: &mut AdmittedSession,
    item: u16,
    target: WorldObjectTarget,
) -> TestResult<UseDisposition> {
    let index = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .ok_or("active item index")?;
    let definition = index
        .definition_ref("Item", &item_key(item), "definition-r1")
        .ok_or("selected tool")?;
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("clock")?;
    member.item_fence = Some(
        owner
            .current_quest_fence(member.game_session_id)
            .await
            .map_err(debug)?
            .ok_or("tool fence")?
            .item_fence(),
    );
    let command = member.continuity.next_command_id;
    let reply = super::quest_world_callbacks_fixtures::wire(
        owner,
        member,
        command,
        world_object::COMMAND_TYPE_USE_INTENT,
        world_object::encode_item_use_intent(&UseIntent {
            target: UseTarget::ItemByDefinition(definition),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Object(target)),
            use_with_position: None,
        })
        .map_err(debug)?,
    )
    .await?;
    world_object::decode_use_result(&reply).map_err(debug)
}

async fn journal(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    member: &mut AdmittedSession,
    quest_index: u32,
    completed: bool,
    phase: usize,
) -> TestResult {
    let QuestLogView::Line(line) =
        super::full_world_support::journey_log(owner, member, QuestLogQuery::Quest { quest_index })
            .await?
    else {
        return Err("expected journal line".into());
    };
    assert_eq!((line.quest_index, line.completed), (quest_index, completed));
    let [mission] = line.missions.as_slice() else {
        return Err("expected one mission line".into());
    };
    assert_eq!(mission.done, completed);
    let doc: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/journals/r4_to_blind_the_enemy.json"
    )))?;
    let expected = &doc["journals"][0]["missions"][0];
    assert_eq!(mission.mission_index, 0);
    assert_eq!(mission.name, expected["name"].as_str().ok_or("mission")?);
    assert_eq!(
        mission.text,
        expected["stages"][phase - 1]["text"]
            .as_str()
            .ok_or("stage")?
    );
    Ok(())
}

async fn walk(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    member: &mut AdmittedSession,
    goal: Position,
) -> TestResult {
    let here = position(owner, member).await?;
    let start = (here.x, here.y, i32::from(here.floor));
    let end = (i32::from(goal.x), i32::from(goal.y), -i32::from(goal.floor));
    for (direction, landing) in
        super::alawars_vault_journey_fixtures::route(owner, start, end, false)?
    {
        eprintln!("Eroth STEP {direction:?} to {landing:?}");
        super::desert_earned_route_fixtures::step(owner, member, direction).await?;
    }
    assert_eq!(
        position(owner, member).await?,
        super::quest_world_callbacks_fixtures::local(goal)
    );
    Ok(())
}

async fn position(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    member: &AdmittedSession,
) -> TestResult<crate::foundation::MovementLocalPosition> {
    Ok(owner
        .runtime
        .lock()
        .await
        .read_actor_position(member.runtime_actor.ok_or("actor")?)
        .map_err(debug)?
        .position())
}
