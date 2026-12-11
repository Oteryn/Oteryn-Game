//! Emergency control-login permissions, live refusal and real durable effects.
use super::offline_world_executor_postgres_cases::{begin_sql_fixture, bind_actor};
use super::offline_world_admin_postgres_cases::label_deployment;
use crate::bestiary_postgres_harness::{
    CHANNEL, CHARACTER, Harness, SESSION, TestResult, WORLD, configured_admin, debug, id, register,
    runtime,
};
use crate::durability::{
    admission_authority_guards::AdmissionGuardStore,
    character_last_position::LastPositionCell,
    fresh_admission::FreshAdmissionStore,
    platform_streams::enforcement_wire::{Code, StreamState},
    runtime_scope_assignment::{
        AssignmentCommand, AssignmentOutcome, AssignmentRequest, ControlActor, OperationKey,
    },
};
use crate::foundation::{
    ChannelId, RuntimeScopeRefV1, WorldId, admission_authority_publication::*,
    fresh_admission_durability::FreshAdmissionDurableOutcomeV1,
};
use crate::node::{offline_admin::*, uuid_text};
use oteryn_gameplay_dispatch::gameplay_transport::composed_test_owner::fresh_fixture;
use sha2::{Digest, Sha256};
use sqlx::{Connection, PgConnection};
use std::time::{SystemTime, UNIX_EPOCH};

#[test]
fn offline_kick_releases_exact_session_and_temple_reset_clears_saved_house_scope() -> TestResult {
    run(true, false, None)
}

#[test]
fn offline_forced_logout_and_sanction_apply_revoke_use_shared_receipts() -> TestResult {
    run(false, false, None)
}

#[test]
fn offline_control_login_cannot_bypass_effect_procedures() -> TestResult {
    run(false, true, None)
}

#[derive(Clone, Copy)]
enum DeathItem {
    Drop,
    Amulet,
}

#[test]
fn offline_release_preserves_unsettled_channel_death_item_recovery() -> TestResult {
    for kick in [false, true] {
        for item in [DeathItem::Drop, DeathItem::Amulet] {
            run(kick, false, Some(item))?;
        }
    }
    Ok(())
}

fn run(kick: bool, check_privileges: bool, death_item: Option<DeathItem>) -> TestResult {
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
                        "offline_character",
                        true,
                        false,
                    )
                    .await?;
                    let suffix = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
                    let login = format!("off_char_{suffix}");
                    let result = exercise(&h, &login, kick, check_privileges, death_item).await;
                    h.cleanup().await?;
                    let mut admin = PgConnection::connect(&admin).await?;
                    sqlx::query(sqlx::AssertSqlSafe(format!("DROP ROLE IF EXISTS {login}")))
                        .execute(&mut admin)
                        .await?;
                    result?;
                    eprintln!("OFFLINE_CHARACTER_ADMIN PG EXECUTED kick={kick}");
                    Ok::<(), Box<dyn std::error::Error>>(())
                })
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "offline Character PostgreSQL worker failed")??;
    Ok(())
}

async fn exercise(
    h: &Harness,
    login: &str,
    kick: bool,
    check_privileges: bool,
    death_item: Option<DeathItem>,
) -> TestResult {
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&h.pool)
            .await?;
    let mut runtime = fresh_fixture::fresh::Source::new(now)?;
    runtime
        .rows
        .retain(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
    h.root
        .publish_runtime_readiness(
            &h.node,
            &AdmissionAuthorityPublicationV1::prepare(&runtime, now).map_err(debug)?,
        )
        .await
        .map_err(debug)?;
    let mut claims = fresh_fixture::fresh::Source::new(now)?;
    claims
        .rows
        .retain(|row| !matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
    AdmissionGuardStore::from_root(h.root.clone())
        .publish(&AdmissionAuthorityPublicationV1::prepare(&claims, now).map_err(debug)?)
        .await
        .map_err(debug)?;
    let options = h.pool.connect_options();
    let database = options.get_database().ok_or("test database name")?;
    let password = format!("{login}_test");
    for statement in [
        format!(
            "CREATE ROLE {login} LOGIN PASSWORD '{password}' IN ROLE oteryn_game_offline_executor"
        ),
        format!("GRANT CONNECT ON DATABASE {database} TO {login}"),
    ] {
        sqlx::query(sqlx::AssertSqlSafe(statement))
            .execute(&h.pool)
            .await?;
    }
    let (_, address) = h
        .database
        .url
        .split_once('@')
        .ok_or("test database address")?;
    let offline_url = format!("postgresql://{login}:{password}@{address}");
    let mut connection = PgConnection::connect(&offline_url).await?;
    if check_privileges {
        assert_offline_login_cannot_write(&mut connection).await?;
    }

    let deployment = label_deployment(h, "staging").await?;
    bind_actor(h, login, &deployment, login).await?;
    if check_privileges {
        cross_world_admission(h, login, &offline_url, &deployment, now).await?;
    } else {
        admit(h, now).await?;
    }

    let world = uuid_text(&id(WORLD));
    let character = uuid_text(&id(CHARACTER));
    let session = uuid_text(&id(SESSION));
    let Err(error) = sqlx::query("SELECT game_admin_offline_release_cleanup($1::text::uuid)")
        .bind(&session)
        .execute(&mut connection)
        .await
    else {
        return Err("the offline login must use the checked terminal operation".into());
    };
    assert_eq!(
        error
            .as_database_error()
            .and_then(|db| db.code())
            .as_deref(),
        Some("42501")
    );
    let make = |seed, action| WorldRequest {
        version: 1,
        operation_id: uuid_text(&id(seed)),
        world_id: world.clone(),
        deployment: deployment.clone(),
        operator: login.into(),
        reason: "offline emergency qualification".into(),
        action,
    };
    let logout = make(
        80,
        WorldAction::Logout {
            request: LogoutRequest {
                character: character.clone(),
                session: session.clone(),
                generation: 1,
                require_kick: kick,
            },
        },
    );
    let sanction = SanctionRequest {
        profile: SanctionProfile::BanCharacter,
        account: None,
        character: Some(character.clone()),
        stream: uuid_text(&id(90)),
        revision: 1,
        prior: None,
        start: Some(now.checked_mul(1000).ok_or("time")?),
        end: None,
        mute_policy: None,
        mute_reason_code: None,
    };
    let apply = make(
        82,
        WorldAction::Sanction {
            decision: sanction.clone(),
        },
    );
    assert!(matches!(
        submit_with_context(&mut connection, &logout, Some(&h.root), None).await,
        Err(Failure::NotIssued(Refusal::HeldWorld))
    ));
    assert!(matches!(
        submit_on(&mut connection, &apply).await,
        Err(Failure::NotIssued(Refusal::HeldWorld))
    ));
    h.root
        .revoke_node_registration(h.node.fact())
        .await
        .map_err(debug)?;
    refuses_repeatable_read(&mut connection, &logout).await?;
    refuses_repeatable_read(&mut connection, &apply).await?;

    if kick {
        assert!(matches!(
            submit_with_context(&mut connection, &logout, Some(&h.root), None).await,
            Err(Failure::NotIssued(Refusal::StaleTarget))
        ));
        sqlx::query("UPDATE game_durability_reconnect_sessions SET security_revoked=true WHERE game_session_id=$1::text::uuid")
            .bind(&session).execute(&h.pool).await?;
    }
    let mut stale = logout.clone();
    if let WorldAction::Logout { request } = &mut stale.action {
        request.generation += 1;
    }
    assert!(matches!(
        submit_with_context(&mut connection, &stale, Some(&h.root), None).await,
        Err(Failure::NotIssued(Refusal::StaleTarget))
    ));
    if let Some(item) = death_item {
        return check_pending_death(h, &mut connection, &logout, item).await;
    }
    // Model acceptance already committed with no finalization or custody effects.
    // The second command is a banker receipt under the same session.
    sqlx::query(
        "INSERT INTO game_coin_exchange_receipts(transaction_id,game_session_id,command_id,
         character_id,world_id,content_digest,exchange,amount,npc_identity,npc_generation,
         npc_key,catalogue_revision,conversation_revision,item_source)
         SELECT game_character_uuid_v7(),s.game_session_id,c.command_id,s.character_id,s.world_id,
                decode(repeat('01',32),'hex'),1,1,uuid_send(s.character_id),1,c.npc_key,1,1,
                CASE WHEN c.npc_key='item-use' THEN s.character_id END
         FROM game_durability_reconnect_sessions s
         CROSS JOIN (VALUES (1,'item-use'),(2,'banker')) c(command_id,npc_key)
         WHERE s.game_session_id=$1::text::uuid",
    )
    .bind(&session)
    .execute(&h.pool)
    .await?;
    for _ in 0..2 {
        let receipt = submit_with_context(&mut connection, &logout, Some(&h.root), None)
            .await
            .map_err(debug)?;
        assert!(matches!(receipt, Committed::Character(receipt)
            if receipt.operation_id == logout.operation_id && matches!(&receipt.effect,
                CharacterEffect::SessionReleased { session_id, generation: 1, .. } if session_id == &session)));
    }
    assert_eq!(
        h.count("game_durability_admission_lifecycle_receipts")
            .await?,
        1
    );
    let terminal: bool = sqlx::query_scalar(
        "SELECT s.session_state=3 AND s.current_transport_ref IS NULL AND g.holder_game_session_id IS NULL
         FROM game_durability_reconnect_sessions s JOIN game_durability_admission_character_guards g USING (character_id)
         WHERE s.game_session_id=$1::text::uuid",
    ).bind(&session).fetch_one(&h.pool).await?;
    assert!(terminal);
    let coin_receipts: Vec<(i16, bool)> = sqlx::query_as(
        "SELECT result,inputs='[]' AND outputs='[]' FROM game_coin_exchange_receipts
         WHERE game_session_id=$1::text::uuid ORDER BY command_id",
    )
    .bind(&session)
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(coin_receipts, [(2, true), (0, true)]);
    if kick {
        relocate(h, &mut connection, &offline_url, make, &world, character).await?;
    } else {
        assert!(
            matches!(submit_on(&mut connection, &apply).await.map_err(debug)?,
            Committed::Sanction(receipt) if receipt.stream_state == StreamState::Active && receipt.result_code == Code::Ok)
        );
        let revoke = make(
            83,
            WorldAction::Sanction {
                decision: SanctionRequest {
                    revision: 2,
                    prior: Some(1),
                    start: None,
                    ..sanction
                },
            },
        );
        refuses_repeatable_read(&mut connection, &revoke).await?;
        for _ in 0..2 {
            assert!(
                matches!(submit_on(&mut connection, &revoke).await.map_err(debug)?,
                Committed::Sanction(receipt) if receipt.stream_state == StreamState::Revoked && receipt.result_code == Code::Ok)
            );
        }
        sqlx::query("UPDATE game_platform_enforcement_configuration SET supported_policy_revision=1 WHERE singleton")
            .execute(&h.pool).await?;
        let now: i64 = sqlx::query_scalar("SELECT game_platform_enforcement_now_ms()")
            .fetch_one(&h.pool)
            .await?;
        let mute = SanctionRequest {
            profile: SanctionProfile::Mute,
            account: Some(uuid_text(&id(40))),
            character: Some(character),
            stream: uuid_text(&id(91)),
            revision: 1,
            prior: None,
            start: Some(now),
            end: now.checked_add(60_000),
            mute_policy: Some(1),
            mute_reason_code: Some(1),
        };
        let unmute = SanctionRequest {
            revision: 2,
            prior: Some(1),
            start: None,
            end: None,
            ..mute.clone()
        };
        for (seed, decision, expected) in [
            (85, mute, StreamState::Active),
            (86, unmute, StreamState::Revoked),
        ] {
            let request = make(seed, WorldAction::Sanction { decision });
            refuses_repeatable_read(&mut connection, &request).await?;
            assert!(
                matches!(submit_on(&mut connection, &request).await.map_err(debug)?,
                Committed::Sanction(receipt) if receipt.stream_state == expected && receipt.result_code == Code::Ok)
            );
        }
        assert_eq!(h.count("game_platform_enforcement_receipts").await?, 4);
        assert_eq!(h.count("game_platform_enforcement_result_outbox").await?, 0);
    }
    let reason: String = sqlx::query_scalar(
        "SELECT convert_from(canonical_request,'UTF8')::jsonb->>'reason'
         FROM admin_command_ledger WHERE ledger_id=$1::text::uuid AND admin_id=$2",
    )
    .bind(&logout.operation_id)
    .bind(login)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(reason, logout.reason);
    Ok(())
}

async fn admit(h: &Harness, now: i64) -> TestResult {
    let result = FreshAdmissionStore::from_root(h.root.clone())
        .commit(&fresh_fixture::fresh::Source::new(now)?.request()?)
        .await
        .map_err(debug)?;
    assert!(
        matches!(result, FreshAdmissionDurableOutcomeV1::Committed(_)),
        "{result:?}"
    );
    Ok(())
}

async fn cross_world_admission(
    h: &Harness,
    login: &str,
    offline_url: &str,
    deployment: &str,
    now: i64,
) -> TestResult {
    let offline_world = id(95);
    let offline_channel = id(96);
    let scope = RuntimeScopeRefV1::channel(
        WorldId::decode(&offline_world).map_err(debug)?,
        ChannelId::decode(&offline_channel).map_err(debug)?,
    );
    let former_holder = register(&h.root, 2).await?;
    sqlx::query(
        "INSERT INTO game_control_scope_grants
         SELECT session_user,$1::text::uuid,$2::text::uuid,n
         FROM unnest(ARRAY[1,2,3]::smallint[]) n",
    )
    .bind(uuid_text(&offline_world))
    .bind(uuid_text(&offline_channel))
    .execute(&h.pool)
    .await?;
    let assignment = h
        .writer
        .submit(&AssignmentRequest {
            operation_key: OperationKey::from_bytes([95; 32]),
            actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
            command: AssignmentCommand::Assign {
                scope,
                target: former_holder.fact(),
            },
        })
        .await
        .map_err(debug)?;
    assert!(
        matches!(assignment, AssignmentOutcome::Committed(_)),
        "{assignment:?}"
    );
    h.root
        .revoke_node_registration(former_holder.fact())
        .await
        .map_err(debug)?;

    let mut status = WorldRequest {
        version: 1,
        operation_id: uuid_text(&id(95)),
        world_id: uuid_text(&offline_world),
        deployment: deployment.into(),
        operator: login.into(),
        reason: "check abandoned World status transaction".into(),
        action: WorldAction::Status,
    };
    let mut stalled = stalled_status(offline_url, &status).await?;
    let budget = std::time::Duration::from_secs(2);
    tokio::time::timeout(budget, admit(h, now)).await??;
    assert_offline_sqlstate(sqlx::query("SELECT 1").execute(&mut stalled).await, "25P04")?;

    status.operation_id = uuid_text(&id(96));
    let mut stalled = stalled_status(offline_url, &status).await?;
    // Exercise the reconnect trigger and its relation fence on the other World.
    tokio::time::timeout(budget, async {
        let mut tx = h.pool.begin().await?;
        let replaced = sqlx::query(
            "UPDATE game_durability_reconnect_sessions
             SET session_state=2,current_generation=current_generation+1,
                 current_transport_ref=decode(repeat('0b',16),'hex')
             WHERE game_session_id=$1::text::uuid AND world_id=$2::text::uuid",
        )
        .bind(uuid_text(&id(SESSION)))
        .bind(uuid_text(&id(WORLD)))
        .execute(&mut *tx)
        .await?;
        assert_eq!(replaced.rows_affected(), 1);
        tx.rollback().await?;
        Ok::<(), sqlx::Error>(())
    })
    .await??;
    assert_offline_sqlstate(sqlx::query("SELECT 1").execute(&mut stalled).await, "25P04")
}

async fn stalled_status(offline_url: &str, request: &WorldRequest) -> TestResult<PgConnection> {
    let mut connection = PgConnection::connect(offline_url).await?;
    sqlx::query("SET transaction_timeout='1s'")
        .execute(&mut connection)
        .await?;
    sqlx::query("BEGIN ISOLATION LEVEL READ COMMITTED")
        .execute(&mut connection)
        .await?;
    sqlx::query("SELECT public.game_admin_offline_lock_executor_slot()")
        .execute(&mut connection)
        .await?;
    sqlx::query("SELECT game_admin_offline_status($1)")
        .bind(oteryn_admin_contracts::canonical(request).map_err(debug)?)
        .execute(&mut connection)
        .await?;
    Ok(connection)
}

async fn check_pending_death(
    h: &Harness,
    connection: &mut PgConnection,
    logout: &WorldRequest,
    item: DeathItem,
) -> TestResult {
    let character = uuid_text(&id(CHARACTER));
    let channel = uuid_text(&id(CHANNEL));
    let occurrence = uuid_text(&id(97));
    let mut tx = h.pool.begin().await?;
    sqlx::query(
        "UPDATE game_character_roots SET character_revision=2
         WHERE character_id=$1::text::uuid AND character_revision=1",
    )
    .bind(&character)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE game_character_progression_state SET character_revision=2
         WHERE character_id=$1::text::uuid AND character_revision=1",
    )
    .bind(&character)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_character_death_receipts(
             death_occurrence_id,command_binding,policy_digest,character_id,
             original_character_revision,committed_character_revision,level_before,level_after,
             experience_before,experience_after,experience_lost,blessings_before,blessings_after,
             amulet_of_loss_item_id,lost_item_ids,item_selection_root,death_world_id,death_channel_id,
             death_spatial_position,death_map_revision,respawn_position,death_policy_revision,
             profile_revision,ruleset_revision,content_revision,simulation_revision,evidence_revision,
             declaration_revision,policy_revision,reward_revision,committed_at)
         SELECT $2::text::uuid,decode('01','hex'),decode(repeat('01',32),'hex'),character_id,
             1,2,level,level,total_experience,total_experience,0,'{}','{}',
             CASE WHEN $5 THEN $6::text::uuid END,
             CASE WHEN $5 THEN ARRAY[]::uuid[] ELSE ARRAY[$6::text::uuid] END,
             decode(repeat('02',32),'hex'),$3::text::uuid,$4::text::uuid,
             decode('00000001000000020007','hex'),'map-1',decode('00000001000000020007','hex'),
             'death-1',profile_revision,ruleset_revision,content_revision,simulation_revision,
             evidence_revision,declaration_revision,'policy-1','reward-1',2
         FROM game_character_progression_state WHERE character_id=$1::text::uuid",
    )
    .bind(&character).bind(&occurrence).bind(&logout.world_id).bind(&channel)
    .bind(matches!(item, DeathItem::Amulet)).bind(uuid_text(&id(98)))
    .execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_character_pending_respawns(character_id,death_occurrence_id,respawn_position)
         SELECT character_id,death_occurrence_id,respawn_position FROM game_character_death_receipts
         WHERE death_occurrence_id=$1::text::uuid",
    ).bind(&occurrence).execute(&mut *tx).await?;
    tx.commit().await?;
    let complete: bool =
        sqlx::query_scalar("SELECT game_player_death_items_complete($1::text::uuid)")
            .bind(&occurrence)
            .fetch_one(&h.pool)
            .await?;
    assert!(!complete);

    assert!(matches!(
        submit_with_context(connection, logout, Some(&h.root), None).await,
        Err(Failure::NotIssued(Refusal::StaleTarget))
    ));
    let mut tx = begin_sql_fixture(connection).await?;
    let direct = sqlx::query("SELECT game_admin_offline_terminal($1,0,'')")
        .bind(oteryn_admin_contracts::canonical(logout).map_err(debug)?)
        .execute(&mut *tx)
        .await;
    tx.rollback().await?;
    let error = direct.err()
        .ok_or("direct terminal writer ignored pending death items")?;
    let error = error
        .as_database_error()
        .ok_or("expected PostgreSQL refusal")?;
    assert_eq!(error.code().as_deref(), Some("OA005"));
    assert_eq!(
        error.message(),
        "session custody changed or recovery is outstanding"
    );
    let recovery_held: bool = sqlx::query_scalar(
        "SELECT s.session_state IN (1,2) AND s.runtime_scope_channel_id=$2::text::uuid
              AND g.holder_game_session_id=s.game_session_id
         FROM game_durability_reconnect_sessions s
         JOIN game_durability_admission_character_guards g USING (character_id)
         JOIN game_character_pending_respawns p USING (character_id)
         WHERE s.game_session_id=$1::text::uuid AND p.death_occurrence_id=$3::text::uuid",
    )
    .bind(uuid_text(&id(SESSION)))
    .bind(channel)
    .bind(occurrence)
    .fetch_one(&h.pool)
    .await?;
    assert!(recovery_held);
    assert_eq!(
        h.count("game_durability_admission_lifecycle_receipts")
            .await?,
        0
    );
    assert_eq!(h.count("admin_command_ledger").await?, 0);
    Ok(())
}

async fn refuses_repeatable_read(
    connection: &mut PgConnection,
    request: &WorldRequest,
) -> TestResult {
    let statement = match request.action {
        WorldAction::Logout { .. } => "SELECT game_admin_offline_terminal($1,0,'')",
        WorldAction::Sanction { .. } => "SELECT game_admin_offline_sanction($1,NULL)",
        _ => return Err("expected a release or sanction".into()),
    };
    let mut tx = connection.begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ").await?;
    let result = sqlx::query(sqlx::AssertSqlSafe(statement))
        .bind(oteryn_admin_contracts::canonical(request).map_err(debug)?)
        .execute(&mut *tx).await;
    tx.rollback().await?;
    assert_offline_sqlstate(result, "25001")
}

fn assert_offline_sqlstate(
    result: Result<sqlx::postgres::PgQueryResult, sqlx::Error>,
    expected: &str,
) -> TestResult {
    let error = result.err().ok_or("offline SQL unexpectedly succeeded")?;
    assert_eq!(error.as_database_error().and_then(|error| error.code()).as_deref(), Some(expected));
    Ok(())
}

async fn assert_offline_login_cannot_write(connection: &mut PgConnection) -> TestResult {
    const TABLES: &[&str] = &[
        "admin_command_claims",
        "admin_command_ledger",
        "admin_node_receipts",
        "admin_world_admission",
        "game_character_last_positions",
        "game_character_recovery_admissions",
        "game_character_roots",
        "game_durability_admission_account_guards",
        "game_durability_admission_character_guards",
        "game_durability_admission_lifecycle_receipts",
        "game_durability_reconnect_attempts",
        "game_durability_reconnect_sessions",
        "game_parties",
        "game_party_members",
        "game_party_membership_notices",
        "game_platform_enforcement_conflicts",
        "game_platform_enforcement_receipts",
        "game_platform_enforcement_result_outbox",
        "game_platform_enforcement_streams",
        "game_svargrond_pit_leases",
    ];
    let exposed: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM unnest($1::text[]) name
         WHERE has_any_column_privilege(name, 'INSERT,UPDATE')
            OR has_table_privilege(name, 'DELETE,TRUNCATE')
         ORDER BY name",
    )
    .bind(TABLES)
    .fetch_all(&mut *connection)
    .await?;

    let all_writable: Vec<String> = sqlx::query_scalar(
        "SELECT c.relname::text FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace
         WHERE n.nspname='public' AND c.relkind IN ('r','p')
           AND (has_any_column_privilege(c.oid,'INSERT,UPDATE')
                OR has_table_privilege(c.oid,'DELETE,TRUNCATE'))
         ORDER BY c.relname",
    )
    .fetch_all(&mut *connection)
    .await?;

    // These statements touch no data regardless of the login's ACLs. They
    // exercise both the table and column privilege paths in PostgreSQL.
    let mut allowed = Vec::new();
    for probe in [
        "INSERT INTO admin_command_claims (operation_id) SELECT NULL::uuid WHERE false",
        "INSERT INTO admin_command_ledger (ledger_id) SELECT NULL::uuid WHERE false",
        "INSERT INTO admin_node_receipts (operation_id) SELECT NULL::uuid WHERE false",
        "UPDATE admin_world_admission SET state = DEFAULT WHERE false",
        "UPDATE game_character_last_positions SET tile_x = DEFAULT WHERE false",
        "UPDATE game_character_recovery_admissions SET reconciled_at = DEFAULT WHERE false",
        "UPDATE game_character_roots SET character_id = DEFAULT WHERE false",
        "UPDATE game_durability_admission_account_guards SET holder_game_session_id = DEFAULT WHERE false",
        "UPDATE game_durability_admission_character_guards SET holder_game_session_id = DEFAULT WHERE false",
        "INSERT INTO game_durability_admission_lifecycle_receipts (operation_key) SELECT NULL::bytea WHERE false",
        "UPDATE game_durability_reconnect_attempts SET state = DEFAULT WHERE false",
        "UPDATE game_durability_reconnect_sessions SET session_state = DEFAULT WHERE false",
        "DELETE FROM game_parties WHERE false",
        "DELETE FROM game_party_members WHERE false",
        "UPDATE game_party_membership_notices SET events = DEFAULT WHERE false",
        "INSERT INTO game_platform_enforcement_conflicts (operation_id) SELECT NULL::uuid WHERE false",
        "UPDATE game_platform_enforcement_receipts SET result_bytes = DEFAULT WHERE false",
        "INSERT INTO game_platform_enforcement_result_outbox (operation_id) SELECT NULL::uuid WHERE false",
        "SELECT game_admin_enforcement_fence(NULL::uuid,1,NULL::uuid,NULL::uuid)",
        "UPDATE game_platform_enforcement_streams SET decision_revision = DEFAULT WHERE false",
        "DELETE FROM game_svargrond_pit_leases WHERE false",
    ] {
        match sqlx::query(sqlx::AssertSqlSafe(probe))
            .execute(&mut *connection)
            .await
        {
            Err(error)
                if error
                    .as_database_error()
                    .and_then(|error| error.code())
                    .as_deref()
                    == Some("42501") => {}
            Ok(_) => allowed.push(probe),
            Err(error) => return Err(error.into()),
        }
    }
    if !exposed.is_empty() || !allowed.is_empty() || !all_writable.is_empty() {
        return Err(format!(
            "offline login has direct writes on {exposed:?}, successful no-op probes {allowed:?}, public table writes {all_writable:?}"
        )
        .into());
    }
    Ok(())
}

async fn relocate(
    h: &Harness,
    connection: &mut PgConnection,
    offline_url: &str,
    make: impl Fn(u8, WorldAction) -> WorldRequest,
    world: &str,
    character: String,
) -> TestResult {
    let channel = uuid_text(&id(CHANNEL));
    let world_id = WorldId::decode(&id(WORLD)).map_err(debug)?;
    let map_revision = format!("sha256:{}", crate::node::operator_files::hex(&[6; 32]));
    let frame = crate::map::boot::bundle_frame_binding_digest(world_id, &map_revision);
    let map_digest: [u8; 32] = Sha256::digest(map_revision.as_bytes()).into();
    let artifact = [7_u8; 32];
    sqlx::query(
        "INSERT INTO game_content_activations(world_id,channel_id,activation_sequence,
        server_artifact_digest,client_artifact_digest,frame_binding_digest,issued_by,issued_at)
        VALUES($1::text::uuid,$2::text::uuid,1,$3,$3,$4,session_user,1)",
    )
    .bind(world)
    .bind(&channel)
    .bind(artifact.as_slice())
    .bind(frame.as_slice())
    .execute(&h.pool)
    .await?;
    let lease_generation: String = sqlx::query_scalar(
        "SELECT lease_generation::text FROM game_durability_admission_character_guards
         WHERE character_id=$1::text::uuid AND holder_game_session_id IS NULL",
    )
    .bind(&character)
    .fetch_one(&h.pool)
    .await?;
    sqlx::query("INSERT INTO game_character_last_positions(character_id,world_id,tile_x,tile_y,tile_floor,
        coordinate_frame_digest,map_revision_digest,server_artifact_digest,character_lease_generation,
        write_sequence,health,mana,rest,house_key,origin_channel_id,origin_tile_x,origin_tile_y,origin_tile_floor)
        VALUES($1::text::uuid,$2::text::uuid,1,1,7,$3,$4,$5,$6::text::numeric,1,42,17,
            ARRAY[5,60000,2000,1000],'oteryn:content.house.admiral_s_avenue_1',$7::text::uuid,2,3,7)")
        .bind(&character).bind(world).bind(frame.as_slice()).bind(map_digest.as_slice())
        .bind(artifact.as_slice()).bind(&lease_generation).bind(&channel).execute(&h.pool).await?;
    let cell = LastPositionCell {
        x: 100,
        y: 201,
        floor: 7,
    };
    let digest = crate::node::operator_files::hex(&[6; 32]);
    let map = TempleMap::fixture(digest.clone(), cell);
    let seal = h.recovery.seal_current().map_err(debug)?;
    let context = CharacterContext {
        seal: &seal,
        map: &map,
    };
    let reset = make(
        84,
        WorldAction::Relocate {
            request: RelocateRequest {
                character: character.clone(),
                channel: channel.clone(),
                character_revision: h.root_revision().await?.parse()?,
                lease_generation: lease_generation.parse()?,
                write_sequence: 1,
                bundle_digest: digest,
                node_config: "/etc/game-node.toml".into(),
                recovery_event: crate::node::operator_files::hex(&seal.record().recovery_event_id),
            },
        },
    );
    let mut stale = reset.clone();
    if let WorldAction::Relocate { request } = &mut stale.action {
        request.recovery_event = crate::node::operator_files::hex(&id(92));
    }
    assert!(matches!(
        submit_with_context(connection, &stale, Some(&h.root), Some(&context)).await,
        Err(Failure::NotIssued(Refusal::StaleTarget))
    ));
    assert!(matches!(
        submit_with_context(connection, &reset, Some(&h.root), Some(&context)).await,
        Err(Failure::NotIssued(Refusal::MissingTemple))
    ));
    sqlx::query(
        "INSERT INTO game_content_activation_temples
         VALUES($1::text::uuid,$2::text::uuid,1,$3,$4,$5,1,$6)",
    )
    .bind(world)
    .bind(&channel)
    .bind(map_digest.as_slice())
    .bind(frame.as_slice())
    .bind([6_u8; 32].as_slice())
    .bind(serde_json::json!({"1": [cell.x, cell.y, cell.floor]}))
    .execute(&h.pool)
    .await?;
    // The offline CLI probes for a retained result, then retries with the
    // loaded temple context on the same one-connection current-thread root.
    let offline_root = crate::durability::DurabilityRoot::connect_test_runtime(offline_url)?;
    assert!(offline_root.maintain_ready_once().await?);
    let executor = OfflineWorldExecutor::new(offline_root);
    assert!(matches!(
        executor.execute(&reset, None, std::future::pending()).await,
        Err(Failure::NotIssued(Refusal::MissingTemple))
    ));
    assert!(
        matches!(slow_socket_relocation(&executor, &reset, context).await?,
            socket::Reply::Committed(Committed::Character(receipt)) if matches!(receipt.effect, CharacterEffect::TempleRelocated { x, y, floor }
                if (x, y, floor) == (cell.x, cell.y, cell.floor)))
    );
    assert!(
        matches!(submit_on(connection, &reset).await.map_err(debug)?,
            Committed::Character(receipt) if matches!(receipt.effect, CharacterEffect::TempleRelocated { x, y, floor }
                if (x, y, floor) == (cell.x, cell.y, cell.floor)))
    );
    drop(executor);
    let stored: (i32, i32, i16, i32, i32, Vec<i32>, String, bool) = sqlx::query_as(
        "SELECT tile_x,tile_y,tile_floor,health,mana,rest,write_sequence::text,
            house_key IS NULL AND origin_channel_id IS NULL AND origin_tile_x IS NULL
            AND origin_tile_y IS NULL AND origin_tile_floor IS NULL
         FROM game_character_last_positions WHERE character_id=$1::text::uuid",
    )
    .bind(&character)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        stored,
        (cell.x, cell.y, cell.floor, 42, 17, vec![5, 60_000, 2_000, 1_000], "2".into(), true),
        "temple relocation must clear the saved House scope and preserve vitals and rest"
    );

    // Retain the previous event in a real old snapshot while the recovery
    // owner commits its successor on a different connection.
    let mut retry = reset;
    retry.operation_id = uuid_text(&id(94));
    let WorldAction::Relocate { request: target } = &mut retry.action else {
        return Err("expected relocation".into());
    };
    target.write_sequence = 2;
    let mut old = connection.begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ").await?;
    sqlx::query("SELECT pg_current_snapshot()").execute(&mut *old).await?;
    let issued_at = seal.record().issued_at.checked_add(1).ok_or("recovery clock")?;
    drop(seal);
    let successor = h.recovery.begin_recovery(1, id(93), issued_at).map_err(debug)?;
    h.root.reconcile_character_recovery(&successor).await.map_err(debug)?;
    drop(successor);
    let WorldAction::Relocate { request: target } = &retry.action else {
        return Err("expected relocation".into());
    };
    let request = oteryn_admin_contracts::canonical(&retry).map_err(debug)?;
    let relocate = || sqlx::query(
        "SELECT * FROM game_admin_offline_relocate(
            $1::text::uuid,$2::text::uuid,$3::text::uuid,$4::text::numeric,$5::text::numeric,
            2,decode($6,'hex'),$7::text::uuid,1,$8)",
    ).bind(world).bind(&channel).bind(&character).bind(target.character_revision.to_string())
        .bind(&lease_generation).bind(&target.bundle_digest).bind(&target.recovery_event).bind(&request);
    let counts = h.count("admin_command_ledger").await?;
    let result = relocate().execute(&mut *old).await;
    old.rollback().await?;
    assert_offline_sqlstate(result, "25001")?;
    let mut current = begin_sql_fixture(connection).await?;
    let result = relocate().execute(&mut *current).await;
    current.rollback().await?;
    assert_offline_sqlstate(result, "OA005")?;
    assert_eq!(h.count("admin_command_ledger").await?, counts);
    Ok(())
}

async fn slow_socket_relocation(
    executor: &OfflineWorldExecutor,
    request: &WorldRequest,
    context: CharacterContext<'_, '_>,
) -> TestResult<socket::Reply> {
    use tokio::{io::AsyncReadExt, net::UnixListener};

    let suffix = uuid_text(&crate::node::operator_files::uuid_v7().map_err(debug)?);
    let path = std::env::temp_dir().join(format!("off-relocate-{suffix}.sock"));
    let listener = UnixListener::bind(&path)?;
    let uid = crate::node::secure_file::effective_uid();
    let server = async {
        let (mut stream, _) = listener.accept().await?;
        let socket::Incoming::Request(accepted) =
            socket::receive(&mut stream, uid, Some(&request.deployment)).await?
        else {
            return Err("executor did not receive a relocation".into());
        };
        assert_eq!(*accepted, *request);
        // Model request preparation longer than the terminal frame budget.
        tokio::time::sleep(socket::FRAME_TIMEOUT + std::time::Duration::from_millis(100)).await;
        let (mut input, mut output) = stream.split();
        let closed = async { let _ = input.read(&mut [0]).await; };
        let committed = executor.execute_when_ready(&accepted, Some(context), closed, socket::accept(&mut output)).await.map_err(debug)?;
        let reply = serde_json::to_vec(&socket::Reply::Committed(committed))?;
        socket::write_frame(&mut output, &reply).await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (client, server) = tokio::join!(socket::request(&path, uid, request), server);
    std::fs::remove_file(path)?;
    let reply = client.map_err(|error| format!("slow relocation client: {error:?}"))?;
    server?;
    Ok(reply)
}
