//! Real admitted Instance death, existing one-item custody, proven return and retirement.
//! Fixture coordinates/content are explicitly authored test data, never gameplay defaults.
use super::fixture::{Harness, debug, id};
use super::{Dependencies, TestResult};
use crate::domain::CharacterRevision;
use crate::durability::activity_handoff::{
    ActivityEnterOutcome, ActivityHandoffOwner, ActivityRefusal, ActivityReturnOutcome,
    ActivityReturnReason, ActivityReturnRequest, RetiringActivity,
};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::durability::character_last_position::{
    FinalLastPosition, LastPositionCell, LastPositionRecord,
};
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::character_revision_sequencer::CharacterRevisionSequencer;
use crate::durability::fresh_admission::{FreshAdmissionStore, OfflineSessionRelease};
use crate::durability::item_decay_retire::ActivityGroundRetirement;
use crate::durability::item_loop_move::{ItemLoopContent, LoopDestination, LoopMoveRequest};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::{
    CurrentCharacterItemFence, ItemDefinitionFacts, ItemStackClass, ItemTransferDestination,
    ItemTransferError, ItemTransferRequest, ItemWeightLookup, ItemWeightRefused,
};
use crate::durability::offline_character::OfflineCharacterError;
use crate::durability::player_death_items::{PlayerDeathDropCause, PlayerDeathItemRequest};
use crate::durability::runtime_scope_assignment::{
    AssignmentCommand, AssignmentOutcome, AssignmentRequest, AssignmentState, ControlActor,
    OperationKey, RuntimeScopeAssignmentWriter,
};
use crate::durability::spell_owner_commit::SpellLane;
use crate::foundation::{
    AuthenticatedTransportRefV1, ChannelContentPin, ChannelRuntimeV1, CommandId, CommandRef,
    GameSessionId, MovementLocalPosition, RuntimeScopeRefV1,
};
use crate::gameplay_transport::death_ml_loss_postgres::death as death_request;
use crate::gameplay_transport::item_fence_of;
use crate::spell::mana_training::CompiledTrainingFormula;
use sqlx::Row;

#[path = "activity_player_death/departed_process.rs"]
mod departed_process;

#[derive(Clone, Copy)]
enum Case {
    RedSkullDrop,
    InstanceLoot,
    Amulet,
    InterruptedDrop,
    DepartedProcessDrop,
}

#[test]
fn activity_player_death_postgres_death_receipt_loss_private_ground_isolation_return_and_retirement()
-> TestResult {
    run_case(Case::RedSkullDrop)
}

#[test]
fn activity_player_death_corpse_allows_manual_and_targeted_instance_loot() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run_with_admin(admin, Case::InstanceLoot, false)
}

#[test]
fn activity_player_death_postgres_amulet_burn_replay_and_pending_obligation() -> TestResult {
    run_case(Case::Amulet)
}

#[test]
fn activity_player_death_postgres_partial_loss_resumes_only_after_proven_owner_loss() -> TestResult
{
    run_case(Case::InterruptedDrop)
}

#[test]
fn activity_player_death_postgres_partial_loss_recovers_through_empty_origin_lifecycle()
-> TestResult {
    run_case(Case::DepartedProcessDrop)
}

#[test]
fn activity_player_death_postgres_corpse_retirement_rejects_commit_and_resumes() -> TestResult
{
    run_case_with_retirement_fault(Case::RedSkullDrop, true)
}

fn run_case(case: Case) -> TestResult {
    run_case_with_retirement_fault(case, false)
}

fn run_case_with_retirement_fault(case: Case, reject_retirement_commit: bool) -> TestResult {
    let Some(admin) = crate::bestiary_postgres_harness::configured_admin() else {
        eprintln!("ACTIVITY_PLAYER_DEATH POSTGRES_CASE_SKIPPED: no configured admin");
        return Ok(());
    };
    run_with_admin(admin, case, reject_retirement_commit)
}

fn run_with_admin(admin: String, case: Case, reject_retirement_commit: bool) -> TestResult {
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            let runtime =
                crate::bestiary_postgres_harness::runtime().map_err(|error| error.to_string())?;
            let h = runtime
                .block_on(Harness::create_with_admission_seed(
                    admin,
                    "activity_player_death",
                    true,
                    false,
                ))
                .map_err(|error| error.to_string())?;
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                runtime.block_on(scenario(&h, case, reject_retirement_commit))
            }));
            let cleanup = runtime
                .block_on(h.cleanup())
                .map_err(|error| error.to_string());
            match result {
                Ok(result) => {
                    result.map_err(|error| error.to_string())?;
                    cleanup
                }
                Err(panic) => std::panic::resume_unwind(panic),
            }
        })?
        .join()
        .map_err(|_| "Instance player-death test panicked")??;
    Ok(())
}

async fn assert_offline_release_preserves_activity_source(
    h: &Harness,
    source: CurrentCharacterItemFence,
) -> TestResult {
    let current = h.node.fact();
    let store = FreshAdmissionStore::from_root(h.root.clone());
    let deployment = format!("test:{}", crate::gameplay_transport::canonical_uuid(&id(96)));
    let label: String = sqlx::query_scalar(
        "SELECT format('ALTER DATABASE %I SET oteryn.offline_deployment = %L',
                       current_database(), $1::text)",
    )
    .bind(&deployment)
    .fetch_one(&h.pool)
    .await?;
    sqlx::query(sqlx::AssertSqlSafe(label)).execute(&h.pool).await?;
    for require_kick in [false, true] {
        // Roll back the temporary registration ending and optional kick fence
        // so the fixture can still exercise its original recovery path.
        let mut tx = h.pool.begin().await?;
        if require_kick {
            sqlx::query("UPDATE game_durability_reconnect_sessions SET security_revoked=true
                         WHERE game_session_id=encode($1,'hex')::uuid")
                .bind(source.game_session_id.as_bytes().as_slice())
                .execute(&mut *tx)
                .await?;
        }
        let ended: bool = sqlx::query_scalar(
            "SELECT game_node_end_registration(encode($1,'hex')::uuid,
                $2::text::numeric, 2::smallint, NULL)",
        )
        .bind(current.node_id().as_bytes().as_slice())
        .bind(current.registration_revision().to_string())
        .fetch_one(&mut *tx)
        .await?;
        assert!(ended);
        sqlx::query("SET LOCAL transaction_timeout = '1s'")
            .execute(&mut *tx)
            .await?;
        let actor: String = sqlx::query_scalar(
            "INSERT INTO game_admin_offline_executor_actors
             SELECT oid, $1, rolname FROM pg_roles WHERE rolname=session_user
             RETURNING actor::text",
        )
        .bind(&deployment)
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query("SELECT public.game_admin_offline_lock_executor_slot()")
            .execute(&mut *tx)
            .await?;
        let uuid = crate::gameplay_transport::canonical_uuid;
        let canonical = serde_json::to_vec(&serde_json::json!({
            "version": 1,
            "operation_id": uuid(&id(97)),
            "world_id": uuid(source.runtime_scope.world_id().as_bytes()),
            "deployment": deployment,
            "operator": actor,
            "reason": "activity custody regression",
            "action": {
                "action": "logout",
                "request": {
                    "character": uuid(source.character_id.as_bytes()),
                    "session": uuid(source.game_session_id.as_bytes()),
                    "generation": source.connection_generation.get(),
                    "require_kick": require_kick,
                }
            }
        }))?;
        let result = store
            .release_offline_session(
                &mut tx,
                OfflineSessionRelease {
                    world: source.runtime_scope.world_id(),
                    character: crate::foundation::CharacterId::decode(source.character_id.as_bytes())
                        .map_err(debug)?,
                    session: source.game_session_id,
                    connection_generation: source.connection_generation.get(),
                    require_kick,
                },
                &canonical,
            )
            .await;
        tx.rollback().await?;
        assert!(matches!(result, Err(OfflineCharacterError::StaleTarget)),
                "unreturned activity source, require_kick={require_kick}: {result:?}");
    }
    Ok(())
}

fn gameplay(
    item: CurrentCharacterItemFence,
    revision: CharacterRevision,
) -> CurrentCharacterGameplayFence {
    CurrentCharacterGameplayFence {
        character_id: item.character_id,
        game_session_id: item.game_session_id,
        connection_generation: item.connection_generation,
        character_lease_generation: item.character_lease_generation,
        runtime_scope: item.runtime_scope,
        scope_ownership_generation: item.scope_ownership_generation,
        expected_character_revision: revision,
    }
}

fn cell_bytes(cell: LastPositionCell) -> Vec<u8> {
    [
        cell.x.to_be_bytes().as_slice(),
        cell.y.to_be_bytes().as_slice(),
        cell.floor.to_be_bytes().as_slice(),
    ]
    .concat()
}

async fn scenario(h: &Harness, case: Case, reject_retirement_commit: bool) -> TestResult {
    // Use the shared real admission/control fixture, choosing vocation while still
    // in its current Channel. No fabricated Instance session, assignment or receipt.
    let (_evidence, enter) = super::activity_runtime_fixtures::prepare_activity_fixture(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let activity = ActivityHandoffOwner::new(h.root.clone());
    let formula = CompiledTrainingFormula::from_profile(
        include_bytes!(
            "../../../../../../tools/content-schema/native-gameplay/build-training.json"
        ),
        "content-1",
    )
    .map_err(debug)?;
    let before = DurableBuildState::default();
    h.root
        .commit_character_build(
            &authority,
            &h.node,
            gameplay(
                enter.participants[0].source,
                CharacterRevision::new(1).map_err(debug)?,
            ),
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(100)).map_err(debug)?,
                cause: BuildCause::VocationChoice,
                after: convert_vocation(&formula, &before, "druid").map_err(debug)?,
                before,
                pruned_stance: None,
            },
            &formula,
        )
        .await
        .map_err(debug)?;
    seed_equipment(h, case).await?;
    let entered = match activity.enter(&authority, &h.node, enter.clone()).await? {
        ActivityEnterOutcome::Entered(receipt) => receipt,
        outcome => return Err(format!("real Instance admission refused: {outcome:?}").into()),
    };
    let store = FreshAdmissionStore::from_root(h.root.clone());
    let current = item_fence_of(
        store
            .current_session_at(enter.participants[0].destination_game_session_id)
            .await?
            .0,
    )
    .ok_or("current Instance fence")?;
    assert_eq!(current.runtime_scope, enter.destination_scope);
    let RuntimeScopeRefV1::Instance { instance_id, .. } = current.runtime_scope else {
        return Err("actual Instance required".into());
    };
    if matches!(case, Case::DepartedProcessDrop) {
        assert_offline_release_preserves_activity_source(h, current).await?;
    }
    if matches!(case, Case::RedSkullDrop) {
        // Initial stock is flat. Only the real current Instance item owner creates
        // main70 -> bag71 -> coin72, with every custody/admission guard enabled.
        let lane = SpellLane::for_scope(current.runtime_scope);
        let permit = lane
            .acquire()
            .await
            .map_err(|_| "Instance spell lane unavailable")?;
        let moved = h
            .root
            .commit_item_loop_move(
                &permit,
                &authority,
                &h.node,
                &current,
                CommandRef::new(current.game_session_id, CommandId::new(11).map_err(debug)?),
                &Weights(enter.destination_content.server_artifact_digest),
                LoopMoveRequest {
                    item: id(72),
                    count: None,
                    pickup_cell: None,
                    destination: LoopDestination::Container(id(71)),
                },
            )
            .await?
            .map_err(debug)?;
        assert_eq!(moved.operation, 1);
        assert!(!moved.replayed);
    }
    let retained_before = retained_snapshot(h).await?;
    let fence = gameplay(current, CharacterRevision::new(2).map_err(debug)?);
    let mut request = death_request(101)?;
    request.death_cell.runtime_scope = current.runtime_scope;
    request.death_cell.spatial_position = cell_bytes(enter.participants[0].destination_cell);
    request.death_cell.map_revision = enter
        .destination_content
        .map_revision_digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    // This fixture explicitly authors its accepted home temple at its origin start.
    // It differs from both the death tile and the normal lever exit.
    let temple = enter.participants[0].source_position.cell;
    request.respawn_position = cell_bytes(temple);
    let sequencer = CharacterRevisionSequencer::new();
    let death = h
        .root
        .settle_runtime_player_death_with_items(
            &sequencer,
            &authority,
            &h.node,
            fence,
            request.clone(),
            None,
            None,
            Some(enter.destination_content.server_artifact_digest),
        )
        .await
        .map_err(debug)?;
    let post_loss = gameplay(current, death.committed_character_revision);
    assert_eq!(death.death_cell.runtime_scope, current.runtime_scope);
    assert_eq!(
        death.death_cell.spatial_position,
        request.death_cell.spatial_position
    );
    let stored: (i16, Option<Vec<u8>>, Vec<u8>, String) = sqlx::query_as(
        "SELECT death_scope_kind,uuid_send(death_channel_id),uuid_send(death_instance_id),death_scope_generation::text FROM game_character_death_receipts WHERE death_occurrence_id=encode($1,'hex')::uuid")
        .bind(request.occurrence.as_bytes().as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(
        stored,
        (
            2,
            None,
            instance_id.to_vec(),
            current.scope_ownership_generation.get().to_string()
        )
    );
    let selection = death
        .items
        .as_ref()
        .ok_or("immutable death item selection")?;
    match case {
        Case::RedSkullDrop | Case::InstanceLoot | Case::InterruptedDrop | Case::DepartedProcessDrop => {
            assert_eq!(selection.lost.len(), 2);
            assert!(selection.lost.contains(&id(70)));
            assert!(selection.lost.contains(&id(75)));
            assert_eq!(selection.amulet, None);
        }
        Case::Amulet => {
            assert!(selection.lost.is_empty());
            assert_eq!(selection.amulet, Some(id(75)));
        }
    }
    assert_eq!(
        h.root
            .pending_player_death_item_occurrence(&authority, &h.node, post_loss)
            .await
            .map_err(debug)?,
        Some(request.occurrence)
    );
    let pending_position: Vec<u8> = sqlx::query_scalar(
        "SELECT respawn_position FROM game_character_pending_respawns WHERE character_id=encode($1,'hex')::uuid AND death_occurrence_id=encode($2,'hex')::uuid",
    )
    .bind(current.character_id.as_bytes().as_slice())
    .bind(request.occurrence.as_bytes().as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(pending_position, request.respawn_position);
    assert!(matches!(
        h.root.pending_respawn(&authority, &h.node, post_loss).await,
        Err(crate::durability::character_progression::CharacterProgressionError::InvalidInput)
    ));
    assert!(matches!(
        h.root
            .consume_pending_respawn(&authority, &h.node, post_loss, Some(request.occurrence))
            .await,
        Err(crate::durability::character_progression::CharacterProgressionError::InvalidInput)
    ));
    assert!(
        activity
            .read_death_return_placement(
                &authority,
                &h.node,
                current,
                *request.occurrence.as_bytes()
            )
            .await?
            .is_none(),
        "the selected item operations must finish before the death return qualifies"
    );
    let return_placement = activity
        .read_return_placement(&authority, &h.node, current)
        .await?
        .ok_or("retained origin metadata")?;
    let mut returning = ActivityReturnRequest {
        return_id: id(104),
        handoff_id: entered.handoff_id,
        command_id: None,
        source: current,
        destination_game_session_id: GameSessionId::decode(&id(105)).map_err(debug)?,
        destination_transport: Some(
            AuthenticatedTransportRefV1::decode(&[105; 16]).map_err(debug)?,
        ),
        destination_generation: return_placement.destination_generation,
        reason: ActivityReturnReason::Death {
            occurrence: *request.occurrence.as_bytes(),
        },
        current_vitals: None,
        current_rest: None,
    };
    assert!(matches!(
        activity
            .return_participant(&authority, &h.node, returning.clone())
            .await?,
        ActivityReturnOutcome::Refused(_)
    ));
    let mut normal_exit = returning.clone();
    normal_exit.reason = ActivityReturnReason::Exit;
    normal_exit.command_id = Some(12);
    assert_eq!(
        activity
            .return_participant(&authority, &h.node, normal_exit.clone())
            .await?,
        ActivityReturnOutcome::Refused(ActivityRefusal::AuthorityRejected),
        "a valid ordinary-exit command must not discard the pending death"
    );
    assert!(
        activity
            .retirement_ready(
                &authority,
                &h.node,
                current.runtime_scope,
                current.scope_ownership_generation
            )
            .await?
            .is_none()
    );
    let before_items: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_player_death_item_records")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(before_items, 0);
    let deps = Dependencies::new()?;
    let dispatch = deps.owner(h, &authority);
    let lane = SpellLane::for_scope(current.runtime_scope);
    let permit = lane.acquire().await.map_err(|_| "spell lane unavailable")?;
    if matches!(case, Case::DepartedProcessDrop) {
        // Commit the real first selected loss, then discard this process-local
        // owner. The new lifecycle must discover and finish the remaining loss.
        h.root
            .commit_player_death_drop(
                &permit,
                &authority,
                &h.node,
                current,
                PlayerDeathDropCause {
                    death_occurrence: *request.occurrence.as_bytes(),
                    item_instance: id(75),
                },
                PlayerDeathItemRequest::selected(&death, id(75), false).map_err(debug)?,
            )
            .await
            .map_err(debug)?;
        drop(permit);
        drop(dispatch);
        drop(deps);
        return departed_process::recover(
            h,
            &_evidence.evidence,
            current,
            request.occurrence,
            enter.participants[0].source.runtime_scope,
            temple,
            death.committed_character_revision,
        )
        .await;
    }
    let departed = if matches!(case, Case::InterruptedDrop) {
        // A real first selected one-item transaction commits; the process then
        // stops before the backpack operation. No incomplete transaction survives.
        h.root
            .commit_player_death_drop(
                &permit,
                &authority,
                &h.node,
                current,
                PlayerDeathDropCause {
                    death_occurrence: *request.occurrence.as_bytes(),
                    item_instance: id(75),
                },
                PlayerDeathItemRequest::selected(&death, id(75), false).map_err(debug)?,
            )
            .await
            .map_err(debug)?;
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_player_death_item_records")
                .fetch_one(&h.pool)
                .await?,
            1
        );
        assert!(
            activity
                .read_departed_death(&authority, &h.node, current)
                .await?
                .is_none(),
            "a historical death cannot impersonate a lost current owner"
        );
        let mut recovery_request = returning.clone();
        recovery_request.destination_transport = None;
        assert_eq!(
            activity
                .recover(&authority, &h.node, recovery_request.clone())
                .await?,
            ActivityReturnOutcome::Refused(ActivityRefusal::OwnerStillCurrent)
        );
        revoke_instance(h, current.runtime_scope).await?;
        assert!(
            dispatch
                .apply_player_death_items(&permit, post_loss, &death)
                .await
                .is_err(),
            "ordinary mutation authority disappears with the source assignment"
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_player_death_item_records")
                .fetch_one(&h.pool)
                .await?,
            1
        );
        assert_eq!(
            activity
                .recover(&authority, &h.node, recovery_request)
                .await?,
            ActivityReturnOutcome::Refused(ActivityRefusal::AuthorityRejected),
            "owner loss alone cannot bypass an unfinished selected loss"
        );
        let mut stale = current;
        stale.character_lease_generation += 1;
        assert!(
            activity
                .read_departed_death(&authority, &h.node, stale)
                .await?
                .is_none()
        );
        let proof = activity
            .read_departed_death(&authority, &h.node, current)
            .await?
            .ok_or("sealed departed death proof")?;
        assert_eq!(proof.source(), current);
        assert_eq!(proof.occurrence(), *request.occurrence.as_bytes());
        assert_eq!(
            proof.origin_scope(),
            enter.participants[0].source.runtime_scope
        );
        let wrong_lane = SpellLane::for_scope(proof.origin_scope());
        let wrong_permit = wrong_lane
            .acquire()
            .await
            .map_err(|_| "spell lane unavailable")?;
        assert!(
            h.root
                .resume_departed_activity_death_items(&wrong_permit, &authority, &h.node, &proof)
                .await
                .is_err()
        );
        drop(wrong_permit);
        h.root
            .resume_departed_activity_death_items(&permit, &authority, &h.node, &proof)
            .await
            .map_err(debug)?;
        Some(proof)
    } else {
        dispatch
            .apply_player_death_items(&permit, post_loss, &death)
            .await
            .map_err(debug)?;
        None
    };
    let first_counts: (i64, i64) = sqlx::query_as("SELECT (SELECT count(*) FROM game_player_death_item_records),(SELECT count(*) FROM game_item_audit_outbox)")
        .fetch_one(&h.pool).await?;
    let replay = h
        .root
        .settle_runtime_player_death_with_items(
            &sequencer,
            &authority,
            &h.node,
            fence,
            request.clone(),
            None,
            None,
            Some(enter.destination_content.server_artifact_digest),
        )
        .await
        .map_err(debug)?;
    assert_eq!(death, replay);
    if let Some(proof) = &departed {
        h.root
            .resume_departed_activity_death_items(&permit, &authority, &h.node, proof)
            .await
            .map_err(debug)?;
    } else {
        dispatch
            .apply_player_death_items(&permit, post_loss, &replay)
            .await
            .map_err(debug)?;
    }
    assert_eq!(sqlx::query_as::<_, (i64, i64)>("SELECT (SELECT count(*) FROM game_player_death_item_records),(SELECT count(*) FROM game_item_audit_outbox)")
        .fetch_one(&h.pool).await?, first_counts, "replay emits neither a second loss nor a second audit");
    assert_eq!(
        first_counts.0,
        i64::try_from(selection.lost.len() + usize::from(selection.amulet.is_some()))?
    );
    let ground = h
        .root
        .read_item_loop_ground_for_scope(current.runtime_scope)
        .await?;
    assert_eq!(ground.len(), usize::from(!selection.lost.is_empty()));
    let corpse_id = ground.first().map(|row| row.item.item_instance_id);
    let contents: Vec<sqlx::types::Uuid> = sqlx::query_scalar(
        "SELECT item_instance_id FROM game_item_corpse_container_entries
         WHERE parent_item_instance_id=$1 ORDER BY item_instance_id")
        .bind(corpse_id.map(sqlx::types::Uuid::from_bytes)).fetch_all(&h.pool).await?;
    let mut expected = selection.lost.clone();
    expected.sort_unstable();
    assert_eq!(contents.iter().map(|id| *id.as_bytes()).collect::<Vec<_>>(), expected);
    if matches!(case, Case::InstanceLoot) {
        return loot_in_instance(&dispatch, current, &permit, corpse_id.ok_or("player corpse")?,
            request.death_cell.spatial_position.as_slice().try_into()?,
            enter.destination_content.server_artifact_digest).await;
    }
    for row in &ground {
        assert!(row.player_corpse);
        assert_eq!(row.item.runtime_scope, current.runtime_scope);
        assert_eq!(
            row.item.ground.spatial_position,
            request.death_cell.spatial_position
        );
    }
    assert!(
        h.root
            .read_item_loop_ground_for_scope(enter.participants[0].source.runtime_scope)
            .await?
            .is_empty(),
        "the origin Channel has no private death-drop visibility"
    );
    let child_parent: Vec<u8> = sqlx::query_scalar("SELECT uuid_send(parent_item_instance_id) FROM (SELECT item_instance_id,parent_item_instance_id FROM game_item_container_entries UNION ALL SELECT item_instance_id,parent_item_instance_id FROM game_item_nested_entries) edges WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(id(71).as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(
        child_parent,
        id(70).to_vec(),
        "the existing death bag retains the actual child identity"
    );
    assert_eq!(
        retained_snapshot(h).await?,
        retained_before,
        "death preserves every child ItemInstance and logical edge including placement provenance"
    );
    let amulet_state: (i64, i16) = sqlx::query_as("SELECT quantity,lifecycle FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(id(75).as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(
        amulet_state,
        if matches!(case, Case::Amulet) {
            (0, 2)
        } else {
            (1, 1)
        }
    );
    drop(permit);
    if departed.is_none() {
        let proven = activity
            .read_death_return_placement(
                &authority,
                &h.node,
                current,
                *request.occurrence.as_bytes(),
            )
            .await?
            .ok_or("complete death return proof")?;
        assert_eq!(proven.exit_position.cell, temple);
        assert_ne!(
            proven.exit_position.cell,
            enter.participants[0].exit_position.cell
        );
        assert_eq!(
            activity
                .return_participant(&authority, &h.node, normal_exit)
                .await?,
            ActivityReturnOutcome::Refused(ActivityRefusal::AuthorityRejected)
        );
    }
    let outcome = if departed.is_some() {
        returning.destination_transport = None;
        let permit = lane.acquire().await.map_err(|_| "spell lane unavailable")?;
        activity
            .recover_departed_death(&permit, &authority, &h.node, returning.clone())
            .await?
    } else {
        activity
            .return_participant(&authority, &h.node, returning.clone())
            .await?
    };
    let returned = match outcome {
        ActivityReturnOutcome::Returned(receipt) => receipt,
        outcome => return Err(format!("proven death return refused: {outcome:?}").into()),
    };
    assert_eq!(returned.exit_cell, temple);
    let return_replay = if departed.is_some() {
        activity
            .recover(&authority, &h.node, returning.clone())
            .await?
    } else {
        activity
            .return_participant(&authority, &h.node, returning.clone())
            .await?
    };
    assert_eq!(return_replay, ActivityReturnOutcome::Replayed(returned));
    let back = item_fence_of(
        store
            .current_session_at(returning.destination_game_session_id)
            .await?
            .0,
    )
    .ok_or("fresh returned Channel fence")?;
    assert_eq!(
        back.runtime_scope,
        enter.participants[0].source.runtime_scope
    );
    assert_eq!(
        back.character_lease_generation,
        current.character_lease_generation + 1
    );
    let back_gameplay = gameplay(back, death.committed_character_revision);
    assert_eq!(
        h.root
            .pending_respawn(&authority, &h.node, back_gameplay)
            .await
            .map_err(debug)?
            .ok_or("handoff must retain pending")?
            .occurrence,
        request.occurrence
    );
    // Authoritative durable placement invokes the actual Channel native owner while
    // the new session/lease/assignment fences remain held, then consumes the row.
    let assignment = h
        .root
        .read_runtime_scope_assignment(back.runtime_scope)
        .await
        .map_err(debug)?
        .ok_or("returned assignment")?;
    assert_eq!(assignment.holder, Some(h.node.fact()));
    let RuntimeScopeRefV1::Channel {
        world_id,
        channel_id,
    } = back.runtime_scope
    else {
        return Err("Channel return required".into());
    };
    let origin_pin = enter.participants[0].source_position;
    let content = ChannelContentPin::from_activation(
        world_id,
        1,
        origin_pin.server_artifact_digest,
        [0x44; 32],
        origin_pin.coordinate_frame_digest,
        origin_pin.map_revision_digest,
        (temple.x, temple.y, temple.floor),
    );
    let mut native = ChannelRuntimeV1::from_committed_assignment(
        world_id,
        channel_id,
        h.node.fact().node_id(),
        h.node.fact().registration_revision(),
        assignment.ownership_generation,
        assignment.source_revision,
        &assignment.decision_identity,
        2,
        content,
    )
    .map_err(debug)?;
    let reservation = native
        .reserve_fresh_session(back.game_session_id)
        .map_err(debug)?;
    let actor = native.commit_fresh_session(reservation).map_err(debug)?;
    let exit = enter.participants[0].exit_position.cell;
    native
        .initialize_pinned_test_position(
            actor,
            MovementLocalPosition {
                x: exit.x,
                y: exit.y,
                floor: exit.floor,
            },
        )
        .map_err(debug)?;
    let temple_native = MovementLocalPosition {
        x: temple.x,
        y: temple.y,
        floor: temple.floor,
    };
    let placed = FinalLastPosition {
        write_sequence: 1,
        record: LastPositionRecord {
            cell: temple,
            vitals: None,
            rest: None,
            ..origin_pin
        },
    };
    let accepted = h
        .root
        .place_and_consume_pending_respawn_placed(
            &authority,
            &h.node,
            back_gameplay,
            request.occurrence,
            placed,
            |pending| {
                let exact = pending.is_some_and(|pending| {
                    pending.occurrence == request.occurrence
                        && pending.respawn_position == request.respawn_position
                });
                std::future::ready(
                    exact
                        && native
                            .place_admitted_respawn(
                                actor,
                                back.game_session_id,
                                Some(temple_native),
                                |cell| cell == temple_native,
                            )
                            .is_ok_and(|position| position.position() == temple_native),
                )
            },
        )
        .await
        .map_err(debug)?;
    assert!(accepted);
    assert!(
        h.root
            .pending_respawn(&authority, &h.node, back_gameplay)
            .await
            .map_err(debug)?
            .is_none()
    );
    let saved: (i32, i32, i16, Option<i32>, Option<i32>) = sqlx::query_as("SELECT tile_x,tile_y,tile_floor,health,mana FROM game_character_last_positions WHERE character_id=encode($1,'hex')::uuid")
        .bind(back.character_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(saved, (temple.x, temple.y, temple.floor, None, None));
    if matches!(
        case,
        Case::RedSkullDrop | Case::InstanceLoot | Case::InterruptedDrop | Case::DepartedProcessDrop
    ) {
        // This is a current Channel session, not the stale pre-entry source fence.
        // Scope refusal therefore proves actual private Ground isolation.
        let take = ItemTransferRequest {
            weight_generation_digest: origin_pin.server_artifact_digest,
            command: CommandRef::new(back.game_session_id, CommandId::new(11).map_err(debug)?),
            source_item_instance_id: id(70),
            destination: ItemTransferDestination::ContainerSlot,
            item: backpack_facts(),
            backpack: None,
            content_revision: "content-1".into(),
            ruleset_revision: "ruleset-1".into(),
            sim_revision: "simulation-1".into(),
        };
        assert!(
            matches!(
                h.root
                    .freeze_item_transfer(
                        &authority,
                        &h.node,
                        back,
                        take,
                        &Weights(origin_pin.server_artifact_digest)
                    )
                    .await,
                Err(ItemTransferError::AuthorityRejected)
            ),
            "current Channel take must refuse the Instance source before container planning"
        );
        assert_eq!(
            h.root
                .read_item_loop_ground_for_scope(current.runtime_scope)
                .await?
                .len(),
            1
        );
    }
    let proof = activity
        .retirement_ready(
            &authority,
            &h.node,
            current.runtime_scope,
            current.scope_ownership_generation,
        )
        .await?
        .ok_or("all participants durably returned")?;
    let channel_lane = SpellLane::for_scope(back.runtime_scope);
    let channel_permit = channel_lane
        .acquire()
        .await
        .map_err(|_| "spell lane unavailable")?;
    assert!(
        h.root
            .retire_activity_ground_step(&channel_permit, &authority, &h.node, &proof)
            .await
            .is_err(),
        "a Channel permit never authorizes private Instance retirement"
    );
    drop(channel_permit);
    let permit = lane.acquire().await.map_err(|_| "spell lane unavailable")?;
    if reject_retirement_commit {
        let before = activity_retirement_rollback_snapshot(h).await?;
        assert_eq!(retirement_snapshot(h).await?, "[]");
        // Refuse the first real retirement at COMMIT. The marker requires its
        // actual terminal item and audit, distinguishing this fault from a timeout.
        sqlx::raw_sql(
            "CREATE SEQUENCE test_activity_retirement_reached_seq;
             CREATE FUNCTION test_reject_activity_retirement() RETURNS trigger
             LANGUAGE plpgsql SECURITY DEFINER AS $$
             BEGIN
               IF EXISTS(SELECT 1 FROM game_item_instances i
                  JOIN game_item_audit_outbox a USING(item_instance_id)
                  WHERE i.item_instance_id=NEW.item_instance_id AND i.lifecycle=2
                    AND i.quantity=0 AND i.last_transaction_id=NEW.transaction_id
                    AND a.transaction_id=NEW.transaction_id
                    AND a.created_xact_id=pg_current_xact_id()) THEN
                 PERFORM nextval('test_activity_retirement_reached_seq');
               END IF;
               RAISE EXCEPTION 'injected activity corpse retirement commit rejection';
             END $$;
             CREATE CONSTRAINT TRIGGER test_reject_activity_retirement
             AFTER INSERT ON game_item_decay_retire_receipts DEFERRABLE INITIALLY DEFERRED
             FOR EACH ROW EXECUTE FUNCTION test_reject_activity_retirement()",
        ).execute(&h.pool).await?;
        let rejected = h.root.retire_activity_ground_step(&permit, &authority, &h.node, &proof).await;
        sqlx::raw_sql(
            "DROP TRIGGER test_reject_activity_retirement ON game_item_decay_retire_receipts;
             DROP FUNCTION test_reject_activity_retirement()",
        ).execute(&h.pool).await?;
        assert!(matches!(&rejected,
            Err(crate::durability::item_decay_retire::DecayRetireError::Unavailable(
                crate::durability::DurabilityError::CommitRejected
            ))
        ), "the injected COMMIT must fail after retirement: {rejected:?}");
        let reached: (i64, bool) = sqlx::query_as(
            "SELECT last_value,is_called FROM test_activity_retirement_reached_seq",
        ).fetch_one(&h.pool).await?;
        assert_eq!(reached, (1, true));
        assert_eq!(activity_retirement_rollback_snapshot(h).await?, before);
        assert_eq!(retirement_snapshot(h).await?, "[]");
        h.root.await_ready().await.map_err(debug)?;
    }
    let mut retired = 0;
    while let ActivityGroundRetirement::Progress(_) = h
        .root
        .retire_activity_ground_step(&permit, &authority, &h.node, &proof)
        .await
        .map_err(debug)?
    {
        retired += 1;
        assert!(retired <= 5, "bounded fixture retirement must advance");
    }
    assert!(
        h.root
            .read_item_loop_ground_for_scope(current.runtime_scope)
            .await?
            .is_empty()
    );
    assert!(
        h.root
            .read_item_loop_ground_for_scope(back.runtime_scope)
            .await?
            .is_empty()
    );
    match case {
        Case::RedSkullDrop | Case::InstanceLoot | Case::InterruptedDrop | Case::DepartedProcessDrop => {
            assert!(retired > 0);
            let live: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_instances WHERE item_instance_id IN(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid) AND lifecycle=1")
                .bind(id(70).as_slice()).bind(id(71).as_slice()).bind(id(75).as_slice()).bind(id(72).as_slice()).fetch_one(&h.pool).await?;
            assert_eq!(
                live, 0,
                "the accepted existing retirement owner resolves the death bag and its child"
            );
        }
        Case::Amulet => assert_eq!(
            retired, 0,
            "a protected carried backpack is never private Ground retirement input"
        ),
    }
    if matches!(case, Case::RedSkullDrop) {
        assert_eq!(
            retired, 5,
            "the corpse, backpack, nested contents and necklace retire through the same owner"
        );
        assert_activity_tree_audits(
            h, &proof, &request.death_cell.spatial_position,
            corpse_id.ok_or("missing player corpse")?,
        ).await?;
    }
    let retirement_before = retirement_snapshot(h).await?;
    assert!(matches!(
        h.root
            .retire_activity_ground_step(&permit, &authority, &h.node, &proof)
            .await
            .map_err(debug)?,
        ActivityGroundRetirement::Complete
    ));
    assert_eq!(
        retirement_snapshot(h).await?,
        retirement_before,
        "completed retirement replay cannot duplicate or rewrite a receipt or audit"
    );
    eprintln!("ACTIVITY_PLAYER_DEATH POSTGRES_CASE_COMPLETED");
    Ok(())
}

async fn seed_equipment(h: &Harness, case: Case) -> TestResult {
    let entries: &[(&str, i64)] = if matches!(case, Case::RedSkullDrop) {
        &[
            ("oteryn:item.tibia.i2854", 1),
            ("oteryn:item.tibia.i3031", 5),
        ]
    } else {
        &[("oteryn:item.tibia.i3031", 5)]
    };
    super::item_look_fixtures::seed_main_backpack(h, entries).await?;
    // Existing fixture construction only. Every death, loss, return and retirement
    // transition below uses the genuine runtime owner with all triggers enabled.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item','oteryn:item.tibia.i3057','definition-r1',1,1,encode($3,'hex')::uuid)")
        .bind(id(75).as_slice()).bind(id(42).as_slice()).bind(id(76).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_equipment_slots(character_id,slot,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,7,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
        .bind(id(41).as_slice()).bind(id(75).as_slice()).bind(id(42).as_slice()).bind(id(76).as_slice()).execute(&mut *tx).await?;
    if matches!(
        case,
        Case::RedSkullDrop | Case::InstanceLoot | Case::InterruptedDrop | Case::DepartedProcessDrop
    ) {
        sqlx::query("INSERT INTO game_character_pvp_state(character_id,world_id,skull,skull_until) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,clock_timestamp()+interval '1 day')")
            .bind(id(41).as_slice()).bind(id(42).as_slice()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn retained_snapshot(h: &Harness) -> TestResult<String> {
    Ok(sqlx::query_scalar(r#"WITH edges AS (
        SELECT item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id
         FROM game_item_container_entries WHERE item_instance_id IN(encode($1,'hex')::uuid,encode($2,'hex')::uuid)
        UNION ALL SELECT item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id
         FROM game_item_nested_entries WHERE item_instance_id IN(encode($1,'hex')::uuid,encode($2,'hex')::uuid)
      ) SELECT jsonb_build_object(
        'items',(SELECT jsonb_agg(to_jsonb(i) ORDER BY item_instance_id) FROM game_item_instances i
          WHERE item_instance_id IN(encode($1,'hex')::uuid,encode($2,'hex')::uuid)),
        'edges',(SELECT jsonb_agg(to_jsonb(e) ORDER BY item_instance_id) FROM edges e))::text"#)
        .bind(id(71).as_slice()).bind(id(72).as_slice()).fetch_one(&h.pool).await?)
}

async fn retirement_snapshot(h: &Harness) -> TestResult<String> {
    Ok(sqlx::query_scalar("SELECT coalesce(jsonb_agg(jsonb_build_array(to_jsonb(r),to_jsonb(a)) ORDER BY r.item_instance_id),'[]'::jsonb)::text FROM game_item_decay_retire_receipts r JOIN game_item_audit_outbox a ON a.item_instance_id=r.item_instance_id AND a.transaction_id=r.transaction_id AND a.event_id=r.event_id WHERE r.cause_kind='ACTIVITY_RETIREMENT'")
        .fetch_one(&h.pool).await?)
}

async fn activity_retirement_rollback_snapshot(h: &Harness) -> TestResult<String> {
    Ok(sqlx::query_scalar(
        r#"WITH picked(item_instance_id) AS (
        VALUES (encode($1,'hex')::uuid),(encode($2,'hex')::uuid),
               (encode($3,'hex')::uuid),(encode($4,'hex')::uuid)
      ) SELECT jsonb_build_object(
        'items',(SELECT jsonb_agg(to_jsonb(i) ORDER BY item_instance_id)
          FROM game_item_instances i JOIN picked USING(item_instance_id)),
        'ground',(SELECT jsonb_agg(to_jsonb(g) ORDER BY item_instance_id)
          FROM game_item_ground_locations g JOIN picked USING(item_instance_id)),
        'direct',(SELECT jsonb_agg(to_jsonb(e) ORDER BY item_instance_id)
          FROM game_item_container_entries e JOIN picked USING(item_instance_id)),
        'nested',(SELECT jsonb_agg(to_jsonb(e) ORDER BY item_instance_id)
          FROM game_item_nested_entries e JOIN picked USING(item_instance_id)),
        'main',(SELECT jsonb_agg(to_jsonb(s) ORDER BY item_instance_id)
          FROM game_item_container_slots s JOIN picked USING(item_instance_id)),
        'equipment',(SELECT jsonb_agg(to_jsonb(s) ORDER BY item_instance_id)
          FROM game_character_equipment_slots s JOIN picked USING(item_instance_id)),
        'corpse',(SELECT jsonb_agg(to_jsonb(e) ORDER BY item_instance_id)
          FROM game_item_corpse_container_entries e JOIN picked USING(item_instance_id)),
        'retirement_edges',(SELECT jsonb_agg(to_jsonb(e) ORDER BY item_instance_id)
          FROM game_player_death_retirement_edges e JOIN picked USING(item_instance_id)),
        'receipts',(SELECT jsonb_agg(to_jsonb(r) ORDER BY item_instance_id)
          FROM game_item_decay_retire_receipts r JOIN picked USING(item_instance_id)),
        'audits',(SELECT jsonb_agg(to_jsonb(a) ORDER BY a.item_instance_id,a.event_id)
          FROM game_item_audit_outbox a JOIN picked USING(item_instance_id)),
        'ground_removal',(SELECT jsonb_agg(to_jsonb(e) ORDER BY item_instance_id)
          FROM game_item_ground_removal_evidence e JOIN picked USING(item_instance_id)),
        'corpse_removal',(SELECT jsonb_agg(to_jsonb(e) ORDER BY item_instance_id)
          FROM game_item_corpse_entry_removal_evidence e JOIN picked USING(item_instance_id)),
        'quantity',(SELECT jsonb_agg(to_jsonb(e) ORDER BY item_instance_id)
          FROM game_item_transfer_quantity_evidence e JOIN picked USING(item_instance_id)))::text"#,
    )
    .bind(id(70).as_slice())
    .bind(id(71).as_slice())
    .bind(id(72).as_slice())
    .bind(id(75).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

async fn assert_activity_tree_audits(
    h: &Harness,
    proof: &RetiringActivity,
    cell: &[u8],
    corpse: [u8; 16],
) -> TestResult {
    let RuntimeScopeRefV1::Instance {
        world_id,
        instance_id,
    } = proof.scope()
    else {
        return Err("retirement proof must retain the actual Instance".into());
    };
    let rows = sqlx::query(
        "SELECT uuid_send(r.item_instance_id) AS item,uuid_send(r.ground_root_item_instance_id) AS root,
          r.fence_scope_ownership_generation::text AS generation,a.envelope,i.quantity,i.lifecycle,
          NOT EXISTS(SELECT 1 FROM game_item_corpse_container_entries e WHERE e.item_instance_id=r.item_instance_id)
          AND NOT EXISTS(SELECT 1 FROM game_item_container_entries e WHERE e.item_instance_id=r.item_instance_id)
          AND NOT EXISTS(SELECT 1 FROM game_item_nested_entries e WHERE e.item_instance_id=r.item_instance_id) AS no_entries
         FROM game_item_decay_retire_receipts r JOIN game_item_instances i ON i.item_instance_id=r.item_instance_id
         JOIN game_item_audit_outbox a ON a.item_instance_id=r.item_instance_id AND a.transaction_id=r.transaction_id
          AND a.event_id=r.event_id AND a.envelope_sha256=r.envelope_sha256 AND a.created_xact_id=r.created_xact_id
         WHERE r.cause_kind='ACTIVITY_RETIREMENT' ORDER BY r.item_instance_id LIMIT 6")
        .fetch_all(&h.pool).await?;
    assert_eq!(rows.len(), 5);
    let parents = std::collections::BTreeMap::from([
        (id(71), id(70)), (id(72), id(71)), (id(70), corpse), (id(75), corpse),
    ]);
    let mut seen = std::collections::BTreeSet::new();
    for row in rows {
        let item: [u8; 16] = row.try_get::<Vec<u8>, _>("item")?.try_into()
            .map_err(|_| "audit item UUID")?;
        assert!(seen.insert(item));
        assert_eq!(row.try_get::<Vec<u8>, _>("root")?.as_slice(), corpse.as_slice());
        let wire: Vec<u8> = row.try_get("envelope")?;
        let (envelope, event) =
            crate::durability::item_decay_retire_audit::decode_decay_retire_envelope(&wire)
                .map_err(debug)?;
        assert_eq!(
            envelope.world_id.as_deref(),
            Some(world_id.as_bytes().as_slice())
        );
        assert_eq!(
            envelope.instance_id.as_deref(),
            Some(instance_id.as_slice())
        );
        assert!(envelope.channel_id.is_none());
        let before = event.before.as_ref().ok_or("retirement before")?;
        let after = event.after.as_ref().ok_or("retirement after")?;
        assert_eq!(before.item_instance_id.as_slice(), item.as_slice());
        assert_eq!(after.item_instance_id.as_slice(), item.as_slice());
        assert_eq!(before.world_id.as_slice(), world_id.as_bytes().as_slice());
        assert_eq!(before.world_id, after.world_id);
        assert_eq!(before.definition, after.definition);
        assert_eq!(before.quantity, if item == id(72) { 5 } else { 1 });
        assert_eq!(before.lifecycle, 1);
        assert_eq!((after.quantity, after.lifecycle), (0, 2));
        assert_eq!(row.try_get::<i64, _>("quantity")?, 0);
        assert_eq!(row.try_get::<i16, _>("lifecycle")?, 2);
        assert!(row.try_get::<bool, _>("no_entries")?);
        let cause = event
            .activity_retirement
            .as_ref()
            .ok_or("activity retirement cause")?;
        assert_eq!(cause.world_id.as_slice(), world_id.as_bytes().as_slice());
        assert_eq!(cause.instance_id.as_slice(), instance_id.as_slice());
        assert_eq!(cause.handoff_id.as_slice(), proof.handoff_id().as_slice());
        assert_eq!(cause.ownership_generation, proof.generation().get());
        assert_eq!(cause.item_instance_id.as_slice(), item.as_slice());
        assert!(
            event.world_reset.is_none() && event.cause.is_none() && event.corpse_entry.is_none()
        );
        assert_eq!(
            event.runtime_scope_ownership_generation,
            row.try_get::<String, _>("generation")?.parse::<u64>()?
        );
        let ground = if let Some(parent) = parents.get(&item) {
            assert!(event.ground.is_none());
            let entry = event.ground_container_entry.as_ref().ok_or("actual corpse custody")?;
            assert_eq!(entry.parent_item_instance_id.as_slice(), parent.as_slice());
            assert_eq!(entry.tree_root_item_instance_id.as_deref(),
                (*parent != corpse).then_some(corpse.as_slice()));
            entry.parent_ground.as_ref().ok_or("corpse Ground")?
        } else {
            assert!(event.ground_container_entry.is_none());
            event.ground.as_ref().ok_or("retired corpse Ground")?
        };
        assert_eq!(ground.world_id.as_slice(), world_id.as_bytes().as_slice());
        assert_eq!(ground.instance_id.as_deref(), Some(instance_id.as_slice()));
        assert!(ground.channel_id.is_empty());
        assert_eq!(ground.spatial_position.as_slice(), cell);
        assert_eq!(
            ground.runtime_scope_ownership_generation,
            proof.generation().get()
        );
    }
    assert_eq!(
        seen,
        std::collections::BTreeSet::from([corpse, id(70), id(71), id(72), id(75)])
    );
    Ok(())
}

struct Weights([u8; 32]);
impl ItemWeightLookup for Weights {
    fn generation_digest(&self) -> [u8; 32] {
        self.0
    }
    fn weight_of(&self, definition: &TypedDefinitionRef) -> Result<u32, ItemWeightRefused> {
        if definition.family == "Item"
            && definition.revision_ref == "definition-r1"
            && matches!(
                definition.production_key.as_str(),
                "oteryn:item.tibia.i2854" | "oteryn:item.tibia.i2853" | "oteryn:item.tibia.i3031" | "oteryn:item.tibia.i3057"
            )
        {
            Ok(1)
        } else {
            Err(ItemWeightRefused::Unknown)
        }
    }
}

impl ItemLoopContent for Weights {
    fn loop_content_digest(&self) -> [u8; 32] {
        self.0
    }
    fn loop_facts(&self, definition: &TypedDefinitionRef) -> Option<ItemDefinitionFacts> {
        self.weight_of(definition).ok()?;
        match definition.production_key.as_str() {
            "oteryn:item.tibia.i2854" | "oteryn:item.tibia.i2853" => Some(ItemDefinitionFacts {
                definition: definition.clone(), ..backpack_facts()
            }),
            "oteryn:item.tibia.i3031" => Some(ItemDefinitionFacts {
                definition: definition.clone(),
                weight: Some(1),
                stack: ItemStackClass::Stackable {
                    proven_maximum: Some(100),
                },
                container_capacity: None,
                container_slot_equip_pattern: false,
            }),
            _ => None,
        }
    }
}

fn backpack_facts() -> ItemDefinitionFacts {
    ItemDefinitionFacts {
        definition: TypedDefinitionRef {
            family: "Item".into(),
            production_key: "oteryn:item.tibia.i2854".into(),
            revision_ref: "definition-r1".into(),
        },
        weight: Some(1),
        stack: ItemStackClass::NonStackable,
        container_capacity: Some(20),
        container_slot_equip_pattern: true,
    }
}

async fn revoke_instance(h: &Harness, scope: RuntimeScopeRefV1) -> TestResult {
    let RuntimeScopeRefV1::Instance {
        world_id,
        instance_id,
    } = scope
    else {
        return Err("revoke exact Instance only".into());
    };
    sqlx::query("INSERT INTO game_control_activity_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,3)")
        .bind(world_id.as_bytes().as_slice()).bind(instance_id.as_slice()).execute(&h.pool).await?;
    let predecessor = h
        .root
        .read_runtime_scope_predecessor(scope)
        .await
        .map_err(debug)?
        .ok_or("control predecessor")?;
    let writer = RuntimeScopeAssignmentWriter::open(h.root.clone(), "sequencer-writer")
        .await
        .map_err(debug)?;
    let result = writer
        .submit(&AssignmentRequest {
            operation_key: OperationKey::from_bytes([121; 32]),
            actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
            command: AssignmentCommand::Revoke { scope, predecessor },
        })
        .await
        .map_err(debug)?;
    let AssignmentOutcome::Committed(receipt) = result else {
        return Err(format!("control revoke refused: {result:?}").into());
    };
    assert_eq!(receipt.assignment.scope, scope);
    assert_eq!(receipt.assignment.state, AssignmentState::Revoked);
    Ok(())
}

async fn loot_in_instance(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    current: CurrentCharacterItemFence,
    permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    corpse: [u8; 16],
    cell: [u8; 10],
    content_digest: [u8; 32],
) -> TestResult {
    use crate::durability::item_loop_move::{QuickLootCommand, QuickLootInput};
    use crate::durability::item_transfer::ItemTransferOutcome;
    use oteryn_protocol_oteryn::quick_loot as wire;

    let command = |number| -> TestResult<_> {
        Ok(CommandRef::new(current.game_session_id, CommandId::new(number).map_err(debug)?))
    };
    let weights = Weights(content_digest);
    let take = ItemTransferRequest {
        command: command(11)?,
        weight_generation_digest: content_digest,
        source_item_instance_id: id(75),
        destination: ItemTransferDestination::MainBackpack,
        item: ItemDefinitionFacts {
            definition: TypedDefinitionRef {
                family: "Item".into(),
                production_key: "oteryn:item.tibia.i3057".into(),
                revision_ref: "definition-r1".into(),
            },
            container_capacity: None,
            container_slot_equip_pattern: false,
            ..backpack_facts()
        },
        backpack: Some(ItemDefinitionFacts {
            definition: TypedDefinitionRef {
                production_key: "oteryn:item.tibia.i2853".into(),
                ..backpack_facts().definition
            },
            ..backpack_facts()
        }),
        content_revision: "content-1".into(),
        ruleset_revision: "ruleset-1".into(),
        sim_revision: "simulation-1".into(),
    };
    let mut frozen = owner.root.freeze_item_transfer(owner.character, owner.holder, current, take, &weights)
        .await.map_err(debug)?;
    assert!(matches!(owner.root.commit_item_transfer(permit, owner.character, owner.holder, current, &mut frozen, &weights)
        .await.map_err(debug)?, ItemTransferOutcome::Committed(_)));

    let result = owner.root.commit_quick_loot(
        permit, owner.character, owner.holder, current, &weights,
        QuickLootCommand {
            command: command(12)?,
            cell,
            premium: false,
            input: QuickLootInput::Legacy(wire::QuickLootRequest {
                action: wire::QuickLootAction::Click,
                corpse: Some(corpse),
                category: None,
                recipient: None,
                recipient_id: None,
                fallback_to_main: false,
                filter_mode: None,
                filter_definition_ref: None,
            }),
            selected_corpse: Some(corpse),
            loop_map_revision: None,
            include_committed_corpse_count: false,
        }
    ).await?.map_err(debug)?;
    let result = wire::decode_quick_loot_result(&result).map_err(debug)?;
    // A dropped backpack is looted after its contents, each as its own transfer.
    assert_eq!(result.items, [
        wire::QuickLootItemResult { item: id(71), accepted: true },
        wire::QuickLootItemResult { item: id(70), accepted: true },
    ]);
    assert!(owner.root.read_corpse_contents(owner.character, corpse).await.map_err(debug)?
        .ok_or("live corpse")?.is_empty());
    Ok(())
}
