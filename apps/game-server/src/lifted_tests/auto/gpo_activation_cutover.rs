use crate::bestiary_postgres_harness::{
    CHANNEL, CHARACTER, Harness, SESSION, TestResult, WORLD, configured_admin, debug, id, runtime,
};
use crate::node::{
    offline_admin::{
        Committed, Failure, LogoutRequest, Refusal, RelocateRequest, SanctionProfile,
        SanctionRequest, WorldAction, WorldRequest, submit_on,
    },
    uuid_text,
};
use oteryn_admin_contracts::canonical;
use sha2::{Digest, Sha256};
use sqlx::{Connection, PgConnection};
use std::time::{SystemTime, UNIX_EPOCH};

#[test]
fn postgres_offline_writers_reserve_before_world_lock() -> TestResult {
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
                        "offline_identity",
                        false,
                        false,
                    )
                    .await?;
                    let suffix = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
                    let login = format!("offline_identity_{suffix}");
                    let result = exercise(&h, &login).await;
                    h.cleanup().await?;
                    sqlx::query(sqlx::AssertSqlSafe(format!("DROP ROLE IF EXISTS {login}")))
                        .execute(&mut PgConnection::connect(&admin).await?)
                        .await?;
                    result?;
                    eprintln!("OFFLINE_IDENTITY PG EXECUTED");
                    Ok::<(), Box<dyn std::error::Error>>(())
                })
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "offline identity PostgreSQL worker failed")??;
    Ok(())
}

async fn exercise(h: &Harness, login: &str) -> TestResult {
    let password = format!("{login}_test");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "CREATE ROLE {login} LOGIN PASSWORD '{password}' IN ROLE oteryn_game_offline_admin"
    )))
    .execute(&h.pool)
    .await?;
    let options = h.pool.connect_options();
    let database = options.get_database().ok_or("test database name")?;
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "GRANT CONNECT ON DATABASE {database} TO {login}"
    )))
    .execute(&h.pool)
    .await?;
    let mut cli =
        PgConnection::connect_with(&(*options).clone().username(login).password(&password)).await?;
    let set = WorldRequest {
        version: 1,
        operation_id: uuid_text(&id(80)),
        world_id: uuid_text(&id(WORLD)),
        operator: login.into(),
        reason: "offline identity qualification".into(),
        action: WorldAction::Maintenance {
            enabled: true,
            expected_revision: "0".into(),
        },
    };

    // A committed binding must win over World contention for every writer.
    // The winner has no ledger to recover yet.
    let hash = Sha256::digest(canonical(&set).map_err(debug)?);
    let reserved: String = sqlx::query_scalar(
        "SELECT admin_identity_reserve($1::text::uuid, $1::text::uuid, 'world.state.set', 1, $2, $2)",
    )
    .bind(&set.operation_id)
    .bind(hash.as_slice())
    .fetch_one(&mut cli)
    .await?;
    assert_eq!(reserved, "reserved");

    let mut world_lock = h.pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(format!("admin-world:{}", set.world_id))
        .execute(&mut *world_lock)
        .await?;
    let mut request = set.clone();
    request.operator = "another-login".into();
    let refused = submit_on(&mut cli, &request).await;
    if !matches!(refused, Err(Failure::NotIssued(Refusal::Forbidden))) {
        return Err(
            format!("wrong login should fail before locking the World: {refused:?}").into(),
        );
    }
    request.operator.clone_from(&set.operator);
    request.reason.push_str(" changed");
    for action in writer_actions(&set) {
        request.action = action;
        let refused = submit_on(&mut cli, &request).await;
        if !matches!(refused, Err(Failure::NotIssued(Refusal::OperationConflict))) {
            return Err(format!(
                "expected identity conflict for {:?} with World held, got {refused:?}",
                request.action
            )
            .into());
        }
    }
    let mut clear = set.clone();
    clear.operation_id = uuid_text(&id(81));
    clear.action = WorldAction::Maintenance {
        enabled: false,
        expected_revision: set.operation_id.clone(),
    };
    assert!(matches!(
        submit_on(&mut cli, &clear).await,
        Err(Failure::NotIssued(Refusal::Busy))
    ));
    world_lock.rollback().await?;
    assert_eq!(h.count("admin_identity_registry").await?, 1);
    assert_eq!(h.count("admin_command_ledger").await?, 0);

    h.root
        .revoke_node_registration(h.node.fact())
        .await
        .map_err(debug)?;
    let Committed::Maintenance(first) = submit_on(&mut cli, &set).await.map_err(debug)? else {
        return Err("expected maintenance receipt".into());
    };
    // Recover the old receipt over a fresh login after the state has changed.
    submit_on(&mut cli, &clear).await.map_err(debug)?;
    cli.close().await?;
    let mut cli =
        PgConnection::connect_with(&(*options).clone().username(login).password(&password)).await?;
    let Committed::Maintenance(recovered) = submit_on(&mut cli, &set).await.map_err(debug)? else {
        return Err("expected retained maintenance receipt".into());
    };
    assert_eq!(
        canonical(&first).map_err(debug)?,
        canonical(&recovered).map_err(debug)?
    );
    assert_eq!(h.count("admin_command_ledger").await?, 2);

    // A surviving ledger alone cannot qualify a receipt. Simulate a row
    // the legacy import could not corroborate, leaving the original audit intact.
    sqlx::query("DELETE FROM admin_identity_registry WHERE id = $1::text::uuid")
        .bind(&set.operation_id)
        .execute(&h.pool)
        .await?;
    assert!(matches!(
        submit_on(&mut cli, &set).await,
        Err(Failure::NotIssued(Refusal::OperationConflict))
    ));
    assert_eq!(h.count("admin_identity_registry").await?, 1);
    assert_eq!(h.count("admin_command_ledger").await?, 2);
    Ok(())
}

fn writer_actions(set: &WorldRequest) -> [WorldAction; 9] {
    let character = uuid_text(&id(CHARACTER));
    let logout = LogoutRequest {
        character: character.clone(),
        session: uuid_text(&id(SESSION)),
        generation: 1,
        require_kick: true,
    };
    let ban = SanctionRequest {
        profile: SanctionProfile::BanCharacter,
        account: None,
        character: Some(character.clone()),
        stream: uuid_text(&id(90)),
        revision: 1,
        prior: None,
        start: Some(1),
        end: None,
        mute_policy: None,
        mute_reason_code: None,
    };
    let mute = SanctionRequest {
        profile: SanctionProfile::Mute,
        account: Some(uuid_text(&id(40))),
        stream: uuid_text(&id(91)),
        end: Some(2),
        mute_policy: Some(1),
        mute_reason_code: Some(1),
        ..ban.clone()
    };
    let revoke = |decision: &SanctionRequest| WorldAction::Sanction {
        decision: SanctionRequest {
            revision: 2,
            prior: Some(1),
            start: None,
            end: None,
            ..decision.clone()
        },
    };
    let unban = revoke(&ban);
    let unmute = revoke(&mute);
    [
        set.action.clone(),
        WorldAction::Maintenance {
            enabled: false,
            expected_revision: set.operation_id.clone(),
        },
        WorldAction::Logout {
            request: LogoutRequest {
                require_kick: false,
                ..logout.clone()
            },
        },
        WorldAction::Logout { request: logout },
        WorldAction::Relocate {
            request: RelocateRequest {
                character,
                channel: uuid_text(&id(CHANNEL)),
                character_revision: 1,
                lease_generation: 1,
                write_sequence: 1,
                bundle_digest: "06".repeat(32),
                node_config: "/etc/game-node.toml".into(),
                recovery_event: "07".repeat(16),
            },
        },
        WorldAction::Sanction { decision: ban },
        unban,
        WorldAction::Sanction { decision: mute },
        unmute,
    ]
}
