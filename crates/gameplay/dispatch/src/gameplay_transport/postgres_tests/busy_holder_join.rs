use super::fixture::{Harness, debug, id};
use super::{Dependencies, TestResult};
use crate::durability::{DB_PASS_DEADLINE, ROOT_RECOVERY_WINDOW};
use crate::foundation::{AuthenticatedTransportRefV1, CharacterId, GameSessionId, MessageType};
use crate::gameplay_transport::composed_admission::{
    FRESH_COMMIT_ACK_BARRIER, FRESH_SPELL_ADMISSION_BARRIER,
};
use crate::gameplay_transport::connection::join_recovery::{JOIN_RECOVERY, JoinRecovery};
use crate::gameplay_transport::connection::{
    ConnectionEnd, ConnectionIdentifiers, FreshAdmissionAuthority, IDLE_LIVENESS, admit_frame_by,
    serve_admitted_by,
};
use crate::gameplay_transport::tcp_tls::read_frame;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Notify;

struct Identifiers;
impl ConnectionIdentifiers for Identifiers {
    fn game_session_id(&self) -> Option<GameSessionId> {
        GameSessionId::decode(&id(91)).ok()
    }

    fn transport_ref(&self) -> Option<AuthenticatedTransportRefV1> {
        AuthenticatedTransportRefV1::decode(&[91; 16]).ok()
    }
}

#[test]
fn busy_holder_join_shared_deadline_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let runtime =
                crate::bestiary_postgres_harness::runtime().map_err(|error| error.to_string())?;
            runtime
                .block_on(async move {
                    for expire in [false, true] {
                        let tag = if expire {
                            "join_spell_deadline"
                        } else {
                            "join_spell_release"
                        };
                        let h =
                            Harness::create_with_admission_seed(admin.clone(), tag, true, false)
                                .await?;
                        let result = exercise(&h, expire, false, false, None, false).await;
                        h.cleanup().await?;
                        result?;
                    }
                    Ok::<_, Box<dyn std::error::Error>>(())
                })
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "join deadline PG thread failed")??;
    Ok(())
}

#[test]
fn fresh_join_snapshot_keeps_foreground_priority_across_scheduled_owner_passes_postgres(
) -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run("join-foreground-priority", move || {
        crate::bestiary_postgres_harness::runtime()?.block_on(async move {
            let h = Harness::create_with_admission_seed(
                admin,
                "join_foreground_priority",
                true,
                false,
            )
            .await?;
            let result = exercise(&h, false, false, false, None, true).await;
            h.cleanup().await?;
            result
        })
    })
}

#[test]
fn busy_holder_fresh_commit_without_ack_retains_exact_reservation_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run("fresh-commit-without-ack", move || {
        crate::bestiary_postgres_harness::runtime()?.block_on(async move {
            let h = Harness::create_with_admission_seed(admin, "fresh_commit_no_ack", true, false).await?;
            let result = exercise(&h, true, true, false, None, false).await;
            h.cleanup().await?;
            result
        })
    })
}

#[test]
fn fresh_join_keeps_promotion_when_optional_stage_times_out_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run("join-promotion", move || {
        crate::bestiary_postgres_harness::runtime()?.block_on(async move {
            let h = Harness::create_with_admission_seed(admin, "join_promotion", true, false).await?;
            let result = exercise(&h, false, false, true, None, false).await;
            h.cleanup().await?;
            result
        })
    })
}

#[test]
fn fresh_join_publishes_vip_online_when_title_refresh_times_out_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run("join-vip-presence", move || {
        crate::bestiary_postgres_harness::runtime()?.block_on(async move {
            let h = Harness::create_with_admission_seed(admin, "join_vip_presence", true, false).await?;
            let result = exercise(&h, false, false, false, Some(LoginRefreshCase::TitleTimeout), false).await;
            h.cleanup().await?;
            result
        })
    })
}

#[test]
fn fresh_join_retries_when_only_the_badge_refresh_fails_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run("join-badge-retry", move || {
        crate::bestiary_postgres_harness::runtime()?.block_on(async move {
            let h = Harness::create_with_admission_seed(admin, "join_badge_retry", true, false).await?;
            let result = exercise(&h, false, false, false, Some(LoginRefreshCase::BadgeFailure), false).await;
            h.cleanup().await?;
            result
        })
    })
}

async fn warm_title_sources(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
) -> TestResult {
    use crate::durability::character_authority::CharacterAuthorityError;
    // The test session does not exist yet. Calling the real owner loads the static
    // title catalogues without making their first parse part of the login budget.
    h.root.await_ready().await?;
    let result = h.root.refresh_character_titles(
        owner.character, owner.holder, super::fence(1)?.item_fence(),
        crate::gameplay_transport::character_info::unix_now_ms(), None, None,
    ).await;
    assert!(matches!(result, Err(CharacterAuthorityError::Rejected)), "{result:?}");
    Ok(())
}

async fn badge_failure_during_join(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    frame: &[u8],
) -> TestResult {
    warm_title_sources(h, owner).await?;
    sqlx::query("INSERT INTO game_account_loyalty_projections(account_id,loyalty_points,platform_revision) SELECT account_id,101,1 FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
        .bind(id(41).as_slice())
        .execute(&h.pool)
        .await?;
    // Fail the badge query immediately. The timeout fallback would already mark
    // a retry on BASE and would miss the discarded error from the badge owner.
    sqlx::query("ALTER TABLE game_account_badges RENAME TO unavailable_game_account_badges")
        .execute(&h.pool).await?;
    let (mut server, _client) = tokio::io::duplex(1 << 20);
    let deadline = tokio::time::Instant::now() + ROOT_RECOVERY_WINDOW;
    let admitted = admit_frame_by(&mut server, frame, owner, &Identifiers, deadline)
        .await.map_err(debug)?;
    let character = admitted.item_fence.ok_or("admission fence")?.character_id;
    let grant: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_titles WHERE character_id=encode($1,'hex')::uuid AND title=$2)")
        .bind(character.as_bytes().as_slice())
        .bind(i16::from(oteryn_protocol_oteryn::character_info::CharacterTitle::Aeternal.id()))
        .fetch_one(&h.pool).await?;
    assert!(grant, "title refresh must commit before the badge error");
    assert!(owner.states.title_refresh.is_marked(character), "badge-only failure must mark a retry");
    sqlx::query("ALTER TABLE unavailable_game_account_badges RENAME TO game_account_badges")
        .execute(&h.pool).await?;
    h.root.await_ready().await?;
    owner.refresh_marked_titles(admitted.runtime_actor.ok_or("admitted actor")?, admitted.game_session_id).await;
    assert!(!owner.states.title_refresh.is_marked(character), "the actor cadence must finish the retry");
    let granted: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_account_badges b JOIN game_character_roots r USING(account_id) WHERE r.character_id=encode($1,'hex')::uuid AND b.badge=$2)")
        .bind(character.as_bytes().as_slice())
        .bind(i16::from(oteryn_protocol_oteryn::cyclopedia_character::Badge::TibiaLoyalistGrade1.id()))
        .fetch_one(&h.pool).await?;
    assert!(granted, "the retry must grant the eligible badge");
    Ok(())
}

async fn vip_online_with_titles_blocked(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    frame: &[u8],
) -> TestResult {
    use crate::chat::relay::{RelayDestination, RelayKey, RelayKeyRing, ReplayWindow, channel_name};
    use crate::gameplay_transport::{canonical_uuid, chat_relay::ChatRelay};
    warm_title_sources(h, owner).await?;
    let world = owner.world_id.as_bytes();
    let channel = channel_name(&canonical_uuid(world))?;
    let mut listener = sqlx::postgres::PgListener::connect_with(&h.pool).await?;
    let ring = RelayKeyRing::new(vec![RelayKey::new(1, 0, [173; 32])])?;
    let options = h.root.chat_relay_connect_options().ok_or("relay options")?;
    let relay = Arc::new(ChatRelay::new(ring.clone(), *world, options).map_err(debug)?);
    let micros: i64 = sqlx::query_scalar("SELECT (extract(epoch FROM clock_timestamp()) * 1000000)::bigint")
        .fetch_one(&h.pool).await?;
    let micros = u64::try_from(micros)?;
    relay.force_ready(micros);
    let target = oteryn_protocol_oteryn::CharacterId::decode(&id(41)).map_err(debug)?;
    // Warm the real sender before starting the bounded join and observe only its online hint.
    relay.send(
        RelayDestination::Presence { target, online: false },
        crate::domain::character_name::CharacterName::parse("Game").map_err(debug)?,
        crate::chat::ChatText::parse("presence").map_err(debug)?,
    ).await.map_err(debug)?;
    listener.listen(&channel).await?;
    owner.states.chat.install_relay(relay);

    let mut blocker = h.pool.begin().await?;
    let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()").fetch_one(&mut *blocker).await?;
    sqlx::query("LOCK TABLE game_character_titles IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *blocker).await?;
    let mut probe = h.pool.acquire().await?;
    let (mut server, _client) = tokio::io::duplex(1 << 20);
    let deadline = tokio::time::Instant::now() + ROOT_RECOVERY_WINDOW;
    let mut join = std::pin::pin!(admit_frame_by(&mut server, frame, owner, &Identifiers, deadline));
    let waiting = async {
        loop {
            let blocked: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM pg_locks WHERE NOT granted AND relation='game_character_titles'::regclass AND $1=ANY(pg_blocking_pids(pid)))",
            ).bind(pid).fetch_one(&mut *probe).await?;
            if blocked {
                return Ok::<_, sqlx::Error>(());
            }
            tokio::task::yield_now().await;
        }
    };
    tokio::select! {
        result = join.as_mut() => return Err(format!("admission ended before title lock contention: {result:?}").into()),
        result = tokio::time::timeout_at(deadline, waiting) => result??,
    }
    let mut replay = ReplayWindow::starting_at(0);
    let online = tokio::time::timeout(DB_PASS_DEADLINE, async {
        loop {
            let notice = listener.recv().await?;
            let now: i64 = sqlx::query_scalar("SELECT (extract(epoch FROM clock_timestamp()) * 1000000)::bigint")
                .fetch_one(&mut *probe).await?;
            if let Ok(line) = replay.receive(&ring, &channel, notice.payload(), u64::try_from(now)?)
                && line.destination == (RelayDestination::Presence { target, online: true })
            {
                return Ok::<_, Box<dyn std::error::Error>>(());
            }
        }
    });
    eprintln!("VIP admission title refresh is waiting on game_character_titles");
    // The lock remains held through both the real admission and relay observation.
    let (admitted, online) = tokio::join!(join, online);
    online??;
    let character = admitted.map_err(debug)?.item_fence.ok_or("admission fence")?.character_id;
    assert_eq!(character.as_bytes(), target.as_bytes());
    assert!(owner.states.title_refresh.is_marked(character), "blocked title work must be retried");
    blocker.rollback().await?;
    Ok(())
}

#[derive(Clone, Copy)]
enum LoginRefreshCase {
    TitleTimeout,
    BadgeFailure,
}

async fn exercise(
    h: &Harness,
    expire: bool,
    ambiguous: bool,
    promoted: bool,
    refresh: Option<LoginRefreshCase>,
    scheduled_retake: bool,
) -> TestResult {
    let source = super::house_transfer_fixtures::RecoverySource::start(h).await?;
    let now = i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs(),
    )?;
    use crate::foundation::admission_authority_publication::{
        AdmissionAuthorityGuardKeyV1, AdmissionAuthorityPublicationV1,
    };
    let mut runtime = super::fresh_fixture::fresh::Source::new(now)?;
    runtime
        .rows
        .retain(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
    let publication = AdmissionAuthorityPublicationV1::prepare(&runtime, now).map_err(debug)?;
    h.root
        .publish_runtime_readiness(&h.node, &publication)
        .await
        .map_err(debug)?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let dependencies = Dependencies::new()?;
    let mut owner = dependencies.owner(h, &authority);
    owner.evidence = &source.evidence;
    let token = super::house_transfer_fixtures::RecoverySource::fresh_token(91)?;
    let frame = oteryn_protocol_oteryn::encode_client_bootstrap(
        &oteryn_protocol_oteryn::ClientBootstrapValue {
            schema_revision: 1,
            character_id: CharacterId::decode(&id(41)).map_err(debug)?,
            admission_material: token.as_bytes(),
            client_build_id: "busy-holder-join",
            supported_capabilities: &[],
        },
    )
    .map_err(debug)?;
    match refresh {
        Some(LoginRefreshCase::TitleTimeout) => return vip_online_with_titles_blocked(h, &owner, &frame).await,
        Some(LoginRefreshCase::BadgeFailure) => return badge_failure_during_join(h, &owner, &frame).await,
        None => {}
    }
    if promoted {
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_character_promotions (character_id,purchase_occurrence_id) VALUES (encode($1,'hex')::uuid,game_character_uuid_v7())")
            .bind(id(41).as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
    }
    if expire && !ambiguous {
        // An unissued attempt keeps the same authenticated grant usable.
        let mut held = h.root.try_acquire_ready()?;
        let (mut server, mut peer) = tokio::io::duplex(1 << 20);
        let deadline = tokio::time::Instant::now() + ROOT_RECOVERY_WINDOW;
        let end = admit_frame_by(&mut server, &frame, &owner, &Identifiers, deadline).await;
        assert!(matches!(
            end,
            Err(ConnectionEnd::AdmissionRefused(
                crate::gameplay_transport::connection::AdmissionRefusal::Unavailable
            ))
        ));
        drop(server);
        assert!(
            matches!(read_frame(&mut peer).await, Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof)
        );
        let count: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_durability_fresh_admission_receipts")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(count, 0);
        assert_eq!(
            held.return_to_pool_observed_until(Instant::now() + DB_PASS_DEADLINE)
                .await,
            sqlx::pool::PoolConnectionReturnDisposition::ReturnedToIdle,
        );
    }
    let barrier = Arc::new((Notify::new(), Notify::new()));
    let release = Notify::new();
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let deadline = tokio::time::Instant::now() + ROOT_RECOVERY_WINDOW;
    let initially_held = scheduled_retake.then(|| h.root.try_acquire_ready()).transpose()?;
    let connect = JOIN_RECOVERY.scope(JoinRecovery::default(), async {
        let _join_foreground = scheduled_retake
            .then(|| owner.join_foreground_demand())
            .transpose()?
            .flatten();
        let joining = admit_frame_by(&mut server, &frame, &owner, &Identifiers, deadline);
        let outcome = if ambiguous {
            FRESH_COMMIT_ACK_BARRIER.scope(barrier.clone(), joining).await
        } else if promoted {
            crate::gameplay_transport::connection::STALL_OPTIONAL_JOIN_STAGE.scope(
                (),
                FRESH_SPELL_ADMISSION_BARRIER.scope(barrier.clone(), joining),
            ).await
        } else {
            FRESH_SPELL_ADMISSION_BARRIER.scope(barrier.clone(), joining).await
        };
        let end = match outcome {
            Ok(admitted) => {
                if promoted {
                    assert!(owner.states.premium_sessions.lock().map_err(|_| "Premium sessions")?
                        .promoted(admitted.game_session_id));
                }
                serve_admitted_by(&mut server, admitted, &owner, IDLE_LIVENESS, Some(deadline)).await
            },
            Err(end) => end,
        };
        drop(server);
        release.notify_one();
        assert!(
            if ambiguous {
                matches!(end, ConnectionEnd::AdmissionRefused(_))
            } else {
                matches!(end, ConnectionEnd::AdmittedThenDisconnected(_))
            },
            "{end:?}"
        );
        let recovery = if expire {
            let pending = JOIN_RECOVERY
                .with(|join| join.take_pending())
                .ok_or("missing recovery handoff")?;
            assert_eq!(
                pending.source.game_session_id,
                Identifiers.game_session_id().ok_or("session")?
            );
            Some(pending)
        } else {
            None
        };
        Ok::<_, Box<dyn std::error::Error>>((end, recovery))
    });
    let holding = async {
        if let Some(mut held) = initially_held {
            let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let attempts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let background = tokio::spawn({
                let root = h.root.clone();
                let stop = Arc::clone(&stop);
                let attempts = Arc::clone(&attempts);
                async move {
                    while !stop.load(std::sync::atomic::Ordering::Acquire) {
                        attempts.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if let Ok(pass) = root.try_issue_background_semantic_pass() {
                            pass.run(|_, _| Box::pin(async { Ok(()) })).await?;
                        }
                        tokio::task::yield_now().await;
                    }
                    Ok::<_, crate::durability::DurabilityError>(())
                }
            });
            assert_eq!(
                held.return_to_pool_observed_until(Instant::now() + DB_PASS_DEADLINE)
                    .await,
                sqlx::pool::PoolConnectionReturnDisposition::ReturnedToIdle,
            );
            barrier.0.notified().await;
            barrier.1.notify_one();
            release.notified().await;
            stop.store(true, std::sync::atomic::Ordering::Release);
            background.await??;
            assert!(attempts.load(std::sync::atomic::Ordering::Relaxed) > 0);
            return Ok::<_, Box<dyn std::error::Error>>(());
        }
        barrier.0.notified().await;
        let mut held = h.root.try_acquire_ready()?;
        barrier.1.notify_one();
        if expire {
            release.notified().await;
        } else {
            tokio::task::yield_now().await;
        }
        assert_eq!(
            held.return_to_pool_observed_until(Instant::now() + DB_PASS_DEADLINE)
                .await,
            sqlx::pool::PoolConnectionReturnDisposition::ReturnedToIdle,
        );
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let peer = async {
        if ambiguous {
            use tokio::io::AsyncReadExt;
            let mut bytes = Vec::new();
            client.read_to_end(&mut bytes).await?;
            assert!(bytes.is_empty());
            return Ok::<_, Box<dyn std::error::Error>>(());
        }
        let first = read_frame(&mut client).await?;
        let first = crate::foundation::decode_wire_envelope(&first).map_err(debug)?;
        if expire {
            assert_eq!(first.message_type(), MessageType::ProtocolError);
            assert_eq!(first.connection_generation(), 0);
            let error =
                oteryn_protocol_oteryn::decode_protocol_error(first.payload()).map_err(debug)?;
            assert_eq!(error.error_code, 1051);
            assert!(
                matches!(read_frame(&mut client).await, Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof)
            );
        } else {
            assert_eq!(first.message_type(), MessageType::ServerAccepted);
            loop {
                let frame = read_frame(&mut client).await?;
                let envelope = crate::foundation::decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() == MessageType::SnapshotCommit {
                    break;
                }
                assert_ne!(envelope.message_type(), MessageType::ProtocolError);
            }
            drop(client);
        }
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (connected, held, peer) =
        tokio::time::timeout(ROOT_RECOVERY_WINDOW + Duration::from_secs(3), async {
            tokio::join!(connect, holding, peer)
        })
        .await?;
    let (end, recovery) = connected?;
    held?;
    peer?;
    let receipts: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_durability_fresh_admission_receipts")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(
        receipts, 1,
        "the expired committed join preserves its original grant receipt"
    );
    if ambiguous {
        let mut pending = recovery.ok_or("fresh COMMIT lost its reconciliation owner")?;
        assert!(!pending.committed && pending.source.runtime_actor.is_none());
        let ended = pending.source;
        let settled = owner.settle_unpublished_join(&mut pending, ended).await
            .map_err(|()| "reconcile ambiguous COMMIT")?;
        let retried = owner.settle_unpublished_join(&mut pending, ended).await
            .map_err(|()| "retry after the reservation was consumed")?;
        assert_eq!(settled.game_session_id, pending.source.game_session_id);
        assert!(settled.runtime_actor.is_some() && settled.item_fence.is_some());
        assert_eq!(retried.runtime_actor, settled.runtime_actor);
        assert_eq!(retried.item_fence, settled.item_fence);
        return Ok(());
    }
    if let (ConnectionEnd::AdmittedThenDisconnected(ended), Some(mut pending)) = (end, recovery) {
        let ended = owner
            .settle_unpublished_join(&mut pending, ended)
            .await
            .map_err(|()| "settle committed join")?;
        assert_eq!(
            owner.lose_control(ended, Duration::ZERO, None).await,
            crate::gameplay_transport::connection::ControlLossResult::Recorded,
        );
        let token = super::house_transfer_fixtures::RecoverySource::token(92)?;
        let resumed = super::house_transfer_fixtures::resume_same_session(
            &owner,
            ended.game_session_id,
            &token,
            92,
            &[],
        )
        .await?;
        assert_eq!(resumed.runtime_actor, ended.runtime_actor);
        assert_eq!(resumed.game_session_id, ended.game_session_id);
        assert!(resumed.continuity.connection_generation > ended.continuity.connection_generation);
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let serving = async {
            let deadline = tokio::time::Instant::now() + ROOT_RECOVERY_WINDOW;
            let end =
                serve_admitted_by(&mut server, resumed, &owner, IDLE_LIVENESS, Some(deadline))
                    .await;
            drop(server);
            end
        };
        let reading = async {
            loop {
                let frame = read_frame(&mut client).await?;
                let envelope = crate::foundation::decode_wire_envelope(&frame).map_err(debug)?;
                assert_ne!(envelope.message_type(), MessageType::ProtocolError);
                if envelope.message_type() == MessageType::SnapshotCommit {
                    break;
                }
            }
            drop(client);
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (end, result) = tokio::time::timeout(ROOT_RECOVERY_WINDOW, async {
            tokio::join!(serving, reading)
        })
        .await?;
        result?;
        assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)));
        let rows: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_durability_reconnect_sessions")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(rows, 1, "reconnect preserves one durable controller");
    }
    Ok(())
}
