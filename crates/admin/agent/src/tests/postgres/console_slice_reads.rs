use super::{
    code,
    read_executors::{ACCOUNT, CHANNEL, CHARACTER, NODE, SESSION, WORLD, fixture, validate_schema},
    run_on_thread,
};
use crate::{
    channel::Agent,
    store::PostgresStore,
    tests::{
        channel::{FixedClock, agent},
        console_slice::{Platform, check_result, enable, exchange, query},
    },
};
use ed25519_dalek::SigningKey;
use oteryn_admin_contracts::{Operation, WireError};
use serde_json::{Value, json};

#[test]
fn postgres_console_signed_overview_reads_current_world_node_and_online_count()
-> Result<(), WireError> {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_on_thread(async |pool| {
        let op = Operation::OpsOverviewGet;
        let schema = include_str!(
            "../../../../../../docs/contracts/admin-control/v1/ops.overview.get.result.schema.json"
        );
        let result = read(pool, op, json!({}), schema).await?;
        assert_eq!(result["players_online"], 1);
        assert_eq!(result["db_available"], true);
        assert_eq!(result["worlds"].as_array().map(Vec::len), Some(1));
        assert_eq!(result["worlds"][0]["world_id"], WORLD);
        assert_eq!(result["worlds"][0]["channels"], json!([CHANNEL]));
        assert_eq!(result["nodes"].as_array().map(Vec::len), Some(1));
        assert_eq!(result["nodes"][0]["node_id"], NODE);
        assert_eq!(result["nodes"][0]["ready"], true);
        Ok(())
    })
}

#[test]
fn postgres_console_signed_player_search_reads_online_presence() -> Result<(), WireError> {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_on_thread(async |pool| {
        let op = Operation::PlayerSearch;
        let schema = include_str!(
            "../../../../../../docs/contracts/admin-control/v1/player.search.result.schema.json"
        );
        let result = read(pool, op, json!({"limit":10,"name_prefix":"Oteryn"}), schema).await?;
        assert_eq!(
            result["players"],
            json!([{
                "character_id":CHARACTER,"world_id":WORLD,"name":"Oteryn Reader","level":1,"online":true,
            }])
        );
        assert!(result["next_cursor"].is_null());
        Ok(())
    })
}

async fn read(
    pool: &sqlx::PgPool,
    op: Operation,
    params: Value,
    schema: &str,
) -> Result<Value, WireError> {
    crate::read::database::MIGRATOR.run(pool).await?;
    fixture(pool).await?;
    online_presence(pool).await?;
    let base = agent()?;
    let mut agent: Agent<_, _, FixedClock> = Agent {
        config: base.config,
        policy: base.policy,
        transport: Platform::default(),
        read_pool: Some(pool.clone()),
        store: PostgresStore { pool: pool.clone() },
        clock: base.clock,
        signing_key: SigningKey::from_bytes(&[8; 32]),
    };
    agent.config.worlds = vec![WORLD.into()];
    agent.config.nodes = vec![NODE.into()];
    enable(&mut agent.policy, op, WORLD);
    let request = query(op, json!({"world_id":WORLD}), params)?;
    let (hello, results) = exchange(&mut agent, &[serde_json::to_value(&request)?]).await?;
    assert!(
        hello["operations"]
            .as_array()
            .ok_or("invalid hello")?
            .contains(&json!({
                "operation":op.name(), "version":1
            }))
    );
    let wire = &results[0];
    let result = check_result(wire, op, schema)?;
    let schema: Value = serde_json::from_str(schema)?;
    validate_schema(&schema, &schema, result);

    let retained: Value = sqlx::query_scalar(
        "SELECT result FROM admin_idempotency WHERE admin_operation_id=$1::text::uuid",
    )
    .bind(&request.admin_operation_id)
    .fetch_one(pool)
    .await?;
    assert_eq!(wire, &retained);
    let ledger: String = sqlx::query_scalar(
        "SELECT ledger_id::text FROM admin_command_ledger WHERE request_id=$1::text::uuid",
    )
    .bind(&request.request_id)
    .fetch_one(pool)
    .await?;
    assert_eq!(wire["game_ledger_id"], ledger);
    Ok(result.clone())
}

async fn online_presence(pool: &sqlx::PgPool) -> Result<(), WireError> {
    let mut tx = pool.begin().await?;
    sqlx::query(
        "INSERT INTO game_durability_reconnect_sessions (
            game_session_id,account_id,character_id,world_id,runtime_scope_kind,runtime_scope_world_id,
            runtime_scope_channel_id,control_loss_epoch,original_grace_deadline,predecessor_generation,
            character_lease_generation,scope_ownership_generation,current_generation,current_transport_ref,session_state)
         VALUES ($1::text::uuid,$2::text::uuid,$3::text::uuid,$4::text::uuid,1,
                 $4::text::uuid,$5::text::uuid,1,1794000000,1,2,1,1,decode(repeat('09',16),'hex'),2)",
    )
    .bind(SESSION).bind(ACCOUNT).bind(CHARACTER).bind(WORLD).bind(CHANNEL)
    .execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_durability_admission_account_guards
         VALUES($1::text::uuid,$2::text::uuid,$3::text::uuid,1,'test',1,'account-current',1,0,'{}')",
    )
    .bind(ACCOUNT).bind(CHARACTER).bind(SESSION).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_durability_admission_character_guards
         VALUES($1::text::uuid,$2::text::uuid,$3::text::uuid,true,2,$4::text::uuid,1,'test',1,'character-current',1,0,'{}')",
    )
    .bind(CHARACTER).bind(ACCOUNT).bind(WORLD).bind(SESSION).execute(&mut *tx).await?;
    tx.commit().await.map_err(code)?;
    Ok(())
}
