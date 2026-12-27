//! `admin.agent.list` reads what the outbound loop records for each accepted heartbeat.
use super::*;
use crate::{
    channel::Agent,
    policy::OperationPolicy,
    tests::channel::{FakeTransport, FixedClock},
};

const WORLD: &str = "019a5620-0000-7000-8000-000000000031";
const OTHER_WORLD: &str = "019a5620-0000-7000-8000-000000000032";

type StoredAgent = Agent<FakeTransport, PostgresStore, FixedClock>;

/// One agent whose store runs as the restricted database role.
async fn agent(pool: &sqlx::PgPool, id: &str, epoch: u64) -> Result<StoredAgent, WireError> {
    let template = crate::tests::channel::agent()?;
    let role_pool = PgPoolOptions::new()
        .max_connections(2)
        .after_connect(|conn, _| {
            Box::pin(async move {
                sqlx::query("SET ROLE oteryn_game_admin_agent")
                    .execute(conn)
                    .await?;
                Ok(())
            })
        })
        .connect_with(pool.connect_options().as_ref().clone())
        .await?;
    let mut agent = Agent::new(
        template.config,
        template.policy,
        template.transport,
        Some(pool.clone()),
        PostgresStore { pool: role_pool },
        template.clock,
        template.signing_key,
    );
    agent.config.agent_id = id.into();
    agent.config.owner_epoch = epoch;
    agent.config.worlds = vec![WORLD.into()];
    let op = Operation::AdminAgentList;
    agent.policy.operations.insert(
        op.name().into(),
        OperationPolicy {
            min_risk_class: op.minimum(),
            allowed_permissions: [op.permission().into()].into(),
            worlds: [WORLD.into()].into(),
        },
    );
    Ok(agent)
}

/// Runs the outbound loop until its heartbeat reaches the database.
async fn serve(agent: &mut StoredAgent) -> Result<(), WireError> {
    let started = tokio::time::timeout(std::time::Duration::from_secs(2), agent.run()).await;
    assert!(started.is_err(), "the outbound loop ended: {started:?}");
    Ok(())
}

async fn list(agent: &mut StoredAgent, params: serde_json::Value) -> Result<AgentPage, WireError> {
    let mut r = request()?;
    let id = uuid::Uuid::now_v7();
    r.request_id = id.to_string();
    r.admin_operation_id.clone_from(&r.request_id);
    r.nonce = URL_SAFE_NO_PAD.encode(id.as_bytes());
    r.operation = Operation::AdminAgentList.name().into();
    r.params = params;
    resign(&mut r)?;
    let response = agent.process(&r).await.map_err(code)?;
    match response.result {
        Some(OperationResult::AdminAgentList(page)) => Ok(page),
        _ => Err(format!("no agent page: {:?}", response.error.map(|e| e.code)).into()),
    }
}

fn listed(AgentPage { agents, .. }: &AgentPage) -> &[oteryn_admin_contracts::Agent] {
    agents
}

fn ids(page: &AgentPage) -> Vec<&str> {
    listed(page).iter().map(|a| a.agent_id.as_str()).collect()
}

async fn cases(pool: &sqlx::PgPool) -> Result<(), WireError> {
    crate::read::database::MIGRATOR.run(pool).await?;
    let mut first = agent(pool, "agent-a", 2).await?;
    assert!(listed(&list(&mut first, json!({"limit":10})).await?).is_empty());

    serve(&mut first).await?;
    let mut second = agent(pool, "agent-b", 1).await?;
    second.config.build_revision = "other-build".into();
    serve(&mut second).await?;
    let mut elsewhere = agent(pool, "agent-c", 1).await?;
    elsewhere.config.worlds = vec![OTHER_WORLD.into()];
    serve(&mut elsewhere).await?;

    let page = list(&mut first, json!({"limit":10})).await?;
    assert_eq!(ids(&page), ["agent-a", "agent-b"]);
    assert!(listed(&page).iter().all(|agent| agent.connected));
    assert_eq!(listed(&page)[0].build, first.config.build_revision);
    assert_eq!(listed(&page)[1].build, "other-build");
    assert_eq!(
        listed(&page)[0].catalog_digest,
        crate::read::activity::catalog_digest().map_err(code)?
    );
    assert!(crate::policy::timestamp(&listed(&page)[0].last_heartbeat).is_some());

    // A predecessor epoch does not replace the row of its successor.
    let mut stale = agent(pool, "agent-a", 1).await?;
    stale.config.build_revision = "stale-build".into();
    serve(&mut stale).await?;
    sqlx::query(
        "UPDATE admin_agent_presence SET last_heartbeat=clock_timestamp()-interval '31 seconds'
         WHERE agent_id='agent-b'",
    )
    .execute(pool)
    .await?;
    let head = list(&mut first, json!({"limit":1})).await?;
    assert_eq!(ids(&head), ["agent-a"]);
    assert_eq!(listed(&head)[0].build, first.config.build_revision);
    assert_eq!(head.next_cursor.as_deref(), Some("agent-a"));
    let tail = list(&mut first, json!({"limit":1,"cursor":"agent-a"})).await?;
    assert_eq!(ids(&tail), ["agent-b"]);
    assert!(!listed(&tail)[0].connected);
    assert_eq!(tail.next_cursor, None);

    // Without a policy rule the operation is neither offered nor answered.
    first
        .policy
        .operations
        .remove(Operation::AdminAgentList.name());
    assert!(list(&mut first, json!({"limit":1})).await.is_err());
    Ok(())
}

#[test]
fn postgres_agent_list_follows_accepted_heartbeats() -> Result<(), WireError> {
    run_optional(cases)
}
