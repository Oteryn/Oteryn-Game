//! Published World Soul War reward entry through an ordinary Player STEP.

use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::soul_war_fixtures::{command, current, kill};
use super::srx3_activity_source_fixture::{
    SourceScene, prepare_player, prepare_player_with_operation,
};
use super::srx3_soul_war_world_fixture_fixtures::source_world;
use super::{TestResult, reset};
use crate::durability::quest_state::soul_war::{SOUL_WAR_REWARD_CLAIM, SoulWarCommand};
use crate::durability::{CheckoutOutcome, DurabilityRoot};
use crate::foundation::{MovementFacing, MovementLocalPosition};
use crate::gameplay_transport::paced_movement::{STEP_CALLBACK_BARRIER, StepCallback};
use crate::gameplay_transport::{
    COMMAND_HOLDER_WINDOW, ComposedFreshAdmission, HOLDER_TICKET_REGISTERED,
    connection::{AdmittedSession, ControllerBinding},
};
use crate::map::view::{EntrySource, MapFacts, compose_tile};
use crate::world_party_runtime_postgres_cases::{
    FreshPlayerOwners, committed_fresh_player_from_source_owned,
};
use oteryn_gameplay_quests::quest::soul_war::MINIMUM_LEVEL;
use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};
use std::sync::Arc;
use tokio::sync::Notify;

// Soul War evidence element 296 and moveevent_teleport_entrance_reward.
const APPROACH: MovementLocalPosition = MovementLocalPosition {
    x: 33621,
    y: 31417,
    floor: 10,
};
const GATE: [i32; 3] = [33621, 31416, 10];
const LANDING: [i32; 3] = [33621, 31411, 10];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Case {
    Incomplete,
    Completed,
    OccupiedReturn,
    HolderContention,
}

#[test]
fn srx3_soul_war_actual_world_reward_entry_returns_incomplete_player_postgres() -> TestResult {
    reward_entry(Case::Incomplete)
}

#[test]
fn srx3_soul_war_actual_world_reward_entry_admits_completed_player_postgres() -> TestResult {
    reward_entry(Case::Completed)
}

#[test]
fn srx3_soul_war_actual_world_reward_entry_returns_to_occupied_origin_postgres() -> TestResult {
    reward_entry(Case::OccupiedReturn)
}

#[test]
fn srx3_soul_war_actual_world_reward_entry_retries_busy_holder_before_ack_postgres() -> TestResult {
    reward_entry(Case::HolderContention)
}

fn reward_entry(case: Case) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async move |admin| {
        reset();
        let scene = source_world(APPROACH)?;
        let h =
            Harness::create_with_admission_seed(admin, "srx3_soul_war_reward_entry", false, false)
                .await?;
        scenario_thread::with_fixture(h, async |h| check_reward_entry(h, &scene, case).await).await
    })
}

async fn check_reward_entry(h: &Harness, scene: &SourceScene, case: Case) -> TestResult {
    let completed = matches!(case, Case::Completed | Case::HolderContention);
    let mut deps = scene.dependencies()?;
    assert!(deps.qualified_room.is_none());
    deps.combat_room = Some(scene.room.clone());
    let evidence = super::house_transfer_fixtures::RecoverySource::start(h).await?;
    super::house_transfer_fixtures::prepare_owned_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut owner = deps.owner(h, &authority);
    owner.evidence = &evidence.evidence;
    owner.active_generation = scene.controller.active();
    super::boss_activity_fixtures::issue_content_and_reset(h, &scene.pin).await?;
    let mut admitted = deps.admitted;
    prepare_player(h, &owner, &mut admitted, MINIMUM_LEVEL).await?;
    let peer = if case == Case::OccupiedReturn {
        Some(prepare_peer(h, &owner, admitted).await?)
    } else {
        None
    };
    let actor = admitted.runtime_actor.ok_or("actual World player")?;
    let session = admitted.game_session_id;
    let started = command(&owner, session, 501, SoulWarCommand::Start).await?;
    assert!(started.result.is_ok() && started.state.access());
    if completed {
        // Settle existing fixture death inputs through the real XP and quest owners.
        for (index, boss) in [
            "cruelty",
            "greed",
            "hatred",
            "malice",
            "spite",
            "megalomania_blue",
        ]
        .into_iter()
        .enumerate()
        {
            kill(
                &owner,
                &h.pool,
                session,
                120 + u8::try_from(index)?,
                &format!("oteryn:creature.goshnar_s_{boss}"),
                true,
            )
            .await?;
        }
    }

    let frame = scene
        .controller
        .active()
        .ok_or("actual World active")?
        .qualify_published_world_context(&scene.room, &scene.pin)
        .ok_or("actual current World frame")?
        .source_frame();
    let source = |p: MovementLocalPosition| frame.source_position((p.x, p.y, p.floor));
    let (x, y, floor) = frame
        .physical_position(LANDING)
        .ok_or("reward landing frame")?;
    let landing = MovementLocalPosition { x, y, floor };
    let cells = scene.room.movement_cells();
    assert_eq!(
        cells.index().lookup(
            cells.scope(),
            crate::content::LogicalCell {
                x,
                y,
                z: i32::from(floor)
            }
        ),
        Ok(crate::content::CollisionClass::Walkable),
        "scripted reward landing must be walkable in the published World"
    );
    let map = owner.bundle_map().ok_or("published chest map")?;
    let chest = crate::map::overlay::TilePos {
        x: 33620,
        y: 31400,
        floor: -10,
    };
    let chest_state = || -> TestResult<_> {
        let tile = compose_tile(&map.overlay, &map.facts, chest)
            .map_err(debug)?
            .ok_or("published Soul War chest tile")?;
        let placement = tile
            .entries
            .iter()
            .find_map(|entry| match entry.source {
                EntrySource::Base {
                    ordinal: 1,
                    placement_key,
                    ..
                } if entry.facts.appearance_id == 15487 => Some(placement_key),
                _ => None,
            })
            .ok_or("published Soul War reward placement")?;
        Ok((tile, map.facts.object_revision(placement)))
    };
    let chest_before = chest_state()?;
    let character = current(&owner, session).await?.character_id;
    let read = async || -> TestResult<_> {
        let fence = current(&owner, session).await?;
        let quest = h
            .root
            .read_soul_war_state(&authority, &h.node, fence)
            .await?;
        let pending = h
            .root
            .pending_soul_war_reward(&authority, character)
            .await?;
        let xp = h
            .root
            .read_character_progression(&authority, character)
            .await?
            .ok_or("owned progression")?;
        let inventory = h
            .root
            .read_item_use_inventory(&authority, &h.node, fence.item_fence())
            .await?;
        Ok((
            fence.expected_character_revision,
            quest,
            pending,
            xp,
            (
                inventory.equipment,
                inventory.backpack,
                inventory.nested,
                inventory.keys,
                inventory.fluids,
            ),
        ))
    };
    let before = read().await?;
    let (_, quest, pending, ..) = &before;
    assert_eq!(
        (
            quest.access(),
            quest.completed(),
            quest.reward_claimed(),
            pending.is_some(),
        ),
        (true, completed, false, completed),
        "reward entry depends on completion even with hunt access"
    );
    let origin = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?;
    assert_eq!(
        source(origin.position()),
        Some([APPROACH.x, APPROACH.y, i32::from(APPROACH.floor)])
    );
    let expected = if completed {
        landing
    } else {
        origin.position()
    };

    super::first_step_statics::load_first_step_statics(&owner)?;
    // Observe the canonical translation before the reward handler has a chance to move it.
    let barrier = Arc::new((Notify::new(), Notify::new()));
    let step = DurabilityRoot::with_holder_owner(STEP_CALLBACK_BARRIER.scope(
        (StepCallback::SourceWorld, Arc::clone(&barrier)),
        owner.ordinary_paced_step(actor, session, StepDirection::North, Some(origin), None),
    ));
    tokio::pin!(step);
    tokio::select! {
        () = barrier.0.notified() => {}
        outcome = &mut step => return Err(format!("north STEP ended before SourceWorld: {outcome:?}").into()),
    }
    let entered = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?;
    assert_eq!(
        source(entered.position()),
        Some(GATE),
        "north STEP committed onto the gate"
    );
    eprintln!("SRX3_SOUL_WAR_REWARD_GATE_ENTERED case={case:?}");
    let occupant = if let Some(peer) = peer {
        let peer_actor = peer.runtime_actor.ok_or("actual World peer")?;
        let (moved, _) = owner
            .ordinary_paced_step(
                peer_actor,
                peer.game_session_id,
                StepDirection::West,
                None,
                None,
            )
            .await;
        assert_eq!(moved.disposition, StepDisposition::Moved);
        let runtime = owner.runtime.lock().await;
        let at = runtime.read_actor_position(peer_actor).map_err(debug)?;
        assert_eq!(
            at.position(),
            origin.position(),
            "peer STEP occupies the origin"
        );
        assert!(
            runtime
                .position_occupied_by_other(actor, origin.position())
                .map_err(debug)?
        );
        Some((peer_actor, at))
    } else {
        None
    };
    let holder = if case == Case::HolderContention {
        let holder = tokio::time::timeout(
            COMMAND_HOLDER_WINDOW,
            owner.root.issue_ready_semantic_pass(),
        )
        .await??;
        assert!(matches!(
            owner.root.checkout_semantic_pass().checkout_outcome(),
            CheckoutOutcome::Busy(_)
        ));
        Some(holder)
    } else {
        None
    };
    barrier.1.notify_one();
    if let Some(holder) = holder {
        let registered = Arc::new(Notify::new());
        // Observe tickets only after translation has reached the callback barrier.
        let queued = HOLDER_TICKET_REGISTERED.scope(Arc::clone(&registered), step.as_mut());
        tokio::pin!(queued);
        tokio::select! {
            biased;
            outcome = &mut queued => return Err(format!("STEP acknowledged before retrying the busy holder: {outcome:?}").into()),
            () = registered.notified() => {}
        }
        assert_eq!(
            owner.runtime.lock().await.read_actor_position(actor),
            Ok(entered)
        );
        assert!(owner.states.step_publications.contains(actor, session));
        holder.run(|_, _| Box::pin(async { Ok(()) })).await?;
    }
    let (outcome, _) = loop {
        tokio::select! {
            outcome = &mut step => break outcome,
            () = barrier.0.notified() => barrier.1.notify_one(),
        }
    };
    assert_eq!(outcome.disposition, StepDisposition::Moved);
    let (after, expected_observation) = {
        let runtime = owner.runtime.lock().await;
        let after = runtime.read_actor_position(actor).map_err(debug)?;
        if let Some((peer, at)) = occupant {
            assert_eq!(
                runtime.read_actor_position(peer),
                Ok(at),
                "return preserves the peer"
            );
        }
        let observation = owner
            .wire_observation(&runtime, expected)
            .ok_or("reward STEP observation frame")?;
        (after, observation)
    };

    assert_eq!(
        read().await?,
        before,
        "STEP alone must preserve quest, entitlement, progression and carried inventory"
    );
    let claim_receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_reward_claim_mint_receipts WHERE character_id=encode($1,'hex')::uuid AND claim_production_key=$2",
    )
    .bind(character.as_bytes().as_slice())
    .bind(SOUL_WAR_REWARD_CLAIM)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        claim_receipts, 0,
        "STEP alone must leave no reward claim receipt"
    );
    assert_eq!(
        chest_state()?,
        chest_before,
        "STEP alone must leave the chest unchanged"
    );
    assert_eq!(
        (outcome.moved_to, after.position(), after.facing()),
        (
            Some(expected_observation),
            expected,
            Some(MovementFacing::North)
        ),
        "final STEP observation and authoritative position must agree at the reward exit"
    );
    eprintln!("SRX3_SOUL_WAR_REWARD_ENTRY_POSTGRES_CASE_EXECUTED case={case:?}");
    Ok(())
}

async fn prepare_peer(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    base: AdmittedSession,
) -> TestResult<AdmittedSession> {
    let now = sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
        .fetch_one(&h.pool)
        .await?;
    let (current, operation) = committed_fresh_player_from_source_owned(
        &FreshPlayerOwners {
            root: h.root.clone(),
            node: h.node.clone(),
            recovery: &h.recovery,
        },
        60,
        63,
        171,
        now,
        Some("platform-test"),
    )
    .await?;
    let session = current.current_game_session_id();
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reserved = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
        // Initialize the peer on the adjacent published Ground 28285.
        runtime
            .initialize_pinned_test_position(
                actor,
                MovementLocalPosition {
                    x: APPROACH.x + 1,
                    ..APPROACH
                },
            )
            .map_err(debug)?;
        actor
    };
    let mut admitted = AdmittedSession {
        game_session_id: session,
        runtime_actor: Some(actor),
        controller: Some(ControllerBinding {
            transport: current.current_transport().ok_or("actual peer transport")?,
            account_id: id(63),
        }),
        ..base
    };
    prepare_player_with_operation(h, owner, &mut admitted, MINIMUM_LEVEL, "knight", &operation)
        .await?;
    Ok(admitted)
}
