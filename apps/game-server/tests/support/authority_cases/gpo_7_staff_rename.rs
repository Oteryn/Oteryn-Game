use super::{TestResult, bestiary_postgres_harness as fixture, uuid};
use ed25519_dalek::SigningKey;
use fixture::{CHANNEL, CHARACTER, Harness, WORLD, debug, id};
use oteryn_admin_contracts::{
    ErrorCode as E, NodeAdminReply as Reply, NodeAdminRequest, NodeReceipt, NodeResult, Request,
    sign,
};
use production_server::node::StaffRenameRoute;
use serde_json::json;

const PREVIEW: &str = include_str!(
    "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-7/preview.request.json"
);

#[test]
fn gpo_7_staff_rename_commits_once_with_projection_and_rolls_back_without_receipt() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    fixture_case(admin, false)
}

#[test]
fn gpo_7_staff_rename_refuses_the_current_session_generation() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    fixture_case(admin, true)
}

fn fixture_case(admin: String, in_session: bool) -> TestResult {
    std::thread::Builder::new()
        .name(format!("staff-rename-session-{in_session}"))
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(debug)?
                .block_on(async {
                    tokio::time::timeout(
                        std::time::Duration::from_secs(180),
                        fixture_scenario(admin, in_session),
                    )
                    .await
                    .map_err(|_| "staff rename PostgreSQL fixture exceeded its deadline")?
                })
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "staff rename PostgreSQL thread panicked")?
        .map_err(Into::into)
}

async fn fixture_scenario(admin: String, in_session: bool) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, if in_session { "gposevenlive" } else { "gposeven" }, true, in_session).await?;
    let outcome = async {
        if !in_session {
            fixture::publish_readiness_for_scope(&h.pool, &h.root, &h.node, 1, fixture::scope()?).await?;
        }
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
        let route = StaffRenameRoute::new(
            &h.root, &authority, &h.node,
            crate::foundation::WorldId::decode(&id(WORLD)).map_err(debug)?,
            crate::foundation::ChannelId::decode(&id(CHANNEL)).map_err(debug)?,
            1,
        );
        let request = request(&h).await?;
        assert_refused(route_call(&h, &route, request.clone()).await?, E::AdmForbidden);
        install_grant(&h, &request).await?;
        if in_session {
            assert_refused(route_call(&h, &route, request).await?, E::CharCmdCharacterInSession);
            assert_eq!(h.root_revision().await?, "1");
            return Ok(());
        }
        println!("gpo_7 staff rename reached the GameNode PostgreSQL route");
        check_refusals(&h, &route, &request).await?;
        check_commit(&h, &route, request).await
    }.await;
    let cleanup = h.cleanup().await;
    outcome?;
    cleanup
}

async fn request(h: &Harness) -> TestResult<Request> {
    let mut request: Request = serde_json::from_str(PREVIEW)?;
    let (issued, expires): (String, String) = sqlx::query_as(
        r#"SELECT to_char(now() AT TIME ZONE 'UTC','YYYY-MM-DD"T"HH24:MI:SS"Z"'),
            to_char((now()+interval '4 minutes') AT TIME ZONE 'UTC','YYYY-MM-DD"T"HH24:MI:SS"Z"')"#,
    ).fetch_one(&h.pool).await?;
    request.issued_at = issued.clone();
    request.expires_at = expires;
    request.actor.step_up_at = Some(issued);
    request.target.world_id = Some(uuid(id(WORLD)));
    request.target.character_id = Some(uuid(id(CHARACTER)));
    request.target.account_ref = Some(uuid(id(40)));
    Ok(request)
}

async fn route_call(h: &Harness, route: &StaffRenameRoute, mut request: Request) -> TestResult<Reply> {
    request.signature = sign(&request, &SigningKey::from_bytes(&[7; 32])).map_err(debug)?;
    for _ in 0..6 {
        let _ = h.root.maintain_ready_once().await?;
        let reply = route.execute(&h.root, NodeAdminRequest {
            agent_id: "test-agent".into(),
            request: request.clone(),
        }).await;
        if !matches!(reply, Reply::NotIssued { code: E::AdmBusy }) {
            return Ok(reply);
        }
        tokio::task::yield_now().await;
    }
    Err("staff rename route remained busy after bounded retries".into())
}

async fn install_grant(h: &Harness, request: &Request) -> TestResult {
    sqlx::query(
        "INSERT INTO game_character_staff_rename_grants
         (signer_key_id,admin_id,world_id,public_key,not_before,not_after)
         VALUES ($1,$2,$3::uuid,$4,now()-interval '1 minute',now()+interval '10 minutes')",
    )
    .bind(&request.signer_key_id)
    .bind(&request.actor.admin_id)
    .bind(uuid(id(WORLD)))
    .bind(SigningKey::from_bytes(&[7; 32]).verifying_key().to_bytes().as_slice())
    .execute(&h.pool).await?;
    Ok(())
}

async fn check_refusals(h: &Harness, route: &StaffRenameRoute, request: &Request) -> TestResult {
    let mut wrong = request.clone();
    wrong.params["additional"] = json!(true);
    assert_refused(route_call(h, route, wrong).await?, E::AdmInvalidParams);

    let mut wrong = request.clone();
    wrong.params["requested_name"] = json!("No Digits 1");
    assert_refused(route_call(h, route, wrong).await?, E::CharCmdNameInvalid);

    // Naming policy revision 2: a blocked name and a reserved one.
    for name in ["Kurwa", "Gamemaster"] {
        let mut wrong = request.clone();
        wrong.params["requested_name"] = json!(name);
        assert_refused(route_call(h, route, wrong).await?, E::CharCmdNameInvalid);
    }
    let reserved: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_name_reservations
         WHERE name_key IN ('kurwa','gamemaster')",
    ).fetch_one(&h.pool).await?;
    assert_eq!(reserved, 0);

    let mut wrong = request.clone();
    wrong.params["requested_name"] = json!("FixtureHero");
    assert_refused(route_call(h, route, wrong).await?, E::CharCmdNameUnavailable);

    let mut wrong = request.clone();
    wrong.params["expected_character_revision"] = json!("2");
    assert_refused(route_call(h, route, wrong).await?, E::CharCmdStalePrecondition);

    let mut wrong = request.clone();
    wrong.params["namelock_ref"] = json!({"sanction_stream_id": uuid(id(18)), "decision_revision": "1"});
    assert_refused(route_call(h, route, wrong).await?, E::CharCmdStalePrecondition);

    let mut unscoped = request.clone();
    unscoped.actor.permission = "game.player.read".into();
    assert_refused(route_call(h, route, unscoped).await?, E::AdmForbidden);

    let mut unstamped = request.clone();
    unstamped.actor.step_up_at = None;
    assert_refused(route_call(h, route, unstamped).await?, E::AdmControlMissing);

    let mut wrong = request.clone();
    wrong.target.account_ref = Some(uuid(id(23)));
    assert_refused(route_call(h, route, wrong).await?, E::CharCmdOwnerMismatch);

    let mut wrong = request.clone();
    wrong.target.world_id = Some(uuid(id(CHANNEL)));
    assert_refused(route_call(h, route, wrong).await?, E::AdmTargetNotFound);

    let mut expired = request.clone();
    expired.issued_at = "2026-11-05T11:59:00Z".into();
    expired.expires_at = "2026-11-05T12:00:00Z".into();
    expired.actor.step_up_at = Some(expired.issued_at.clone());
    assert_refused(route_call(h, route, expired).await?, E::AdmExpired);
    Ok(())
}

async fn check_commit(h: &Harness, route: &StaffRenameRoute, mut request: Request) -> TestResult {
    let preview = completed(route_call(h, route, request.clone()).await?)?;
    let digest = preview.preview.ok_or("missing Game preview")?.digest;
    assert_eq!(h.root_revision().await?, "1");
    assert_eq!(h.count("game_character_service_changes").await?, 0);

    let mut execute = request.clone();
    execute.dry_run = false;
    execute.params["preview_digest"] = json!(digest);
    execute.request_id = uuid(id(171));
    execute.admin_operation_id = uuid(id(172));

    let mut changed = execute.clone();
    changed.params["evidence_ref"] = json!("other-evidence");
    assert_refused(route_call(h, route, changed).await?, E::AdmPreviewStale);

    sqlx::query("DELETE FROM game_character_staff_rename_grants").execute(&h.pool).await?;
    assert_refused(route_call(h, route, execute.clone()).await?, E::AdmForbidden);
    install_grant(h, &request).await?;
    assert_refused(route_call(h, route, execute.clone()).await?, E::AdmPreviewStale);
    request.request_id = uuid(id(173));
    request.admin_operation_id = uuid(id(174));
    let refreshed = completed(route_call(h, route, request.clone()).await?)?;
    execute.params["preview_digest"] = json!(refreshed.preview.ok_or("missing refreshed preview")?.digest);

    sqlx::raw_sql(
        "CREATE FUNCTION fixture_staff_receipt_write_fail() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN RAISE EXCEPTION 'staff receipt fixture refusal'; END $$;
         CREATE TRIGGER fixture_staff_receipt_write_fail BEFORE INSERT ON admin_node_receipts
         FOR EACH ROW EXECUTE FUNCTION fixture_staff_receipt_write_fail();",
    ).execute(&h.pool).await?;
    assert_refused(route_call(h, route, execute.clone()).await?, E::AdmTargetUnavailable);
    assert_eq!(h.root_revision().await?, "1");
    assert_eq!(h.count("game_character_service_changes").await?, 0);
    assert_eq!(h.count("admin_command_ledger").await?, 2);
    sqlx::query("DROP TRIGGER fixture_staff_receipt_write_fail ON admin_node_receipts")
        .execute(&h.pool).await?;

    let receipt = completed(route_call(h, route, execute.clone()).await?)?;
    let NodeResult::CharacterRenameStaff(ref result) = receipt.result else {
        return Err("unexpected operation result".into());
    };
    assert_eq!(result.previous_name, "Fixture Hero");
    assert_eq!(result.name, "Redwood Vale");
    assert_eq!(result.character_revision, "2");
    assert_eq!(h.root_revision().await?, "2");
    let audit: (String, String, String, String, String) = sqlx::query_as(
        "SELECT c.old_name,c.new_name,o.projection_epoch::text,o.projection_revision::text,l.ledger_id::text
         FROM game_character_service_changes c
         JOIN game_character_service_outbox o USING(character_id)
         JOIN admin_command_ledger l ON l.admin_operation_id=c.staff_operation_id
         WHERE c.staff_grant_revision IS NOT NULL",
    ).fetch_one(&h.pool).await?;
    assert_eq!(audit, (result.previous_name.clone(), result.name.clone(), result.projection_epoch.clone(),
                       result.projection_revision.clone(), receipt.ledger_id.clone()));
    assert_eq!(h.count("game_character_service_name_holds").await?, 1);

    let replay = completed(route_call(h, route, execute.clone()).await?)?;
    assert_eq!(serde_json::to_value(replay)?, serde_json::to_value(receipt)?);
    execute.params["requested_name"] = json!("Other Name");
    assert_refused(route_call(h, route, execute).await?, E::AdmIdempotencyConflict);
    assert_eq!(h.count("game_character_service_changes").await?, 1);
    assert_eq!(h.count("admin_node_receipts").await?, 3);

    request.request_id = uuid(id(175));
    request.admin_operation_id = uuid(id(176));
    request.params["expected_character_revision"] = json!("2");
    request.params["requested_name"] = json!("Fixture Hero");
    assert_refused(route_call(h, route, request).await?, E::CharCmdNameUnavailable);
    Ok(())
}

fn completed(reply: Reply) -> TestResult<Box<NodeReceipt>> {
    match reply {
        Reply::Completed { receipt } => Ok(receipt),
        other => Err(format!("expected durable staff rename receipt, got {other:?}").into()),
    }
}

fn assert_refused(reply: Reply, expected: E) {
    assert!(
        matches!(reply, Reply::NotIssued { code } if code == expected),
        "expected {expected:?}, got {reply:?}"
    );
}
