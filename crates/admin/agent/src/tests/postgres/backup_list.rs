use super::*;
use crate::tests::backup_list::{CatalogDirectory, enable, list_request};

#[test]
fn postgres_backup_list_retains_signed_response_and_read_audit_together() -> Result<(), WireError> {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_on_thread(receipt_case)
}

async fn receipt_case(pool: &sqlx::PgPool) -> Result<(), WireError> {
    crate::read::database::MIGRATOR.run(pool).await?;
    let directory = CatalogDirectory::new()?;
    let fixture = crate::tests::channel::agent()?;
    let mut agent = crate::channel::Agent {
        config: fixture.config,
        policy: fixture.policy,
        transport: fixture.transport,
        read_pool: None,
        store: PostgresStore { pool: pool.clone() },
        clock: fixture.clock,
        signing_key: fixture.signing_key,
    };
    enable(&mut agent.config, &mut agent.policy, &directory.catalog())?;
    let mut request = list_request()?;
    let response = agent.process(&request).await.map_err(code)?;
    assert_eq!(response.status, Status::Succeeded);
    let receipts: Vec<serde_json::Value> = sqlx::query_scalar(
        "SELECT i.result FROM admin_idempotency i
         JOIN admin_command_ledger l USING (admin_operation_id)
         WHERE i.admin_operation_id=$1::uuid AND l.ledger_id=$2::uuid
           AND l.operation='db.backup.list' AND l.status='succeeded'",
    )
    .bind(&request.admin_operation_id)
    .bind(&response.game_ledger_id)
    .fetch_all(pool)
    .await?;
    assert_eq!(receipts, [serde_json::to_value(&response)?]);

    std::fs::remove_file(directory.catalog())?;
    request.nonce = URL_SAFE_NO_PAD.encode([31; 16]);
    resign(&mut request)?;
    let replay = agent.process(&request).await.map_err(code)?;
    assert_eq!(serde_json::to_value(replay)?, receipts[0]);
    Ok(())
}
