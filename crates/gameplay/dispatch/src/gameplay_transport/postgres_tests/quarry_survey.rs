//! Exercise the integrated Quarry Survey source with ordinary protocol STEP.
use super::fixture::{Harness, debug, id, run};
use super::l6_paradox_native_fixtures::at;
use super::quest_world_callbacks_fixtures::{local, wire};
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::content::{NativeEntryStart, channel_content_pin::ChannelContentPin};
use crate::durability::{
    quest_state::{QuestCause, QuestTransitionOutcome, QuestTransitionRequest},
    reward_claim_mint::QuestRewardAdmission,
};
use crate::foundation::{CharacterId, CharacterLease, CommandId, CommandRef, WorldId};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::map::{
    boot::BundleWorld,
    floor::{Ground, resolve_landing},
    overlay::TilePos,
};
use crate::movement::CardinalStep;
use oteryn_gameplay_quests::quest::{
    loader, reward_callbacks,
    world_callbacks::{self, Position, Trigger},
};
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_PACED_MOVEMENT_V1, COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection,
    StepDirection::{East, North, South},
    StepDisposition, decode_step_result_profile, encode_step_intent,
};
use std::sync::Arc;

const QUEST: &str = "oteryn:quest.authored.quarry_survey";
const TRACK: &str = "oteryn:quest-progress/quarry-survey/stage";
const ACCEPT: &str = "oteryn:quest-reward/quarry-survey/accept";
const SURFACE: Position = Position {
    x: 32516,
    y: 31027,
    floor: -9,
};
const ENTRY: Position = Position {
    y: 31028,
    ..SURFACE
};
const BELOW: Position = Position {
    floor: -10,
    ..ENTRY
};
const INSPECT: Position = Position {
    x: 32525,
    y: 31025,
    ..BELOW
};
const EXIT: Position = Position { y: 31030, ..BELOW };
const MIN: TilePos = TilePos {
    x: 32514,
    y: 31020,
    floor: -10,
};
const MAX: TilePos = TilePos {
    x: 32537,
    y: 31039,
    floor: -9,
};

fn tile(position: Position) -> TilePos {
    TilePos {
        x: position.x,
        y: position.y,
        floor: position.floor,
    }
}

#[test]
fn quarry_survey_gated_entry_native_egress_and_reentry_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("quarry-survey", || {
        run(async |admin| {
            let h =
                Harness::create_with_admission_seed(admin, "quarry_survey", false, false).await?;
            let result = exercise(&h).await;
            h.cleanup().await?;
            result
        })
    })?;
    println!("POSTGRES_CASE_COMPLETED quarry_survey_gated_entry_native_egress_and_reentry");
    Ok(())
}

async fn exercise(h: &Harness) -> TestResult {
    let fresh = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let world = super::source_world_crop::compiled_region(MIN, MAX, tile(SURFACE), native)?;
    assert_source_world(&world)?;

    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = activated.frame_binding().digest();
    let identity = generation.identity();
    let start = local(SURFACE);
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        identity.server_artifact_digest(),
        identity.client_artifact_digest(),
        frame,
        world.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let room = activated
        .qualified_room()
        .bundle_view(
            cells,
            frame,
            world.map_revision_digest(),
            NativeEntryStart {
                x: start.x,
                y: start.y,
                floor: start.floor,
            },
        )
        .ok_or("Quarry Survey bundle room")?;
    let mut deps = Dependencies::with_content(
        pin,
        room.clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    deps.combat_room = Some(room);
    deps.runtime
        .lock()
        .await
        .initialize_pinned_test_position(deps.actor, start)
        .map_err(debug)?;

    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    let lowered = loader::load_embedded_quest_state("content-1").map_err(debug)?;
    let catalogue = lowered.catalogue();
    let callbacks = world_callbacks::load_for(catalogue)?;
    let entry = callbacks
        .iter()
        .find(|row| row.quest == QUEST && row.selector.position == Some(ENTRY))
        .ok_or("integrated Quarry Survey entry")?;
    let inspect = callbacks
        .iter()
        .find(|row| row.quest == QUEST && row.selector.position == Some(INSPECT))
        .ok_or("integrated Quarry Survey inspection")?;
    assert_eq!(
        (entry.trigger, entry.teleport),
        (Trigger::StepIn, Some(BELOW))
    );
    assert!(entry.is_read_only() && entry.return_on_failure);
    assert_eq!((inspect.trigger, inspect.teleport), (Trigger::StepIn, None));
    assert!(inspect.requires_world_admission);
    assert!(
        callbacks
            .iter()
            .filter(|row| row.quest == QUEST)
            .all(|row| {
                [SURFACE, BELOW, EXIT]
                    .into_iter()
                    .all(|position| !row.selector.matches_position(position))
            })
    );

    let rewards = reward_callbacks::load_for(catalogue)?;
    let accept = rewards.iter().find(|row| row.key == ACCEPT).ok_or(ACCEPT)?;
    let report = rewards
        .iter()
        .find(|row| row.key == "oteryn:quest-reward/quarry-survey/report")
        .ok_or("Quarry Survey report")?;
    let directions = "From the quarry landing go 2 north, 9 east, 1 north";
    assert!(accept.reply.iter().any(|line| line.contains(directions)));
    assert!(report.failure_reply.iter().any(|line| {
        line.contains("If you accepted the survey and still need to check the floor")
            && line.contains(directions)
    }));
    let catalogue = Arc::new(catalogue.clone());
    owner.quest_catalogue = Some(Arc::clone(&catalogue));

    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let session = admitted.game_session_id;
    let fence = owner
        .current_quest_fence_durable(session)
        .await
        .map_err(debug)?
        .ok_or("current fence")?;
    deps.runtime
        .lock()
        .await
        .bind_attacker_lease(
            deps.actor,
            session,
            CharacterLease::new(
                CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    admitted.item_fence = Some(fence.item_fence());
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(admitted.world_id.as_bytes().as_slice()).bind(admitted.channel_id.as_bytes().as_slice())
        .execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
        .bind(admitted.world_id.as_bytes().as_slice()).bind(admitted.channel_id.as_bytes().as_slice())
        .bind(identity.server_artifact_digest().as_slice()).bind(identity.client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            identity.server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[4, 6, 11, CAPABILITY_PACED_MOVEMENT_V1, 15, 18],
    )
    .ok_or("Quarry Survey STEP capabilities")?;

    let state = || {
        h.root
            .read_character_quest_state(&authority, fence.character_id)
    };
    let before = state().await?;
    assert!(!before.tracks().contains_key(TRACK));
    assert_eq!(quest_receipts(h, fence.character_id.as_bytes()).await?, 0);
    step(&mut owner, &mut admitted, South).await?;
    assert_eq!(
        at(&owner, &admitted).await?,
        SURFACE,
        "unaccepted STEP returns to origin"
    );
    assert_eq!(state().await?, before);
    assert_eq!(quest_receipts(h, fence.character_id.as_bytes()).await?, 0);

    // Establish the ordinary predecessor through the canonical reward writer.
    // The separate Neris case exercises the framed conversation itself.
    let fence = super::death_ml_loss_composed_fixtures::current_fence(&owner, session).await?;
    let weights = crate::gameplay_transport::item_ref_admission::NativeItemWeights(native)
        .with_wheel(owner.premium_coordinator);
    let accepted = owner
        .revision_sequencer
        .acquire(fence.character_id)
        .await
        .commit_quest_reward(
            owner.root,
            owner.character,
            owner.holder,
            fence,
            QuestTransitionRequest {
                transition_key: ACCEPT.into(),
                cause: QuestCause::Command(CommandRef::new(
                    session,
                    CommandId::new(950).map_err(debug)?,
                )),
            },
            catalogue,
            QuestRewardAdmission {
                selected_fish: None,
                native,
                weights: &weights,
                fee_payment: None,
                actor_conditions: None,
                carried_use: None,
                creature_use: None,
                peer_use: None,
            },
            &owner.premium_coordinator,
        )
        .await
        .map_err(|error| format!("canonical Quarry acceptance: {error:?}"))?;
    assert!(matches!(accepted, QuestTransitionOutcome::Committed(_)));
    owner.refresh_quest_session(session, false).await;
    let accepted = state().await?;
    assert_eq!(accepted.tracks().get(TRACK), Some(&1));
    assert_eq!(quest_receipts(h, fence.character_id.as_bytes()).await?, 1);

    step(&mut owner, &mut admitted, South).await?;
    assert_eq!(at(&owner, &admitted).await?, BELOW);
    assert_eq!(state().await?, accepted, "entry reads the accepted stage");
    for (direction, steps) in [(North, 2), (East, 9), (North, 1)] {
        for _ in 0..steps {
            step(&mut owner, &mut admitted, direction).await?;
        }
    }
    assert_eq!(at(&owner, &admitted).await?, INSPECT);
    let inspected = state().await?;
    assert_eq!(inspected.tracks().get(TRACK), Some(&2));
    let receipts = quest_receipts(h, fence.character_id.as_bytes()).await?;
    assert_eq!(receipts, 2, "one acceptance and one durable inspection");

    route(&mut owner, &mut admitted, EXIT, &[], SURFACE).await?;
    assert_eq!(state().await?, inspected);
    step(&mut owner, &mut admitted, South).await?;
    assert_eq!(at(&owner, &admitted).await?, BELOW);
    route(&mut owner, &mut admitted, INSPECT, &[EXIT], INSPECT).await?;
    route(&mut owner, &mut admitted, EXIT, &[], SURFACE).await?;
    assert_eq!(state().await?, inspected);
    assert_eq!(
        quest_receipts(h, fence.character_id.as_bytes()).await?,
        receipts
    );
    Ok(())
}

async fn step(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    direction: StepDirection,
) -> TestResult {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("STEP clock")?;
    let command = admitted.continuity.next_command_id;
    let reply = wire(
        owner,
        admitted,
        command,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        encode_step_intent(direction),
    )
    .await?;
    assert_eq!(
        decode_step_result_profile(&reply, true, false)
            .map_err(debug)?
            .disposition,
        StepDisposition::Moved,
        "Quarry Survey STEP {direction:?}"
    );
    Ok(())
}

async fn quest_receipts(h: &Harness, character: &[u8]) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts
         WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2",
    )
    .bind(character)
    .bind(QUEST)
    .fetch_one(&h.pool)
    .await?)
}

async fn route(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    target: Position,
    excluded: &[Position],
    arrival: Position,
) -> TestResult {
    let origin = local(at(owner, admitted).await?);
    let target = local(target);
    assert_eq!(origin.floor, target.floor);
    let excluded: Vec<_> = excluded.iter().copied().map(local).collect();
    let directions = super::srx3_primal_terminal::source_route(
        &owner.movement_cells,
        origin,
        target,
        &excluded,
        false,
    )?;
    assert!(!directions.is_empty());
    assert!(directions.len() <= usize::from(MAX.x - MIN.x + 1) * usize::from(MAX.y - MIN.y + 1));
    for direction in directions {
        step(owner, admitted, direction).await?;
    }
    assert_eq!(at(owner, admitted).await?, arrival);
    Ok(())
}

fn assert_source_world(world: &BundleWorld) -> TestResult {
    let floors = world.floors();
    let ground = |(x, y, z): (i32, i32, i32)| {
        let (Ok(x), Ok(y), Ok(floor)) = (u16::try_from(x), u16::try_from(y), i8::try_from(-z))
        else {
            return Ground::Absent;
        };
        world.qualification_step_ground(TilePos { x, y, floor })
    };
    for position in [SURFACE, ENTRY, BELOW, INSPECT, EXIT] {
        let at = tile(position);
        assert_eq!(
            world.qualification_step_ground(at),
            Ground::Walkable,
            "{at:?}"
        );
        assert!(
            !floors.contains(at),
            "unexpected floor-change item at {at:?}"
        );
        assert_eq!(
            floors.teleport(at),
            (position == EXIT).then_some(tile(SURFACE))
        );
    }
    // Probe the z9 band and its immediate approaches without the Quest callback.
    let inside = |x, y| {
        (i32::from(MIN.x)..=i32::from(MAX.x)).contains(&x)
            && (i32::from(MIN.y)..=i32::from(MAX.y)).contains(&y)
    };
    for x in MIN.x - 1..=MAX.x + 1 {
        for y in MIN.y - 1..=MAX.y + 1 {
            let at = TilePos {
                x,
                y,
                floor: ENTRY.floor,
            };
            assert!(
                !floors.teleport(at).is_some_and(|to| {
                    to.floor == BELOW.floor && inside(i32::from(to.x), i32::from(to.y))
                }),
                "raw ingress at {at:?}"
            );
            let origin = (i32::from(x), i32::from(y), 9);
            if ground(origin) != Ground::Walkable {
                continue;
            }
            for direction in [
                CardinalStep::North,
                CardinalStep::East,
                CardinalStep::South,
                CardinalStep::West,
            ] {
                assert!(
                    !resolve_landing(floors, ground, |_| true, origin, direction)
                        .is_ok_and(|(x, y, z)| z == 10 && inside(x, y)),
                    "native floor/portal ingress from {at:?} via {direction:?}"
                );
            }
        }
    }
    Ok(())
}
