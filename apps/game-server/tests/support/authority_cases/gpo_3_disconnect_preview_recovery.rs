use crate::bestiary_postgres_harness::{
    CHANNEL, Harness, TestResult, WORLD, configured_admin, debug, id, runtime,
};
use ed25519_dalek::SigningKey;
use oteryn_admin_agent::{
    channel::{Agent, SystemClock, Transport},
    config::Config,
    policy::Policy,
    store::{IdempotencyStore, PostgresStore},
};
use oteryn_admin_contracts::{
    ErrorCode as E, NodeAdminReply as Reply, NodeAdminRequest, Request, Response, Status,
    node_command_binding, sign, verify_signature,
};
use production_server::{
    foundation::{ChannelId, WorldId},
    node::execute_character_session_disconnect,
};
use serde_json::{Value, json};
use sqlx::postgres::PgPoolOptions;
use std::time::Duration;
use tokio::{sync::mpsc, time::Instant};

const AGENT: &str = "test-agent";

#[test]
fn disconnect_preview_recovery_posts_live_and_offline_projections() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime().map_err(debug)?.block_on(async {
                for (tag, offline) in [("gpo3_prev_live", false), ("gpo3_prev_off", true)] {
                    let h = Harness::create(admin.clone(), tag, false)
                        .await
                        .map_err(debug)?;
                    let result = recover_lost_preview(&h, offline).await.map_err(debug);
                    h.cleanup().await.map_err(debug)?;
                    result?;
                }
                Ok(())
            })
        })?
        .join()
        .map_err(|_| "disconnect preview recovery case panicked")??;
    Ok(())
}

#[derive(Clone)]
struct Platform(mpsc::UnboundedSender<Value>);

impl Transport for Platform {
    async fn post(&self, endpoint: &str, body: Value) -> Result<Value, E> {
        match endpoint {
            "hello" | "heartbeat" => Ok(Value::Null),
            "channel" => std::future::pending().await,
            "results" => {
                self.0.send(body).map_err(|_| E::AdmTargetUnavailable)?;
                Ok(json!({"status":"recorded"}))
            }
            _ => Err(E::AdmUnknownOperation),
        }
    }
}

async fn recover_lost_preview(h: &Harness, offline: bool) -> TestResult {
    let mut request: Request = serde_json::from_str(include_str!(
        "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-3/preview.request.json"
    ))?;
    (request.issued_at, request.expires_at) = sqlx::query_as(
        r#"SELECT to_char(statement_timestamp() AT TIME ZONE 'UTC','YYYY-MM-DD"T"HH24:MI:SS"Z"'),
                  to_char((statement_timestamp()+interval '1 minute') AT TIME ZONE 'UTC','YYYY-MM-DD"T"HH24:MI:SS"Z"')"#,
    ).fetch_one(&h.pool).await?;
    request.actor.step_up_at = Some(request.issued_at.clone());
    let platform_key = SigningKey::from_bytes(&[1; 32]);
    request.signature = sign(&request, &platform_key).map_err(debug)?;
    sqlx::query(
        "INSERT INTO game_admin_disconnect_grants VALUES($1,$2::text::uuid,$3::text::uuid)",
    )
    .bind(&request.actor.admin_id)
    .bind(&request.target.world_id)
    .bind(request.params["channel_id"].as_str())
    .execute(&h.pool)
    .await?;
    if offline {
        let mut tx = h.pool.begin().await?;
        sqlx::query(
            "UPDATE game_durability_reconnect_sessions
             SET session_state=3,current_transport_ref=NULL,prepared_attempt_ref=NULL",
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE game_durability_admission_character_guards SET holder_game_session_id=NULL",
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE game_durability_admission_account_guards
             SET holder_game_session_id=NULL,presence_character_id=NULL",
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
    } else {
        sqlx::query("UPDATE game_durability_reconnect_sessions SET session_state=2")
            .execute(&h.pool)
            .await?;
    }

    let pool = PgPoolOptions::new()
        .after_connect(|conn, _| {
            Box::pin(async move {
                sqlx::query("SET ROLE oteryn_game_admin_agent")
                    .execute(conn)
                    .await?;
                Ok(())
            })
        })
        .connect_with(h.pool.connect_options().as_ref().clone())
        .await?;
    let mut store = PostgresStore { pool };
    let binding = node_command_binding(&request).map_err(debug)?;
    // An earlier delivery with the same intent and operation but another
    // request ID must not publish the retained projection.
    let mut other_delivery = request.clone();
    other_delivery.request_id = "019a5620-0000-7000-8000-000000000099".into();
    other_delivery.signature = sign(&other_delivery, &platform_key).map_err(debug)?;
    assert!(
        store
            .journal(AGENT, 1, &other_delivery, &binding)
            .await
            .map_err(debug)?
    );
    assert!(
        store
            .journal(AGENT, 1, &request, &binding)
            .await
            .map_err(debug)?
    );

    let world = WorldId::decode(&id(WORLD)).map_err(debug)?;
    let channel = ChannelId::decode(&id(CHANNEL)).map_err(debug)?;
    let envelope = NodeAdminRequest {
        agent_id: AGENT.into(),
        request: request.clone(),
    };
    let deadline = Instant::now() + production_server::durability::ROOT_RECOVERY_WINDOW;
    let original = loop {
        let reply = execute_character_session_disconnect(
            &h.root,
            world,
            channel,
            h.node.fact(),
            1,
            envelope.clone(),
        )
        .await;
        let now = Instant::now();
        if !matches!(reply, Reply::NotIssued { code: E::AdmBusy }) || now >= deadline {
            break reply;
        }
        h.root
            .wait_holder_retry(now, (now + Duration::from_millis(10)).min(deadline))
            .await;
    };
    let Reply::CharacterDisconnectPreview { preview } = original else {
        return Err(format!("expected a committed disconnect preview, got {original:?}").into());
    };
    // The reply is available only to the test. The restarted agent receives
    // neither the reply nor a resend, and has no node socket configured.
    assert_eq!(preview.effects.len(), usize::from(!offline));
    let expected = serde_json::to_value(preview)?;
    let (completed_at, bodyless): (String, bool) = sqlx::query_as(
        r#"SELECT to_char((p.expires_at - interval '5 minutes') AT TIME ZONE 'UTC',
                          'YYYY-MM-DD"T"HH24:MI:SS.US"Z"'), d.body IS NULL
           FROM game_admin_disconnect_previews p JOIN admin_result_delivery d USING (request_id)"#,
    )
    .fetch_one(&h.pool)
    .await?;
    assert!(bodyless);

    let (results, mut posted) = mpsc::unbounded_channel();
    let key = SigningKey::from_bytes(&[2; 32]);
    let mut agent = Agent {
        config: {
            let mut config = Config::parse(include_str!(
                "../../../../../docs/contracts/admin-control/v1/agent.example.toml"
            ))
            .map_err(debug)?;
            config.agent_id = AGENT.into();
            config
        },
        policy: Policy::parse(
            &include_str!("../../../../../docs/contracts/admin-control/v1/policy.example.toml")
                .replace(
                    "REPLACE_WITH_PLATFORM_PUBLIC_KEY",
                    "6kpsY-KcUgq-9VB7Ey7F-ZVHdq6-vnuSQh7qaRRG0iw",
                ),
        )
        .map_err(debug)?,
        transport: Platform(results),
        read_pool: None,
        store,
        clock: SystemClock,
        signing_key: key.clone(),
    };
    let body = tokio::select! {
        result = agent.run() => return Err(format!("agent stopped before recovery: {result:?}").into()),
        body = tokio::time::timeout(Duration::from_secs(6), posted.recv()) =>
            body.map_err(|_| "no matching disconnect preview POST after the node reply was lost")?
                .ok_or("result channel closed")?,
    };
    let response: Response = serde_json::from_value(body.clone())?;
    verify_signature(&body, &response.signature, &key.verifying_key()).map_err(debug)?;
    assert_eq!(response.status, Status::Succeeded);
    assert_eq!(response.request_id, request.request_id);
    assert_eq!(response.admin_operation_id, request.admin_operation_id);
    assert_eq!(
        response.completed_at.as_deref(),
        Some(completed_at.as_str())
    );
    assert_eq!(body["dry_run_preview"], expected);
    assert!(response.error.is_none());
    assert!(response.result.is_none());
    assert!(response.game_ledger_id.is_none());
    assert!(response.audit_event_ids.is_empty());
    assert_eq!(h.count("admin_node_receipts").await?, 0);
    assert_eq!(h.count("admin_command_claims").await?, 0);
    assert_eq!(h.count("admin_command_ledger").await?, 0);
    assert_eq!(h.count("game_admin_disconnect_pending").await?, 0);
    let token_unused: bool =
        sqlx::query_scalar("SELECT NOT consumed FROM game_admin_disconnect_previews")
            .fetch_one(&h.pool)
            .await?;
    assert!(token_unused);
    Ok(())
}
