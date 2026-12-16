//! One character crosses the Demona level door and claims both rings in the ring room.
//!
//! The source expertise door and the two independent, once-only Demona rewards.
use super::classic_quest_native_fixtures;
use super::annihilator_route_fixtures::{step, use_target};
use super::fixture::{Harness, debug, id, run};
use super::full_world_support::{position, relogin};
use super::quest_world_callbacks_fixtures::wire;
use super::questpc8_authored_programmes_fixtures::object_target;
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::content::{CollisionClass, LogicalCell, channel_content_pin::ChannelContentPin};
use crate::durability::{
    fresh_admission::FreshAdmissionStore, item_mint::TypedDefinitionRef,
    starter_grant::StarterTemplate,
};
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{
        ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority, LogoutReply,
        SessionContinuity,
    },
    item_ref_admission::NativeItemWeights,
    last_position::AdmissionPosition,
    quest_log::QuestLogLines,
};
use crate::map::{
    floor::{Ground, resolve_landing},
    overlay::TilePos,
};
use crate::movement::CardinalStep;
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state, log::loader::load_embedded_quest_log,
};
use oteryn_protocol_oteryn::quest_log::{
    COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestLogView, decode_quest_log,
    encode_quest_log_query,
};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::StepDirection::{East, North, South, West};
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

const QUEST: &str = "oteryn:quest.demona_ring_quest";
const GATE: TilePos = tile(32483, 31722, -15);
// Approach from the Griffin Shield room, on the unchecked side of the gate.
const START: TilePos = tile(32484, 31722, -15);
// The main room, the northeastern descent into the long hallway, and the treasure floor.
const LANDINGS: [TilePos; 3] = [
    tile(32500, 31676, -14),
    tile(32508, 31655, -15),
    tile(32504, 31576, -14),
];
// Crystal chest.lua (201189f8), lines 1555–1569.
const CHESTS: [(TilePos, &str, &str); 2] = [
    (
        tile(32504, 31596, -14),
        "oteryn:reward-claim.kv.demonaring1",
        "oteryn:item.tibia.i3049",
    ),
    (
        tile(32515, 31596, -14),
        "oteryn:reward-claim.kv.demonaring2",
        "oteryn:item.tibia.i3051",
    ),
];

const fn tile(x: u16, y: u16, floor: i8) -> TilePos {
    TilePos { x, y, floor }
}

#[test]
fn demona_ring_from_demona_gate_through_both_ring_chests() -> TestResult {
    classic_quest_native_fixtures::run("demona-ring-journey")
}

#[test]
fn demona_ring_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("demona-ring", || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "demona_ring", false, false).await?;
            let result = journey(&h).await;
            h.cleanup().await?;
            result
        })
    })?;
    eprintln!("POSTGRES_CASE_COMPLETED demona_ring_full_journey");
    Ok(())
}

async fn journey(h: &Harness) -> TestResult {
    let loaded = load_embedded_quest_state("content-1").map_err(debug)?;
    let catalogue = Arc::new(loaded.catalogue().clone());
    let journal = load_embedded_quest_log(&loaded)?.content;
    let quests = journal.active().quests();
    let index = quests.iter().position(|quest| quest.key == QUEST);
    assert!(index.is_none_or(|index| !quests[index].shown_in_quest_log));
    let log = QuestLogLines::new(journal).ok_or("quest log bounds")?;

    let request = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let mut admitted = deps.admitted;
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            admitted.world_id,
            "content-1",
        )?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &activation).await?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    // Include the two placement regions split by x=32512. The compiler loads all floors.
    let world = super::source_world_crop::compiled_regions(
        START,
        tile(CHESTS[1].0.x, GATE.y, GATE.floor),
        START,
        native,
    )?;
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        activation.frame_binding().digest(),
        world.map_revision_digest(),
        (
            i32::from(START.x),
            i32::from(START.y),
            -i16::from(START.floor),
        ),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        admitted.world_id,
        admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        2,
        pin,
    )
    .map_err(debug)?;
    let store = FreshAdmissionStore::from_root(h.root.clone());
    let current = store.current_session(admitted.game_session_id).await?;
    let reservation = runtime
        .reserve_fresh_session(admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    runtime
        .bind_attacker_lease(
            deps.actor,
            admitted.game_session_id,
            current.current_character_lease(),
        )
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("initial item fence")?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence,
            generation.identity().server_artifact_digest(),
            request.operation(),
        )
        .await
        .map_err(debug)?;
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence,
            &NativeItemWeights(native),
            &StarterTemplate {
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;

    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(catalogue);
    owner.quest_log_content = Some(log);
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence);
    let capabilities = [4, 6, 11, 15, 16, 18];
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &capabilities)
            .ok_or("journey capabilities")?;
    assert_eq!(
        admitted.continuity.selected_capabilities.as_slice(),
        capabilities,
        "the client must negotiate both base-object USE and its precise refusal"
    );
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;
    deps.initialize(&owner).await;
    let initial = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("initial fence")?;
    assert!(owner.track_restored(
        admitted.game_session_id,
        deps.actor,
        &AdmissionPosition::FirstLogin,
        initial
    ));
    assert_state(h, &owner, &mut admitted, index, 0).await?;

    let level = required_level()?;
    super::questpc6_fibula_route_fixtures::level(&owner, &mut admitted, level - 1).await?;
    let gate = object_target(&owner, GATE, 1)?;
    assert_eq!(
        use_target(&mut owner, &mut admitted, &gate).await?,
        UseDisposition::Locked
    );
    assert_eq!(actor_tile(&owner, &admitted).await?, START);
    assert_state(h, &owner, &mut admitted, index, 0).await?;
    super::questpc6_fibula_route_fixtures::level(&owner, &mut admitted, level).await?;
    let gate = object_target(&owner, GATE, 1)?;
    assert_eq!(
        use_target(&mut owner, &mut admitted, &gate).await?,
        UseDisposition::Committed
    );
    assert_eq!(actor_tile(&owner, &admitted).await?, GATE);
    assert_state(h, &owner, &mut admitted, index, 0).await?;

    for landing in LANDINGS {
        walk_to(&mut owner, &mut admitted, landing).await?;
        assert_state(h, &owner, &mut admitted, index, 0).await?;
    }
    for (offset, &(chest, _, _)) in CHESTS.iter().enumerate() {
        walk_to(
            &mut owner,
            &mut admitted,
            tile(chest.x, chest.y - 1, chest.floor),
        )
        .await?;
        let target = object_target(&owner, chest, 1)?;
        assert_eq!(
            use_target(&mut owner, &mut admitted, &target).await?,
            UseDisposition::Committed
        );
        assert_state(h, &owner, &mut admitted, index, offset + 1).await?;
    }
    let saved = actor_tile(&owner, &admitted).await?;
    let mut successor = reconnect(h, &deps, &owner, admitted).await?;
    let next = owner
        .current_quest_fence(successor.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("successor fence")?;
    assert_eq!(next.character_id, initial.character_id);
    assert_eq!(
        next.character_lease_generation,
        initial.character_lease_generation + 1
    );
    assert_eq!(actor_tile(&owner, &successor).await?, saved);
    assert_state(h, &owner, &mut successor, index, CHESTS.len()).await?;

    for (chest, _, _) in CHESTS {
        walk_to(
            &mut owner,
            &mut successor,
            tile(chest.x, chest.y - 1, chest.floor),
        )
        .await?;
        let target = object_target(&owner, chest, 1)?;
        assert_eq!(
            use_target(&mut owner, &mut successor, &target).await?,
            UseDisposition::NothingToUse
        );
        assert_state(h, &owner, &mut successor, index, CHESTS.len()).await?;
    }
    Ok(())
}

fn required_level() -> TestResult<u32> {
    let shard: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/definitions/quests-00000-00099.json",
    )))?;
    let row = &shard["records"][22]["definition"];
    assert_eq!(row["identity"]["key"], QUEST);
    assert_eq!(row["shown_in_quest_log"], false);
    assert_eq!(row["requirements"]["premium"], false);
    assert_eq!(
        row["claims"]
            .as_array()
            .ok_or("Demona claims")?
            .iter()
            .map(|claim| claim["key"].as_str())
            .collect::<Vec<_>>(),
        CHESTS.map(|(_, claim, _)| Some(claim)),
    );
    Ok(row["requirements"]["min_level"]
        .as_u64()
        .ok_or("Demona minimum level")?
        .try_into()?)
}

async fn assert_state(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    index: Option<usize>,
    claimed: usize,
) -> TestResult {
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("quest fence")?;
    let state = h
        .root
        .read_character_quest_state(owner.character, fence.character_id)
        .await
        .map_err(debug)?;
    assert_eq!(
        state
            .states()
            .get(QUEST)
            .is_some_and(|state| state.completed),
        claimed == CHESTS.len(),
    );
    for (i, (_, claim, _)) in CHESTS.iter().enumerate() {
        let marker = claim
            .trim_start_matches("oteryn:reward-claim.")
            .replace('.', "/");
        let track = format!("oteryn:quest-progress/{marker}/claimed");
        assert_eq!(
            state.tracks().get(&track).copied(),
            (i < claimed).then_some(1),
            "{track}"
        );
    }
    let claims: Vec<String> = sqlx::query_scalar(
        "SELECT claim_production_key FROM game_reward_claims
         WHERE character_id = encode($1,'hex')::uuid ORDER BY claim_production_key LIMIT 3",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        claims,
        CHESTS[..claimed]
            .iter()
            .map(|(_, claim, _)| *claim)
            .collect::<Vec<_>>()
    );
    let obligations: Vec<(String, String)> = sqlx::query_as(
        "SELECT m.claim_production_key, o.state FROM game_reward_claim_mint_receipts m
         JOIN game_character_quest_obligations o
           ON o.claim_game_session_id = m.game_session_id AND o.claim_command_id = m.command_id
         WHERE m.character_id = encode($1,'hex')::uuid
         ORDER BY m.claim_production_key LIMIT 3",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        obligations
            .iter()
            .map(|(key, state)| (key.as_str(), state.as_str()))
            .collect::<Vec<_>>(),
        CHESTS[..claimed]
            .iter()
            .map(|(_, claim, _)| (*claim, "CONSUMED"))
            .collect::<Vec<_>>(),
    );
    let inventory = owner
        .observe_character_inventory(
            admitted.runtime_actor.ok_or("actor")?,
            admitted.game_session_id,
        )
        .await
        .ok_or("admitted backpack")?;
    assert!(inventory.main_backpack.is_some());
    let native_items = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .ok_or("native item index")?;
    let mut expected = CHESTS[..claimed]
        .iter()
        .map(|(_, _, key)| {
            let reference = native_items
                .definition_ref("Item", key, "definition-r1")
                .ok_or("reward definition")?;
            Ok((reference, 1))
        })
        .collect::<TestResult<Vec<_>>>()?;
    let mut actual: Vec<_> = inventory
        .entries
        .iter()
        .map(|entry| (entry.item_definition_ref, entry.count.get()))
        .collect();
    actual.sort_unstable();
    expected.sort_unstable();
    assert_eq!(actual, expected);

    // Probe the production rate window without consuming one of its live slots.
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        loop {
            let mut queries = admitted.continuity.quest_log.queries;
            if queries.admit(tokio::time::Instant::now()) {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await?;
    let command = admitted.continuity.next_command_id;
    let journal = wire(
        owner,
        admitted,
        command,
        COMMAND_TYPE_QUEST_LOG_QUERY,
        encode_quest_log_query(&QuestLogQuery::ListOnly).map_err(debug)?,
    )
    .await?;
    let Some(QuestLogView::List(lines)) = decode_quest_log(&journal).map_err(debug)?.view else {
        return Err("expected the production Quest Log list".into());
    };
    assert!(index.is_none_or(|index| lines.iter().all(|line| line.quest_index as usize != index)));
    Ok(())
}

async fn actor_tile(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: &AdmittedSession,
) -> TestResult<TilePos> {
    let MovementLocalPosition { x, y, floor } =
        position(owner, session.runtime_actor.ok_or("actor")?).await?;
    Ok(tile(x.try_into()?, y.try_into()?, (-floor).try_into()?))
}

async fn walk_to(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    target: TilePos,
) -> TestResult {
    let start = actor_tile(owner, admitted).await?;
    let map = owner.bundle_map().ok_or("committed Demona map")?;
    let start = (
        i32::from(start.x),
        i32::from(start.y),
        -i32::from(start.floor),
    );
    let goal = (
        i32::from(target.x),
        i32::from(target.y),
        -i32::from(target.floor),
    );
    let cells = owner.effective_movement_cells();
    let ground = |(x, y, z)| {
        let at = LogicalCell { x, y, z };
        match cells.index().lookup(cells.scope(), at) {
            Ok(CollisionClass::Walkable) => Ground::Walkable,
            Ok(CollisionClass::Blocked) => Ground::Blocked,
            Err(_) => Ground::Absent,
        }
    };
    let mut queue = VecDeque::from([start]);
    let mut parents = BTreeMap::from([(start, (start, North))]);
    while let Some(cell) = queue.pop_front() {
        if cell == goal {
            let mut at = goal;
            let mut path = Vec::new();
            while at != start {
                let (before, direction) = parents[&at];
                path.push((direction, at));
                at = before;
            }
            for (direction, (x, y, z)) in path.into_iter().rev() {
                step(owner, admitted, direction).await?;
                assert_eq!(
                    actor_tile(owner, admitted).await?,
                    tile(x.try_into()?, y.try_into()?, (-z).try_into()?)
                );
            }
            return Ok(());
        }
        for (direction, cardinal) in [
            (North, CardinalStep::North),
            (East, CardinalStep::East),
            (South, CardinalStep::South),
            (West, CardinalStep::West),
        ] {
            let Ok(next) = resolve_landing(&map.floors, ground, |_| true, cell, cardinal) else {
                continue;
            };
            if let std::collections::btree_map::Entry::Vacant(parent) = parents.entry(next) {
                parent.insert((cell, direction));
                queue.push_back(next);
            }
        }
    }
    Err(format!("source Demona route from {start:?} to {goal:?} is disconnected").into())
}

async fn reconnect(
    h: &Harness,
    deps: &Dependencies,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    old: AdmittedSession,
) -> TestResult<AdmittedSession> {
    assert_eq!(
        owner.logout_session(old).await,
        LogoutReply::Result(oteryn_protocol_oteryn::logout::LogoutResult::Accepted),
    );
    let session = relogin(h).await?;
    assert_ne!(session, old.game_session_id);
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("successor quest fence")?;
    let position = owner.read_admission_position(fence).await.map_err(debug)?;
    assert!(matches!(position, AdmissionPosition::Stored(_)));
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        owner
            .initialize_admitted_position(&mut runtime, actor, session, &position)
            .await
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        actor
    };
    assert!(owner.track_restored(session, actor, &position, fence));
    let mut successor = AdmittedSession {
        game_session_id: session,
        runtime_actor: Some(actor),
        controller: Some(ControllerBinding {
            transport: current.current_transport().ok_or("successor controller")?,
            account_id: id(40),
        }),
        item_fence: Some(fence.item_fence()),
        continuity: SessionContinuity {
            connection_generation: current.current_connection_generation().get(),
            selected_capabilities: old.continuity.selected_capabilities,
            ..SessionContinuity::FRESH
        },
        ..old
    };
    owner.admit_progression_session(&mut successor).await;
    owner.admit_quest_session(&successor).await;
    deps.initialize_player(owner, actor, session).await;
    Ok(successor)
}
