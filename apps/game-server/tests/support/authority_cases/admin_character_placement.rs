//! Mounted R4 placement qualification exercises the production socket executor.
#![cfg(feature = "test-support")]

use crate::bestiary_postgres_harness::{
    self as fixture, CHANNEL, CHARACTER, Harness, TestResult, WORLD, id,
};
use crate::foundation::{
    ChannelId, CharacterId, RuntimeScopeRefV1, WorldId,
    admission_authority_publication::{
        AdmissionAuthorityGuardKeyV1, AdmissionAuthorityGuardStateV1,
        AdmissionAuthorityPublicationChangeV1, AdmissionPublicationPreconditionV1,
        AdmissionPublicationPurposeV1, AdmissionPublicationSourceV1,
    },
};
use crate::production_server::node::{
    OfflineCharacterAdminReply, execute_offline_character_admin, uuid_text,
};
use oteryn_admin_contracts::{
    EffectApprovalEvidence, ErrorCode as E, NodeAdminReply, NodeAdminRequest, NodeReceipt,
    PlacementParams, Request, effect_command_digest, effect_intent_digest, sign,
};
use oteryn_gameplay_durability::{
    admin_effects::{
        Attempt, AttemptError, EffectLedgerRead, authorize_effect, read_effect_ledger,
        register_effect_attempt,
    },
    durability::{
        CheckoutOutcome, DurabilityRoot,
        admission_authority_guards::{AdmissionGuardStore, encode_guard},
        fresh_admission_composition::COMPOSITION_SOURCE_AUTHORITY,
        runtime_scope_assignment::{
            AssignmentCommand, AssignmentOutcome, AssignmentRequest, ControlActor, OperationKey,
        },
    },
};
use serde_json::{Value, json};
use sqlx::types::Json;

const AGENT: &str = "placement-agent";
const DESTINATION: u8 = 84;
const OTHER_WORLD: u8 = 85;
const ACCOUNT: u8 = 40;

#[test]
fn admin_placement_control_role_commits_channel_and_world() -> TestResult {
    run_case("placement_control_ch", async |h| {
        exercise_control_placement(h, true).await
    })?;
    run_world_case("placement_control_world", async |h| {
        exercise_control_placement(h, false).await
    })
}

async fn exercise_control_placement(h: &Harness, channel: bool) -> TestResult {
    let (draft, _) = setup(h, channel).await?;
    install_policy(h).await?;
    install_grants(h, &draft, true).await?;
    let previous_admission = if channel {
        None
    } else {
        Some(seed_offline_guard(h).await?)
    };

    // Startup options set the effective role on every pooled connection used by the CLI executor.
    let control = DurabilityRoot::connect_test_runtime(&format!(
        "{}?options[role]=oteryn_game_control",
        h.database.url
    ))?;
    assert!(control.maintain_ready_once().await?);
    let CheckoutOutcome::Acquired(mut connection) = control.checkout_ready().checkout_outcome()
    else {
        return Err("could not check out a control connection".into());
    };
    let role: String = sqlx::query_scalar("SELECT current_user::text")
        .fetch_one(&mut *connection)
        .await?;
    assert_eq!(role, "oteryn_game_control");
    assert_eq!(
        connection
            .return_to_pool_observed_until(
                std::time::Instant::now() + std::time::Duration::from_secs(5)
            )
            .await,
        sqlx::pool::PoolConnectionReturnDisposition::ReturnedToIdle
    );

    let seal = h.recovery.seal_current().map_err(fixture::debug)?;
    let scope = scope(WORLD, CHANNEL)?;
    let deliver = async |request: &Request| -> TestResult<NodeReceipt> {
        assert!(matches!(
            register(h, request).await?,
            Ok(Attempt::Registered)
        ));
        let reply = execute_offline_character_admin(
            &control,
            NodeAdminRequest {
                agent_id: AGENT.into(),
                request: request.clone(),
            },
            scope,
            &seal,
        )
        .await;
        match reply {
            OfflineCharacterAdminReply::Node(reply) => complete(reply),
            other => Err(format!("expected control placement receipt, got {other:?}").into()),
        }
    };
    let preview = deliver(&draft).await?;
    assert_eq!(projection(h).await?, (uuid(WORLD), "1".into(), 0));
    let command = approve(h, &draft, preview).await?;
    let receipt = deliver(&command).await?;
    let expected_world = if channel { WORLD } else { OTHER_WORLD };
    let receipt = serde_json::to_value(receipt)?;
    let placement = &receipt["result"]["result"]["placement"];
    assert_eq!(placement["world_id"], uuid(expected_world));
    if channel {
        assert_eq!(placement["channel_id"], uuid(DESTINATION));
    }
    assert_eq!(serde_json::to_value(deliver(&command).await?)?, receipt);
    assert_eq!(projection(h).await?, (uuid(expected_world), "2".into(), 1));
    if let Some(key) = previous_admission {
        control.await_ready().await?;
        let rows = AdmissionGuardStore::from_root(control).load(&[key]).await?;
        let guard = rows
            .first()
            .and_then(Option::as_ref)
            .ok_or("missing rebound admission guard")?;
        assert_eq!(guard.publication_revision, 2);
        assert!(matches!(
            &guard.state,
            AdmissionAuthorityGuardStateV1::Character { world_id, lease_generation: 2, holder: None, .. }
                if world_id.as_bytes() == &id(OTHER_WORLD)
        ));
    }

    Ok(())
}

async fn seed_offline_guard(h: &Harness) -> TestResult<AdmissionAuthorityGuardKeyV1> {
    let key = AdmissionAuthorityGuardKeyV1::Character(
        CharacterId::decode(&id(CHARACTER)).map_err(fixture::debug)?,
    );
    let change = AdmissionAuthorityPublicationChangeV1 {
        key: key.clone(),
        precondition: AdmissionPublicationPreconditionV1::Bootstrap {
            restored_publication_high_water: None,
        },
        publication_revision: 1,
        source: AdmissionPublicationSourceV1 {
            authority: COMPOSITION_SOURCE_AUTHORITY.into(),
            purpose: AdmissionPublicationPurposeV1::CharacterOwnershipAndLease,
            source_revision: 1,
            decision_identity: "placement-guard-fixture".into(),
            source_observed_at: super::now_secs()?,
            clock_uncertainty_seconds: 0,
        },
        state: AdmissionAuthorityGuardStateV1::Character {
            account_id: uuid(ACCOUNT),
            world_id: WorldId::decode(&id(WORLD)).map_err(fixture::debug)?,
            eligible: true,
            lease_generation: 1,
            holder: None,
        },
    };
    let payload = encode_guard(&change, 16384)?;
    let mut tx = h.pool.begin().await?;
    sqlx::query(
        "INSERT INTO game_durability_admission_character_guards
         (character_id,account_id,world_id,eligible,lease_generation,publication_revision,source_authority,
          source_revision,decision_identity,source_observed_at,clock_uncertainty_seconds,change_json)
         VALUES($1::uuid,$2::uuid,$3::uuid,true,1,1,$4,1,$5,$6,0,$7)",
    )
    .bind(uuid(CHARACTER)).bind(uuid(ACCOUNT)).bind(uuid(WORLD)).bind(&change.source.authority)
    .bind(&change.source.decision_identity).bind(change.source.source_observed_at).bind(&payload)
    .execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_durability_admission_guard_history
         (guard_key,publication_revision,source_authority,source_revision,decision_identity,change_json)
         VALUES(decode('02','hex')||uuid_send($1::uuid),1,$2,1,$3,$4)",
    )
    .bind(uuid(CHARACTER)).bind(&change.source.authority).bind(&change.source.decision_identity)
    .bind(&payload).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(key)
}

#[test]
fn placement_control_cannot_write_protected_tables_directly() -> TestResult {
    run_case("placement_direct_grants", async |h| {
        for statement in [
            "UPDATE game_character_account_guards SET account_id=account_id WHERE false",
            "UPDATE game_character_recovery_admissions SET reconciled_at=reconciled_at WHERE false",
            "UPDATE game_durability_admission_character_guards SET lease_generation=lease_generation WHERE false",
            "INSERT INTO game_durability_admission_character_guards(character_id) SELECT NULL::uuid WHERE false",
            "UPDATE game_durability_admission_runtime_guards SET ready=ready WHERE false",
            "INSERT INTO game_durability_admission_guard_history(guard_key) SELECT NULL::bytea WHERE false",
            "UPDATE game_character_roots SET character_revision=character_revision WHERE false",
            "UPDATE game_character_progression_state SET character_revision=character_revision WHERE false",
            "INSERT INTO game_character_placement_reservations(reservation_ref) SELECT NULL::uuid WHERE false",
            "INSERT INTO game_character_placement_commits(operation_id) SELECT NULL::uuid WHERE false",
            "INSERT INTO game_character_channel_transfers(operation_id) SELECT NULL::uuid WHERE false",
            "INSERT INTO game_character_pending_channel_placements(operation_id) SELECT NULL::uuid WHERE false",
            "INSERT INTO game_character_world_transfers(operation_id) SELECT NULL::uuid WHERE false",
            "INSERT INTO admin_command_ledger(ledger_id) SELECT NULL::uuid WHERE false",
            "INSERT INTO admin_node_receipts(operation_id) SELECT NULL::uuid WHERE false",
        ] {
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL ROLE oteryn_game_control")
                .execute(&mut *tx)
                .await?;
            let denied = sqlx::query(sqlx::AssertSqlSafe(statement))
                .execute(&mut *tx)
                .await;
            tx.rollback().await?;
            assert!(
                matches!(denied, Err(sqlx::Error::Database(ref error))
                if error.code().as_deref()==Some("42501")),
                "{statement}: {denied:?}"
            );
        }
        Ok(())
    })
}

#[test]
fn placement_runtime_can_close_proven_refusal_only_for_its_route() -> TestResult {
    run_case("placement_runtime_close", async |h| {
        let (draft, _) = setup(h, true).await?;
        install_policy(h).await?;
        install_grants(h, &draft, true).await?;
        assert!(matches!(
            register(h, &draft).await?,
            Ok(Attempt::Registered)
        ));
        let mut own = draft.clone();
        own.request_id = uuid(98);
        own.admin_operation_id = uuid(99);
        own.issued_at = utc(h, -90).await?;
        own.expires_at = utc(h, -30).await?;
        signed(&mut own)?;
        assert!(matches!(register(h, &own).await?, Ok(Attempt::Registered)));

        let mut other = own.clone();
        other.request_id = uuid(100);
        other.admin_operation_id = uuid(101);
        other.target.world_id = Some(uuid(OTHER_WORLD));
        signed(&mut other)?;
        let other_agent = "other-placement-agent";
        let mut setup = h.pool.begin().await?;
        assert!(
            sqlx::query_scalar::<_, bool>("SELECT game_admin_set_effect_owner($1,$2,1)")
                .bind(format!("world/{}", uuid(OTHER_WORLD)))
                .bind(other_agent)
                .fetch_one(&mut *setup)
                .await?
        );
        assert!(matches!(
            register_effect_attempt(
                &mut setup,
                &serde_json::to_value(&other)?,
                &effect_command_digest(&other).map_err(fixture::debug)?,
                other_agent,
                1,
            )
            .await,
            Ok(Attempt::Registered)
        ));
        sqlx::query("INSERT INTO game_admin_runtime_refusal_routes VALUES(session_user,$1)")
            .bind(format!("world/{}", uuid(WORLD)))
            .execute(&mut *setup)
            .await?;
        setup.commit().await?;

        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
            .execute(&mut *tx)
            .await?;
        let can_read: bool = sqlx::query_scalar(
            "SELECT has_table_privilege(current_user, 'admin_effect_attempts', 'SELECT')",
        )
        .fetch_one(&mut *tx)
        .await?;
        assert!(!can_read);
        for (id, expected) in [
            (&other.request_id, false),
            (&draft.request_id, false),
            (&own.request_id, true),
        ] {
            let result: Option<Value> =
                sqlx::query_scalar("SELECT game_admin_reconcile_runtime_refusal($1::uuid)")
                    .bind(id)
                    .fetch_one(&mut *tx)
                    .await?;
            assert_eq!(result.is_some(), expected);
            if let Some(result) = result {
                assert_eq!(result["reason"], "ADM_EXPIRED");
            }
        }
        tx.commit().await?;
        let states: Vec<String> = sqlx::query_scalar(
            "SELECT state FROM admin_effect_attempts WHERE request_id IN ($1::uuid,$2::uuid) ORDER BY request_id",
        ).bind(&own.request_id).bind(&other.request_id).fetch_all(&h.pool).await?;
        assert_eq!(states, ["no_effect", "pending"]);
        Ok(())
    })
}

#[test]
fn admin_placement_refuses_unreconciled_recovery_fence() -> TestResult {
    run_case("placement_stale_recovery_ch", async |h| {
        stale_placement(h, true).await
    })?;
    run_world_case("placement_stale_recovery_world", async |h| {
        stale_placement(h, false).await
    })
}

async fn stale_placement(h: &Harness, channel: bool) -> TestResult {
    let (draft, _) = setup(h, channel).await?;
    install_policy(h).await?;
    install_grants(h, &draft, true).await?;
    let preview = complete(deliver(h, &draft).await?)?;
    let command = approve(h, &draft, preview).await?;

    advance_recovery_file(h)?;
    assert_refused(deliver(h, &command).await?, E::AdmTargetUnavailable);
    assert_eq!(projection(h).await?, (uuid(WORLD), "1".into(), 0));
    let attempt: String =
        sqlx::query_scalar("SELECT state FROM admin_effect_attempts WHERE request_id=$1::uuid")
            .bind(&command.request_id)
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(attempt, "pending");
    Ok(())
}

pub(super) fn advance_recovery_file(h: &Harness) -> TestResult {
    let seal = h.recovery.seal_current().map_err(fixture::debug)?;
    let predecessor = seal.record().recovery_generation;
    let issued_at = (seal.record().issued_at + 1).max(u64::try_from(super::now_secs()?)?);
    drop(seal);
    drop(
        h.recovery
            .begin_recovery(predecessor, id(96), issued_at)
            .map_err(fixture::debug)?,
    );
    Ok(())
}

#[test]
fn admin_placement_replays_lost_reply_after_source_channel_revoke() -> TestResult {
    run_case("placement_revoke_replay", async |h| {
        let (draft, _) = setup(h, true).await?;
        install_policy(h).await?;
        install_grants(h, &draft, true).await?;
        let preview = complete(deliver(h, &draft).await?)?;
        let command = approve(h, &draft, preview).await?;
        let lost_reply = serde_json::to_vec(&complete(deliver(h, &command).await?)?)?;
        let mut expired = draft;
        expired.request_id = uuid(98);
        expired.admin_operation_id = uuid(99);
        expired.issued_at = utc(h, -90).await?;
        expired.expires_at = utc(h, -30).await?;
        signed(&mut expired)?;
        assert!(matches!(
            register(h, &expired).await?,
            Ok(Attempt::Registered)
        ));
        let OfflineCharacterAdminReply::NoEffect(original_refusal) =
            offline_reply(h, expired.clone()).await
        else {
            return Err("expired placement did not seal a refusal".into());
        };
        revoke_source(h).await?;
        let replay = complete(socket(h, command.clone()).await)?;
        assert_eq!(serde_json::to_vec(&replay)?, lost_reply);
        let OfflineCharacterAdminReply::NoEffect(refusal) = offline_reply(h, expired).await else {
            return Err("revoking the Channel hid the retained refusal".into());
        };
        assert_eq!(
            serde_json::to_vec(&refusal)?,
            serde_json::to_vec(&original_refusal)?
        );

        let mut changed = command;
        changed.signature.push('x');
        assert_refused(socket(h, changed).await, E::AdmIdempotencyConflict);
        assert_eq!(projection(h).await?, (uuid(WORLD), "2".into(), 1));
        Ok(())
    })
}

#[test]
fn admin_placement_owner_channel_commits_consumes_permit_and_replays_exact_receipt() -> TestResult {
    run_case("placement_channel", async |h| {
        let (draft, destination) = setup(h, true).await?;
        install_policy(h).await?;
        install_grants(h, &draft, true).await?;
        let preview = complete(deliver(h, &draft).await?)?;
        assert_eq!(projection(h).await?, (uuid(WORLD), "1".into(), 0));
        let command = approve(h, &draft, preview).await?;
        let receipt = complete(deliver(h, &command).await?)?;
        let original = serde_json::to_value(&receipt)?;
        assert_eq!(
            original["result"]["result"]["placement"]["channel_id"],
            uuid(DESTINATION)
        );
        assert_eq!(projection(h).await?, (uuid(WORLD), "2".into(), 1));
        let replay = complete(deliver(h, &command).await?)?;
        assert_eq!(serde_json::to_vec(&replay)?, serde_json::to_vec(&receipt)?);

        let mut conflict = command.clone();
        conflict.request_id = uuid(90);
        conflict.params["expected_character_revision"] = json!("2");
        signed(&mut conflict)?;
        assert!(matches!(
            register(h, &conflict).await?,
            Ok(Attempt::ConflictRecorded)
        ));

        assert_refused(socket(h, conflict).await, E::AdmIdempotencyConflict);

        let proof = ledger(h, &command, None)
            .await?
            .ok_or("missing Game receipt")?;
        assert_eq!(proof["status"], "committed");
        assert_eq!(proof["receipt"], original);
        assert_eq!(
            proof["intent_digest"],
            effect_command_digest(&command).map_err(fixture::debug)?
        );
        let pending: String = sqlx::query_scalar(
            "SELECT t.channel_id::text FROM game_character_pending_channel_placements p
             JOIN game_character_channel_transfers t USING(operation_id)",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(pending, uuid(DESTINATION));
        assert_eq!(destination, scope(WORLD, DESTINATION)?);
        assert!(matches!(
            consume_at_admission(h, CHANNEL, 2).await,
            Err(sqlx::Error::Database(error)) if error.code().as_deref()==Some("OTH02")
        ));
        consume_at_admission(h, DESTINATION, 3).await?;
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM game_character_pending_channel_placements",
            )
            .fetch_one(&h.pool)
            .await?,
            0
        );
        Ok(())
    })
}

#[test]
fn admin_placement_uses_numeric_recovery_generation() -> TestResult {
    run_case("placement_generation", async |h| {
        for _ in 1..10 {
            admit_recovery(h).await?;
        }
        let (draft, _) = setup(h, true).await?;
        install_policy(h).await?;
        install_grants(h, &draft, true).await?;
        let reply = deliver(h, &draft).await?;
        assert!(
            matches!(&reply, NodeAdminReply::Completed { .. }),
            "{reply:?}"
        );
        assert_eq!(
            serde_json::to_value(complete(reply)?)?["result"]["result"]["recovery_generation"],
            "10"
        );
        Ok(())
    })
}

#[test]
fn admin_placement_world_refuses_pending_paid_character_service() -> TestResult {
    run_world_case("placement_paid_service", async |h| {
        let (draft, _) = setup(h, false).await?;
        install_policy(h).await?;
        install_grants(h, &draft, true).await?;
        let preview = complete(deliver(h, &draft).await?)?;
        let command = approve(h, &draft, preview).await?;
        seed_paid_service(h).await?;
        assert!(matches!(
            register(h, &command).await?,
            Ok(Attempt::Registered)
        ));
        let first = offline_reply(h, command.clone()).await;
        clear_paid_service(h).await?;
        let replay = offline_reply(h, command).await;
        assert_precondition_replay(first, replay)?;
        assert_eq!(projection(h).await?, (uuid(WORLD), "1".into(), 0));
        Ok(())
    })
}

async fn seed_paid_service(h: &Harness) -> TestResult {
    sqlx::query(
        "WITH purchase AS (
            INSERT INTO store_purchase_requests
                (purchase_request_id, account_id, character_id, binding_digest, state, checkout_world_id)
            VALUES ($1::uuid,$2::uuid,$3::uuid,decode(repeat('ab',32),'hex'),1,$4::uuid)
            RETURNING purchase_request_id,character_id,checkout_world_id
         )
         INSERT INTO game_store_character_service_reservations
             (purchase_request_id,character_id,world_id,old_sex,new_sex)
         SELECT purchase_request_id,character_id,checkout_world_id,2,1 FROM purchase",
    )
    .bind(uuid(98))
    .bind(uuid(ACCOUNT))
    .bind(uuid(CHARACTER))
    .bind(uuid(WORLD))
    .execute(&h.pool)
    .await?;
    Ok(())
}

async fn clear_paid_service(h: &Harness) -> TestResult {
    sqlx::query(
        r#"WITH refused AS (
            UPDATE store_purchase_requests
            SET state=2, answer=convert_to('{"result":"INSUFFICIENT_BALANCE"}','UTF8')
            WHERE purchase_request_id=$1::uuid
            RETURNING purchase_request_id
        )
        UPDATE game_store_character_service_reservations
        SET state=3 WHERE purchase_request_id IN (SELECT purchase_request_id FROM refused)"#,
    )
    .bind(uuid(98))
    .execute(&h.pool)
    .await?;
    Ok(())
}

#[test]
fn admin_placement_channel_lock_timeout_is_retryable_and_executes_nothing() -> TestResult {
    run_case("placement_full_channel_lock_timeout", async |h| {
        let (draft, _) = setup(h, true).await?;
        install_policy(h).await?;
        install_grants(h, &draft, true).await?;
        let command = approve(h, &draft, complete(deliver(h, &draft).await?)?).await?;
        fill_destination(h).await?;
        assert!(matches!(
            register(h, &command).await?,
            Ok(Attempt::Registered)
        ));
        // A concurrent re-registration holds the command row past the lock timeout,
        // and the destination empties before it lets go.
        let mut gate = h.pool.begin().await?;
        let gate_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *gate)
            .await?;
        sqlx::query(
            "SELECT FROM admin_effect_commands c JOIN admin_effect_attempts a USING(operation_id)
             WHERE a.request_id=$1::uuid FOR NO KEY UPDATE OF c",
        )
        .bind(&command.request_id)
        .execute(&mut *gate)
        .await?;
        let seam = async {
            let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
            let mut first_wait = None;
            loop {
                let waiter = gate_waiter(h, gate_pid).await?;
                match (&first_wait, waiter) {
                    (None, Some(waiter)) => first_wait = Some(waiter),
                    (Some(first), waiter) if waiter.as_ref() != Some(first) => break,
                    _ => {}
                }
                if tokio::time::Instant::now() >= deadline {
                    return Err("the executor's lock wait did not end".into());
                }
                tokio::time::sleep(std::time::Duration::from_millis(1)).await;
            }
            empty_destination(&h.pool).await?;
            gate.rollback().await?;
            TestResult::Ok(())
        };
        let (first, seam) = tokio::join!(offline_reply(h, command.clone()), seam);
        seam?;
        assert!(
            matches!(
                first,
                OfflineCharacterAdminReply::Node(NodeAdminReply::NotIssued { code: E::AdmBusy })
            ),
            "expected a retryable refusal, got {first:?}"
        );
        let state: String =
            sqlx::query_scalar("SELECT state FROM admin_effect_attempts WHERE request_id=$1::uuid")
                .bind(&command.request_id)
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(state, "pending");
        assert_eq!(projection(h).await?, (uuid(WORLD), "1".into(), 0));
        let replay = offline_reply(h, command).await;
        assert!(
            matches!(
                replay,
                OfflineCharacterAdminReply::Node(NodeAdminReply::Completed { .. })
            ),
            "expected the retry to execute, got {replay:?}"
        );
        Ok(())
    })
}

/// The backend `holder` blocks, with the start of the statement that waits.
async fn gate_waiter(h: &Harness, holder: i32) -> TestResult<Option<(i32, String)>> {
    Ok(sqlx::query_as(
        "SELECT pid, query_start::text FROM pg_stat_activity
         WHERE $1 = ANY(pg_blocking_pids(pid)) ORDER BY pid LIMIT 1",
    )
    .bind(holder)
    .fetch_optional(&h.pool)
    .await?)
}

#[test]
fn admin_placement_channel_refuses_full_destination_on_replay() -> TestResult {
    run_case("placement_full_channel", async |h| {
        let (draft, _) = setup(h, true).await?;
        install_policy(h).await?;
        install_grants(h, &draft, true).await?;
        let command = approve(h, &draft, complete(deliver(h, &draft).await?)?).await?;
        fill_destination(h).await?;
        assert!(matches!(
            register(h, &command).await?,
            Ok(Attempt::Registered)
        ));
        let first = offline_reply(h, command.clone()).await;
        empty_destination(&h.pool).await?;
        let replay = offline_reply(h, command).await;
        assert_precondition_replay(first, replay)?;
        assert_eq!(projection(h).await?, (uuid(WORLD), "1".into(), 0));
        Ok(())
    })
}

async fn fill_destination(h: &Harness) -> TestResult {
    sqlx::query(
        "UPDATE game_channel_pvp_types SET player_capacity=1 WHERE world_id=$1::uuid AND channel_id=$2::uuid",
    )
    .bind(uuid(WORLD)).bind(uuid(DESTINATION)).execute(&h.pool).await?;
    sqlx::query(
        "INSERT INTO game_durability_reconnect_sessions (
             game_session_id,account_id,character_id,world_id,runtime_scope_kind,runtime_scope_world_id,
             runtime_scope_channel_id,control_loss_epoch,original_grace_deadline,predecessor_generation,
             character_lease_generation,scope_ownership_generation,current_generation,current_transport_ref,session_state)
         VALUES ($1::uuid,$2::uuid,$3::uuid,$4::uuid,1,$4::uuid,$5::uuid,1,10,1,1,1,1,decode(repeat('09',16),'hex'),2)",
    )
    .bind(uuid(91)).bind(uuid(92)).bind(uuid(93)).bind(uuid(WORLD)).bind(uuid(DESTINATION))
    .execute(&h.pool).await?;
    Ok(())
}

async fn empty_destination(db: impl sqlx::PgExecutor<'_>) -> TestResult {
    sqlx::query("DELETE FROM game_durability_reconnect_sessions WHERE game_session_id=$1::uuid")
        .bind(uuid(91))
        .execute(db)
        .await?;
    Ok(())
}

fn assert_precondition_replay(
    first: OfflineCharacterAdminReply,
    replay: OfflineCharacterAdminReply,
) -> TestResult {
    let (OfflineCharacterAdminReply::NoEffect(first), OfflineCharacterAdminReply::NoEffect(replay)) =
        (&first, &replay)
    else {
        return Err(
            format!("expected sealed refusal and replay, got {first:?} and {replay:?}").into(),
        );
    };
    assert_eq!(first.reason, E::AdmPreconditionFailed);
    assert_eq!(serde_json::to_value(first)?, serde_json::to_value(replay)?);
    Ok(())
}

#[test]
fn offline_stats_refusal_for_pending_paid_service_is_sealed() -> TestResult {
    run_case("stats_paid_service", async |h| {
        let (draft, _) = setup(h, false).await?;
        assert!(
            sqlx::query_scalar::<_, bool>(
                "SELECT game_admin_replace_effect_authority('test',1,'[]')"
            )
            .fetch_one(&h.pool)
            .await?
        );
        // Exercise the database proof independently of native content activation.
        let vectors: Value = serde_json::from_str(include_str!(
            "../../../../../docs/contracts/admin-control/v1/fixtures/adm-g10/player.stats.set.vectors.json"
        ))?;
        let mut command: Request =
            serde_json::from_value(vectors["cases"]["success"]["request"].clone())?;
        command.target = draft.target;
        command.issued_at = draft.issued_at;
        command.expires_at = draft.expires_at;
        command.actor.step_up_at = Some(command.issued_at.clone());
        command.params["expected_character_revision"] = json!("1");
        signed(&mut command)?;
        assert!(matches!(
            register(h, &command).await?,
            Ok(Attempt::Registered)
        ));
        assert_eq!(
            reconcile_refusal(h, &command, Some("ADM_PRECONDITION_FAILED")).await?,
            None
        );
        seed_paid_service(h).await?;
        let first = reconcile_refusal(h, &command, Some("ADM_PRECONDITION_FAILED")).await?;
        clear_paid_service(h).await?;
        let replay = offline_reply(h, command).await;
        let receipt = first.ok_or("missing sealed stats refusal")?;
        assert_precondition_replay(
            OfflineCharacterAdminReply::NoEffect(serde_json::from_value(receipt)?),
            replay,
        )?;
        Ok(())
    })
}

async fn reconcile_refusal(
    h: &Harness,
    request: &Request,
    reason: Option<&str>,
) -> TestResult<Option<Value>> {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_control")
        .execute(&mut *tx)
        .await?;
    let receipt = sqlx::query_scalar("SELECT game_admin_reconcile_offline_refusal($1,$2,$3)")
        .bind(Json(request))
        .bind(AGENT)
        .bind(reason)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(receipt)
}

#[test]
fn admin_control_fences_migration_is_rerunnable() -> TestResult {
    run_case("admin_control_fences_rerun", async |h| {
        let definition = "SELECT pg_get_functiondef('game_admin_world_placement_blocked(uuid,uuid,bigint)'::regprocedure)";
        let before: String = sqlx::query_scalar(definition).fetch_one(&h.pool).await?;
        for _ in 0..2 {
            sqlx::raw_sql(include_str!(
                "../../../migrations/3694_admin_control_fences.sql"
            ))
            .execute(&h.pool)
            .await?;
            let after: String = sqlx::query_scalar(definition).fetch_one(&h.pool).await?;
            assert_eq!(after, before);
        }
        Ok(())
    })
}

#[test]
fn admin_placement_preserves_selection_after_destination_revocation() -> TestResult {
    run_case("placement_destination_revoked", async |h| {
        let (draft, destination) = setup(h, true).await?;
        install_policy(h).await?;
        install_grants(h, &draft, true).await?;
        let command = approve(h, &draft, complete(deliver(h, &draft).await?)?).await?;
        complete(deliver(h, &command).await?)?;
        revoke(h, destination).await?;
        let admission = consume_at_admission(h, CHANNEL, 2).await;
        assert!(
            matches!(
                &admission,
                Err(sqlx::Error::Database(error)) if error.code().as_deref()==Some("OTH02")
            ),
            "{admission:?}"
        );
        let selected: String = sqlx::query_scalar(
            "SELECT t.channel_id::text FROM game_character_pending_channel_placements p
             JOIN game_character_channel_transfers t USING(operation_id)
             WHERE p.character_id=$1::uuid",
        )
        .bind(uuid(CHARACTER))
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(selected, uuid(DESTINATION));
        assert_eq!(projection(h).await?, (uuid(WORLD), "2".into(), 1));
        Ok(())
    })
}

async fn revoke(h: &Harness, scope: RuntimeScopeRefV1) -> TestResult {
    let RuntimeScopeRefV1::Channel {
        world_id,
        channel_id,
    } = scope
    else {
        return Err("expected a channel scope".into());
    };
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,$1::uuid,$2::uuid,3) ON CONFLICT DO NOTHING")
        .bind(uuid_text(world_id.as_bytes()))
        .bind(uuid_text(channel_id.as_bytes()))
        .execute(&h.pool)
        .await?;
    h.root.await_ready().await?;
    let predecessor = h
        .root
        .read_runtime_scope_predecessor(scope)
        .await
        .map_err(fixture::debug)?
        .ok_or("missing source assignment")?;
    h.root.await_ready().await?;
    assert!(matches!(
        h.writer
            .submit(&AssignmentRequest {
                operation_key: OperationKey::from_bytes([93; 32]),
                actor: ControlActor::new("oteryn_test_admin").map_err(fixture::debug)?,
                command: AssignmentCommand::Revoke { scope, predecessor },
            })
            .await
            .map_err(fixture::debug)?,
        AssignmentOutcome::Committed(_)
    ));
    Ok(())
}

#[test]
fn admin_placement_case_bound_staff_world_commits_root_projection_and_replay() -> TestResult {
    run_world_case("placement_world", async |h| {
        let (draft, _) = setup(h, false).await?;
        install_policy(h).await?;
        install_grants(h, &draft, true).await?;
        let preview = complete(deliver(h, &draft).await?)?;
        assert_eq!(projection(h).await?, (uuid(WORLD), "1".into(), 0));
        let command = approve(h, &draft, preview).await?;
        let receipt = complete(deliver(h, &command).await?)?;
        let result = serde_json::to_value(&receipt)?;
        assert_eq!(
            result["result"]["result"]["placement"],
            json!({
                "command": "TransferCharacterWorld", "from_world_id": uuid(WORLD), "world_id": uuid(OTHER_WORLD),
            })
        );
        assert_eq!(projection(h).await?, (uuid(OTHER_WORLD), "2".into(), 1));
        assert_eq!(
            serde_json::to_vec(&complete(deliver(h, &command).await?)?)?,
            serde_json::to_vec(&receipt)?,
        );
        assert_eq!(projection(h).await?, (uuid(OTHER_WORLD), "2".into(), 1));
        let durable: (String, String) = sqlx::query_as(
            "SELECT t.to_world_id::text,o.snapshot->>'world_id'
             FROM game_character_world_transfers t JOIN game_character_service_outbox o USING(character_id)
             WHERE t.admin_placement",
        ).fetch_one(&h.pool).await?;
        assert_eq!(durable, (uuid(OTHER_WORLD), uuid(OTHER_WORLD)));
        Ok(())
    })
}

#[test]
fn admin_placement_restore_reattests_the_surviving_receipt_unchanged() -> TestResult {
    run_case("placement_survived", async |h| {
        let (draft, _) = setup(h, true).await?;
        install_policy(h).await?;
        install_grants(h, &draft, true).await?;
        let preview = complete(deliver(h, &draft).await?)?;
        let command = approve(h, &draft, preview).await?;
        let completed = serde_json::to_value(complete(deliver(h, &command).await?)?)?;
        assert!(settlement(h, &command, 2).await?.is_none());
        admit_recovery(h).await?;
        assert!(settlement(h, &command, 1).await?.is_none());
        let proof = settlement(h, &command, 2)
            .await?
            .ok_or("missing restored placement evidence")?;
        assert_eq!(proof["recovery_generation"], "2");
        assert_eq!(proof["recovery_event_id"], uuid(96));
        assert_eq!(proof["outcome"]["status"], "committed");
        assert_eq!(proof["outcome"]["receipt"], completed);
        assert_eq!(settlement(h, &command, 2).await?, Some(proof));
        Ok(())
    })
}

#[test]
fn admin_placement_restore_seals_expired_lost_delivery_and_fences_reissue() -> TestResult {
    run_case("placement_lost", async |h| {
        let (draft, _) = setup(h, true).await?;
        install_policy(h).await?;
        install_grants(h, &draft, true).await?;
        let preview = complete(deliver(h, &draft).await?)?;
        let command = approve(h, &draft, preview).await?;
        let mut lost = command.clone();
        lost.expires_at = utc(h, -30).await?;
        lost.issued_at = utc(h, -90).await?;
        signed(&mut lost)?;
        assert!(settlement(h, &lost, 1).await?.is_none());
        admit_recovery(h).await?;
        assert!(settlement(h, &command, 2).await?.is_none());
        let proof = settlement(h, &lost, 2)
            .await?
            .ok_or("missing restored no-effect proof")?;
        assert_eq!(proof["outcome"]["status"], "no_effect");
        assert_eq!(proof["outcome"]["receipt"]["reason"], "ADM_EXPIRED");
        assert_eq!(settlement(h, &lost, 2).await?, Some(proof));
        assert_refused(deliver(h, &command).await?, E::AdmIdempotencyConflict);
        assert_eq!(projection(h).await?, (uuid(WORLD), "1".into(), 0));
        Ok(())
    })
}

#[test]
fn admin_placement_disabled_bad_input_and_missing_approver_scope_are_refused() -> TestResult {
    run_case("placement_scope", async |h| {
        let (mut draft, _) = setup(h, true).await?;
        install_grants(h, &draft, false).await?;
        assert_refused(deliver(h, &draft).await?, E::AdmForbidden);
        let mut invalid = draft.clone();
        invalid.params["placement"]["target_world_id"] = json!(uuid(OTHER_WORLD));
        assert_refused(socket(h, invalid).await, E::AdmInvalidParams);
        install_policy(h).await?;
        draft.request_id = uuid(96);
        draft.admin_operation_id = uuid(97);
        signed(&mut draft)?;
        let preview = complete(deliver(h, &draft).await?)?;
        let command = approve(h, &draft, preview).await?;
        assert_refused(deliver(h, &command).await?, E::AdmForbidden);
        assert_eq!(projection(h).await?, (uuid(WORLD), "1".into(), 0));
        Ok(())
    })
}

#[test]
fn admin_placement_world_refuses_a_character_without_a_vocation() -> TestResult {
    run_case("placement_unchosen_vocation", async |h| {
        let (draft, _) = setup(h, false).await?;
        install_policy(h).await?;
        install_grants(h, &draft, true).await?;
        let chosen: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM game_character_build_state WHERE vocation<>'none')",
        )
        .fetch_one(&h.pool)
        .await?;
        assert!(!chosen);
        // The same draft previews for a Knight in the case-bound staff case.
        assert_refused(deliver(h, &draft).await?, E::AdmPreconditionFailed);
        assert_eq!(projection(h).await?, (uuid(WORLD), "1".into(), 0));
        Ok(())
    })
}

#[test]
fn admin_placement_world_refuses_a_running_store_xp_boost() -> TestResult {
    run_world_case("placement_xp_boost", async |h| {
        let (draft, _) = setup(h, false).await?;
        install_policy(h).await?;
        install_grants(h, &draft, true).await?;
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO game_store_hunting_xp_boosts(operation_id,character_id,world_id,remaining_minutes,next_minute_at)
             VALUES(game_character_uuid_v7(),$1::uuid,$2::uuid,30,statement_timestamp())",
        )
        .bind(uuid(CHARACTER))
        .bind(uuid(WORLD))
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;

        assert_refused(deliver(h, &draft).await?, E::AdmPreconditionFailed);
        assert_eq!(projection(h).await?, (uuid(WORLD), "1".into(), 0));
        eprintln!("PG_ASSERT admin_placement_running_xp_boost_refused ok");
        Ok(())
    })
}

#[test]
fn admin_placement_world_preview_refuses_pending_rename() -> TestResult {
    run_world_case("placement_preview_pending_rename", async |h| {
        let (draft, _) = setup(h, false).await?;
        install_policy(h).await?;
        install_grants(h, &draft, true).await?;
        let purchase = reserve_rename(h).await?;

        assert_refused(deliver(h, &draft).await?, E::AdmPreconditionFailed);
        let proof = ledger(h, &draft, None)
            .await?
            .ok_or("missing World placement preview refusal")?;
        assert_eq!(proof["status"], "no_effect");
        assert_eq!(proof["receipt"]["reason"], "ADM_PRECONDITION_FAILED");
        assert_eq!(projection(h).await?, (uuid(WORLD), "1".into(), 0));
        let hold: (String, i16, String) = sqlx::query_as(
            "SELECT world_id::text, state, name_key FROM game_store_character_service_reservations
             WHERE purchase_request_id=$1::uuid",
        )
        .bind(&purchase)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(hold, (uuid(WORLD), 1, "redwoodvale".into()));
        eprintln!("PG_ASSERT admin_placement_preview_pending_rename_refused ok");
        Ok(())
    })
}

#[test]
fn admin_placement_world_refuses_rename_reserved_after_preview() -> TestResult {
    run_world_case("placement_pending_rename", async |h| {
        let (draft, _) = setup(h, false).await?;
        install_policy(h).await?;
        install_grants(h, &draft, true).await?;
        let preview = complete(deliver(h, &draft).await?)?;
        let command = approve(h, &draft, preview).await?;
        let purchase = reserve_rename(h).await?;

        assert_refused(deliver(h, &command).await?, E::AdmPreconditionFailed);
        assert_eq!(projection(h).await?, (uuid(WORLD), "1".into(), 0));
        let hold: (String, i16, String) = sqlx::query_as(
            "SELECT world_id::text, state, name_key FROM game_store_character_service_reservations
             WHERE purchase_request_id=$1::uuid",
        )
        .bind(&purchase)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(hold, (uuid(WORLD), 1, "redwoodvale".into()));
        eprintln!("PG_ASSERT admin_placement_pending_rename_refused ok");
        Ok(())
    })
}

#[test]
fn admin_placement_store_hold_exact_replay_returns_original_receipt() -> TestResult {
    run_world_case("placement_store_hold_replay", async |h| {
        let command = registered_world_placement(h).await?;
        let purchase = reserve_rename(h).await?;
        let original = offline_reply(h, command.clone()).await;
        release_rename(h, &purchase).await?;
        let replay = offline_reply(h, command.clone()).await;
        let (
            OfflineCharacterAdminReply::NoEffect(original),
            OfflineCharacterAdminReply::NoEffect(replay),
        ) = (&original, &replay)
        else {
            return Err(format!(
                "expected durable Store hold refusal and replay, got {original:?} then {replay:?}"
            )
            .into());
        };
        assert_eq!(original.reason, E::AdmPreconditionFailed);
        assert_eq!(serde_json::to_vec(original)?, serde_json::to_vec(replay)?);
        let proof = ledger(h, &command, None)
            .await?
            .ok_or("missing Store hold ledger proof")?;
        assert_eq!(proof["status"], "no_effect");
        assert_eq!(proof["receipt"], serde_json::to_value(original)?);
        assert_eq!(projection(h).await?, (uuid(WORLD), "1".into(), 0));
        eprintln!("PG_ASSERT admin_placement_store_hold_exact_replay ok");
        Ok(())
    })
}

#[test]
fn admin_placement_store_hold_replay_rejects_changed_binding() -> TestResult {
    run_world_case("placement_store_hold_binding", async |h| {
        let command = registered_world_placement(h).await?;
        let purchase = reserve_rename(h).await?;
        let first = offline_reply(h, command.clone()).await;
        release_rename(h, &purchase).await?;
        revoke_source(h).await?;

        let mut changed = command.clone();
        changed.params["capacity_reservation_ref"] = json!(uuid(97));
        signed(&mut changed)?;
        let reply = offline_reply(h, changed).await;
        if !matches!(
            reply,
            OfflineCharacterAdminReply::Node(NodeAdminReply::NotIssued {
                code: E::AdmIdempotencyConflict
            })
        ) {
            return Err(
                format!("expected changed Store hold binding to conflict, got {reply:?}").into(),
            );
        }
        let (
            OfflineCharacterAdminReply::NoEffect(original),
            OfflineCharacterAdminReply::NoEffect(replay),
        ) = (first, offline_reply(h, command).await)
        else {
            return Err("binding mismatch did not preserve the original refusal".into());
        };
        assert_eq!(serde_json::to_vec(&original)?, serde_json::to_vec(&replay)?);
        assert_eq!(projection(h).await?, (uuid(WORLD), "1".into(), 0));
        eprintln!("PG_ASSERT admin_placement_store_hold_changed_binding ok");
        Ok(())
    })
}

#[test]
fn admin_placement_store_hold_blocks_control_role_writer() -> TestResult {
    run_world_case("placement_store_hold_writer", async |h| {
        let command = registered_world_placement(h).await?;
        assert!(try_control_world_placement(h, &command, false).await?);
        let purchase = reserve_rename(h).await?;
        if try_control_world_placement(h, &command, true).await? {
            return Err(
                "control-role SQL writer applied World placement over a pending Store hold".into(),
            );
        }
        let proof = ledger(h, &command, None)
            .await?
            .ok_or("missing direct writer ledger proof")?;
        assert_eq!(proof["status"], "no_effect");
        assert_eq!(proof["receipt"]["reason"], "ADM_PRECONDITION_FAILED");
        assert_eq!(projection(h).await?, (uuid(WORLD), "1".into(), 0));
        release_rename(h, &purchase).await?;
        let OfflineCharacterAdminReply::NoEffect(replay) = offline_reply(h, command).await else {
            return Err("direct writer refusal could not be replayed".into());
        };
        assert_eq!(proof["receipt"], serde_json::to_value(&replay)?);
        eprintln!("PG_ASSERT admin_placement_store_hold_control_writer ok");
        Ok(())
    })
}

#[test]
fn admin_placement_store_hold_proves_refusal_to_control_ledger() -> TestResult {
    run_world_case("placement_store_hold_verifier", async |h| {
        let (draft, _) = setup(h, false).await?;
        install_policy(h).await?;
        install_grants(h, &draft, true).await?;
        assert!(matches!(
            register(h, &draft).await?,
            Ok(Attempt::Registered)
        ));
        let purchase = reserve_rename(h).await?;
        let proof = ledger(h, &draft, Some("ADM_PRECONDITION_FAILED"))
            .await?
            .ok_or("missing Store hold reconciliation proof")?;
        if proof["status"] != "no_effect" {
            return Err(format!("Store hold verifier left the preview {}", proof["status"]).into());
        }
        assert_eq!(proof["receipt"]["reason"], "ADM_PRECONDITION_FAILED");
        release_rename(h, &purchase).await?;
        assert_eq!(ledger(h, &draft, None).await?, Some(proof));
        eprintln!("PG_ASSERT admin_placement_store_hold_control_verifier ok");
        Ok(())
    })
}

async fn registered_world_placement(h: &Harness) -> TestResult<Request> {
    let (draft, _) = setup(h, false).await?;
    install_policy(h).await?;
    install_grants(h, &draft, true).await?;
    let preview = complete(deliver(h, &draft).await?)?;
    let command = approve(h, &draft, preview).await?;
    assert!(matches!(
        register(h, &command).await?,
        Ok(Attempt::Registered)
    ));
    Ok(command)
}

async fn try_control_world_placement(
    h: &Harness,
    command: &Request,
    keep_refusal: bool,
) -> TestResult<bool> {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_control")
        .execute(&mut *tx)
        .await?;
    let request = serde_json::to_value(command)?;
    let params: PlacementParams = serde_json::from_value(command.params.clone())?;
    let targets =
        [params.placement.source(), params.placement.destination()].map(|(world, channel)| {
            let mut target = request["target"].clone();
            target["placement_world_id"] = json!(world);
            target["placement_channel_id"] = json!(channel);
            target["placement_profile"] = json!(params.authorization.profile());
            target
        });
    authorize_effect(&mut tx, &request, &targets)
        .await
        .map_err(fixture::debug)?;
    let applied: bool = sqlx::query_scalar("SELECT game_admin_apply_character_placement($1,$2)")
        .bind(Json(&request))
        .bind(AGENT)
        .fetch_one(&mut *tx)
        .await?;
    if keep_refusal && !applied {
        tx.commit().await?;
    } else {
        tx.rollback().await?;
    }
    Ok(applied)
}

async fn reserve_rename(h: &Harness) -> TestResult<String> {
    let purchase = uuid(98);
    let mut tx = h.pool.begin().await?;
    sqlx::query(
        "INSERT INTO store_purchase_requests
         (purchase_request_id, account_id, character_id, binding_digest, state, checkout_world_id)
         VALUES ($1::uuid, $2::uuid, $3::uuid, decode(repeat('ab',32),'hex'), 1, $4::uuid)",
    )
    .bind(&purchase)
    .bind(uuid(ACCOUNT))
    .bind(uuid(CHARACTER))
    .bind(uuid(WORLD))
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_store_character_service_reservations
         (purchase_request_id, character_id, world_id, requested_name,
          origin_session_id, origin_connection_generation)
         VALUES ($1::uuid, $2::uuid, $3::uuid, 'Redwood Vale', $4::uuid, 1)",
    )
    .bind(&purchase)
    .bind(uuid(CHARACTER))
    .bind(uuid(WORLD))
    .bind(uuid(99))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(purchase)
}

async fn revoke_source(h: &Harness) -> TestResult {
    let source = scope(WORLD, CHANNEL)?;
    h.root.await_ready().await?;
    let predecessor = h
        .root
        .read_runtime_scope_predecessor(source)
        .await
        .map_err(fixture::debug)?
        .ok_or("missing source assignment")?;
    h.root.await_ready().await?;
    assert!(matches!(
        h.writer
            .submit(&AssignmentRequest {
                operation_key: OperationKey::from_bytes([93; 32]),
                actor: ControlActor::new("oteryn_test_admin").map_err(fixture::debug)?,
                command: AssignmentCommand::Revoke {
                    scope: source,
                    predecessor
                },
            })
            .await
            .map_err(fixture::debug)?,
        AssignmentOutcome::Committed(_)
    ));
    Ok(())
}

async fn release_rename(h: &Harness, purchase: &str) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query(
        r#"UPDATE store_purchase_requests
           SET state=2, answer=convert_to('{"result":"ACCOUNT_RESTRICTED"}','UTF8')
           WHERE purchase_request_id=$1::uuid AND state=1"#,
    )
    .bind(purchase)
    .execute(&mut *tx)
    .await?;
    let released = sqlx::query(
        "UPDATE game_store_character_service_reservations SET state=3
         WHERE purchase_request_id=$1::uuid AND state=1",
    )
    .bind(purchase)
    .execute(&mut *tx)
    .await?;
    assert_eq!(released.rows_affected(), 1);
    tx.commit().await?;
    Ok(())
}

#[test]
fn admin_placement_approver_revocation_after_preview_fences_commit() -> TestResult {
    run_case("placement_revoked", async |h| {
        let (draft, _) = setup(h, true).await?;
        install_policy(h).await?;
        install_grants(h, &draft, true).await?;
        let preview = complete(deliver(h, &draft).await?)?;
        let command = approve(h, &draft, preview).await?;
        assert!(
            sqlx::query_scalar::<_, bool>("SELECT game_admin_revoke_effect_approval($1,2)")
                .bind(uuid(79))
                .fetch_one(&h.pool)
                .await?
        );
        assert_refused(deliver(h, &command).await?, E::AdmForbidden);
        assert_eq!(projection(h).await?, (uuid(WORLD), "1".into(), 0));
        Ok(())
    })
}

#[test]
fn admin_placement_durable_online_character_is_refused_before_any_move() -> TestResult {
    run_case("placement_online", async |h| {
        let (draft, _) = setup(h, true).await?;
        install_policy(h).await?;
        install_grants(h, &draft, true).await?;
        sqlx::query(
            "INSERT INTO game_durability_reconnect_sessions (
                 game_session_id,account_id,character_id,world_id,runtime_scope_kind,runtime_scope_world_id,
                 runtime_scope_channel_id,control_loss_epoch,original_grace_deadline,predecessor_generation,
                 character_lease_generation,scope_ownership_generation,current_generation,current_transport_ref,session_state)
             VALUES ($1::uuid,$2::uuid,$3::uuid,$4::uuid,1,$4::uuid,$5::uuid,1,10,1,1,1,1,decode(repeat('09',16),'hex'),2)",
        )
        .bind(uuid(91)).bind(uuid(ACCOUNT)).bind(uuid(CHARACTER)).bind(uuid(WORLD)).bind(uuid(CHANNEL))
        .execute(&h.pool).await?;
        assert_refused(deliver(h, &draft).await?, E::AdmPreconditionFailed);
        assert_eq!(projection(h).await?, (uuid(WORLD), "1".into(), 0));
        Ok(())
    })
}

#[test]
fn admin_placement_stale_destination_fence_refuses_approved_commit() -> TestResult {
    run_case("placement_stale", async |h| {
        let (draft, destination) = setup(h, true).await?;
        install_policy(h).await?;
        install_grants(h, &draft, true).await?;
        let preview = complete(deliver(h, &draft).await?)?;
        let command = approve(h, &draft, preview).await?;
        fixture::publish_readiness_for_scope(&h.pool, &h.root, &h.node, 1, destination).await?;
        assert_refused(deliver(h, &command).await?, E::AdmPreviewStale);
        let mut different = command.clone();
        different
            .reason
            .as_mut()
            .ok_or("missing case")?
            .text
            .push('!');
        signed(&mut different)?;
        assert_refused(socket(h, different).await, E::AdmIdempotencyConflict);
        let retained = ledger(h, &command, None)
            .await?
            .ok_or("missing refusal ledger")?;
        assert_eq!(retained["status"], "no_effect");
        assert_eq!(retained["receipt"]["reason"], "ADM_PREVIEW_STALE");
        let replay = offline_reply(h, command).await;
        let OfflineCharacterAdminReply::NoEffect(receipt) = replay else {
            return Err(format!("expected exact refusal receipt, got {replay:?}").into());
        };
        assert_eq!(serde_json::to_value(receipt)?, retained["receipt"]);
        assert_eq!(projection(h).await?, (uuid(WORLD), "1".into(), 0));
        Ok(())
    })
}

#[test]
fn admin_placement_expired_delivery_can_be_sealed_and_never_reissued() -> TestResult {
    run_case("placement_expired", async |h| {
        let (draft, _) = setup(h, true).await?;
        install_policy(h).await?;
        install_grants(h, &draft, true).await?;
        let preview = complete(deliver(h, &draft).await?)?;
        let mut command = approve(h, &draft, preview).await?;
        let live_expiry = command.expires_at.clone();
        command.expires_at = utc(h, -1).await?;
        signed(&mut command)?;
        assert!(matches!(
            register(h, &command).await?,
            Ok(Attempt::Registered)
        ));
        assert_eq!(
            ledger(h, &command, None)
                .await?
                .ok_or("missing pending proof")?["status"],
            "issued_unknown"
        );
        assert_refused(socket(h, command.clone()).await, E::AdmExpired);
        let proof = ledger(h, &command, Some("ADM_EXPIRED"))
            .await?
            .ok_or("missing sealed proof")?;
        assert_eq!(proof["status"], "no_effect");
        assert_eq!(proof["receipt"]["reason"], "ADM_EXPIRED");
        assert_refused(socket(h, command.clone()).await, E::AdmExpired);
        command.request_id = uuid(90);
        command.expires_at = live_expiry;
        signed(&mut command)?;
        assert_refused(deliver(h, &command).await?, E::AdmIdempotencyConflict);
        assert_eq!(projection(h).await?, (uuid(WORLD), "1".into(), 0));
        Ok(())
    })
}

pub(super) fn run_case(
    tag: &'static str,
    case: impl AsyncFnOnce(&Harness) -> TestResult + Send + 'static,
) -> TestResult {
    run_case_with(tag, None, case)
}

/// A World placement needs a character that chose its vocation.
fn run_world_case(
    tag: &'static str,
    case: impl AsyncFnOnce(&Harness) -> TestResult + Send + 'static,
) -> TestResult {
    run_case_with(tag, Some("Knight"), case)
}

fn run_case_with(
    tag: &'static str,
    vocation: Option<&'static str>,
    case: impl AsyncFnOnce(&Harness) -> TestResult + Send + 'static,
) -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::runtime()
                .map_err(fixture::debug)?
                .block_on(async {
                    let h = match vocation {
                        Some(vocation) => {
                            Harness::create_offline_with_vocation(admin, tag, vocation).await?
                        }
                        None => {
                            Harness::create_with_admission_seed(admin, tag, true, false).await?
                        }
                    };
                    let result = case(&h).await;
                    h.cleanup().await?;
                    result
                })
                .map_err(fixture::debug)
        })?
        .join()
        .map_err(|_| "offline admin authority thread failed")?
        .map_err(Into::into)
}

fn uuid(seed: u8) -> String {
    uuid_text(&id(seed))
}

fn scope(world: u8, channel: u8) -> TestResult<RuntimeScopeRefV1> {
    Ok(RuntimeScopeRefV1::channel(
        WorldId::decode(&id(world)).map_err(fixture::debug)?,
        ChannelId::decode(&id(channel)).map_err(fixture::debug)?,
    ))
}

async fn setup(h: &Harness, channel: bool) -> TestResult<(Request, RuntimeScopeRefV1)> {
    super::initialize_s2(&h.root, &h.node).await?;
    super::allow(&h.root, &h.node, ACCOUNT).await?;
    let destination_world = if channel { WORLD } else { OTHER_WORLD };
    let destination = scope(destination_world, DESTINATION)?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,$1::uuid,$2::uuid,1)")
        .bind(uuid(destination_world))
        .bind(uuid(DESTINATION))
        .execute(&h.pool)
        .await?;
    assert!(matches!(
        h.writer
            .submit(&AssignmentRequest {
                operation_key: OperationKey::from_bytes([DESTINATION; 32]),
                actor: ControlActor::new("oteryn_test_admin").map_err(fixture::debug)?,
                command: AssignmentCommand::Assign {
                    scope: destination,
                    target: h.node.fact()
                },
            })
            .await
            .map_err(fixture::debug)?,
        AssignmentOutcome::Committed(_)
    ));
    for ready in [scope(WORLD, CHANNEL)?, destination] {
        fixture::publish_readiness_for_scope(&h.pool, &h.root, &h.node, 1, ready).await?;
    }

    if channel {
        sqlx::query(
            "INSERT INTO game_channel_pvp_types(world_id,channel_id,pvp_type)
                     VALUES($1::uuid,$2::uuid,2),($1::uuid,$3::uuid,2) ON CONFLICT DO NOTHING",
        )
        .bind(uuid(WORLD))
        .bind(uuid(CHANNEL))
        .bind(uuid(DESTINATION))
        .execute(&h.pool)
        .await?;
        consume_at_admission(h, CHANNEL, 1).await?;
    } else {
        let policy_revision = h.readiness_world_policy_revision().await?;
        sqlx::query(
            "INSERT INTO game_control_field_policy_grants
             SELECT session_user,id,$3 FROM unnest(ARRAY[$1::uuid,$2::uuid]) id
             ON CONFLICT DO NOTHING",
        )
        .bind(uuid(WORLD))
        .bind(uuid(OTHER_WORLD))
        .bind(&policy_revision)
        .execute(&h.pool)
        .await?;
        sqlx::query(
            "INSERT INTO game_spell_field_world_policies
             (world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity)
             SELECT id,$3,2,8,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'placement-fixture'
             FROM unnest(ARRAY[$1::uuid,$2::uuid]) id",
        )
        .bind(uuid(WORLD))
        .bind(uuid(OTHER_WORLD))
        .bind(&policy_revision)
        .execute(&h.pool)
        .await?;
    }
    let mut draft: Request = serde_json::from_str(if channel {
        include_str!(
            "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-14-b/placement-channel-owner-preview-request.json"
        )
    } else {
        include_str!(
            "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-14-b/placement-world-staff-preview-request.json"
        )
    })?;
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint")
            .fetch_one(&h.pool)
            .await?;
    draft.request_id = uuid(75);
    draft.admin_operation_id = uuid(76);
    draft.issued_at = utc(h, -1).await?;
    draft.expires_at = utc(h, 120).await?;
    draft.actor.step_up_at = Some(draft.issued_at.clone());
    draft.target.account_ref = Some(uuid(ACCOUNT));
    draft.target.character_id = Some(uuid(CHARACTER));
    draft.target.world_id = Some(uuid(WORLD));
    draft.params["account_id"] = json!(uuid(ACCOUNT));
    draft.params["character_id"] = json!(uuid(CHARACTER));
    draft.params["transfer_operation_id"] = json!(uuid(77));
    draft.params["capacity_reservation_ref"] = json!(uuid(78));
    draft.params["expected_character_revision"] = json!("1");
    draft.params["expected_lifecycle_revision"] = json!("1");
    draft.params["transfer_policy_revision"] = json!("1");
    if channel {
        draft.params["placement"]["world_id"] = json!(uuid(WORLD));
        draft.params["placement"]["expected_from_channel_id"] = json!(uuid(CHANNEL));
        draft.params["placement"]["target_channel_id"] = json!(uuid(DESTINATION));
        draft.params["authorization"]["owner_authenticated_at_ms"] = json!(now - 3000);
        draft.params["authorization"]["consented_at_ms"] = json!(now - 2000);
        draft.params["authorization"]["consent_expires_at_ms"] = json!(now + 600_000);
    } else {
        draft.params["placement"]["expected_from_world_id"] = json!(uuid(WORLD));
        draft.params["placement"]["target_world_id"] = json!(uuid(OTHER_WORLD));
    }
    signed(&mut draft)?;
    let (from_channel, to_channel) = if channel {
        (Some(uuid(CHANNEL)), Some(uuid(DESTINATION)))
    } else {
        (None, None)
    };
    sqlx::query(
        "INSERT INTO game_character_placement_reservations
         SELECT $1::uuid,$2::uuid,$3,$4::uuid,$5::uuid,$6::uuid,$7::uuid,$8::uuid,$9::uuid,
             1,recovery_generation,clock_timestamp()+interval '10 minutes'
         FROM game_character_recovery_admissions ORDER BY recovery_generation DESC LIMIT 1",
    )
    .bind(uuid(78))
    .bind(uuid(77))
    .bind(effect_intent_digest(&draft).map_err(fixture::debug)?)
    .bind(uuid(ACCOUNT))
    .bind(uuid(CHARACTER))
    .bind(uuid(WORLD))
    .bind(uuid(destination_world))
    .bind(from_channel)
    .bind(to_channel)
    .execute(&h.pool)
    .await?;
    assert!(
        sqlx::query_scalar::<_, bool>("SELECT game_admin_set_effect_owner($1,$2,1)")
            .bind(format!("world/{}", uuid(WORLD)))
            .bind(AGENT)
            .fetch_one(&h.pool)
            .await?
    );
    Ok((draft, destination))
}

async fn install_policy(h: &Harness) -> TestResult {
    assert!(
        sqlx::query_scalar::<_, bool>(
            "SELECT game_character_replace_placement_policy('test',1,true,true)",
        )
        .fetch_one(&h.pool)
        .await?
    );
    Ok(())
}

async fn install_grants(h: &Harness, request: &Request, approver_destination: bool) -> TestResult {
    let params: PlacementParams = serde_json::from_value(request.params.clone())?;
    let mut grants = Vec::new();
    for (index, (world, channel)) in [params.placement.source(), params.placement.destination()]
        .into_iter()
        .enumerate()
    {
        let mut target = serde_json::to_value(&request.target)?;
        target["placement_world_id"] = json!(world);
        target["placement_channel_id"] = json!(channel);
        target["placement_profile"] = json!(params.authorization.profile());
        for admin in ["senior-gm", "reviewing-gm"] {
            if admin == "reviewing-gm" && index == 1 && !approver_destination {
                continue;
            }
            grants.push(json!({
                "admin_id":admin,"operation":request.operation,"version":1,
                "permission":request.actor.permission,"target":target,
            }));
        }
    }
    assert!(
        sqlx::query_scalar::<_, bool>("SELECT game_admin_replace_effect_authority('test',1,$1)")
            .bind(Json(grants))
            .fetch_one(&h.pool)
            .await?
    );
    Ok(())
}

async fn utc(h: &Harness, offset_seconds: i64) -> TestResult<String> {
    Ok(sqlx::query_scalar(
        r#"SELECT to_char((clock_timestamp()+$1*interval '1 second') AT TIME ZONE 'UTC',
                          'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"')"#,
    )
    .bind(offset_seconds)
    .fetch_one(&h.pool)
    .await?)
}

fn signed(request: &mut Request) -> TestResult {
    request.signature =
        sign(request, &ed25519_dalek::SigningKey::from_bytes(&[71; 32])).map_err(fixture::debug)?;
    Ok(())
}

async fn approve(h: &Harness, draft: &Request, preview: NodeReceipt) -> TestResult<Request> {
    let preview = preview.preview.ok_or("missing committed dry run")?;
    let approved: String = sqlx::query_scalar(
        r#"SELECT to_char(clock_timestamp() AT TIME ZONE 'UTC','YYYY-MM-DD"T"HH24:MI:SS.US"Z"')"#,
    )
    .fetch_one(&h.pool)
    .await?;
    let approval = EffectApprovalEvidence {
        contract: "oteryn.admin-effect-approval.v1".into(),
        approval_id: uuid(79),
        operation_id: uuid(77),
        requester: "senior-gm".into(),
        approver: "reviewing-gm".into(),
        approved_at: approved.clone(),
        approver_step_up_at: approved.clone(),
        authority_revision: 1,
        approval_revision: 1,
        preview_digest: preview.digest.clone(),
    };
    assert!(
        sqlx::query_scalar::<_, bool>("SELECT game_admin_record_effect_approval($1)")
            .bind(Json(&approval))
            .fetch_one(&h.pool)
            .await?
    );
    let mut command = draft.clone();
    command.request_id = uuid(80);
    command.admin_operation_id = uuid(77);
    command.dry_run = false;
    command.issued_at = approved.clone();
    command.params["preview_digest"] = json!(preview.digest);
    command.approvals = vec![oteryn_admin_contracts::Approval {
        admin_id: approval.approver,
        approved_at: approved,
        approval_id: approval.approval_id,
    }];
    signed(&mut command)?;
    Ok(command)
}

async fn register(h: &Harness, request: &Request) -> TestResult<Result<Attempt, AttemptError>> {
    let mut tx = h.pool.begin().await?;
    let result = register_effect_attempt(
        &mut tx,
        &serde_json::to_value(request)?,
        &effect_command_digest(request).map_err(fixture::debug)?,
        AGENT,
        1,
    )
    .await;
    tx.commit().await?;
    Ok(result)
}

async fn socket(h: &Harness, request: Request) -> NodeAdminReply {
    match offline_reply(h, request).await {
        OfflineCharacterAdminReply::Node(reply) => reply,
        OfflineCharacterAdminReply::NoEffect(receipt) => NodeAdminReply::NotIssued {
            code: receipt.reason,
        },
    }
}

async fn offline_reply(h: &Harness, request: Request) -> OfflineCharacterAdminReply {
    let (Ok(seal), Ok(scope)) = (h.recovery.seal_current(), scope(WORLD, CHANNEL)) else {
        return OfflineCharacterAdminReply::Node(NodeAdminReply::ReadFailed);
    };
    execute_offline_character_admin(
        &h.root,
        NodeAdminRequest {
            agent_id: AGENT.into(),
            request,
        },
        scope,
        &seal,
    )
    .await
}

async fn deliver(h: &Harness, request: &Request) -> TestResult<NodeAdminReply> {
    assert!(matches!(
        register(h, request).await?,
        Ok(Attempt::Registered)
    ));
    Ok(socket(h, request.clone()).await)
}

fn assert_refused(reply: NodeAdminReply, expected: E) {
    assert!(
        matches!(reply, NodeAdminReply::NotIssued { code } if code==expected),
        "{reply:?}"
    );
}

fn complete(reply: NodeAdminReply) -> TestResult<NodeReceipt> {
    match reply {
        NodeAdminReply::Completed { receipt } => Ok(*receipt),
        other => Err(format!("expected committed receipt, got {other:?}").into()),
    }
}

async fn projection(h: &Harness) -> TestResult<(String, String, i64)> {
    Ok(sqlx::query_as(
        "SELECT world_id::text,character_revision::text,(SELECT count(*) FROM game_character_placement_commits)
         FROM game_character_roots WHERE character_id=$1::uuid",
    ).bind(uuid(CHARACTER)).fetch_one(&h.pool).await?)
}

async fn settlement(h: &Harness, request: &Request, generation: i64) -> TestResult<Option<Value>> {
    Ok(sqlx::query_scalar(
        "SELECT game_character_placement_settlement($1,'platform/test',$2,$3,$4,1,$5::bigint::numeric)",
    )
    .bind(Json(request)).bind(effect_intent_digest(request).map_err(fixture::debug)?).bind(effect_command_digest(request).map_err(fixture::debug)?).bind(AGENT).bind(generation)
    .fetch_one(&h.pool).await?)
}

async fn admit_recovery(h: &Harness) -> TestResult {
    let seal = h.recovery.seal_current().map_err(fixture::debug)?;
    let predecessor = seal.record().recovery_generation;
    let issued_at = (seal.record().issued_at + 1).max(u64::try_from(super::now_secs()?)?);
    drop(seal);
    let transition = h
        .recovery
        .begin_recovery(predecessor, id(95 + u8::try_from(predecessor)?), issued_at)
        .map_err(fixture::debug)?;
    // The preceding admin delivery returns its holder asynchronously; reconciliation never waits.
    assert!(h.root.maintain_ready_once().await?);
    h.root
        .reconcile_character_recovery(&transition)
        .await
        .map_err(fixture::debug)?;
    Ok(())
}

async fn ledger(h: &Harness, request: &Request, close: Option<&str>) -> TestResult<Option<Value>> {
    let mut tx = h.pool.begin().await?;
    let result = read_effect_ledger(
        &mut tx,
        &EffectLedgerRead {
            issuer: "platform/test",
            operation_id: &request.admin_operation_id,
            intent_digest: &effect_command_digest(request).map_err(fixture::debug)?,
            previous_request_id: &request.request_id,
            agent_id: AGENT,
            owner_epoch: 1,
        },
        close,
    )
    .await?;
    tx.commit().await?;
    Ok(result)
}

async fn consume_at_admission(h: &Harness, channel: u8, sequence: u8) -> Result<(), sqlx::Error> {
    // Exercise the same trigger boundary as the fresh-admission receipt writer.
    sqlx::query(
        "INSERT INTO game_durability_fresh_admission_receipts VALUES(
         '\\x01'::bytea || decode(repeat($1,32),'hex'),
         $2::uuid,$3::uuid,$4::uuid,$5::uuid,$6::uuid,$7,1,1,decode(repeat('ab',16),'hex'),1,'{}',1)",
    )
    .bind(format!("{sequence:02x}")).bind(uuid(sequence+90)).bind(uuid(ACCOUNT)).bind(uuid(CHARACTER))
    .bind(uuid(WORLD)).bind(uuid(channel)).bind(i64::from(sequence))
    .execute(&h.pool).await.map(|_| ())
}

/// A World transfer names no Channel, and with two of them nothing may choose one for it.
#[test]
fn admin_placement_world_refuses_a_destination_with_two_channels() -> TestResult {
    run_world_case("placement_two_channels", async |h| {
        const SECOND: u8 = DESTINATION + 2;
        let (draft, _) = setup(h, false).await?;
        install_policy(h).await?;
        install_grants(h, &draft, true).await?;
        // One Channel in the destination World: the preview knows where the Character goes.
        let command = approve(h, &draft, complete(deliver(h, &draft).await?)?).await?;
        sqlx::query(
            "INSERT INTO game_control_scope_grants VALUES(session_user,$1::uuid,$2::uuid,1)",
        )
        .bind(uuid(OTHER_WORLD))
        .bind(uuid(SECOND))
        .execute(&h.pool)
        .await?;
        assert!(matches!(
            h.writer
                .submit(&AssignmentRequest {
                    operation_key: OperationKey::from_bytes([SECOND; 32]),
                    actor: ControlActor::new("oteryn_test_admin").map_err(fixture::debug)?,
                    command: AssignmentCommand::Assign {
                        scope: scope(OTHER_WORLD, SECOND)?,
                        target: h.node.fact()
                    },
                })
                .await
                .map_err(fixture::debug)?,
            AssignmentOutcome::Committed(_)
        ));
        assert_refused(deliver(h, &command).await?, E::AdmTargetUnavailable);
        assert_eq!(projection(h).await?, (uuid(WORLD), "1".into(), 0));
        Ok(())
    })
}
