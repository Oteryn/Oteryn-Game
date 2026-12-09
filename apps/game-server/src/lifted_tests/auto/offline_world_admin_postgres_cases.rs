use super::offline_world_executor_postgres_cases::{begin_sql_fixture, bind_actor};
use crate::bestiary_postgres_harness::{
    CHANNEL, CHARACTER, Harness, SESSION, TestResult, WORLD, configured_admin, debug, id, register, runtime, scope,
};
use crate::durability::runtime_scope_assignment::{
    AssignmentCommand, AssignmentOutcome, AssignmentRequest, ControlActor, OperationKey,
};
use crate::node::{
    offline_admin::{
        Committed, Failure, LogoutRequest, Refusal, RelocateRequest, SanctionProfile,
        SanctionRequest, WorldAction, WorldRequest, submit_on,
    },
    uuid_text,
};
use oteryn_admin_contracts::{NodeResult, WorldState};
use sqlx::{Connection, PgConnection};
use std::time::{SystemTime, UNIX_EPOCH};

const INTERNAL_FENCES: [&str; 3] = [
    "game_admin_offline_lock_world(uuid)",
    "game_admin_offline_lock_character(uuid,uuid,numeric,numeric)",
    "game_admin_offline_recovery_fence()",
];

#[test]
fn offline_sql_boundary_keeps_fences_out_of_grant_inventory() -> TestResult {
    let migration = include_str!("../../../migrations/3673_offline_world_admin.sql");
    let (_, grants) = migration
        .split_once("CREATE TEMP TABLE offline_admin_grants")
        .ok_or("offline login grant inventory")?;
    let directly_executable: Vec<_> = INTERNAL_FENCES
        .into_iter()
        .filter(|fence| grants.contains(&format!("'{fence}'")))
        .collect();
    assert_eq!(directly_executable, Vec::<&str>::new());
    Ok(())
}

#[test]
fn offline_sql_boundary_reuses_death_item_completion_for_release() {
    let migration = include_str!("../../../migrations/3673_offline_world_admin.sql");
    assert!(
        migration.contains("public.game_player_death_items_complete(p.death_occurrence_id)"),
        "offline release must check the native completion predicate for drops and amulet burns"
    );
}

#[test]
fn offline_world_postgres_fences_live_holder_and_reconciles_audited_receipt() -> TestResult {
    run(false)
}

#[test]
fn offline_postgres_refuses_production_without_state_or_evidence() -> TestResult {
    run(true)
}

fn run(production: bool) -> TestResult {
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
                    let result = exercise(&h, &login, production).await;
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

async fn exercise(h: &Harness, login: &str, production: bool) -> TestResult {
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

    let deployment = label_deployment(h, if production { "production" } else { "staging" }).await?;
    let actor = format!("legacy_{login}");
    let world = uuid_text(&id(WORLD));
    let absent_revision = "0";
    let request = |seed, action| WorldRequest {
        version: 1,
        operation_id: uuid_text(&id(seed)),
        world_id: world.clone(),
        deployment: deployment.clone(),
        operator: actor.clone(),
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
        "GRANT oteryn_game_offline_executor TO {login}"
    )))
    .execute(&h.pool)
    .await?;
    if production {
        return production_refusals(h, &mut connection, &set).await;
    }
    let Err(error) = sqlx::query("UPDATE admin_world_admission SET state=DEFAULT WHERE false")
        .execute(&mut connection)
        .await
    else {
        return Err("the offline login must write World state through the procedure".into());
    };
    assert_eq!(
        error
            .as_database_error()
            .and_then(|error| error.code())
            .as_deref(),
        Some("42501")
    );
    bind_actor(h, login, &deployment, &actor).await?;
    let mut tx = begin_sql_fixture(&mut connection).await?;
    let direct = sqlx::query("SELECT game_admin_offline_maintenance($1)")
        .bind(oteryn_admin_contracts::canonical(&set).map_err(debug)?)
        .execute(&mut *tx)
        .await;
    tx.rollback().await?;
    let Err(error) = direct else {
        return Err("calling the procedure directly must still respect World custody".into());
    };
    assert_eq!(
        error
            .as_database_error()
            .and_then(|error| error.code())
            .as_deref(),
        Some("OA004")
    );

    let mut foreign = set.clone();
    foreign.deployment = format!("staging:{}", id_text(92));
    assert!(matches!(
        submit_on(&mut connection, &foreign).await,
        Err(Failure::NotIssued(Refusal::Forbidden))
    ));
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
    assert_eq!(audit.0, actor);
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

    label_deployment(h, "production").await?;
    assert!(matches!(
        submit_on(&mut connection, &status).await,
        Err(Failure::NotIssued(Refusal::Forbidden))
    ));
    assert_eq!(h.count("admin_command_ledger").await?, 3);
    Ok(())
}

pub(super) async fn label_deployment(h: &Harness, environment: &str) -> TestResult<String> {
    let options = h.pool.connect_options();
    let database = options.get_database().ok_or("test database name")?;
    let deployment = format!("{environment}:{}", id_text(91));
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "ALTER DATABASE {database} SET oteryn.offline_deployment = '{deployment}'",
    )))
    .execute(&h.pool)
    .await?;
    Ok(deployment)
}

async fn production_refusals(
    h: &Harness,
    connection: &mut PgConnection,
    set: &WorldRequest,
) -> TestResult {
    h.root
        .revoke_node_registration(h.node.fact())
        .await
        .map_err(debug)?;

    let directly_executable: Vec<String> = sqlx::query_scalar(
        "SELECT fence FROM unnest($1::text[]) AS fences(fence)
         WHERE has_function_privilege(session_user, fence, 'EXECUTE')",
    )
    .bind(INTERNAL_FENCES.as_slice())
    .fetch_all(&mut *connection)
    .await?;
    assert_eq!(directly_executable, Vec::<String>::new());

    // The original wire request was sufficient to write maintenance on this
    // unheld World. An unbound request must now also be refused.
    let mut legacy = serde_json::to_value(set)?;
    legacy
        .as_object_mut()
        .ok_or("request object")?
        .remove("deployment");
    assert_sql_refused(
        connection,
        "SELECT game_admin_offline_maintenance($1)",
        &oteryn_admin_contracts::canonical(&legacy).map_err(debug)?,
    )
    .await?;

    for sql in [
        "SELECT game_admin_offline_prepare_logout($1)",
        "SELECT game_admin_offline_prepare_relocation($1)",
    ] {
        assert_sql_refused(
            connection,
            sql,
            &oteryn_admin_contracts::canonical(set).map_err(debug)?,
        )
        .await?;
    }

    let mut actions = vec![
        WorldAction::Status,
        set.action.clone(),
        WorldAction::Maintenance {
            enabled: false,
            expected_revision: "0".into(),
        },
        WorldAction::Relocate {
            request: RelocateRequest {
                character: id_text(CHARACTER),
                channel: id_text(CHANNEL),
                character_revision: 1,
                lease_generation: 1,
                write_sequence: 1,
                node_config: "/etc/oteryn/node.toml".into(),
                bundle_digest: "ab".repeat(32),
                recovery_event: "ab".repeat(16),
            },
        },
    ];
    for require_kick in [false, true] {
        actions.push(WorldAction::Logout {
            request: LogoutRequest {
                character: id_text(CHARACTER),
                session: id_text(SESSION),
                generation: 1,
                require_kick,
            },
        });
    }
    for (profile, mute) in [
        (SanctionProfile::BanCharacter, false),
        (SanctionProfile::Mute, true),
    ] {
        for revoke in [false, true] {
            actions.push(WorldAction::Sanction {
                decision: SanctionRequest {
                    profile,
                    account: mute.then(|| id_text(40)),
                    character: Some(id_text(CHARACTER)),
                    stream: id_text(93),
                    revision: if revoke { 2 } else { 1 },
                    prior: revoke.then_some(1),
                    start: (!revoke).then_some(1),
                    end: (mute && !revoke).then_some(2),
                    mute_policy: mute.then_some(1),
                    mute_reason_code: mute.then_some(1),
                },
            });
        }
    }
    for action in actions {
        let sql = match action {
            WorldAction::Status => "SELECT game_admin_offline_status($1)",
            WorldAction::Maintenance { .. } => "SELECT game_admin_offline_maintenance($1)",
            WorldAction::Relocate { .. } => {
                "SELECT game_admin_offline_relocate(NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,$1)"
            }
            WorldAction::Logout { .. } => "SELECT game_admin_offline_terminal($1,0,'')",
            WorldAction::Sanction { .. } => "SELECT game_admin_offline_sanction($1,NULL)",
        };
        let request = WorldRequest {
            action,
            ..set.clone()
        };
        assert!(request.is_valid(), "{request:?}");
        assert_sql_refused(
            connection,
            sql,
            &oteryn_admin_contracts::canonical(&request).map_err(debug)?,
        )
        .await?;
        assert!(
            matches!(
                submit_on(connection, &request).await,
                Err(Failure::NotIssued(Refusal::Forbidden))
            ),
            "{request:?}"
        );
    }

    let mut foreign = set.clone();
    foreign.deployment = format!("staging:{}", id_text(91));
    sqlx::query("SELECT set_config('oteryn.offline_deployment',$1,false)")
        .bind(&foreign.deployment)
        .execute(&mut *connection)
        .await?;
    assert_sql_refused(
        connection,
        "SELECT game_admin_offline_maintenance($1)",
        &oteryn_admin_contracts::canonical(&foreign).map_err(debug)?,
    )
    .await?;

    for table in [
        "admin_world_admission",
        "admin_command_claims",
        "admin_command_ledger",
        "admin_node_receipts",
    ] {
        assert_eq!(h.count(table).await?, 0, "{table}");
    }
    eprintln!("OFFLINE_PRODUCTION_GATE PG EXECUTED");
    Ok(())
}

async fn assert_sql_refused(
    connection: &mut PgConnection,
    sql: &'static str,
    bytes: &[u8],
) -> TestResult {
    let mut tx = connection.begin().await?;
    let outcome = sqlx::query(sql).bind(bytes).execute(&mut *tx).await;
    tx.rollback().await?;
    let code = outcome
        .as_ref()
        .err()
        .and_then(sqlx::Error::as_database_error)
        .and_then(|error| error.code());
    if code.as_deref() != Some("42501") {
        return Err(format!("{sql} must refuse production with 42501, got {code:?}").into());
    }
    Ok(())
}

fn id_text(seed: u8) -> String {
    uuid_text(&id(seed))
}
