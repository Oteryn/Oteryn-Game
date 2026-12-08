//! Mounted R4 placement qualification exercises the production socket executor.
#![cfg(feature = "test-support")]

use crate::bestiary_postgres_harness::{
    self as fixture, CHANNEL, CHARACTER, Harness, TestResult, WORLD, id,
};
use crate::foundation::{ChannelId, RuntimeScopeRefV1, WorldId};
use crate::production_server::node::{
    OfflineCharacterAdminReply, execute_offline_character_admin, uuid_text,
};
use oteryn_admin_contracts::{
    EffectApprovalEvidence, ErrorCode as E, NodeAdminReply, NodeAdminRequest, NodeReceipt,
    PlacementParams, Request, effect_command_digest, effect_intent_digest, sign,
};
use oteryn_gameplay_durability::{
    admin_effects::{
        Attempt, AttemptError, EffectLedgerRead, read_effect_ledger, register_effect_attempt,
    },
    durability::{
        CheckoutOutcome, DurabilityRoot,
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
    run_case("placement_control_world", async |h| {
        exercise_control_placement(h, false).await
    })
}

async fn exercise_control_placement(h: &Harness, channel: bool) -> TestResult {
    let (draft, _) = setup(h, channel).await?;
    install_policy(h).await?;
    install_grants(h, &draft, true).await?;

    // Startup options set the effective role on every pooled connection used by the CLI executor.
    let control = DurabilityRoot::connect_test_runtime(&format!(
        "{}?options[role]=oteryn_game_control", h.database.url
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
            .return_to_pool_observed_until(std::time::Instant::now() + std::time::Duration::from_secs(5))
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

    if channel {
        let mut refused = draft.clone();
        refused.request_id = uuid(98);
        refused.admin_operation_id = uuid(99);
        signed(&mut refused)?;
        assert!(matches!(
            register(h, &refused).await?,
            Ok(Attempt::Registered)
        ));
        let request = Json(&refused);
        let mut runtime = h.pool.begin().await?;
        sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
            .execute(&mut *runtime)
            .await?;
        let closure: Value = sqlx::query_scalar(
            "SELECT game_admin_reconcile_local_effect($1,$2,a.owner_epoch,'ADM_PRECONDITION_FAILED')
             FROM admin_effect_attempts a
             WHERE a.request_id=($1->>'request_id')::uuid AND a.agent_id=$2 AND a.envelope=$1",
        )
        .bind(request)
        .bind(AGENT)
        .fetch_one(&mut *runtime)
        .await?;
        runtime.commit().await?;
        assert_eq!(closure["status"], "no_effect");
        assert_eq!(closure["receipt"]["reason"], "ADM_PRECONDITION_FAILED");
    }
    Ok(())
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
fn admin_placement_requires_reconciled_local_seal() -> TestResult {
    run_case("placement_unreconciled", async |h| {
        let (draft, _) = setup(h, true).await?;
        install_policy(h).await?;
        install_grants(h, &draft, true).await?;
        let command = approve(h, &draft, complete(deliver(h, &draft).await?)?).await?;
        drop(
            h.recovery
                .begin_recovery(1, id(97), u64::try_from(super::now_secs()?)?)
                .map_err(fixture::debug)?,
        );
        assert_refused(deliver(h, &command).await?, E::AdmTargetUnavailable);
        assert_eq!(projection(h).await?, (uuid(WORLD), "1".into(), 0));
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
    run_case("placement_paid_service", async |h| {
        let (draft, _) = setup(h, false).await?;
        install_policy(h).await?;
        install_grants(h, &draft, true).await?;
        let preview = complete(deliver(h, &draft).await?)?;
        let command = approve(h, &draft, preview).await?;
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
        assert_refused(deliver(h, &command).await?, E::AdmPreconditionFailed);
        assert_eq!(projection(h).await?, (uuid(WORLD), "1".into(), 0));
        Ok(())
    })
}

#[test]
fn admin_placement_admits_through_native_rules_after_destination_revocation() -> TestResult {
    run_case("placement_destination_revoked", async |h| {
        let (draft, destination) = setup(h, true).await?;
        install_policy(h).await?;
        install_grants(h, &draft, true).await?;
        let command = approve(h, &draft, complete(deliver(h, &draft).await?)?).await?;
        complete(deliver(h, &command).await?)?;
        revoke(h, destination).await?;
        let fallback = consume_at_admission(h, CHANNEL, 2).await;
        assert!(fallback.is_ok(), "{fallback:?}");
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM game_character_pending_channel_placements"
            )
            .fetch_one(&h.pool)
            .await?,
            0,
        );
        assert_eq!(projection(h).await?, (uuid(WORLD), "2".into(), 1));
        Ok(())
    })
}

#[test]
fn admin_placement_replays_receipt_after_source_revocation() -> TestResult {
    run_case("placement_source_revoked", async |h| {
        let (draft, _) = setup(h, true).await?;
        install_policy(h).await?;
        install_grants(h, &draft, true).await?;
        let command = approve(h, &draft, complete(deliver(h, &draft).await?)?).await?;
        let receipt = complete(deliver(h, &command).await?)?;
        revoke(h, scope(WORLD, CHANNEL)?).await?;
        let reply = socket(h, command.clone()).await;
        assert!(
            matches!(&reply, NodeAdminReply::Completed { .. }),
            "{reply:?}"
        );
        assert_eq!(
            serde_json::to_vec(&complete(reply)?)?,
            serde_json::to_vec(&receipt)?
        );
        let mut altered = command;
        altered.signature.push('x');
        assert_refused(socket(h, altered).await, E::AdmIdempotencyConflict);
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
    let predecessor = h
        .root
        .read_runtime_scope_predecessor(scope)
        .await
        .map_err(fixture::debug)?
        .ok_or("missing source assignment")?;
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
    run_case("placement_world", async |h| {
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
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::runtime()
                .map_err(fixture::debug)?
                .block_on(async {
                    let h = Harness::create_with_admission_seed(admin, tag, true, false).await?;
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

#[track_caller]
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
