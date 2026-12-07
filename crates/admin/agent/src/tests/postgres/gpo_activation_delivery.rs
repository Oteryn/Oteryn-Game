use super::*;
use crate::channel::Agent;

#[test]
fn postgres_policy_query_cannot_claim_gpo_preview_identity() -> Result<(), WireError> {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_on_thread(policy_query_cannot_claim_preview)
}

async fn policy_query_cannot_claim_preview(pool: &sqlx::PgPool) -> Result<(), WireError> {
    crate::read::database::MIGRATOR.run(pool).await?;
    let writer = PgPoolOptions::new()
        .after_connect(|conn, _| {
            Box::pin(async move {
                conn.execute("SET SESSION AUTHORIZATION oteryn_game_admin_agent")
                    .await?;
                Ok(())
            })
        })
        .connect_with(pool.connect_options().as_ref().clone())
        .await?;
    let base = crate::tests::channel::agent()?;
    let mut agent = Agent {
        config: base.config,
        policy: base.policy,
        transport: base.transport,
        read_pool: None,
        store: PostgresStore {
            pool: writer.clone(),
        },
        clock: base.clock,
        signing_key: base.signing_key,
    };

    let vector: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../docs/contracts/admin-control/v1/vectors/player.kick-v2.json"
    ))?;
    let mut preview: Request = serde_json::from_value(vector["request"].clone())?;
    preview.dry_run = true;
    resign(&mut preview)?;
    let logical = uuid::Uuid::parse_str(&preview.admin_operation_id)?;
    let delivery = uuid::Uuid::parse_str(&preview.request_id)?;
    let reserved: String =
        sqlx::query_scalar("SELECT public.admin_identity_reserve($1,$2,$3,$4,$5,$6)")
            .bind(logical)
            .bind(delivery)
            .bind(&preview.operation)
            .bind(i32::try_from(preview.operation_version)?)
            .bind(URL_SAFE_NO_PAD.decode(effect_command_digest(&preview)?)?)
            .bind(URL_SAFE_NO_PAD.decode(digest(&preview)?)?)
            .fetch_one(&writer)
            .await?;
    assert_eq!(reserved, "reserved");

    let registry_before: Vec<serde_json::Value> = sqlx::query_scalar(
        "SELECT to_jsonb(r) FROM admin_identity_registry r WHERE id IN ($1,$2) ORDER BY id",
    )
    .bind(logical)
    .bind(delivery)
    .fetch_all(pool)
    .await?;
    assert_eq!(registry_before.len(), 2);

    // Use a preview reservation with neither an ADM4 claim nor a journal.
    // A query must respect both UUID roles even when those tables are empty.
    let mut query = request()?;
    for id in [logical, delivery] {
        query.request_id = id.to_string();
        query.admin_operation_id.clone_from(&query.request_id);
        query.nonce = URL_SAFE_NO_PAD.encode(id.as_bytes());
        resign(&mut query)?;
        agent.deliver(json!([&query])).await.map_err(code)?;
        let posts = agent.transport.take_results().map_err(code)?;
        assert_eq!(posts.len(), 1);
        let rejected: Response = serde_json::from_value(posts[0].clone())?;
        assert_eq!(
            rejected.error.as_ref().map(|error| error.code),
            Some(ErrorCode::AdmIdempotencyConflict)
        );
        assert!(rejected.result.is_none());
        assert_eq!(rejected.request_id, query.request_id);
        let audit_id = rejected
            .game_ledger_id
            .as_deref()
            .ok_or("missing conflict audit")?;
        assert_ne!(audit_id, query.request_id);
        let stored: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT FROM admin_command_ledger WHERE ledger_id=$1::uuid
               AND request_id=$2 AND status='rejected' AND error_code='ADM_IDEMPOTENCY_CONFLICT')",
        )
        .bind(audit_id)
        .bind(id)
        .fetch_one(pool)
        .await?;
        assert!(stored);
        verify_signature(&rejected, &rejected.signature, &key().verifying_key())?;
    }
    let (revision, claimed, retained, journaled): (i64, bool, bool, bool) = sqlx::query_as(
        "SELECT (SELECT revision FROM admin_effect_authority WHERE singleton),
                EXISTS (SELECT 1 FROM admin_command_claims WHERE operation_id IN ($1,$2)),
                EXISTS (SELECT 1 FROM admin_idempotency WHERE admin_operation_id IN ($1,$2)),
                EXISTS (SELECT 1 FROM admin_result_delivery WHERE request_id IN ($1,$2))",
    )
    .bind(logical)
    .bind(delivery)
    .fetch_one(pool)
    .await?;
    assert_eq!(
        (revision, claimed, retained, journaled),
        (0, false, false, false)
    );
    let registry_after: Vec<serde_json::Value> = sqlx::query_scalar(
        "SELECT to_jsonb(r) FROM admin_identity_registry r WHERE id IN ($1,$2) ORDER BY id",
    )
    .bind(logical)
    .bind(delivery)
    .fetch_all(pool)
    .await?;
    assert_eq!(registry_after, registry_before);
    let query = request()?;
    let receipt = agent.process(&query).await.map_err(code)?;
    assert_eq!(receipt.status, Status::Succeeded);
    let binding = digest(&query.params)?;
    let matched = agent
        .store
        .lookup_claim(&query, &binding, false)
        .await
        .map_err(code)?
        .ok_or("missing matching retained receipt")?;
    assert_eq!(
        serde_json::to_value(&matched)?,
        serde_json::to_value(&receipt)?
    );
    let mut changed = query;
    changed.nonce = URL_SAFE_NO_PAD.encode([42; 16]);
    resign(&mut changed)?;
    let rejected = agent.process(&changed).await.map_err(code)?;
    assert_eq!(
        rejected.error.map(|error| error.code),
        Some(ErrorCode::AdmIdempotencyConflict)
    );
    eprintln!("ADMIN_PG_EXECUTED: policy query respected both preview identities at revision zero");
    Ok(())
}
