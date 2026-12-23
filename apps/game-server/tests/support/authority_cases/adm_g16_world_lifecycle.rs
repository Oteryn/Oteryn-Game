use crate::bestiary_postgres_harness as fixture;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ed25519_dalek::SigningKey;
use oteryn_admin_contracts::{
    EffectApprovalEvidence, Request, digest, effect_command_digest, effect_intent_digest, sign,
};
use oteryn_gameplay_durability::admin_effects::{
    Attempt, EffectLedgerRead, authorize_effect, lock_effect_attempt, read_effect_ledger,
    record_effect_attempt, register_effect_attempt, store_effect_preview,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool, types::Json};

const WORLD: &str = "01946e8e-0ad0-7a00-8000-000000000010";
const SECOND_WORLD: &str = "01946e8e-0ad0-7a00-8000-000000000011";
const CHANNELS: [&str; 2] = [
    "01946e8e-0ad0-7a00-8000-000000000020",
    "01946e8e-0ad0-7a00-8000-000000000021",
];
const OPERATION: &str = "01946e8e-0ad0-7a00-8000-000000000140";
const SECOND_OPERATION: &str = "01946e8e-0ad0-7a00-8000-000000000141";
const CREATE_REGISTRY: &str = "registry topology revision 1";
const RETIRE_REGISTRY: &str = "closed registry topology";
const BUNDLE: &str = "newhaven content bundle";
const ARCHIVE: &str = "newhaven retirement archive manifest";
const AGENT: &str = "adm-g16-fixture";
const CREATE_VECTOR: &str = include_str!(
    "../../../../../docs/contracts/admin-control/v1/fixtures/adm-g16/world.create.json"
);
const RETIRE_VECTOR: &str = include_str!(
    "../../../../../docs/contracts/admin-control/v1/fixtures/adm-g16/world.retire.json"
);

#[test]
fn adm_g16_create_effect_is_closed_atomic_and_preserves_channel_identity() -> fixture::TestResult {
    run_case("adm_g16_create", exercise_creation)
}

#[test]
fn adm_g16_retire_effect_fences_a_stale_cut_and_prevents_reopening() -> fixture::TestResult {
    run_case("adm_g16_retire", exercise_retirement)
}

fn run_case(
    tag: &'static str,
    exercise: impl AsyncFnOnce(&PgPool) -> fixture::TestResult + Send + 'static,
) -> fixture::TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .name(tag.into())
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::runtime()
                .map_err(|error| error.to_string())?
                .block_on(async move {
                    let harness = fixture::Harness::create(admin, tag, false).await?;
                    let result = exercise(&harness.pool).await;
                    harness.cleanup().await?;
                    result
                })
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "world lifecycle test thread failed")??;
    Ok(())
}

async fn create(
    conn: &mut PgConnection,
    world: &str,
    operation: &str,
    channels: &[&str],
) -> Result<Vec<u8>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT game_admin_world_create($1::text::uuid, $2::text::uuid,
         sha256(convert_to($3, 'UTF8')), sha256(convert_to($4, 'UTF8')),
         'ruleset-1', $5::text[]::uuid[])",
    )
    .bind(world)
    .bind(operation)
    .bind(CREATE_REGISTRY)
    .bind(BUNDLE)
    .bind(channels)
    .fetch_one(conn)
    .await
}

async fn exercise_creation(pool: &PgPool) -> fixture::TestResult {
    let mut read = pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_admin_read")
        .execute(&mut *read)
        .await?;
    assert!(create_available(&mut read, WORLD).await?);
    read.rollback().await?;
    let mut tx = pool.begin().await?;
    let revision = create(&mut tx, WORLD, OPERATION, &CHANNELS).await?;
    assert_eq!(revision.len(), 32);
    assert!(!visible(pool, WORLD).await?);

    let mut competing = pool.begin().await?;
    let conflict = create(&mut competing, WORLD, SECOND_OPERATION, &CHANNELS).await;
    assert!(conflict.is_err_and(|error| has_sqlstate(&error, "55P03")));
    competing.rollback().await?;

    tx.rollback().await?;
    assert!(!visible(pool, WORLD).await?);

    let approved = approved_execution(pool, CREATE_VECTOR, OPERATION, 1, None).await?;
    let mut tx = pool.begin().await?;
    authorize_execution(&mut tx, &approved).await?;
    create(&mut tx, WORLD, OPERATION, &CHANNELS).await?;
    let unreceipted = tx.commit().await;
    assert!(unreceipted.is_err_and(|error| has_sqlstate(&error, "23514")));
    assert!(!visible(pool, WORLD).await?);
    let unresolved = effect_receipt(pool, &approved, 1).await?;
    assert_eq!(unresolved["status"], "issued_unknown");
    assert!(unresolved["receipt"].is_null());

    let mut tx = pool.begin().await?;
    authorize_execution(&mut tx, &approved).await?;
    create(&mut tx, WORLD, OPERATION, &CHANNELS).await?;
    finish_effect(&mut tx, &approved, &[0; 32]).await?;
    let wrong_receipt = tx.commit().await;
    assert!(wrong_receipt.is_err_and(|error| has_sqlstate(&error, "23514")));
    assert!(!visible(pool, WORLD).await?);

    let mut tx = pool.begin().await?;
    authorize_execution(&mut tx, &approved).await?;
    assert_eq!(
        create(&mut tx, WORLD, OPERATION, &[CHANNELS[1], CHANNELS[0]]).await?,
        revision,
    );
    finish_effect(&mut tx, &approved, &revision).await?;
    tx.commit().await?;
    let recorded = effect_receipt(pool, &approved, 1).await?;
    assert_eq!(recorded["status"], "committed");
    assert_eq!(
        recorded["receipt"]["result"],
        json!({"world_id": WORLD, "state": "closed"})
    );
    assert_eq!(
        recorded["receipt"]["effective_revision"],
        URL_SAFE_NO_PAD.encode(&revision)
    );

    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_admin_read")
        .execute(&mut *tx)
        .await?;
    assert!(!create_available(&mut tx, WORLD).await?);
    assert!(!create_available(&mut tx, SECOND_WORLD).await?);
    let (state, ruleset, channels, stored_revision): (String, String, Vec<String>, Vec<u8>) =
        sqlx::query_as(
            "SELECT admission_state, ruleset_revision, channel_ids, effect_revision
             FROM admin_read.world_lifecycle WHERE world_id = $1::text::uuid",
        )
        .bind(WORLD)
        .fetch_one(&mut *tx)
        .await?;
    assert_eq!(state, "closed");
    assert_eq!(ruleset, "ruleset-1");
    assert_eq!(channels, CHANNELS);
    assert_eq!(stored_revision, revision);

    let result = create(&mut tx, SECOND_WORLD, SECOND_OPERATION, &CHANNELS).await;
    assert!(result.is_err_and(|error| has_sqlstate(&error, "42501")));
    tx.rollback().await?;

    for (world, operation, channels, code) in [
        (WORLD, OPERATION, CHANNELS.as_slice(), "23505"),
        (SECOND_WORLD, SECOND_OPERATION, CHANNELS.as_slice(), "23505"),
        (
            SECOND_WORLD,
            SECOND_OPERATION,
            [SECOND_WORLD].as_slice(),
            "22023",
        ),
        (
            SECOND_WORLD,
            SECOND_OPERATION,
            [CHANNELS[0]; 2].as_slice(),
            "22023",
        ),
    ] {
        let mut tx = pool.begin().await?;
        let result = create(&mut tx, world, operation, channels).await;
        assert!(result.is_err_and(|error| has_sqlstate(&error, code)));
        tx.rollback().await?;
    }
    assert!(!visible(pool, SECOND_WORLD).await?);
    Ok(())
}

async fn create_available(conn: &mut PgConnection, world: &str) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT game_admin_world_create_available($1::text::uuid, $2::text[]::uuid[])",
    )
    .bind(world)
    .bind(CHANNELS.as_slice())
    .fetch_one(conn)
    .await
}

async fn visible(pool: &PgPool, world: &str) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT FROM admin_world_admission WHERE world_id = $1::text::uuid)
          OR EXISTS (SELECT FROM admin_read.world_lifecycle WHERE world_id = $1::text::uuid)",
    )
    .bind(world)
    .fetch_one(pool)
    .await
}

async fn cut(pool: &PgPool, world: &str) -> Result<Option<Vec<u8>>, sqlx::Error> {
    sqlx::query_scalar("SELECT game_admin_world_retirement_cut($1::text::uuid)")
        .bind(world)
        .fetch_one(pool)
        .await
}

async fn retire(conn: &mut PgConnection, cut: &[u8]) -> Result<Vec<u8>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT game_admin_world_retire($1::text::uuid, $2::text::uuid,
         sha256(convert_to($3, 'UTF8')), $4, sha256(convert_to($5, 'UTF8')))",
    )
    .bind(WORLD)
    .bind(SECOND_OPERATION)
    .bind(RETIRE_REGISTRY)
    .bind(cut)
    .bind(ARCHIVE)
    .fetch_one(conn)
    .await
}

async fn exercise_retirement(pool: &PgPool) -> fixture::TestResult {
    let existing: String = sqlx::query_scalar("SELECT encode($1, 'hex')::uuid::text")
        .bind(fixture::id(fixture::WORLD).as_slice())
        .fetch_one(pool)
        .await?;
    sqlx::query(
        "INSERT INTO admin_world_admission(world_id, state, revision)
         VALUES ($1::text::uuid, 'closed', $2::text::uuid)",
    )
    .bind(&existing)
    .bind(OPERATION)
    .execute(pool)
    .await?;
    assert!(
        cut(pool, &existing).await?.is_none(),
        "live runtime owns a scope"
    );

    let created = approved_execution(pool, CREATE_VECTOR, OPERATION, 1, None).await?;
    let mut tx = pool.begin().await?;
    authorize_execution(&mut tx, &created).await?;
    let created_revision = create(&mut tx, WORLD, OPERATION, &CHANNELS).await?;
    finish_effect(&mut tx, &created, &created_revision).await?;
    tx.commit().await?;
    let original = cut(pool, WORLD)
        .await?
        .ok_or("missing initial retirement cut")?;
    sqlx::query(
        "UPDATE admin_world_admission SET state='open', revision=$2::text::uuid
         WHERE world_id=$1::text::uuid",
    )
    .bind(WORLD)
    .bind(SECOND_OPERATION)
    .execute(pool)
    .await?;
    assert!(cut(pool, WORLD).await?.is_none());
    sqlx::query(
        "UPDATE admin_world_admission SET state='closed',
         revision='01946e8e-0ad0-7a00-8000-000000000142' WHERE world_id=$1::text::uuid",
    )
    .bind(WORLD)
    .execute(pool)
    .await?;

    let mut conn = pool.acquire().await?;
    let stale = retire(&mut conn, &original).await;
    assert!(stale.is_err_and(|e| has_sqlstate(&e, "23514")));
    let current = cut(pool, WORLD)
        .await?
        .ok_or("missing current retirement cut")?;
    assert_ne!(current, original);
    cut_follows_the_newest_assignment(pool).await?;

    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_admin_agent")
        .execute(&mut *tx)
        .await?;
    let unauthorized = retire(&mut tx, &current).await;
    assert!(unauthorized.is_err_and(|e| has_sqlstate(&e, "42501")));
    tx.rollback().await?;

    let mut tx = pool.begin().await?;
    let revision = retire(&mut tx, &current).await?;
    assert_eq!(cut(pool, WORLD).await?, Some(current.clone()));
    tx.rollback().await?;

    let approved =
        approved_execution(pool, RETIRE_VECTOR, SECOND_OPERATION, 2, Some(&current)).await?;
    let mut tx = pool.begin().await?;
    authorize_execution(&mut tx, &approved).await?;
    assert_eq!(retire(&mut tx, &current).await?, revision);
    finish_effect(&mut tx, &approved, &revision).await?;
    tx.commit().await?;
    assert!(cut(pool, WORLD).await?.is_none());
    let recorded = effect_receipt(pool, &approved, 2).await?;
    assert_eq!(recorded["status"], "committed");
    assert_eq!(
        recorded["receipt"]["result"]["archive_digest"],
        hash_bytes(ARCHIVE)
    );

    let (archive_pinned, state, archived_revision): (bool, String, Vec<u8>) = sqlx::query_as(
        "SELECT archive_digest = sha256(convert_to($2, 'UTF8')), admission_state, effect_revision
         FROM admin_read.world_lifecycle WHERE world_id = $1::text::uuid",
    )
    .bind(WORLD)
    .bind(ARCHIVE)
    .fetch_one(pool)
    .await?;
    assert!(archive_pinned);
    assert_eq!(state, "closed");
    assert_eq!(archived_revision, revision);

    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
        .execute(&mut *tx)
        .await?;
    let reopen =
        sqlx::query("UPDATE admin_world_admission SET state='open' WHERE world_id=$1::text::uuid")
            .bind(WORLD)
            .execute(&mut *tx)
            .await;
    assert!(reopen.is_err_and(|error| retired_refusal(&error)));
    tx.rollback().await?;

    let incoming = sqlx::query(
        "UPDATE game_character_roots SET world_id=$1::text::uuid
         WHERE character_id=encode($2, 'hex')::uuid",
    )
    .bind(WORLD)
    .bind(fixture::id(fixture::CHARACTER).as_slice())
    .execute(pool)
    .await;
    assert!(incoming.is_err_and(|error| retired_refusal(&error)));
    Ok(())
}

/// Revision 100 is newer than 99, but sorts before it as text.
async fn cut_follows_the_newest_assignment(pool: &PgPool) -> fixture::TestResult {
    let mut tx = pool.begin().await?;
    // Two closed scopes without their control history; the transaction is rolled back.
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_runtime_scope_assignments
            (scope_key, world_id, channel_id, ownership_generation, state,
             source_revision, decision_identity, operation_key, decided_at)
         SELECT decode('01', 'hex') || uuid_send($1::text::uuid) || uuid_send(channel),
                $1::text::uuid, channel, 1, 2, revision, 'adm-g16-cut-' || revision,
                decode(repeat('00', 32), 'hex'), 1
         FROM (VALUES ('01946e8e-0ad0-7a00-8000-000000000030'::uuid, 99),
                      ('01946e8e-0ad0-7a00-8000-000000000031'::uuid, 100)) AS s(channel, revision)",
    )
    .bind(WORLD)
    .execute(&mut *tx)
    .await?;
    let read = "SELECT game_admin_world_retirement_cut($1::text::uuid)";
    let before: Option<Vec<u8>> = sqlx::query_scalar(read)
        .bind(WORLD)
        .fetch_one(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE game_runtime_scope_assignments
         SET source_revision = 101, ownership_generation = 2 WHERE source_revision = 100",
    )
    .execute(&mut *tx)
    .await?;
    let after: Option<Vec<u8>> = sqlx::query_scalar(read)
        .bind(WORLD)
        .fetch_one(&mut *tx)
        .await?;
    assert!(before.is_some() && after.is_some());
    assert_ne!(before, after);
    tx.rollback().await?;
    Ok(())
}

fn retired_refusal(error: &sqlx::Error) -> bool {
    has_sqlstate(error, "23514")
        && error
            .as_database_error()
            .is_some_and(|error| error.message() == "World is retired")
}

fn has_sqlstate(error: &sqlx::Error, code: &str) -> bool {
    error.as_database_error().and_then(|e| e.code()).as_deref() == Some(code)
}

fn hash_bytes(text: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(text.as_bytes()))
}

async fn fresh_ids_and_time(pool: &PgPool, request: &mut Request) -> fixture::TestResult {
    let (request_id, operation_id, nonce, issued, expires): (String, String, Vec<u8>, String, String) =
        sqlx::query_as(
            r#"SELECT uuidv7()::text, uuidv7()::text, uuid_send(uuidv7()),
               to_char(now() AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"'),
               to_char((now() AT TIME ZONE 'UTC') + interval '2 minutes', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"')"#,
        )
        .fetch_one(pool)
        .await?;
    request.request_id = request_id;
    request.admin_operation_id = operation_id;
    request.nonce = URL_SAFE_NO_PAD.encode(nonce);
    request.actor.step_up_at = Some(issued.clone());
    request.issued_at = issued;
    request.expires_at = expires;
    Ok(())
}

async fn approved_execution(
    pool: &PgPool,
    vector: &str,
    operation_id: &str,
    authority_revision: i64,
    cut: Option<&[u8]>,
) -> fixture::TestResult<Request> {
    let vector: Value = serde_json::from_str(vector)?;
    let mut request: Request = serde_json::from_value(vector["preview"]["request"].clone())?;
    let requester = request.actor.admin_id.clone();
    let approver = vector["execute"]["request"]["approvals"][0]["admin_id"]
        .as_str()
        .ok_or("missing approver")?;
    let grants = [requester.as_str(), approver].map(|admin| {
        json!({
            "admin_id": admin,
            "operation": request.operation,
            "version": request.operation_version,
            "permission": request.actor.permission,
            "target": request.target,
        })
    });
    let installed: bool =
        sqlx::query_scalar("SELECT game_admin_replace_effect_authority('test',$1,$2)")
            .bind(authority_revision)
            .bind(Json(grants))
            .fetch_one(pool)
            .await?;
    assert!(installed);
    let owner: bool = sqlx::query_scalar("SELECT game_admin_set_effect_owner($1,$2,$3)")
        .bind(format!("world/{WORLD}"))
        .bind(AGENT)
        .bind(authority_revision)
        .fetch_one(pool)
        .await?;
    assert!(owner);

    request.params["registry_snapshot_digest"] = json!(hash_bytes(if cut.is_some() {
        RETIRE_REGISTRY
    } else {
        CREATE_REGISTRY
    }));
    if let Some(cut) = cut {
        request.params["expected_world_revision"] = json!(URL_SAFE_NO_PAD.encode(cut));
    } else {
        request.params["bundle_digest"] = json!(hash_bytes(BUNDLE));
    }
    fresh_ids_and_time(pool, &mut request).await?;
    let key = SigningKey::from_bytes(&[7; 32]);
    request.signature = sign(&request, &key).map_err(fixture::debug)?;

    let targets = [serde_json::to_value(&request.target)?];
    let mut tx = pool.begin().await?;
    register(&mut tx, &request, authority_revision).await?;
    let mut preview_receipt = vector["preview"]["response"].clone();
    preview_receipt["request_id"] = json!(request.request_id);
    preview_receipt["admin_operation_id"] = json!(request.admin_operation_id);
    preview_receipt["agent_id"] = json!(AGENT);
    preview_receipt["completed_at"] = json!(request.issued_at);
    // Exercise the persistence fence with an operation-specific preview artifact.
    // The Registry and archive producer are outside this case.
    let preview = json!({
        "contract": "oteryn.admin-effect-preview.v1",
        "operation": request.operation,
        "operation_version": request.operation_version,
        "intent_digest": effect_intent_digest(&request).map_err(fixture::debug)?,
        "target": request.target,
        "impact": { "world_id": WORLD, "channel_ids": CHANNELS },
    });
    let preview_digest = digest(&preview).map_err(fixture::debug)?;
    preview_receipt["dry_run_preview"]["digest"] = json!(preview_digest);
    preview_receipt["signature"] = json!(sign(&preview_receipt, &key).map_err(fixture::debug)?);
    let request_json = serde_json::to_value(&request)?;
    authorize_effect(&mut tx, &request_json, &targets)
        .await
        .map_err(fixture::debug)?;
    store_effect_preview(&mut tx, &request_json, &preview_digest, &preview)
        .await
        .map_err(fixture::debug)?;
    record_effect_attempt(&mut tx, &request_json, AGENT, &preview_receipt)
        .await
        .map_err(fixture::debug)?;
    tx.commit().await?;

    fresh_ids_and_time(pool, &mut request).await?;
    request.admin_operation_id = operation_id.into();
    request.dry_run = false;
    request.params["preview_digest"] = json!(preview_digest);
    request.approvals = vec![oteryn_admin_contracts::Approval {
        admin_id: approver.into(),
        approved_at: request.issued_at.clone(),
        approval_id: request.request_id.clone(),
    }];
    let evidence = EffectApprovalEvidence {
        contract: "oteryn.admin-effect-approval.v1".into(),
        approval_id: request.request_id.clone(),
        operation_id: operation_id.into(),
        requester,
        approver: approver.into(),
        approved_at: request.issued_at.clone(),
        approver_step_up_at: request.issued_at.clone(),
        authority_revision,
        approval_revision: 1,
        preview_digest,
    };
    let recorded: bool = sqlx::query_scalar("SELECT game_admin_record_effect_approval($1)")
        .bind(Json(evidence))
        .fetch_one(pool)
        .await?;
    assert!(recorded);
    request.signature = sign(&request, &key).map_err(fixture::debug)?;
    let mut tx = pool.begin().await?;
    register(&mut tx, &request, authority_revision).await?;
    tx.commit().await?;
    Ok(request)
}

async fn register(
    tx: &mut PgConnection,
    request: &Request,
    owner_epoch: i64,
) -> fixture::TestResult {
    assert_eq!(
        register_effect_attempt(
            tx,
            &serde_json::to_value(request)?,
            &effect_command_digest(request).map_err(fixture::debug)?,
            AGENT,
            owner_epoch,
        )
        .await
        .map_err(fixture::debug)?,
        Attempt::Registered,
    );
    Ok(())
}

async fn authorize_execution(tx: &mut PgConnection, request: &Request) -> fixture::TestResult {
    let request_json = serde_json::to_value(request)?;
    assert_eq!(
        lock_effect_attempt(tx, &request_json, AGENT)
            .await
            .map_err(fixture::debug)?,
        Attempt::Registered,
    );
    authorize_effect(tx, &request_json, &[serde_json::to_value(&request.target)?])
        .await
        .map_err(fixture::debug)?;
    Ok(())
}

async fn finish_effect(
    tx: &mut PgConnection,
    request: &Request,
    revision: &[u8],
) -> fixture::TestResult {
    let request_json = serde_json::to_value(request)?;
    let result = if request.operation == "world.create" {
        json!({"world_id": WORLD, "state": "closed"})
    } else {
        json!({"world_id": WORLD, "state": "retired", "archive_digest": hash_bytes(ARCHIVE)})
    };
    let mut receipt = json!({
        "request_id": request.request_id,
        "admin_operation_id": request.admin_operation_id,
        "status": "succeeded",
        "error": null,
        "result": result,
        "dry_run_preview": null,
        "game_ledger_id": request.request_id,
        "audit_event_ids": [],
        "effective_revision": URL_SAFE_NO_PAD.encode(revision),
        "progress": null,
        "completed_at": request.issued_at,
        "agent_id": AGENT,
        "agent_build": env!("CARGO_PKG_VERSION"),
        "signature": "",
    });
    receipt["signature"] =
        json!(sign(&receipt, &SigningKey::from_bytes(&[7; 32])).map_err(fixture::debug)?);
    record_effect_attempt(tx, &request_json, AGENT, &receipt)
        .await
        .map_err(fixture::debug)?;
    Ok(())
}

async fn effect_receipt(
    pool: &PgPool,
    request: &Request,
    owner_epoch: i64,
) -> fixture::TestResult<Value> {
    let mut tx = pool.begin().await?;
    let command_digest = effect_command_digest(request).map_err(fixture::debug)?;
    let read = EffectLedgerRead {
        issuer: "platform/test",
        operation_id: &request.admin_operation_id,
        intent_digest: &command_digest,
        previous_request_id: &request.request_id,
        agent_id: AGENT,
        owner_epoch,
    };
    let evidence = read_effect_ledger(&mut tx, &read, None)
        .await?
        .ok_or("missing bound lifecycle attempt")?;
    tx.commit().await?;
    Ok(evidence)
}
