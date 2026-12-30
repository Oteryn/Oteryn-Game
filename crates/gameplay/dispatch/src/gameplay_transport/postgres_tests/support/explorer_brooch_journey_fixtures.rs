//! Shared admission, movement, and durable reward checks for the three native journeys.
#![allow(
    dead_code,
    reason = "the auto-mounted support module can land in a shard with none of its journey callers"
)]
use super::classic_quest_native_fixtures;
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
use crate::map::view::{MapFacts, placement_key};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state, log::loader::load_embedded_quest_log,
};
use oteryn_protocol_oteryn::quest_log::{
    COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestLogView, decode_quest_log,
    encode_quest_log_query,
};
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1,
    COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, StepDisposition,
    decode_step_result_profile, encode_step_intent,
};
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
    use super::kill_reward_e2e_fixtures::scenario_thread::{
        LARGE_STACK_BYTES, run_async_with_stack, with_fixture,
    };
    run_async_with_stack(LARGE_STACK_BYTES, async move |admin| {
        let h = Harness::create_with_admission_seed(admin, &name.replace('-', "_"), false, false)
            .await?;
        eprintln!("POSTGRES_DATABASE_STARTED {name}");
        with_fixture(h, async move |h| play_route(h, name, route, play).await).await
    })?;
    println!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?}",
        started.elapsed()
    );
    Ok(())
}

async fn play_route(
    h: &Harness,
    name: &str,
    route: Route,
    play: impl for<'a, 'f, 's> AsyncFnOnce(
        &mut ComposedFreshAdmission<'a, 'f, 's>,
        &Harness,
        AdmittedSession,
        Option<usize>,
    ) -> TestResult,
) -> TestResult {
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("production generation")?;
    let native = generation.native_gameplay().ok_or("native catalogue")?;
    let world = if route.spawn.is_some() {
        // Keep the spawn family for the source sewer rat.
        super::source_world_crop::compiled_region(route.start, route.start, route.start, native)?
    } else {
        classic_quest_native_fixtures::world(native, name, position(route.start))?
    };
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = world.frame_binding_digest(world_id);
    let map = world.map_revision_digest();
    let (x, y, floor) = local_tuple(route.start);
    let entry = activation
        .qualified_room()
        .bundle_view(
            cells.clone(),
            frame,
            map,
            crate::content::NativeEntryStart { x, y, floor },
        )
        .ok_or("source bundle admission room")?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        activation.activation_sequence(),
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        map,
        (x, y, floor),
    );
    let mut deps = Dependencies::with_content_and_capacity(
        pin,
        activation.qualified_room().clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        // The player, the placed resident and the four Parchment Room demons, with spares.
        8,
    )?;
    if let Some((creature, position)) = route.spawn {
        let runtime = deps.runtime.get_mut();
        native.install_companion_policies(runtime).map_err(debug)?;
        let mut sources = world
            .activation_spawns(|key| {
                let policy = runtime.companion_policy(key).ok()?;
                Some((
                    u64::try_from(policy.maximum_health).ok()?,
                    policy.blocked_by_nearby_players,
                ))
            })
            .ok_or("source creature policies")?;
        for (points, _) in &mut sources {
            points.retain(|point| {
                point.position == local_tuple(position) && point.creature == creature
            });
        }
        sources.retain(|(points, _)| !points.is_empty());
        assert_eq!(
            runtime
                .begin_activation_spawn_sources(sources)
                .map_err(debug)?,
            1
        );
        let realized = runtime.realize_activation_spawn_window(0).map_err(debug)?;
        assert_eq!((realized.realized, realized.remaining), (1, 0));
    }
    sqlx::query(
        "INSERT INTO game_control_scope_grants
         VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)",
    )
    .bind(id(42).as_slice())
    .bind(id(43).as_slice())
    .execute(&h.pool)
    .await?;
    sqlx::query(
        "SELECT game_content_record_activation(
            encode($1,'hex')::uuid, encode($2,'hex')::uuid, $3::text::numeric, NULL, $4, $5, $6
        )",
    )
    .bind(id(42).as_slice())
    .bind(id(43).as_slice())
    .bind(activation.activation_sequence().to_string())
    .bind(generation.identity().server_artifact_digest().as_slice())
    .bind(generation.identity().client_artifact_digest().as_slice())
    .bind(frame.as_slice())
    .execute(&h.pool)
    .await?;

    let loaded = load_embedded_quest_state("content-1").map_err(debug)?;
    let log = load_embedded_quest_log(&loaded)?.content;
    let index = log
        .active()
        .quests()
        .iter()
        .position(|quest| quest.key == route.quest);
    assert!(index.is_none_or(|i| !log.active().quests()[i].shown_in_quest_log));
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.rooms = crate::gameplay_transport::SeamRooms::new(Some(&entry), Some(&entry));
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(loaded.catalogue().clone()));
    owner.quest_log_content = Some(QuestLogLines::new(log).ok_or("quest log bounds")?);

    let request = super::prepare_current_session(h).await?;
    let player = enter(
        &owner,
        h,
        &request,
        deps.admitted.game_session_id,
        deps.actor,
    )
    .await?;
    owner.test_step_wait_receipts = Some(true);
    assert_at(&owner, &player, route.start).await?;
    play(&mut owner, h, player, index).await
}

fn position(cell: TilePos) -> Position {
    Position {
        x: cell.x,
        y: cell.y,
        floor: cell.floor,
    }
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
        CAPABILITY_PACED_MOVEMENT_V1,
        15,
        16,
        oteryn_protocol_oteryn::attack::CAPABILITY_ATTACK_V1,
        18,
        CAPABILITY_DIAGONAL_MOVEMENT_V1,
    ];
    let selected = SelectedCapabilities::select(owner.offered_capabilities(), &capabilities)
        .ok_or("journey capabilities")?;
    assert_eq!(selected.as_slice(), capabilities);
    let mut admitted = AdmittedSession {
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
    owner.admit_progression_session(&mut admitted).await;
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
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(120))
        .ok_or("logout clock")?;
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
    super::reward_journey_fixtures::wait_for_journal_query(player).await?;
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

pub(super) async fn step_expect(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    player: &mut AdmittedSession,
    direction: StepDirection,
    expected: StepDisposition,
) -> TestResult {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(2))
        .ok_or("step clock")?;
    let command = player.continuity.next_command_id;
    let reply = super::quest_world_callbacks_fixtures::wire(
        owner,
        player,
        command,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        encode_step_intent(direction),
    )
    .await?;
    assert_eq!(
        decode_step_result_profile(&reply, true, true)
            .map_err(debug)?
            .disposition,
        expected,
        "STEP {direction:?}",
    );
    Ok(())
}

pub(super) async fn walk_to(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    player: &mut AdmittedSession,
    target: TilePos,
) -> TestResult {
    classic_quest_native_fixtures::walk_to(owner, player, position(target), 0).await?;
    assert_at(owner, player, target).await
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

/// The lever inside the Edron Orc Cave entrance opens the stone west of it (Crystal uid 1017).
pub(super) async fn open_edron_orc_cave(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    player: &mut AdmittedSession,
) -> TestResult {
    let at = |x, y| TilePos { x, y, floor: -8 };
    walk_to(owner, player, at(33173, 31897)).await?;
    let map = owner.bundle_map().ok_or("journey bundle")?;
    let key = placement_key(at(33172, 31896), 3).ok_or("orc cave lever")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let lever = WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    };
    use_expect(owner, player, &lever, UseDisposition::Committed).await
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
          ORDER BY r.claim_production_key, i.item_instance_id LIMIT 3",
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
         WHERE character_id = encode($1,'hex')::uuid ORDER BY claim_production_key LIMIT 3",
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
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(2))
        .ok_or("key USE clock")?;
    let (next, disposition, _) = super::item_craft_fixtures::exchange_selected(
        owner,
        *player,
        player.continuity.next_command_id,
        &payload,
        Some(reference),
        0,
    )
    .await?;
    *player = next;
    assert_eq!(
        disposition,
        UseDisposition::Committed,
        "lock at {position:?}"
    );
    Ok(())
}
