use crate::bestiary_postgres_harness::{
    CHANNEL, Harness, TestResult, WORLD, configured_admin, debug, id, register, runtime, scope,
};
use crate::durability::runtime_scope_assignment::{
    AssignmentCommand, AssignmentOutcome, AssignmentRequest, ControlActor, OperationKey,
};
use crate::node::{
    offline_admin::{Committed, Failure, Refusal, WorldAction, WorldRequest, submit_on},
    uuid_text,
};
use oteryn_admin_contracts::{NodeResult, WorldState};
use sqlx::{Connection, PgConnection};
use std::time::{SystemTime, UNIX_EPOCH};

#[test]
fn offline_world_postgres_fences_live_holder_and_reconciles_audited_receipt() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime()
                .map_err(debug)?
                .block_on(async {
                    let h = Harness::create_with_admission_seed(
                        admin.clone(),
                        "offline_world",
                        false,
                        false,
                    )
                    .await?;
                    let suffix = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
                    let login = format!("offline_world_{suffix}");
                    let result = exercise(&h, &login).await;
                    h.cleanup().await?;
                    let mut admin = PgConnection::connect(&admin).await?;
                    sqlx::query(sqlx::AssertSqlSafe(format!("DROP ROLE IF EXISTS {login}")))
                        .execute(&mut admin)
                        .await?;
                    result?;
                    eprintln!("OFFLINE_WORLD_ADMIN PG EXECUTED");
                    Ok::<(), Box<dyn std::error::Error>>(())
                })
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "offline world PostgreSQL worker failed")??;
    Ok(())
}

async fn exercise(h: &Harness, login: &str) -> TestResult {
    let options = h.pool.connect_options();
    let database = options.get_database().ok_or("test database name")?;
    let password = format!("{login}_test");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "CREATE ROLE {login} LOGIN PASSWORD '{password}'"
    )))
    .execute(&h.pool)
    .await?;
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "GRANT CONNECT ON DATABASE {database} TO {login}"
    )))
    .execute(&h.pool)
    .await?;
    let (_, address) = h
        .database
        .url
        .split_once('@')
        .ok_or("test database address")?;
    let mut connection =
        PgConnection::connect(&format!("postgresql://{login}:{password}@{address}")).await?;

    let world = uuid_text(&id(WORLD));
    let absent_revision = "0";
    let request = |seed, action| WorldRequest {
        version: 1,
        operation_id: uuid_text(&id(seed)),
        world_id: world.clone(),
        operator: login.into(),
        reason: "emergency maintenance test".into(),
        action,
    };
    let set = request(
        80,
        WorldAction::Maintenance {
            enabled: true,
            expected_revision: absent_revision.into(),
        },
    );
    assert!(matches!(
        submit_on(&mut connection, &set).await,
        Err(Failure::NotIssued(Refusal::Forbidden))
    ));
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "GRANT oteryn_game_offline_admin TO {login}"
    )))
    .execute(&h.pool)
    .await?;
    let Err(error) = sqlx::query("UPDATE admin_world_admission SET state=DEFAULT WHERE false")
        .execute(&mut connection)
        .await
    else {
        return Err("the offline login must write World state through the procedure".into());
    };
    assert_eq!(
        error.as_database_error().and_then(|error| error.code()).as_deref(),
        Some("42501")
    );
    let Err(error) = sqlx::query("SELECT game_admin_offline_maintenance($1)")
        .bind(oteryn_admin_contracts::canonical(&set).map_err(debug)?)
        .execute(&mut connection)
        .await
    else {
        return Err("calling the procedure directly must still respect World custody".into());
    };
    assert_eq!(
        error.as_database_error().and_then(|error| error.code()).as_deref(),
        Some("OA004")
    );

    let mut wrong_actor = set.clone();
    wrong_actor.operator = "different-control-login".into();
    assert!(matches!(
        submit_on(&mut connection, &wrong_actor).await,
        Err(Failure::NotIssued(Refusal::Forbidden))
    ));
    let status = request(81, WorldAction::Status);
    assert!(matches!(
        submit_on(&mut connection, &status).await,
        Err(Failure::NotIssued(Refusal::HeldWorld))
    ));
    let mut wrong_world = set.clone();
    wrong_world.world_id = uuid_text(&id(CHANNEL));
    assert!(matches!(
        submit_on(&mut connection, &wrong_world).await,
        Err(Failure::NotIssued(Refusal::UnknownWorld))
    ));
    assert!(matches!(
        submit_on(&mut connection, &set).await,
        Err(Failure::NotIssued(Refusal::HeldWorld))
    ));
    assert_eq!(h.count("admin_world_admission").await?, 0);
    assert_eq!(h.count("admin_command_ledger").await?, 0);

    h.root
        .revoke_node_registration(h.node.fact())
        .await
        .map_err(debug)?;

    // Register the successor before the snapshot. Changing the assignment
    // afterward leaves the registration high-water unchanged.
    let next = register(&h.root, 2).await?;
    let scope = scope()?;
    let predecessor = h.root.read_runtime_scope_predecessor(scope).await
        .map_err(debug)?.ok_or("existing World assignment")?;
    let mut stale = connection.begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ").await?;
    sqlx::query("SELECT pg_current_snapshot()").execute(&mut *stale).await?;
    let assignment = h.writer.submit(&AssignmentRequest {
        operation_key: OperationKey::from_bytes([8; 32]),
        actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
        command: AssignmentCommand::Replace { scope, predecessor, target: next.fact() },
    }).await.map_err(debug)?;
    let AssignmentOutcome::Committed(assignment) = assignment else {
        return Err(format!("test assignment did not commit: {assignment:?}").into());
    };
    assert_eq!(assignment.assignment.ownership_generation, 2);
    let result = sqlx::query("SELECT game_admin_offline_maintenance($1)")
        .bind(oteryn_admin_contracts::canonical(&set).map_err(debug)?)
        .execute(&mut *stale).await;
    stale.rollback().await?;
    let error = result.err().ok_or("stale snapshot admitted offline maintenance")?;
    assert_eq!(error.as_database_error().and_then(|error| error.code()).as_deref(), Some("25001"));
    assert_eq!(h.count("admin_world_admission").await?, 0);
    assert_eq!(h.count("admin_command_ledger").await?, 0);
    assert_eq!(h.count("admin_node_receipts").await?, 0);
    let clear = request(82, WorldAction::Maintenance {
        enabled: false, expected_revision: absent_revision.into(),
    });
    for (statement, request) in [
        ("SELECT game_admin_offline_status($1)", &status),
        ("SELECT game_admin_offline_maintenance($1)", &clear),
    ] {
        let mut tx = connection.begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ").await?;
        let result = sqlx::query(sqlx::AssertSqlSafe(statement))
            .bind(oteryn_admin_contracts::canonical(request).map_err(debug)?)
            .execute(&mut *tx).await;
        tx.rollback().await?;
        let error = result.err().ok_or("offline World procedure accepted repeatable read")?;
        assert_eq!(error.as_database_error().and_then(|error| error.code()).as_deref(), Some("25001"));
    }

    sqlx::query("SET default_transaction_isolation = 'repeatable read'")
        .execute(&mut connection).await?;
    // The CLI still sees the real holder even when the login defaults to
    // repeatable read. Once custody ends, the existing CLI checks succeed.
    assert!(matches!(submit_on(&mut connection, &set).await,
        Err(Failure::NotIssued(Refusal::HeldWorld))));
    h.root.revoke_node_registration(next.fact()).await.map_err(debug)?;
    let mut blocking = h.pool.begin().await?;
    sqlx::query("LOCK TABLE game_runtime_scope_assignments IN ROW EXCLUSIVE MODE")
        .execute(&mut *blocking)
        .await?;
    assert!(matches!(
        submit_on(&mut connection, &set).await,
        Err(Failure::NotIssued(Refusal::Busy))
    ));
    blocking.rollback().await?;

    let Committed::Status(report) = submit_on(&mut connection, &status).await.map_err(debug)?
    else {
        return Err("expected a report".into());
    };
    assert_eq!(report.state, WorldState::Open);
    assert!(report.revision.is_none());
    assert!(report.observed_at.ends_with('Z'));
    assert_eq!(h.count("admin_world_admission").await?, 0);
    assert_eq!(h.count("admin_node_receipts").await?, 0);

    // Drop the caller's first result and reconcile by the same operation id.
    submit_on(&mut connection, &set).await.map_err(debug)?;
    let Committed::Maintenance(receipt) = submit_on(&mut connection, &set).await.map_err(debug)?
    else {
        return Err("expected the retained node receipt".into());
    };
    let NodeResult::WorldStateSet(result) = receipt.result else {
        return Err("expected world state result".into());
    };
    assert_eq!(receipt.operation_id, set.operation_id);
    assert_eq!(result.previous_state, WorldState::Open);
    assert_eq!(result.state, WorldState::Maintenance);
    assert_eq!(result.sessions_kicked, 0);
    let mut changed = set.clone();
    changed.reason.push_str(" changed");
    assert!(matches!(
        submit_on(&mut connection, &changed).await,
        Err(Failure::NotIssued(Refusal::OperationConflict))
    ));
    assert_eq!(h.count("admin_node_receipts").await?, 1);
    assert_eq!(h.count("admin_command_ledger").await?, 2);
    let audit: (String, Vec<u8>) = sqlx::query_as(
        "SELECT admin_id,canonical_request FROM admin_command_ledger WHERE ledger_id=$1::text::uuid",
    )
    .bind(&receipt.ledger_id)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(audit.0, login);
    assert_eq!(serde_json::from_slice::<WorldRequest>(&audit.1)?, set);
    assert!(
        matches!(submit_on(&mut connection, &status).await.map_err(debug)?,
        Committed::Status(report) if report.state == WorldState::Open && report.revision.is_none())
    );
    let mut clear = request(
        82,
        WorldAction::Maintenance {
            enabled: false,
            expected_revision: absent_revision.into(),
        },
    );
    assert!(matches!(
        submit_on(&mut connection, &clear).await,
        Err(Failure::NotIssued(Refusal::RevisionChanged))
    ));
    clear.action = WorldAction::Maintenance {
        enabled: false,
        expected_revision: set.operation_id,
    };
    assert!(
        matches!(submit_on(&mut connection, &clear).await.map_err(debug)?,
        Committed::Maintenance(receipt) if matches!(&receipt.result, NodeResult::WorldStateSet(result)
            if result.previous_state == WorldState::Maintenance && result.state == WorldState::Open))
    );
    assert_eq!(h.count("admin_command_ledger").await?, 3);
    Ok(())
}
