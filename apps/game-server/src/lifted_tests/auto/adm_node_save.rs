use super::adm_raid_node::{AGENT, NOW, completed, delivery, register};
use crate::bestiary_postgres_harness::{self as fixture, Harness, SESSION, TestResult, id};
use crate::gameplay_transport::gameplay_drain::ChannelSaves;
use crate::node::{dispatch_save_fixture, uuid_text};
use oteryn_admin_contracts::{
    ErrorCode as E, NodeAdminReply as Reply, NodeResult, Request, SaveReceipt,
};
use serde_json::{Value, json};

#[test]
fn a_signed_save_of_a_drained_world_issues_one_host_drain_receipt() -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let run = || -> TestResult {
                fixture::runtime()?.block_on(async {
                    let h = Harness::create(admin, "adm_node_save", false).await?;
                    let result = exercise(&h).await;
                    h.cleanup().await?;
                    result
                })
            };
            run().map_err(fixture::debug)
        })?
        .join()
        .map_err(|_| "node save PostgreSQL thread failed")??;
    Ok(())
}

fn code(reply: Reply) -> Option<E> {
    match reply {
        Reply::NotIssued { code } => Some(code),
        _ => None,
    }
}

fn saved(reply: Reply) -> TestResult<SaveReceipt> {
    match completed(reply)?.result {
        NodeResult::WorldSaveNow(receipt) => Ok(receipt),
        other => Err(format!("expected a save receipt, got {other:?}").into()),
    }
}

async fn template(h: &Harness, vector: &str) -> TestResult<Request> {
    let vector: Value = serde_json::from_str(vector)?;
    let mut request: Request = serde_json::from_value(vector["request"].clone())?;
    request.issued_at = sqlx::query_scalar(NOW).fetch_one(&h.pool).await?;
    request.expires_at = sqlx::query_scalar(
        "SELECT to_char((clock_timestamp()+interval '5 minutes') AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"')",
    )
    .fetch_one(&h.pool)
    .await?;
    request.target.world_id = Some(uuid_text(fixture::scope()?.world_id().as_bytes()));
    request.target.node_id = Some(uuid_text(h.node.fact().node_id().as_bytes()));
    Ok(request)
}

async fn exercise(h: &Harness) -> TestResult {
    let save = template(
        h,
        include_str!("../../../../../docs/contracts/admin-control/v1/vectors/phase-2/world.save_now-valid.json"),
    )
    .await?;
    let drain = template(
        h,
        include_str!(
            "../../../../../docs/contracts/admin-control/v1/vectors/phase-2/node.drain-valid.json"
        ),
    )
    .await?;
    let ready: bool = sqlx::query_scalar("SELECT game_admin_set_effect_owner($1,$2,1)")
        .bind(format!(
            "world/{}",
            uuid_text(fixture::scope()?.world_id().as_bytes())
        ))
        .bind(AGENT)
        .fetch_one(&h.pool)
        .await?;
    assert!(ready);
    let off = ChannelSaves::off_for_test();
    let send = async |request: &Request, saves: &ChannelSaves, tag| {
        let delivery = delivery(request, tag)?;
        register(h, &delivery).await?;
        dispatch_save_fixture(h, saves, delivery).await
    };

    // Without a registered attempt and a grant of the Game authority nothing is told.
    assert_eq!(
        code(dispatch_save_fixture(h, &off, delivery(&save, 70)?).await?),
        Some(E::AdmForbidden)
    );
    // Neither does a registered attempt without that grant, and none of the two starts a save.
    // Attempts are registered only once the authority is there, so it starts with no grant.
    let ready: bool = sqlx::query_scalar("SELECT game_admin_replace_effect_authority('test',1,$1)")
        .bind(json!([]))
        .fetch_one(&h.pool)
        .await?;
    assert!(ready);
    assert_eq!(code(send(&save, &off, 78).await?), Some(E::AdmForbidden));
    assert_eq!(off.asked_for_test(), 0);
    let grant = |request: &Request, permission: &str| {
        json!({"admin_id":request.actor.admin_id,"operation":request.operation,"version":1,
               "permission":permission,"target":request.target})
    };
    let ready: bool = sqlx::query_scalar("SELECT game_admin_replace_effect_authority('test',2,$1)")
        .bind(json!([
            grant(&save, "game.world.ops"),
            grant(&drain, "game.node.ops")
        ]))
        .fetch_one(&h.pool)
        .await?;
    assert!(ready);

    // A Channel that is not loaded has nothing that could answer for its players.
    let closed = ChannelSaves::default();
    assert_eq!(
        code(send(&save, &closed, 71).await?),
        Some(E::AdmTargetUnavailable)
    );
    let mut dry = save.clone();
    dry.dry_run = true;
    assert_eq!(
        code(send(&dry, &off, 72).await?),
        Some(E::AdmPreconditionFailed)
    );
    assert_eq!(off.asked_for_test(), 0);
    // Without the background save the position of a player in the game is not durable.
    assert_eq!(
        code(send(&save, &off, 73).await?),
        Some(E::AdmTargetUnavailable)
    );
    assert_eq!(h.count("admin_node_receipts").await?, 0);

    sqlx::query(
        "UPDATE game_durability_reconnect_sessions SET session_state=3,current_transport_ref=NULL
         WHERE game_session_id=$1::text::uuid",
    )
    .bind(uuid_text(&id(SESSION)))
    .execute(&h.pool)
    .await?;
    let open = saved(send(&save, &off, 74).await?)?;
    assert_eq!(open.drain_receipt, None);
    assert_eq!(h.count("admin_host_drain_receipts").await?, 0);

    let NodeResult::NodeDrain(sealed) = completed(send(&drain, &off, 75).await?)?.result else {
        return Err("expected a drain result".into());
    };
    assert!(sealed.admission_closed && sealed.gameplay_sealed);

    let command = delivery(&save, 76)?;
    register(h, &command).await?;
    let first = saved(dispatch_save_fixture(h, &off, command.clone()).await?)?;
    let saves = off.asked_for_test();
    let digest = first.drain_receipt.clone().ok_or("drain receipt missing")?;
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT receipt_digest,saved_revision::text,save_operation_id::text
         FROM admin_host_drain_receipts",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        rows,
        [(
            digest.clone(),
            first.save_receipt_id.clone(),
            command.request.admin_operation_id.clone()
        )]
    );

    // The same command gets its stored answer without another save, and a later save tells the receipt of this closing.
    let again = saved(dispatch_save_fixture(h, &off, command).await?)?;
    assert_eq!(again.save_receipt_id, first.save_receipt_id);
    assert_eq!(off.asked_for_test(), saves);
    assert_eq!(again.drain_receipt, Some(digest.clone()));
    let later = saved(send(&save, &off, 77).await?)?;
    assert_ne!(later.save_receipt_id, first.save_receipt_id);
    assert_eq!(later.drain_receipt, Some(digest));
    assert_eq!(h.count("admin_host_drain_receipts").await?, 1);

    // The receipt belongs to an earlier assignment of the Channel. Its drain is used up, so a save
    // still succeeds and has no receipt to give until the World is drained again.
    sqlx::query("UPDATE admin_host_drain_receipts SET ownership_generation=ownership_generation+1")
        .execute(&h.pool)
        .await?;
    let moved = saved(send(&save, &off, 79).await?)?;
    assert_eq!(moved.drain_receipt, None);
    assert_eq!(h.count("admin_host_drain_receipts").await?, 1);
    Ok(())
}
