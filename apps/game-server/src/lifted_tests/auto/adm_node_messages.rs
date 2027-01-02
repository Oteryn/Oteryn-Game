use super::adm_raid_node::{AGENT, NOW, completed, delivery, register};
use crate::bestiary_postgres_harness::{
    self as fixture, CHARACTER, Harness, SESSION, TestResult, id,
};
use crate::foundation::{ChannelRuntimeV1, GameSessionId};
use crate::gameplay_transport::ChannelMessages;
use crate::node::{dispatch_messages_fixture, uuid_text};
use oteryn_admin_contracts::{ErrorCode as E, NodeAdminReply as Reply, NodeResult, Request};
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_protocol_oteryn::zones_nologout::{ServerMessage, ServerMessageCategory};
use serde_json::{Value, json};
use tokio::sync::Mutex;

const GRANT: &str = "SELECT game_admin_replace_effect_authority('test',1,$1)";

#[test]
fn signed_node_messages_reach_the_live_session_once_with_a_durable_receipt() -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let run = || -> TestResult {
                fixture::runtime()?.block_on(async {
                    let h = Harness::create(admin, "adm_node_messages", false).await?;
                    let result = exercise(&h).await;
                    h.cleanup().await?;
                    result
                })
            };
            run().map_err(fixture::debug)
        })?
        .join()
        .map_err(|_| "node message PostgreSQL thread failed")??;
    Ok(())
}

fn code(reply: Reply) -> Option<E> {
    match reply {
        Reply::NotIssued { code } => Some(code),
        _ => None,
    }
}

async fn template(h: &Harness, vector: &str, world: &str) -> TestResult<Request> {
    let vector: Value = serde_json::from_str(vector)?;
    let mut request: Request = serde_json::from_value(vector["request"].clone())?;
    request.issued_at = sqlx::query_scalar(NOW).fetch_one(&h.pool).await?;
    request.expires_at = sqlx::query_scalar(
        "SELECT to_char((clock_timestamp()+interval '5 minutes') AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"')",
    )
    .fetch_one(&h.pool)
    .await?;
    request.target.world_id = Some(world.into());
    Ok(request)
}

async fn exercise(h: &Harness) -> TestResult {
    let assignment = fixture::scope()?;
    let world = assignment.world_id();
    let channel = assignment.channel_id().ok_or("test channel missing")?;
    let world_text = uuid_text(world.as_bytes());
    let runtime = Mutex::new(
        ChannelRuntimeV1::from_committed_assignment(
            world,
            channel,
            h.node.fact().node_id(),
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            4,
            ChannelContentPin::test(world),
        )
        .map_err(fixture::debug)?,
    );
    let owner = ChannelMessages::default();
    let session = GameSessionId::decode(&id(SESSION))?;
    sqlx::query("UPDATE game_durability_reconnect_sessions SET session_state=2 WHERE game_session_id=$1::text::uuid")
        .bind(uuid_text(&id(SESSION)))
        .execute(&h.pool)
        .await?;
    let ready: bool = sqlx::query_scalar("SELECT game_admin_set_effect_owner($1,$2,1)")
        .bind(format!("world/{world_text}"))
        .bind(AGENT)
        .fetch_one(&h.pool)
        .await?;
    assert!(ready);
    let mut message = template(
        h,
        include_str!("../../../../../docs/contracts/admin-control/v1/vectors/phase-2/player.message-valid.json"),
        &world_text,
    )
    .await?;
    message.target.character_id = Some(uuid_text(&id(CHARACTER)));
    let broadcast = template(
        h,
        include_str!("../../../../../docs/contracts/admin-control/v1/vectors/phase-2/world.broadcast-valid.json"),
        &world_text,
    )
    .await?;
    let call = async |delivery| dispatch_messages_fixture(h, &runtime, &owner, delivery).await;
    let send = async |request: &Request, tag| {
        let delivery = delivery(request, tag)?;
        register(h, &delivery).await?;
        call(delivery).await
    };

    // Without a provisioned Game authority snapshot nothing is sent.
    assert!(owner.join_for_test(session, 1));
    for (request, tag) in [(&message, 70), (&broadcast, 71)] {
        let refused = call(delivery(request, tag)?).await?;
        assert_eq!(code(refused), Some(E::AdmForbidden));
    }
    let grants = json!([
        {"admin_id":message.actor.admin_id,"operation":"player.message","version":1,
         "permission":"game.player.moderate",
         "target":{"world_id":world_text,"channel_id":uuid_text(channel.as_bytes()),
                   "node_id":uuid_text(h.node.fact().node_id().as_bytes()),
                   "account_ref":null,"character_id":message.target.character_id}},
        {"admin_id":broadcast.actor.admin_id,"operation":"world.broadcast","version":1,
         "permission":"game.world.ops","target":broadcast.target},
    ]);
    let ready: bool = sqlx::query_scalar(GRANT)
        .bind(&grants)
        .fetch_one(&h.pool)
        .await?;
    assert!(ready);

    let mut wide = message.clone();
    wide.params["text"] = json!("\u{105}".repeat(128));
    assert_eq!(code(send(&wide, 72).await?), Some(E::AdmInvalidParams));
    let mut dry = broadcast.clone();
    dry.dry_run = true;
    assert_eq!(code(send(&dry, 73).await?), Some(E::AdmPreconditionFailed));

    // The durable session is on connection generation 1. A connection of
    // another generation is not the accepted recipient.
    let replaced = ChannelMessages::default();
    assert!(replaced.join_for_test(session, 2));
    let stale = delivery(&message, 74)?;
    register(h, &stale).await?;
    assert_eq!(
        code(dispatch_messages_fixture(h, &runtime, &replaced, stale).await?),
        Some(E::AdmTargetUnavailable)
    );
    assert_eq!(replaced.take_for_test(session, 2), None);

    // A busy runtime refuses the whole command: no message and no receipt.
    {
        let _held = runtime.lock().await;
        assert_eq!(code(send(&message, 75).await?), Some(E::AdmBusy));
    }
    assert_eq!(owner.take_for_test(session, 1), None);
    assert_eq!(h.count("admin_node_receipts").await?, 0);

    let signed = delivery(&message, 76)?;
    register(h, &signed).await?;
    let first = completed(call(signed.clone()).await?)?;
    assert!(matches!(&first.result, NodeResult::PlayerMessage(result) if result.delivered));
    let notice = owner.take_for_test(session, 1).ok_or("message missing")?;
    assert_eq!(
        notice.message,
        ServerMessage::StatusText("Please contact support.".into())
    );
    let replay = completed(call(signed).await?)?;
    assert_eq!(serde_json::to_value(&first)?, serde_json::to_value(replay)?);
    assert_eq!(owner.take_for_test(session, 1), None);

    let signed = delivery(&broadcast, 77)?;
    register(h, &signed).await?;
    let first = completed(call(signed.clone()).await?)?;
    assert!(matches!(&first.result, NodeResult::WorldBroadcast(result) if result.recipients == 1));
    let notice = owner.take_for_test(session, 1).ok_or("broadcast missing")?;
    assert_eq!(notice.category, ServerMessageCategory::Global);
    assert_eq!(
        json!(broadcast.params["text"]),
        match notice.message {
            ServerMessage::Warning(text) => json!(text),
            _ => Value::Null,
        }
    );
    completed(call(signed).await?)?;
    assert_eq!(owner.take_for_test(session, 1), None);
    assert_eq!(h.count("admin_node_receipts").await?, 2);
    let ledger: Vec<String> = sqlx::query_scalar(
        "SELECT operation FROM admin_command_ledger WHERE operation IN ('player.message','world.broadcast')
         ORDER BY operation",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(ledger, ["player.message", "world.broadcast"]);

    sqlx::query("UPDATE game_durability_reconnect_sessions SET security_revoked=true WHERE game_session_id=$1::text::uuid")
        .bind(uuid_text(&id(SESSION)))
        .execute(&h.pool)
        .await?;
    assert_eq!(code(send(&message, 78).await?), Some(E::AdmTargetNotFound));
    runtime.lock().await.retire_owner_cycle();
    assert_eq!(
        code(send(&broadcast, 79).await?),
        Some(E::AdmTargetUnavailable)
    );
    Ok(())
}
