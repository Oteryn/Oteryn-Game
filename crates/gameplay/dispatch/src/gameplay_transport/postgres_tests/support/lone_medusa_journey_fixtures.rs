//! Clear the source Medusa's room and claim the reward from the original pile of bones.
use super::fixture::{Harness, debug, id, run};
use super::quest_world_callbacks_fixtures::{local, wire};
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::content::world_reward_claims::{BoundPlacement, bind_embedded_reward_claims};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{
    ChannelContentPin, GameSessionId, GameSessionState,
    fresh_admission_durability::FreshAdmissionCommitRequestV1,
};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority, LogoutReply, SessionContinuity,
};
use crate::gameplay_transport::last_position::AdmissionPosition;
use crate::gameplay_transport::quest_log::QuestLogLines;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state, log::loader::load_embedded_quest_log,
    world_callbacks::Position,
};
use oteryn_gameplay_world::map::view::MapFacts;
use oteryn_protocol_oteryn::{
    attack::ChaseMode,
    logout::LogoutResult,
    quest_log::{
        COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestLogView, decode_quest_log,
        encode_quest_log_query,
    },
    world_object::{
        COMMAND_TYPE_USE_INTENT, UseDisposition, WorldObjectTarget, decode_use_result,
        encode_use_intent,
    },
};
use std::{sync::Arc, time::Duration};

pub(super) const NAME: &str = "lone_medusa_full_journey";
const QUEST: &str = "oteryn:quest.lone_medusa_quest";
const MEDUSA: &str = "oteryn:creature.medusa";
const SPAWN: (i32, i32, i16) = (32411, 32764, 1);
const START: TilePos = TilePos {
    x: 32411,
    y: 32765,
    floor: -1,
};

pub(super) fn journey() -> TestResult {
    run(async |admin| {
        super::reset();
        let h = Harness::create_with_admission_seed(admin, NAME, false, false).await?;
        super::kill_reward_e2e_fixtures::scenario_thread::with_fixture(h, play).await
    })
}

async fn play(h: &Harness) -> TestResult {
    let records: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/definitions/quests-00000-00099.json"
    )))?;
    let quest = records["records"]
        .as_array()
        .ok_or("quest definitions")?
        .iter()
        .map(|row| &row["definition"])
        .find(|quest| quest["identity"]["key"] == QUEST)
        .ok_or("Lone Medusa definition")?;
    assert_eq!(quest["identity"]["key"], QUEST);
    assert_eq!(quest["kind"], "reward_only");
    assert_eq!(quest["requirements"]["premium"], true);
    assert_eq!(quest["shown_in_quest_log"], false);
    let claims = quest["claims"].as_array().ok_or("Medusa claim list")?;
    assert_eq!(claims.len(), 1);
    let claim = claims[0]["key"].as_str().ok_or("Medusa claim key")?;

    let request = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = super::fence(1)?.runtime_scope.world_id();
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let world = super::source_world_crop::compiled_region(
        TilePos {
            x: 32405,
            y: 32763,
            floor: -1,
        },
        TilePos {
            x: 32413,
            y: 32767,
            floor: -1,
        },
        START,
        native,
    )?;
    let bound = bind_embedded_reward_claims(world.base().as_ref(), &|_| true)?;
    let placements = &bound
        .served
        .iter()
        .find(|row| row.key.as_str() == claim)
        .ok_or("Crystal Medusa reward placement")?
        .placements;
    let [bones] = placements.as_slice() else {
        return Err("expected one pile of bones".into());
    };
    let [reward] = bones.placement.items.as_slice() else {
        return Err("expected one pearl stack".into());
    };
    assert!(bones.contents.is_empty());
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let room = activation
        .qualified_room()
        .bundle_view(
            cells.clone(),
            world.frame_binding_digest(world_id),
            world.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: i32::from(START.x),
                y: i32::from(START.y),
                floor: 1,
            },
        )
        .ok_or("Medusa combat room")?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        world.map_revision_digest(),
        (i32::from(START.x), i32::from(START.y), 1),
    );
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(room.frame_binding().digest().as_slice()).execute(&h.pool).await?;
    let mut deps = Dependencies::with_content_and_capacity(
        pin,
        activation.qualified_room().clone(),
        native.spell_book().clone(),
        8,
    )?;
    deps.combat_room = Some(room);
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
        .ok_or("source spawn policies")?;
    sources.retain(|(points, _)| {
        points
            .iter()
            .any(|point| point.creature == MEDUSA && point.position == SPAWN)
    });
    assert_eq!(
        runtime
            .begin_activation_spawn_sources(sources)
            .map_err(debug)?,
        1
    );
    let spawned = runtime.realize_activation_spawn_window(0).map_err(debug)?;
    assert_eq!((spawned.realized, spawned.remaining), (1, 0));
    let medusa = runtime
        .visible_entities()
        .creatures
        .into_iter()
        .find(|row| runtime.matches_live_creature_identity(row.actor, MEDUSA.as_bytes()))
        .ok_or("native Medusa")?;

    let (consumer, clock, premium_pin, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &premium_pin.activation_id,
            premium_pin.switch_over_us,
            premium_pin.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(premium_pin),
        Some(h.root.clone()),
    );
    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    let log = load_embedded_quest_log(&lowered)?.content;
    let index = log
        .active()
        .quests()
        .iter()
        .position(|row| row.key == QUEST);
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(lowered.catalogue().clone()));
    owner.quest_log_content = Some(QuestLogLines::new(log).ok_or("journal lines")?);
    owner.premium_coordinator = Some(&premium);

    let mut admitted = deps.admitted;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[3, 4, 6, 11, 13, 15, 16, 17, 18, 25],
    )
    .ok_or("Medusa journey capabilities")?;
    let session = admitted.game_session_id;

    // Arrange a classed adventurer before first entry loads the live build and vitals.
    owner.admit_progression_session(&mut admitted).await;
    let (_, build) =
        super::character_build_fixtures::initialize_build(&owner, session, "knight", 119).await?;
    super::qengine_outfit_stories_fixtures::earn_level(&owner, &admitted, &authority, 2000).await?;
    admit(h, &owner, &request, session, &mut admitted, false).await?;
    assert!(owner.session_premium_gate(session).await.premium_current());
    assert_log(&owner, &mut admitted, index).await?;
    let reward_key = reward.item.key().as_str();
    assert_eq!(reward_ledger(h, reward_key).await?, (vec![], vec![]));

    super::annihilator_combat::prepare_supplies(&owner, &admitted, &build, true).await?;
    let xp_before = super::rottin_rewards_fixtures::experience(h).await?;
    super::elvenbane_combat_fixtures::fight(
        &mut owner,
        &mut admitted,
        medusa.actor,
        medusa.generation,
        super::annihilator_combat::KNIGHT_POTION,
        1200,
        ChaseMode::Chase,
    )
    .await?;
    let xp = super::rottin_rewards_fixtures::experience(h).await?;
    assert!(
        xp > xp_before,
        "the real Medusa kill settled combat experience"
    );
    assert_log(&owner, &mut admitted, index).await?;
    assert_eq!(reward_ledger(h, reward_key).await?, (vec![], vec![]));

    // Chase can end at the pile itself. Take the approach from the room entrance
    // so the journey always exercises a wire STEP to the reward.
    super::desert_earned_route_fixtures::walk_to(
        &mut owner,
        &mut admitted,
        Position {
            x: START.x,
            y: START.y,
            floor: START.floor,
        },
    )
    .await?;
    let route = super::desert_earned_route_fixtures::walk_to_adjacent(
        &mut owner,
        &mut admitted,
        local(Position {
            x: bones.cell.x,
            y: bones.cell.y,
            floor: bones.cell.floor,
        }),
    )
    .await?;
    assert!(!route.is_empty());
    assert_eq!(
        use_bones(&mut owner, &mut admitted, bones).await?,
        UseDisposition::Committed
    );
    let expected = (vec![i64::from(reward.count)], vec![claim.to_owned()]);
    assert_eq!(reward_ledger(h, reward_key).await?, expected);
    assert_log(&owner, &mut admitted, index).await?;

    let parked = super::full_world_support::position(&owner, deps.actor).await?;
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(120))
        .ok_or("logout clock")?;
    assert_eq!(
        owner.logout_session(admitted).await,
        LogoutReply::Result(LogoutResult::Accepted)
    );
    let store = FreshAdmissionStore::from_root(h.root.clone());
    let old = store.current_session(session).await?;
    assert_eq!(old.session_state(), GameSessionState::Terminal);
    let (successor, request) = super::full_world_support::relogin_request(h).await?;
    assert_ne!(successor, session);
    let current = store.current_session(successor).await?;
    assert_eq!(current.commit().character_id(), old.commit().character_id());
    assert_eq!(
        current.current_character_lease().generation(),
        old.current_character_lease().generation() + 1
    );
    admit(h, &owner, &request, successor, &mut admitted, true).await?;
    assert_eq!(
        super::full_world_support::position(&owner, admitted.runtime_actor.ok_or("relog actor")?)
            .await?,
        parked
    );
    assert_log(&owner, &mut admitted, index).await?;
    assert_eq!(reward_ledger(h, reward_key).await?, expected);
    assert_eq!(
        use_bones(&mut owner, &mut admitted, bones).await?,
        UseDisposition::NothingToUse
    );
    assert_eq!(reward_ledger(h, reward_key).await?, expected);
    assert_eq!(super::rottin_rewards_fixtures::experience(h).await?, xp);
    Ok(())
}

async fn admit(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    request: &FreshAdmissionCommitRequestV1,
    session: GameSessionId,
    admitted: &mut AdmittedSession,
    restoring: bool,
) -> TestResult {
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    let transport = current.current_transport().ok_or("admission transport")?;
    let actor = if restoring {
        let mut runtime = owner.runtime.lock().await;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        runtime.commit_fresh_session(reservation).map_err(debug)?
    } else {
        admitted.runtime_actor.ok_or("initial actor")?
    };
    let (outcome, item_fence, position) =
        Box::pin(owner.initialize_first_entry(request, session, transport, actor)).await;
    assert_eq!(outcome, FirstEntryOutcome::Positioned);
    let position = position.ok_or("admission position")?;
    assert_eq!(matches!(position, AdmissionPosition::Stored(_)), restoring);
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "gameplay fence")?
        .ok_or("positioned session")?;
    assert!(owner.track_restored(session, actor, &position, fence));
    *admitted = AdmittedSession {
        game_session_id: session,
        runtime_actor: Some(actor),
        first_entry: outcome,
        item_fence,
        controller: Some(ControllerBinding {
            transport,
            account_id: id(40),
        }),
        continuity: SessionContinuity {
            selected_capabilities: admitted.continuity.selected_capabilities,
            connection_generation: current.current_connection_generation().get(),
            ..SessionContinuity::FRESH
        },
        ..*admitted
    };
    owner.admit_progression_session(admitted).await;
    owner.admit_premium(id(40), session);
    owner.admit_quest_session(admitted).await;
    Ok(())
}

async fn use_bones(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    bones: &BoundPlacement,
) -> TestResult<UseDisposition> {
    let map = owner.bundle_map().ok_or("Medusa map")?;
    let key = bones.bundle_placement_key;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let payload = encode_use_intent(&WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    })
    .map_err(debug)?;
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(2))
        .ok_or("USE pacing")?;
    let command = admitted.continuity.next_command_id;
    let reply = wire(owner, admitted, command, COMMAND_TYPE_USE_INTENT, payload).await?;
    decode_use_result(&reply).map_err(debug)
}

async fn assert_log(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    index: Option<usize>,
) -> TestResult {
    super::reward_journey_fixtures::wait_for_journal_query(admitted).await?;
    let request = encode_quest_log_query(&QuestLogQuery::ListOnly).map_err(debug)?;
    let command = admitted.continuity.next_command_id;
    let reply = wire(
        owner,
        admitted,
        command,
        COMMAND_TYPE_QUEST_LOG_QUERY,
        request,
    )
    .await?;
    let Some(QuestLogView::List(entries)) = decode_quest_log(&reply).map_err(debug)?.view else {
        return Err("Medusa journal list".into());
    };
    assert!(
        entries
            .iter()
            .all(|entry| Some(entry.quest_index as usize) != index)
    );
    Ok(())
}

async fn reward_ledger(h: &Harness, reward: &str) -> TestResult<(Vec<i64>, Vec<String>)> {
    let quantities = sqlx::query_scalar(
        "SELECT i.quantity::bigint FROM game_item_container_entries e
         JOIN game_item_instances i USING (item_instance_id)
         WHERE e.character_id=encode($1,'hex')::uuid AND i.lifecycle=1
           AND i.definition_production_key=$2",
    )
    .bind(id(41).as_slice())
    .bind(reward)
    .fetch_all(&h.pool)
    .await?;
    let claims = sqlx::query_scalar(
        "SELECT claim_production_key FROM game_reward_claims
         WHERE character_id=encode($1,'hex')::uuid ORDER BY claim_production_key",
    )
    .bind(id(41).as_slice())
    .fetch_all(&h.pool)
    .await?;
    Ok((quantities, claims))
}
