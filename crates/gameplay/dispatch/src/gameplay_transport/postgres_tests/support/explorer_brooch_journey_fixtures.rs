//! Fresh bootstrap, journal, and durable custody checks for retained-map chest journeys.
use super::fixture::{Harness, debug, id};
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{
    ExactActorRef, GameSessionId, MovementLocalPosition, WorldId,
    fresh_admission_durability::FreshAdmissionCommitRequestV1,
};
use crate::gameplay_transport::AdmissionRetryBudget;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority, LogoutReply, SessionContinuity,
};
use crate::gameplay_transport::quest_log::QuestLogLines;
use crate::map::overlay::TilePos;
use crate::map::view::MapFacts;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state, log::loader::load_embedded_quest_log,
};
use oteryn_protocol_oteryn::quest_log::{
    COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestLogView, decode_quest_log,
    encode_quest_log_query,
};
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
use oteryn_protocol_oteryn::world_spatial::StepDirection;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(super) const fn cell(x: u16, y: u16, z: i8) -> TilePos {
    TilePos { x, y, floor: -z }
}

pub(super) struct Route {
    pub(super) quest: &'static str,
    pub(super) start: TilePos,
    pub(super) spawn: Option<(&'static str, TilePos)>,
}

pub(super) fn run(
    name: &'static str,
    route: Route,
    play: impl for<'a, 'f, 's> AsyncFnOnce(
        &mut ComposedFreshAdmission<'a, 'f, 's>,
        &Harness,
        AdmittedSession,
        Option<usize>,
    ) -> TestResult
    + Send
    + 'static,
) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, name, false, false).await?;
        eprintln!("POSTGRES_DATABASE_STARTED {name}");
        let result = async {
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
            let world_id = WorldId::decode(&id(42)).map_err(debug)?;
            let (controller, activation) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(world_id, "content-1")?;
            let generation = controller.active().ok_or("production generation")?;
            let native = generation.native_gameplay().ok_or("native catalogue")?;
            // Compile the whole retained region containing the entry. The
            // commands below validate the actual route through all its floors.
            let world = super::source_world_crop::compiled_regions(
                route.start, route.start, route.start, native,
            )?;
            let cells = world.movement_cells(activation.qualified_room().movement_cells()).map_err(debug)?;
            let frame = world.frame_binding_digest(world_id);
            let map = world.map_revision_digest();
            let (x, y, floor) = local_tuple(route.start);
            let entry = activation.qualified_room().bundle_view(
                cells.clone(), frame, map, crate::content::NativeEntryStart { x, y, floor },
            ).ok_or("source bundle admission room")?;
            let pin = ChannelContentPin::from_activation(
                world_id, 1, generation.identity().server_artifact_digest(),
                generation.identity().client_artifact_digest(), frame, map, (x, y, floor),
            );
            let mut deps = Dependencies::with_content_and_capacity(
                pin, activation.qualified_room().clone(), crate::spell::cast::v1_spell_book().map_err(debug)?, 4,
            )?;
            if let Some((creature, position)) = route.spawn {
                let runtime = deps.runtime.get_mut();
                native.install_companion_policies(runtime).map_err(debug)?;
                let mut sources = world.activation_spawns(|key| {
                    let policy = runtime.companion_policy(key).ok()?;
                    Some((u64::try_from(policy.maximum_health).ok()?, policy.blocked_by_nearby_players))
                }).ok_or("source creature policies")?;
                sources.retain(|(points, _)| points.iter().any(|point| {
                    point.position == local_tuple(position) && point.creature == creature
                }));
                assert_eq!(runtime.begin_activation_spawn_sources(sources).map_err(debug)?, 1);
                let realized = runtime.realize_activation_spawn_window(0).map_err(debug)?;
                assert_eq!((realized.realized, realized.remaining), (1, 0));
            }
            sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
                .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
            sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
                .bind(id(42).as_slice()).bind(id(43).as_slice())
                .bind(generation.identity().server_artifact_digest().as_slice())
                .bind(generation.identity().client_artifact_digest().as_slice())
                .bind(frame.as_slice()).execute(&h.pool).await?;

            let loaded = load_embedded_quest_state("content-1").map_err(debug)?;
            let log = load_embedded_quest_log(&loaded)?.content;
            let index = log.active().quests().iter().position(|quest| quest.key == route.quest);
            assert!(index.is_none_or(|i| !log.active().quests()[i].shown_in_quest_log));
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(generation);
            owner.rooms = crate::gameplay_transport::SeamRooms::new(Some(&entry), Some(&entry));
            owner.movement_cells = (&cells).into();
            owner.quest_catalogue = Some(Arc::new(loaded.catalogue().clone()));
            owner.quest_log_content = Some(QuestLogLines::new(log).ok_or("quest log bounds")?);

            let request = super::prepare_current_session(&h).await?;
            let player = enter(
                &owner, &h, &request, deps.admitted.game_session_id, deps.actor,
            ).await?;
            assert_at(&owner, &player, route.start).await?;
            play(&mut owner, &h, player, index).await
        }.await;
        let cleanup = h.cleanup().await;
        result?;
        cleanup
    });
    println!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

fn local_tuple(pos: TilePos) -> (i32, i32, i16) {
    (i32::from(pos.x), i32::from(pos.y), -i16::from(pos.floor))
}

async fn enter(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    request: &FreshAdmissionCommitRequestV1,
    session: GameSessionId,
    actor: ExactActorRef,
) -> TestResult<AdmittedSession> {
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    let transport = current.current_transport().ok_or("admitted controller")?;
    let budget = AdmissionRetryBudget::for_root(&session, owner.root);
    let (first_entry, item_fence, position) =
        Box::pin(owner.enter_committed_actor(&budget, request, session, transport, actor)).await;
    assert_eq!(first_entry, FirstEntryOutcome::Positioned);
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "admitted character fence unavailable")?
        .ok_or("admitted character fence")?;
    assert_eq!(item_fence, Some(fence.item_fence()));
    assert!(owner.track_restored(
        session,
        actor,
        &position.ok_or("first entry position")?,
        fence
    ));
    let capabilities = [
        4,
        6,
        oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
        13,
        15,
        16,
        oteryn_protocol_oteryn::attack::CAPABILITY_ATTACK_V1,
        18,
        oteryn_protocol_oteryn::world_spatial::CAPABILITY_DIAGONAL_MOVEMENT_V1,
    ];
    let selected = SelectedCapabilities::select(owner.offered_capabilities(), &capabilities)
        .ok_or("journey capabilities")?;
    assert_eq!(selected.as_slice(), capabilities);
    let admitted = AdmittedSession {
        game_session_id: session,
        world_id: owner.world_id,
        channel_id: owner.channel_id,
        runtime_actor: Some(actor),
        first_entry,
        controller: Some(ControllerBinding {
            transport,
            account_id: id(40),
        }),
        continuity: SessionContinuity {
            connection_generation: current.current_connection_generation().get(),
            selected_capabilities: selected,
            ..SessionContinuity::FRESH
        },
        item_fence,
    };
    owner.admit_quest_session(&admitted).await;
    Ok(admitted)
}

pub(super) async fn relog(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    player: AdmittedSession,
    destination: TilePos,
) -> TestResult<AdmittedSession> {
    let old = player.item_fence.ok_or("initial item fence")?;
    owner.clock_origin -= Duration::from_secs(120);
    assert_eq!(
        owner.logout_session(player).await,
        LogoutReply::Result(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    );
    let (session, request) = super::full_world_support::relogin_request(h).await?;
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reserved = runtime.reserve_fresh_session(session).map_err(debug)?;
        runtime.commit_fresh_session(reserved).map_err(debug)?
    };
    let next = enter(owner, h, &request, session, actor).await?;
    let new = next.item_fence.ok_or("successor item fence")?;
    assert_ne!(next.game_session_id, player.game_session_id);
    assert_eq!(new.character_id, old.character_id);
    assert_eq!(
        new.character_lease_generation,
        old.character_lease_generation + 1
    );
    assert_at(owner, &next, destination).await?;
    Ok(next)
}

pub(super) async fn assert_at(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    player: &AdmittedSession,
    pos: TilePos,
) -> TestResult {
    let (x, y, floor) = local_tuple(pos);
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(player.runtime_actor.ok_or("live actor")?)
            .map_err(debug)?
            .position(),
        MovementLocalPosition { x, y, floor },
    );
    Ok(())
}

pub(super) async fn hidden_log(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    player: &mut AdmittedSession,
    index: Option<usize>,
) -> TestResult {
    let command = player.continuity.next_command_id;
    let payload = encode_quest_log_query(&QuestLogQuery::ListOnly).map_err(debug)?;
    let reply = super::quest_world_callbacks_fixtures::wire(
        owner,
        player,
        command,
        COMMAND_TYPE_QUEST_LOG_QUERY,
        payload,
    )
    .await?;
    let Some(QuestLogView::List(entries)) = decode_quest_log(&reply).map_err(debug)?.view else {
        return Err("expected a quest log list".into());
    };
    assert!(index.is_none_or(|i| entries.iter().all(|row| row.quest_index as usize != i)));
    Ok(())
}

pub(super) async fn walk(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    player: &mut AdmittedSession,
    segments: &[(StepDirection, usize)],
) -> TestResult {
    for &(direction, count) in segments {
        for _ in 0..count {
            super::annihilator_route_fixtures::step(owner, player, direction).await?;
        }
    }
    Ok(())
}

/// Between authored waypoints, select a path from the same floor table and
/// live collision index dispatch uses. Each selected step still goes over the
/// command connection and must succeed. The caller chooses each quest gate.
pub(super) async fn walk_to(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    player: &mut AdmittedSession,
    target: TilePos,
) -> TestResult {
    let origin = owner
        .runtime
        .lock()
        .await
        .read_actor_position(player.runtime_actor.ok_or("route actor")?)
        .map_err(debug)?
        .position();
    let from = (origin.x, origin.y, i32::from(origin.floor));
    let to = (
        i32::from(target.x),
        i32::from(target.y),
        -i32::from(target.floor),
    );
    for direction in route_steps(owner, from, to)? {
        super::annihilator_route_fixtures::step(owner, player, direction).await?;
    }
    assert_at(owner, player, target).await
}

fn route_steps(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    from: crate::map::floor::Cell,
    to: crate::map::floor::Cell,
) -> TestResult<Vec<StepDirection>> {
    use crate::content::{CollisionClass, LogicalCell};
    use crate::map::floor::{Cell, Ground, player_door_entry_blocked, resolve_landing};
    use crate::movement::CardinalStep;
    use std::collections::{HashMap, VecDeque, hash_map::Entry};

    let cells = owner.movement_cells();
    let map = owner.bundle_map().ok_or("route map")?;
    let ground = |(x, y, z)| {
        let cell = LogicalCell { x, y, z };
        if map.facts.doors_block_player(cell, 1)
            || player_door_entry_blocked(cells, cell, &map.facts)
        {
            return Ground::Blocked;
        }
        match cells.index().lookup(cells.scope(), cell) {
            Ok(CollisionClass::Walkable) => Ground::Walkable,
            Ok(CollisionClass::Blocked) => Ground::Blocked,
            Err(_) => Ground::Absent,
        }
    };
    let within = |p: Cell| {
        (from.0.min(to.0) - 32..=from.0.max(to.0) + 32).contains(&p.0)
            && (from.1.min(to.1) - 32..=from.1.max(to.1) + 32).contains(&p.1)
            && (from.2.min(to.2)..=from.2.max(to.2)).contains(&p.2)
    };
    let directions = [
        (CardinalStep::North, StepDirection::North),
        (CardinalStep::East, StepDirection::East),
        (CardinalStep::South, StepDirection::South),
        (CardinalStep::West, StepDirection::West),
        (CardinalStep::NorthEast, StepDirection::NorthEast),
        (CardinalStep::SouthEast, StepDirection::SouthEast),
        (CardinalStep::SouthWest, StepDirection::SouthWest),
        (CardinalStep::NorthWest, StepDirection::NorthWest),
    ];
    let mut queue = VecDeque::from([from]);
    let mut previous = HashMap::from([(from, (from, StepDirection::North))]);
    while let Some(at) = queue.pop_front() {
        if at == to {
            let mut path = Vec::new();
            let mut at = to;
            while at != from {
                let (prior, direction) = previous[&at];
                path.push(direction);
                at = prior;
            }
            path.reverse();
            return Ok(path);
        }
        for (cardinal, direction) in directions {
            if let Ok(next) = resolve_landing(&map.floors, ground, |_| true, at, cardinal)
                && within(next)
                && let Entry::Vacant(entry) = previous.entry(next)
            {
                entry.insert((at, direction));
                queue.push_back(next);
            }
        }
    }
    Err(format!(
        "no retained walk from {from:?} to {to:?}; visited {} tiles, target is {:?}",
        previous.len(),
        ground(to)
    )
    .into())
}

pub(super) fn chest(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    claim: &str,
) -> TestResult<WorldObjectTarget> {
    let map = owner.bundle_map().ok_or("journey bundle")?;
    let report = crate::content::world_reward_claims::bind_embedded_reward_claims(
        map.overlay.base().as_ref(),
        &|_| true,
    )?;
    let served = report
        .served
        .iter()
        .find(|row| row.key.as_str() == claim)
        .ok_or_else(|| format!("unbound journey claim {claim}"))?;
    let [placement] = served.placements.as_slice() else {
        return Err(format!("expected one placement for {claim}").into());
    };
    let mut target = map.overlay.base().digest().to_vec();
    target.extend_from_slice(&placement.bundle_placement_key.to_be_bytes());
    Ok(WorldObjectTarget {
        placement: target,
        expected_revision: map.facts.object_revision(placement.bundle_placement_key),
    })
}

pub(super) async fn use_expect(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    player: &mut AdmittedSession,
    object: &WorldObjectTarget,
    expected: UseDisposition,
) -> TestResult {
    assert_eq!(
        super::annihilator_route_fixtures::use_target(owner, player, object).await?,
        expected
    );
    Ok(())
}

pub(super) type RewardRow = (String, String, i64, Option<i32>, Vec<u8>);

pub(super) async fn rewards(h: &Harness, player: &AdmittedSession) -> TestResult<Vec<RewardRow>> {
    let fence = player.item_fence.ok_or("reward fence")?;
    Ok(sqlx::query_as(
        "SELECT r.claim_production_key, i.definition_production_key, i.quantity::bigint,
                k.key_number, uuid_send(i.item_instance_id)
           FROM game_quest_callback_carried(encode($1,'hex')::uuid, encode($2,'hex')::uuid) c
           JOIN game_item_instances i ON i.item_instance_id = c.item
           JOIN game_reward_claim_mint_receipts r ON r.item_instance_id = i.item_instance_id
           LEFT JOIN game_item_keys k ON k.item_instance_id = i.item_instance_id
          ORDER BY r.claim_production_key",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(player.world_id.as_bytes().as_slice())
    .fetch_all(&h.pool)
    .await?)
}

pub(super) async fn claims(
    h: &Harness,
    player: &AdmittedSession,
    expected: &[&str],
    consumed: i64,
) -> TestResult {
    let fence = player.item_fence.ok_or("claim fence")?;
    let character = fence.character_id.as_bytes().as_slice();
    let keys: Vec<String> = sqlx::query_scalar(
        "SELECT claim_production_key FROM game_reward_claims
         WHERE character_id = encode($1,'hex')::uuid ORDER BY claim_production_key",
    )
    .bind(character)
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(keys, expected);
    let states: Vec<(String, i64)> = sqlx::query_as(
        "SELECT state, count(*) FROM game_character_quest_obligations
         WHERE character_id = encode($1,'hex')::uuid GROUP BY state ORDER BY state",
    )
    .bind(character)
    .fetch_all(&h.pool)
    .await?;
    let expected_states = (consumed > 0).then_some(("CONSUMED".to_owned(), consumed));
    assert_eq!(states, expected_states.as_slice());
    Ok(())
}

pub(super) async fn assert_progress(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    player: &AdmittedSession,
    quest: &str,
    complete: bool,
    tracks: &[(&str, Option<i64>)],
) -> TestResult {
    let fence = player.item_fence.ok_or("quest fence")?;
    let state = h
        .root
        .read_character_quest_state(owner.character, fence.character_id)
        .await
        .map_err(debug)?;
    assert_eq!(
        state.states().get(quest).is_some_and(|row| row.completed),
        complete
    );
    for &(track, value) in tracks {
        assert_eq!(state.tracks().get(track).copied(), value, "{track}");
    }
    Ok(())
}

pub(super) async fn use_key(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    player: &mut AdmittedSession,
    position: TilePos,
    definition: &str,
    copies: usize,
) -> TestResult {
    use oteryn_protocol_oteryn::world_object::{
        MapUseTarget, UseIntent, UseTarget, encode_item_use_intent,
    };
    let reference = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|items| items.definition_ref("Item", definition, "definition-r1"))
        .ok_or("key definition")?;
    let target = super::questpc8_authored_programmes_fixtures::object_target(owner, position, 1)?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(target)),
        use_with_position: None,
    })
    .map_err(debug)?;
    // The protocol selects carried handles by definition. Two copper keys
    // share a definition, so the key owner may first reject the wrong number.
    for offset in 0..copies {
        owner.clock_origin -= Duration::from_secs(2);
        let (next, disposition, _) = super::item_craft_fixtures::exchange_selected(
            owner,
            *player,
            player.continuity.next_command_id,
            &payload,
            Some(reference),
            offset,
        )
        .await?;
        *player = next;
        if disposition == UseDisposition::Committed {
            return Ok(());
        }
        assert_eq!(
            disposition,
            UseDisposition::KeyMismatch,
            "lock at {position:?}"
        );
    }
    Err(format!("no carried key opened {position:?}").into())
}
