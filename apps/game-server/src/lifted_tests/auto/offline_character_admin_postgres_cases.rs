//! Emergency control-login permissions, live refusal and real durable effects.
use crate::bestiary_postgres_harness::{
    CHANNEL, CHARACTER, Harness, SESSION, TestResult, WORLD, configured_admin, debug, id, runtime,
};
use crate::durability::{
    admission_authority_guards::AdmissionGuardStore,
    character_last_position::LastPositionCell,
    fresh_admission::FreshAdmissionStore,
    platform_streams::enforcement_wire::{Code, StreamState},
};
use crate::foundation::{WorldId, admission_authority_publication::*};
use crate::node::{offline_admin::*, uuid_text};
use oteryn_gameplay_dispatch::gameplay_transport::composed_test_owner::fresh_fixture;
use sha2::{Digest, Sha256};
use sqlx::{Connection, PgConnection};
use std::time::{SystemTime, UNIX_EPOCH};

#[test]
fn offline_kick_releases_exact_session_and_temple_reset_preserves_saved_vitals() -> TestResult {
    run(true)
}

#[test]
fn offline_forced_logout_and_sanction_apply_revoke_use_shared_receipts() -> TestResult {
    run(false)
}

fn run(kick: bool) -> TestResult {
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
                    let result = exercise(&h, &login, kick).await;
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

async fn exercise(h: &Harness, login: &str, kick: bool) -> TestResult {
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
    FreshAdmissionStore::from_root(h.root.clone())
        .commit(&fresh_fixture::fresh::Source::new(now)?.request()?)
        .await
        .map_err(debug)?;

    let options = h.pool.connect_options();
    let database = options.get_database().ok_or("test database name")?;
    let password = format!("{login}_test");
    for statement in [
        format!(
            "CREATE ROLE {login} LOGIN PASSWORD '{password}' IN ROLE oteryn_game_control, oteryn_game_offline_admin"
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
    let world = uuid_text(&id(WORLD));
    let character = uuid_text(&id(CHARACTER));
    let session = uuid_text(&id(SESSION));
    let make = |seed, action| WorldRequest {
        version: 1,
        operation_id: uuid_text(&id(seed)),
        world_id: world.clone(),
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
            assert!(
                matches!(submit_on(&mut connection, &request).await.map_err(debug)?,
                Committed::Sanction(receipt) if receipt.stream_state == expected && receipt.result_code == Code::Ok)
            );
        }
        assert_eq!(h.count("game_platform_enforcement_receipts").await?, 4);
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
    sqlx::query("INSERT INTO game_character_last_positions(character_id,world_id,tile_x,tile_y,tile_floor,
        coordinate_frame_digest,map_revision_digest,server_artifact_digest,character_lease_generation,
        write_sequence,health,mana) VALUES($1::text::uuid,$2::text::uuid,1,1,7,$3,$4,$5,1,1,42,17)")
        .bind(&character).bind(world).bind(frame.as_slice()).bind(map_digest.as_slice())
        .bind(artifact.as_slice()).execute(&h.pool).await?;
    let cell = LastPositionCell {
        x: 100,
        y: 201,
        floor: 7,
    };
    let digest = crate::node::operator_files::hex(&[6; 32]);
    let map = TempleMap::fixture(digest.clone(), map_revision, cell);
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
                channel,
                character_revision: h.root_revision().await?.parse()?,
                lease_generation: 1,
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
    // The offline CLI probes for a retained result, then retries with the
    // loaded temple context on the same one-connection current-thread root.
    let offline_root = crate::durability::DurabilityRoot::connect_test_runtime(offline_url)?;
    assert!(offline_root.maintain_ready_once().await?);
    assert!(matches!(
        submit(&offline_root, &reset, None).await,
        Err(Failure::NotIssued(Refusal::MissingTemple))
    ));
    assert!(
        matches!(submit(&offline_root, &reset, Some(context)).await.map_err(debug)?,
            Committed::Character(receipt) if matches!(receipt.effect, CharacterEffect::TempleRelocated { x, y, floor }
                if (x, y, floor) == (cell.x, cell.y, cell.floor)))
    );
    assert!(
        matches!(submit_on(connection, &reset).await.map_err(debug)?,
            Committed::Character(receipt) if matches!(receipt.effect, CharacterEffect::TempleRelocated { x, y, floor }
                if (x, y, floor) == (cell.x, cell.y, cell.floor)))
    );
    drop(offline_root);
    let stored: (i32, i32, i16, i32, i32, String) = sqlx::query_as(
        "SELECT tile_x,tile_y,tile_floor,health,mana,write_sequence::text
         FROM game_character_last_positions WHERE character_id=$1::text::uuid",
    )
    .bind(character)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(stored, (cell.x, cell.y, cell.floor, 42, 17, "2".into()));
    Ok(())
}
