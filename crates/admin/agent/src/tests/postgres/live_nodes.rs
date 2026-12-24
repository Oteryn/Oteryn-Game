//! An agent with `nodes = []` serves the GameNodes that hold its Worlds now.
use super::read_executors::{CHARACTER, NODE, OTHER_WORLD, SESSION, WORLD, fixture};
use super::sanctions::command;
use super::*;
use crate::{
    config::{Config, EnvironmentTrust},
    node_admin::NodeAdminConfig,
    policy::{Environment, OperationPolicy},
    read::ops::reports_on,
};
use serde_json::Value;

const NOT_FOUND: Result<Value, ErrorCode> = Err(ErrorCode::AdmTargetNotFound);

/// The incarnation that takes the World over from `NODE`.
const NEXT: &str = "019a5620-0000-7000-8000-000000000022";
/// The node that holds `OTHER_WORLD`.
const OTHER_NODE: &str = "019a5620-0000-7000-8000-000000000023";
const OTHER_CHANNEL: &str = "019a5620-0000-7000-8000-000000000052";

type LiveAgent = crate::channel::Agent<
    crate::tests::channel::FakeTransport,
    crate::tests::channel::MemoryStore,
    crate::tests::channel::FixedClock,
>;

fn allow(agent: &mut LiveAgent, op: Operation, worlds: &[&str]) {
    agent.policy.operations.insert(
        op.name().into(),
        OperationPolicy {
            min_risk_class: op.minimum(),
            allowed_permissions: [op.permission().into()].into(),
            worlds: worlds.iter().map(|world| (*world).to_owned()).collect(),
        },
    );
}

async fn live_agent(pool: &sqlx::PgPool) -> Result<LiveAgent, WireError> {
    crate::read::database::MIGRATOR.run(pool).await?;
    fixture(pool).await?;
    let mut agent = crate::tests::channel::agent()?;
    agent.read_pool = Some(pool.clone());
    agent.config.worlds = vec![WORLD.into()];
    agent.config.nodes = vec![];
    for op in [
        Operation::NodeList,
        Operation::NodeGet,
        Operation::OpsOverviewGet,
        Operation::OpsAlertsList,
        Operation::OpsMetricsSeries,
    ] {
        allow(&mut agent, op, &[WORLD]);
    }
    Ok(agent)
}

/// What a restart commits: a new registration supersedes the old one and takes
/// the Channel over at the next ownership generation.
async fn restart(pool: &sqlx::PgPool) -> Result<(), WireError> {
    pool.execute(sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "BEGIN;
         SET LOCAL session_replication_role=replica;
         INSERT INTO game_node_bootstrap_authorizations(authorization_digest,launch_binding,issued_at)
         VALUES (decode(repeat('01',32),'hex'),'adm-test-next',2);
         INSERT INTO game_node_registrations(node_id,registration_revision,authorization_digest,launch_binding,state,registered_at)
         VALUES ('{NEXT}',2,decode(repeat('01',32),'hex'),'adm-test-next',1,2);
         UPDATE game_node_registrations SET state=3,ended_at=2,superseded_by='{NEXT}' WHERE node_id='{NODE}';
         UPDATE game_runtime_scope_assignments SET ownership_generation=2,holder_node_id='{NEXT}',
             holder_registration_revision=2,source_revision=2,decision_identity='adm-assign-2'
         WHERE world_id='{WORLD}';
         COMMIT;"
    ))))
    .await?;
    Ok(())
}

/// A second live node that holds only `OTHER_WORLD`.
async fn other_world_node(pool: &sqlx::PgPool) -> Result<(), WireError> {
    pool.execute(sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "BEGIN;
         SET LOCAL session_replication_role=replica;
         INSERT INTO game_node_bootstrap_authorizations(authorization_digest,launch_binding,issued_at)
         VALUES (decode(repeat('02',32),'hex'),'adm-test-other',3);
         INSERT INTO game_node_registrations(node_id,registration_revision,authorization_digest,launch_binding,state,registered_at)
         VALUES ('{OTHER_NODE}',3,decode(repeat('02',32),'hex'),'adm-test-other',1,3);
         INSERT INTO game_runtime_scope_assignments (
             scope_key,world_id,channel_id,ownership_generation,state,holder_node_id,holder_registration_revision,
             source_revision,decision_identity,operation_key,decided_at
         ) VALUES (decode('01','hex') || uuid_send('{OTHER_WORLD}') || uuid_send('{OTHER_CHANNEL}'),
             '{OTHER_WORLD}','{OTHER_CHANNEL}',1,1,'{OTHER_NODE}',3,3,'adm-assign-3',decode(repeat('00',32),'hex'),1);
         COMMIT;"
    ))))
    .await?;
    Ok(())
}

async fn query(
    agent: &mut LiveAgent,
    op: Operation,
    target: Value,
    params: Value,
) -> Result<Result<Value, ErrorCode>, WireError> {
    let mut r = request()?;
    let id = uuid::Uuid::now_v7();
    r.request_id = id.to_string();
    r.admin_operation_id.clone_from(&r.request_id);
    r.nonce = URL_SAFE_NO_PAD.encode(id.as_bytes());
    r.operation = op.name().into();
    r.target = serde_json::from_value(target)?;
    r.params = params;
    r.actor.permission = op.permission().into();
    r.risk_class = op.minimum();
    resign(&mut r)?;
    let response = agent.process(&r).await.map_err(code)?;
    // A refusal is as final and signed as a result.
    verify_signature(
        &response,
        &response.signature,
        &agent.signing_key.verifying_key(),
    )?;
    if let Some(error) = response.error {
        assert_eq!(response.status, Status::Rejected);
        return Ok(Err(error.code));
    }
    Ok(Ok(serde_json::to_value(response.result)?))
}

async fn node_get(
    agent: &mut LiveAgent,
    target: Value,
) -> Result<Result<Value, ErrorCode>, WireError> {
    let node = query(agent, Operation::NodeGet, target, json!({})).await?;
    Ok(node.map(|node| node["node_id"].clone()))
}

/// The Node IDs that `node.list` and the overview both show.
async fn listed(agent: &mut LiveAgent) -> Result<Vec<Value>, WireError> {
    let mut seen = Vec::new();
    for (op, params) in [
        (Operation::NodeList, json!({"limit":10})),
        (Operation::OpsOverviewGet, json!({})),
    ] {
        let page = query(agent, op, json!({}), params).await?.map_err(code)?;
        let nodes = page["nodes"].as_array().ok_or("missing nodes")?;
        seen.push(
            nodes
                .iter()
                .map(|node| node["node_id"].clone())
                .collect::<Vec<_>>(),
        );
    }
    assert_eq!(seen[0], seen[1]);
    seen.pop().ok_or_else(|| "no listing".into())
}

#[test]
fn postgres_live_nodes_follow_a_restart() -> Result<(), WireError> {
    run_optional(follow_restart)
}

async fn follow_restart(pool: &sqlx::PgPool) -> Result<(), WireError> {
    let mut agent = live_agent(pool).await?;
    for trusted in [false, true] {
        if trusted {
            agent.signing_key = ed25519_dalek::SigningKey::from_bytes(&[13; 32]);
            agent.policy.environment = Some(Environment::Test);
            agent.config.environment_trust = Some(EnvironmentTrust {
                environment: Environment::Test,
                public_key: agent.signing_key.verifying_key(),
                not_before: NOW,
                not_after: NOW + 120,
            });
        } else {
            assert_eq!(listed(&mut agent).await?, [json!(NODE)]);
            let node = node_get(&mut agent, json!({"node_id":NODE})).await?;
            assert_eq!(node, Ok(json!(NODE)));
            let early = node_get(&mut agent, json!({"node_id":NEXT})).await?;
            assert_eq!(early, NOT_FOUND);
            restart(pool).await?;
        }
        assert_eq!(listed(&mut agent).await?, [json!(NEXT)]);
        let node = node_get(&mut agent, json!({"node_id":NEXT})).await?;
        assert_eq!(node, Ok(json!(NEXT)));
        let stale = node_get(&mut agent, json!({"node_id":NODE})).await?;
        assert_eq!(stale, NOT_FOUND);
    }

    // No live holder: nothing to list, and the last holder is not a target.
    pool.execute(sqlx::raw_sql(
        "BEGIN;
         SET LOCAL session_replication_role=replica;
         UPDATE game_runtime_scope_assignments SET state=2,ownership_generation=3,source_revision=9,
             decision_identity='adm-revoke',holder_node_id=NULL,holder_registration_revision=NULL;
         COMMIT;",
    ))
    .await?;
    assert!(listed(&mut agent).await?.is_empty());
    let revoked = node_get(&mut agent, json!({"node_id":NEXT})).await?;
    assert_eq!(revoked, NOT_FOUND);
    eprintln!("ADMIN_PG_EXECUTED: live nodes across a restart and after a revoke");
    Ok(())
}

#[test]
fn postgres_live_nodes_stay_inside_the_agent_worlds() -> Result<(), WireError> {
    run_optional(world_scope)
}

async fn world_scope(pool: &sqlx::PgPool) -> Result<(), WireError> {
    let mut agent = live_agent(pool).await?;
    other_world_node(pool).await?;
    assert_eq!(listed(&mut agent).await?, [json!(NODE)]);
    let other = json!({"node_id":OTHER_NODE});
    assert_eq!(node_get(&mut agent, other.clone()).await?, NOT_FOUND);

    // The policy still limits a World that the agent is configured for.
    agent.config.worlds.push(OTHER_WORLD.into());
    assert_eq!(node_get(&mut agent, other.clone()).await?, NOT_FOUND);

    // With both Worlds in scope the Node must also hold the World it is named with.
    allow(&mut agent, Operation::NodeGet, &[WORLD, OTHER_WORLD]);
    assert_eq!(node_get(&mut agent, other).await?, Ok(json!(OTHER_NODE)));
    let pair = json!({"world_id":OTHER_WORLD,"node_id":OTHER_NODE});
    assert_eq!(node_get(&mut agent, pair).await?, Ok(json!(OTHER_NODE)));
    let mismatch = json!({"world_id":WORLD,"node_id":OTHER_NODE});
    assert_eq!(node_get(&mut agent, mismatch).await?, NOT_FOUND);
    eprintln!("ADMIN_PG_EXECUTED: live node World scope");
    Ok(())
}

#[test]
fn postgres_live_node_commands_reach_only_the_current_node() -> Result<(), WireError> {
    run_optional(commands)
}

async fn commands(pool: &sqlx::PgPool) -> Result<(), WireError> {
    use std::time::Duration;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::{UnixListener, UnixStream},
    };

    let mut agent = live_agent(pool).await?;
    other_world_node(pool).await?;
    let dir = tempfile::tempdir()?;
    let socket_path = dir.path().join("admin.sock");
    let listener = UnixListener::bind(&socket_path)?;
    let (peer, _other) = UnixStream::pair()?;
    agent.config.node_admin = Some(NodeAdminConfig {
        socket_path,
        world_id: WORLD.into(),
        node_id: String::new(),
        node_uid: peer.peer_cred()?.uid(),
    });
    allow(&mut agent, Operation::PlayerKick, &[WORLD]);
    let kick = |node: &str| -> Result<Request, WireError> {
        let mut r = command(
            Operation::PlayerKick,
            json!({"world_id":WORLD,"node_id":node,"character_id":CHARACTER}),
            json!({"expected_game_session_id":SESSION,"expected_session_generation":"1"}),
        )?;
        r.operation_version = 2;
        resign(&mut r)?;
        Ok(r)
    };

    restart(pool).await?;
    for refused in [NODE, OTHER_NODE] {
        let response = agent.process(&kick(refused)?).await.map_err(code)?;
        assert_eq!(response.status, Status::Rejected);
        assert_eq!(
            response.error.map(|error| error.code),
            Some(ErrorCode::AdmTargetNotFound)
        );
    }
    assert!(
        tokio::time::timeout(Duration::from_millis(50), listener.accept())
            .await
            .is_err(),
        "a refused command opened the node socket"
    );

    let current = kick(NEXT)?;
    let serve = async {
        let (mut socket, _) = listener.accept().await?;
        let length = socket.read_u32().await? as usize;
        assert!(length <= NODE_ADMIN_MAX_FRAME);
        let mut bytes = vec![0; length];
        socket.read_exact(&mut bytes).await?;
        let sent: NodeAdminRequest = serde_json::from_slice(&bytes)?;
        // An answer that only the node gives here.
        let reply = serde_json::to_vec(&NodeAdminReply::NotIssued {
            code: ErrorCode::AdmPreconditionFailed,
        })?;
        socket.write_u32(u32::try_from(reply.len())?).await?;
        socket.write_all(&reply).await?;
        Ok::<_, WireError>(sent.request)
    };
    let (sent, response) = tokio::time::timeout(Duration::from_secs(6), async {
        tokio::join!(serve, agent.process(&current))
    })
    .await?;
    let sent = sent?;
    assert_eq!(sent.request_id, current.request_id);
    assert_eq!(sent.target.node_id.as_deref(), Some(NEXT));
    assert_eq!(
        response.map_err(code)?.error.map(|error| error.code),
        Some(ErrorCode::AdmPreconditionFailed)
    );
    eprintln!("ADMIN_PG_EXECUTED: node command routing by the live assignment");
    Ok(())
}

#[test]
fn postgres_live_nodes_scope_alerts_and_metrics() -> Result<(), WireError> {
    run_optional(diagnostics)
}

async fn diagnostics(pool: &sqlx::PgPool) -> Result<(), WireError> {
    let mut agent = live_agent(pool).await?;
    let mut alerts = Vec::new();
    for node in [None, Some(NEXT), Some(NODE)] {
        let id = uuid::Uuid::now_v7().to_string();
        sqlx::query(
            "INSERT INTO admin_diagnostic_alerts(alert_id,kind,opened_at,world_id,node_id)
             VALUES($1::uuid,'lag',to_timestamp($2::double precision),$3::uuid,$4::uuid)",
        )
        .bind(&id)
        .bind(NOW as f64)
        .bind(WORLD)
        .bind(node)
        .execute(pool)
        .await?;
        alerts.push(id);
    }
    // The source keeps the ID it was configured with; its endpoint outlives restarts.
    agent.config.diagnostics = serde_json::from_value(json!({"metrics":[{
        "node_id":"game-node","world_id":WORLD,
        "url":"http://127.0.0.1:9/metrics","series":["tick_time_ms"]
    }]}))?;
    let series = json!({"metric":"tick_time_ms","from":"2026-11-05T11:00:00Z",
                        "to":"2026-11-05T12:00:00Z","step_seconds":1});
    restart(pool).await?;

    let list = Operation::OpsAlertsList;
    let page = query(&mut agent, list, json!({}), json!({"limit":10})).await?;
    let page = page.map_err(code)?;
    let mut found: Vec<_> = page["alerts"]
        .as_array()
        .ok_or("missing alerts")?
        .iter()
        .filter_map(|alert| alert["alert_id"].as_str().map(String::from))
        .collect();
    found.sort();
    let mut expected = alerts[..2].to_vec();
    expected.sort();
    assert_eq!(found, expected);

    let metrics = Operation::OpsMetricsSeries;
    let target = json!({"node_id":NEXT});
    // The step is refused only after the source was found. A valid step would
    // start the collector, which every test in the process shares.
    let found = query(&mut agent, metrics, target, series.clone()).await?;
    assert_eq!(found, Err(ErrorCode::AdmInvalidParams));
    let stale = query(&mut agent, metrics, json!({"node_id":NODE}), series).await?;
    assert_eq!(stale, NOT_FOUND);
    eprintln!("ADMIN_PG_EXECUTED: live node diagnostics");
    Ok(())
}

#[tokio::test]
async fn live_nodes_need_the_read_connection() -> Result<(), WireError> {
    let mut agent = crate::tests::channel::agent()?;
    agent.config.nodes = vec![];
    allow(&mut agent, Operation::NodeGet, &["w-antica"]);
    let node = node_get(&mut agent, json!({"node_id":NODE})).await?;
    assert_eq!(node, Err(ErrorCode::AdmTargetUnavailable));
    Ok(())
}

#[test]
fn node_route_names_a_node_only_with_a_fixed_list() -> Result<(), WireError> {
    let load = |nodes: &str, node_id: &str| {
        Config::parse(&format!(
            r#"
agent_id = "test-agent"
platform_endpoint = "https://platform.example/"
mtls_certificate_path = "cert.pem"
mtls_private_key_path = "key.pem"
mtls_ca_path = "ca.pem"
signing_key_path = "signing.key"
policy_file_path = "policy.toml"
db_url_env_name = "ADMIN_TEST_DB_URL"
owner_epoch = 1
worlds = ["{WORLD}"]
nodes = [{nodes}]
build_revision = "test-build"

[node_admin]
socket_path = "/run/oteryn-admin/node.sock"
world_id = "{WORLD}"
node_uid = 60001
{node_id}
"#
        ))
    };
    let fixed = format!("\"{NODE}\"");
    let named = format!("node_id = \"{NODE}\"");
    let config = load("", "")?;
    assert!(config.nodes.is_empty());
    assert!(load("", &named).is_err());
    assert_eq!(load(&fixed, &named)?.nodes, [NODE]);
    assert!(load(&fixed, "").is_err());
    Ok(())
}

#[test]
fn a_source_reports_on_the_only_current_node_of_its_world() -> Result<(), WireError> {
    let id = |text: &str| uuid::Uuid::parse_str(text);
    let one = [(id(WORLD)?, id(NEXT)?), (id(OTHER_WORLD)?, id(OTHER_NODE)?)];
    assert!(reports_on(Some(&one), NODE, WORLD, NEXT));
    assert!(!reports_on(Some(&one), NODE, WORLD, NODE));
    assert!(!reports_on(Some(&one), NODE, WORLD, OTHER_NODE));
    // Two Channels of one World on two nodes: the source could be either.
    let two = [(id(WORLD)?, id(NODE)?), (id(WORLD)?, id(NEXT)?)];
    assert!(!reports_on(Some(&two), NODE, WORLD, NEXT));
    // A fixed list keeps the exact ID.
    assert!(reports_on(None, NODE, WORLD, NODE));
    assert!(!reports_on(None, NODE, WORLD, NEXT));
    Ok(())
}
