//! Refusals from the composed STEP authority leave tutorial progress and notices alone.
use super::fixture::{Harness, debug, id, run};
use super::tutorial_vitals_fixture::{admit, native_asset_revisions, publish_native_activation};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::character_build::{BuildFormula, BuildOccurrence};
use crate::durability::character_last_position::LastPositionCell;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::npc_travel::{PendingArrival, TravelOccurrence};
use crate::foundation::{CommandId, CommandRef, MovementLocalPosition, WorldId};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::gameplay_transport::newhaven_travel::{Departure, Invocation};
use crate::gameplay_transport::npc_travel::{FrozenTravel, TravelCapture, TravelHoldSlot};
use crate::gameplay_transport::vocation_choice::{RetainedNpcVocation, vocation_choice_request};
use oteryn_gameplay_quests::tutorial::{FORCEFIELD_ARRIVAL, ISLET_TEMPLE};
use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

#[test]
fn pending_tutorial_vocation_rejects_step_without_hint_or_progress() -> TestResult {
    refusal(
        Case::Vocation,
        "pending_tutorial_vocation_rejects_step_without_hint_or_progress",
    )
}

#[test]
fn pending_newhaven_travel_rejects_step_without_hint_or_progress() -> TestResult {
    refusal(
        Case::Travel,
        "pending_newhaven_travel_rejects_step_without_hint_or_progress",
    )
}

#[test]
fn missing_current_tutorial_fence_rejects_step_without_hint_or_progress() -> TestResult {
    refusal(
        Case::Fence,
        "missing_current_tutorial_fence_rejects_step_without_hint_or_progress",
    )
}

#[test]
fn failed_tutorial_position_reconciliation_rejects_step_without_hint_or_progress() -> TestResult {
    refusal(
        Case::Reconcile,
        "failed_tutorial_position_reconciliation_rejects_step_without_hint_or_progress",
    )
}

#[derive(Clone, Copy)]
enum Case {
    Vocation,
    Travel,
    Fence,
    Reconcile,
}

fn refusal(case: Case, name: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        run(async |admin| {
            let h = Harness::create_newhaven(admin, "tutorial_step_refusal").await?;
            let request = prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let world = WorldId::decode(&id(42)).map_err(debug)?;
            let (controller, pin) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    world,
                    "content-1",
                )?;
            publish_native_activation(&h, &pin).await?;
            let active = controller.active().ok_or("active generation")?;
            native_asset_revisions(&h, active).await?;
            let room = pin.qualified_room().clone();
            let channel_pin = ChannelContentPin::from_activation(
                world,
                pin.activation_sequence(),
                pin.identity().server_artifact_digest(),
                pin.identity().client_artifact_digest(),
                pin.frame_binding().digest(),
                room.map_revision_digest(),
                ISLET_TEMPLE,
            );
            let deps = Dependencies::with_content(
                channel_pin,
                room,
                crate::spell::cast::v1_spell_book().map_err(debug)?,
            )?;
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(active);
            let mut admitted = deps.admitted;
            Box::pin(owner.admit_progression_session(&mut admitted)).await;
            admit(&owner, &deps, &request).await?;
            let session = admitted.game_session_id;
            let fence = owner
                .current_quest_fence(session)
                .await
                .map_err(debug)?
                .ok_or("gameplay fence")?;
            let before = stored_progress(&h, fence).await?;
            assert!(owner.tutorial_enabled().await);
            assert!(owner.take_tutorial_notice(session).is_none());
            match case {
                Case::Vocation => {
                    let formula = active
                        .native_gameplay()
                        .and_then(|native| native.training_formula())
                        .ok_or("vocation formula")?;
                    let before = h
                        .root
                        .read_character_build_state(&authority, fence.character_id)
                        .await
                        .map_err(debug)?;
                    let request = vocation_choice_request(
                        BuildOccurrence::from_bytes(id(88)).map_err(debug)?,
                        before,
                        "knight",
                        formula,
                        None,
                    )
                    .map_err(debug)?;
                    assert!(owner.states.tutorial_sessions.retain_vocation(
                        session,
                        RetainedNpcVocation {
                            fence,
                            request,
                            formula_digest: formula.digest(),
                        }
                    ));
                }
                Case::Travel => hold_departure(&deps, &owner, fence).await?,
                Case::Fence => {
                    let binding = admitted.controller.ok_or("controller")?;
                    FreshAdmissionStore::from_root(h.root.clone())
                        .release_logout_session(
                            session,
                            &crate::gameplay_transport::canonical_uuid(&binding.account_id),
                            binding.transport,
                        )
                        .await
                        .map_err(debug)?;
                    assert!(
                        owner
                            .current_quest_fence(session)
                            .await
                            .map_err(debug)?
                            .is_none()
                    );
                }
                Case::Reconcile => {
                    // Place on the island with the islet milestone still stored, then make the
                    // tutorial row unreadable to the real reconciliation transaction.
                    position_on_island(&deps).await?;
                    sqlx::query(
                        "ALTER TABLE game_character_tutorial RENAME TO hidden_tutorial_progress",
                    )
                    .execute(&h.pool)
                    .await?;
                }
            }
            let position = deps
                .runtime
                .lock()
                .await
                .read_actor_position(deps.actor)
                .map_err(debug)?
                .position();
            let direction = if matches!(case, Case::Reconcile) {
                StepDirection::East
            } else {
                StepDirection::West
            };
            let (outcome, wait) = owner.paced_step(deps.actor, session, direction).await;
            if matches!(case, Case::Reconcile) {
                sqlx::query(
                    "ALTER TABLE hidden_tutorial_progress RENAME TO game_character_tutorial",
                )
                .execute(&h.pool)
                .await?;
            }
            assert_eq!(outcome.disposition, StepDisposition::Rejected);
            assert!(outcome.moved_to.is_none());
            assert!(wait.is_none());
            assert!(owner.take_tutorial_notice(session).is_none());
            assert_eq!(
                deps.runtime
                    .lock()
                    .await
                    .read_actor_position(deps.actor)
                    .map_err(debug)?
                    .position(),
                position
            );
            assert_eq!(stored_progress(&h, fence).await?, before);
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            println!("POSTGRES_CASE_COMPLETED {name}");
            Ok(())
        })
    })
}

async fn stored_progress(
    h: &Harness,
    fence: CurrentCharacterGameplayFence,
) -> TestResult<(i64, i16, bool, bool, bool)> {
    Ok(sqlx::query_as("SELECT version,step,hunting,corruptor,pending_islet FROM game_character_tutorial WHERE character_id=encode($1,'hex')::uuid")
        .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&h.pool).await?)
}

async fn position_on_island(deps: &Dependencies) -> TestResult {
    let mut runtime = deps.runtime.lock().await;
    let mut movement = runtime.borrow_movement_position();
    let mut at = movement.read(deps.actor).map_err(debug)?;
    let (x, y, floor) = FORCEFIELD_ARRIVAL;
    for x in at.position().x + 1..=x {
        at = movement
            .commit_cardinal(at, MovementLocalPosition { x, ..at.position() })
            .map_err(debug)?;
    }
    for y in at.position().y + 1..=y {
        at = movement
            .commit_cardinal(at, MovementLocalPosition { y, ..at.position() })
            .map_err(debug)?;
    }
    assert_eq!(at.position(), MovementLocalPosition { x, y, floor });
    Ok(())
}

async fn hold_departure(
    deps: &Dependencies,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    fence: CurrentCharacterGameplayFence,
) -> TestResult {
    let route = crate::content::newhaven_travel::NewhavenRoute::Seagull;
    let session = deps.admitted.game_session_id;
    let mut runtime = deps.runtime.lock().await;
    let position = runtime.read_actor_position(deps.actor).map_err(debug)?;
    let capture = TravelCapture {
        session: fence.item_fence(),
        content: position.context(),
        position_revision: position.revision(),
    };
    let (x, y, floor) = route.destination();
    let frozen = FrozenTravel {
        command: CommandRef::new(session, CommandId::new(1).map_err(debug)?),
        npc: "oteryn:npc.a_seagull".into(),
        route: route.key().into(),
        fare: 0,
        arrival: PendingArrival {
            occurrence: TravelOccurrence::from_bytes(id(77)).map_err(debug)?,
            world_id: deps.admitted.world_id,
            destination: LastPositionCell { x, y, floor },
        },
    };
    let work = runtime.issue_owner_work().map_err(debug)?;
    let mut slot = TravelHoldSlot::default();
    slot.start(
        frozen.clone(),
        capture.clone(),
        work,
        runtime.owner_fence().map_err(debug)?,
        std::time::Instant::now(),
    )
    .map_err(debug)?;
    owner
        .states
        .newhaven_travel
        .holds
        .lock()
        .map_err(debug)?
        .insert(
            session,
            Invocation {
                actor: deps.actor,
                npc: EntityRef {
                    identity: id(76),
                    generation: 1,
                },
                capture,
                frozen,
                route: Departure::Tutorial(route),
                refusal: None,
                slot,
                committed: false,
                placed: None,
            },
        );
    assert!(owner.states.newhaven_travel.held(session));
    Ok(())
}
