use super::read_executors::WORLD;
use super::*;
use crate::{config::AnalyticsContext, policy::OperationPolicy, read::analytics::wealth_actor_id};
use hmac::{KeyInit, Mac, SimpleHmac};
use sha2::Sha256;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use uuid::Uuid;

#[test]
fn postgres_top_wealth_orders_ties_by_key_before_limiting() -> Result<(), WireError> {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_on_thread(top_wealth_ties)
}

async fn top_wealth_ties(pool: &sqlx::PgPool) -> Result<(), WireError> {
    crate::read::database::MIGRATOR.run(pool).await?;
    let op = Operation::AnalyticsQuery;
    let mut agent = crate::tests::channel::agent()?;
    agent.config.worlds = vec![WORLD.into()];
    agent.config.analytics_worlds.insert(
        WORLD.into(),
        AnalyticsContext {
            launched_at: "2020-01-01T00:00:00Z".into(),
            ruleset_revision: "rules-test".into(),
            content_revision: "content-test".into(),
        },
    );
    agent.policy.operations.insert(
        op.name().into(),
        OperationPolicy {
            min_risk_class: op.minimum(),
            allowed_permissions: [op.permission().into()].into(),
            worlds: [WORLD.into()].into(),
        },
    );

    // Use one transaction timestamp for fixture selection and the executor's UTC day.
    let mut tx = pool.begin().await?;
    let observed_at: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM transaction_timestamp()))::bigint")
            .fetch_one(&mut *tx)
            .await?;
    let world: Uuid = WORLD.parse()?;
    let mut mac = SimpleHmac::<Sha256>::new_from_slice(agent.signing_key.as_bytes())
        .map_err(|_| "invalid order key")?;
    mac.update(b"oteryn/admin/analytics/top-wealth/order/v1\0");
    mac.update(&observed_at.div_euclid(86_400).to_be_bytes());
    mac.update(world.as_bytes());
    let order_key = mac.finalize().into_bytes();
    let candidates: Vec<_> = (1..=32)
        .map(|suffix| Uuid::from_u128(0x019a_5620_0000_7000_8000_0000_0000_0000 + suffix))
        .collect();
    let ordered: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM unnest($1::uuid[]) AS ids(id) ORDER BY md5(encode($2, 'hex') || id::text), id",
    )
    .bind(&candidates)
    .bind(order_key.as_slice())
    .fetch_all(&mut *tx)
    .await?;
    // The first two ranks must reverse UUID order, and LIMIT must cut the third tie.
    let tied = ordered
        .windows(3)
        .find(|ids| ids[0] > ids[1])
        .ok_or("no tied fixtures with reversed UUID order")?;

    tx.execute("SET LOCAL session_replication_role=replica")
        .await?;
    sqlx::query(
        "INSERT INTO game_character_roots(character_id,account_id,world_id,lifecycle,
            character_revision,profile_revision,ruleset_revision,content_revision,
            starter_template_revision,name)
         SELECT id,id,$2,1,1,'p','r','c','s','Wealth Reader ' || chr(64 + n::int)
         FROM unnest($1::uuid[]) WITH ORDINALITY AS ids(id,n)",
    )
    .bind(tied)
    .bind(world)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_account_bank_balances(account_id,world_id,balance,last_entry_id)
         SELECT id,$2,50,uuidv7() FROM unnest($1::uuid[]) AS ids(id)",
    )
    .bind(tied)
    .bind(world)
    .execute(&mut *tx)
    .await?;
    tx.execute("SET LOCAL session_replication_role=origin")
        .await?;
    tx.execute("SET LOCAL ROLE oteryn_game_admin_read").await?;

    let mut request = request()?;
    request.operation = op.name().into();
    request.target = serde_json::from_value(json!({"world_id":WORLD}))?;
    request.params = json!({"query_id":"top_wealth","params":{"limit":2},"grain":"day",
        "from":OffsetDateTime::from_unix_timestamp(observed_at - 60)?.format(&Rfc3339)?,
        "to":OffsetDateTime::from_unix_timestamp(observed_at + 60)?.format(&Rfc3339)?});
    let result = crate::read::execute(
        op,
        &request,
        (&agent.config, &agent.policy, &agent.signing_key),
        None,
        Some(tx),
        tokio::time::Instant::now() + std::time::Duration::from_secs(10),
    )
    .await
    .map_err(code)?;
    let actor_id = |id| wealth_actor_id(&agent.signing_key, world, id, observed_at).map_err(code);
    assert_eq!(
        serde_json::to_value(result)?["rows"],
        json!([
            {"rank":1,"analytics_actor_id":actor_id(tied[0])?,"gold":"50"},
            {"rank":2,"analytics_actor_id":actor_id(tied[1])?,"gold":"50"}
        ]),
        "equal-gold ranks must follow keyed order"
    );
    eprintln!("ADMIN_READ_PG_EXECUTED: top-wealth keyed tie order before LIMIT");
    Ok(())
}
