//! Readiness publication against the actual durable runtime guard.
use super::*;

pub(super) async fn seed_readiness_issuance(
    h: &crate::bestiary_postgres_harness::Harness,
    scope: RuntimeScopeRefV1,
) -> crate::bestiary_postgres_harness::TestResult {
    let channel = scope.channel_id().ok_or("expected Channel scope")?;
    sqlx::query(
        "INSERT INTO game_content_activations
         (world_id, channel_id, activation_sequence, server_artifact_digest,
          client_artifact_digest, frame_binding_digest, issued_by, issued_at)
         VALUES (encode($1, 'hex')::uuid, encode($2, 'hex')::uuid, 1, $3, $3, $3, session_user, 0)",
    )
    .bind(scope.world_id().as_bytes().as_slice())
    .bind(channel.as_bytes().as_slice())
    .bind([1_u8; 32].as_slice())
    .execute(&h.pool)
    .await?;
    Ok(())
}

#[test]
fn readiness_publish_refuses_activation_issued_only_for_another_channel()
-> crate::bestiary_postgres_harness::TestResult {
    use crate::bestiary_postgres_harness::{self as fixture, Harness, TestResult, debug};
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            fixture::runtime().map_err(debug)?.block_on(async {
                let h = Harness::create_with_admission_seed(admin, "readiness_exact_activation", false, false).await?;
                let result: TestResult = async {
                    let scope = fixture::scope()?;
                    let channel = scope.channel_id().ok_or("expected Channel scope")?;
                    let mut other_channel = *channel.as_bytes();
                    other_channel[15] ^= 0x80;
                    seed_readiness_issuance(
                        &h,
                        RuntimeScopeRefV1::channel(
                            scope.world_id(),
                            ChannelId::decode(&other_channel).map_err(debug)?,
                        ),
                    ).await?;

                    let mut config = NodeConfig::parse(super::super::config::tests::NODE.as_bytes())?;
                    config.readiness.source_authority = "game-runtime-publisher".into();
                    let readiness = Readiness { root: &h.root, proof: &h.node, scope, generation: 1, activation_sequence: 1, config: &config };
                    let published = readiness.publish(true, None).await;
                    assert!(
                        matches!(published, Err(BootError::ContentActivation("no issuance for ready scope"))),
                        "{published:?}"
                    );
                    let ready: bool = sqlx::query_scalar(
                        "SELECT EXISTS (SELECT 1 FROM game_durability_admission_runtime_guards WHERE ready)",
                    ).fetch_one(&h.pool).await?;
                    assert!(!ready, "a foreign activation must never publish ready");
                    Ok(())
                }.await;
                h.cleanup().await?;
                result
            }).map_err(debug)
        })?
        .join().map_err(|_| "readiness activation scenario panicked")?
        .map_err(Into::into)
}

#[test]
fn readiness_publish_refuses_a_superseded_activation_sequence()
-> crate::bestiary_postgres_harness::TestResult {
    use crate::bestiary_postgres_harness::{self as fixture, Harness, TestResult, debug};
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            fixture::runtime().map_err(debug)?.block_on(async {
                let h = Harness::create_with_admission_seed(
                    admin, "readiness_superseded", false, false,
                ).await?;
                let result: TestResult = async {
                    let scope = fixture::scope()?;
                    seed_readiness_issuance(&h, scope).await?;
                    let mut config = NodeConfig::parse(super::super::config::tests::NODE.as_bytes())?;
                    config.readiness.source_authority = "game-runtime-publisher".into();
                    let readiness = Readiness {
                        root: &h.root, proof: &h.node, scope, generation: 1, activation_sequence: 1, config: &config,
                    };
                    // The issuer can advance the sequence without changing any digest.
                    let inserted = sqlx::query(
                        "INSERT INTO game_content_activations
                         (world_id, channel_id, activation_sequence, previous_sequence,
                          server_artifact_digest, client_artifact_digest, frame_binding_digest,
                          issued_by, issued_at)
                         SELECT world_id, channel_id, 2, activation_sequence,
                                server_artifact_digest, client_artifact_digest, frame_binding_digest,
                                session_user, 1 FROM game_content_activations
                         WHERE world_id = encode($1, 'hex')::uuid
                           AND channel_id = encode($2, 'hex')::uuid AND activation_sequence = 1",
                    )
                    .bind(scope.world_id().as_bytes().as_slice())
                    .bind(scope.channel_id().ok_or("expected Channel scope")?.as_bytes().as_slice())
                    .execute(&h.pool).await?;
                    assert_eq!(inserted.rows_affected(), 1);
                    let published = readiness.publish(true, None).await;
                    assert!(matches!(published, Err(BootError::ContentActivation(_))), "{published:?}");
                    let ready: bool = sqlx::query_scalar(
                        "SELECT EXISTS (SELECT 1 FROM game_durability_admission_runtime_guards WHERE ready)",
                    ).fetch_one(&h.pool).await?;
                    assert!(!ready, "sequence one must never publish against sequence two");
                    readiness.publish(false, None).await.map_err(debug)?;
                    let current = Readiness { activation_sequence: 2, ..readiness };
                    current.publish(true, None).await.map_err(debug)?;
                    Ok(())
                }.await;
                h.cleanup().await?;
                result
            }).map_err(debug)
        })?
        .join().map_err(|_| "superseded readiness scenario panicked")?
        .map_err(Into::into)
}

#[test]
fn readiness_publish_boot_database_errors_are_bounded()
-> crate::bestiary_postgres_harness::TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| readiness_retry_scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "readiness retry scenario panicked")?
        .map_err(Into::into)
}

fn readiness_retry_scenario() -> crate::bestiary_postgres_harness::TestResult {
    use crate::bestiary_postgres_harness::{self as fixture, Harness};
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    fixture::runtime()?.block_on(async {
        let h = Harness::create(admin, "readiness_retry_budget", true).await?;
        let mut config = NodeConfig::parse(super::super::config::tests::NODE.as_bytes())?;
        config.readiness.source_authority = "game-runtime-publisher".into();
        let readiness = Readiness {
            root: &h.root, proof: &h.node, scope: fixture::fence(1)?.runtime_scope,
            generation: 1, activation_sequence: 1, config: &config,
        };
        seed_readiness_issuance(&h, readiness.scope).await?;
        readiness.prepare(true, None).await.map_err(|error| format!("{error:?}"))?;
        sqlx::raw_sql("CREATE SEQUENCE readiness_failed_attempts; GRANT USAGE ON SEQUENCE readiness_failed_attempts TO PUBLIC; CREATE FUNCTION fail_readiness_publication() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN PERFORM nextval('readiness_failed_attempts'); RAISE EXCEPTION 'injected readiness publication outage'; END $$; CREATE TRIGGER fail_readiness_publication BEFORE INSERT ON game_durability_admission_guard_history FOR EACH ROW EXECUTE FUNCTION fail_readiness_publication()")
            .execute(&h.pool).await?;
        let result = tokio::time::timeout(Duration::from_secs(8), readiness.publish(true, None)).await;
        let attempted: bool = sqlx::query_scalar("SELECT is_called FROM readiness_failed_attempts").fetch_one(&h.pool).await?;
        assert!(attempted, "the production publication reached the injected DB error: {result:?}");
        h.cleanup().await?;
        assert!(result.is_ok(), "readiness publication ignored the boot budget");
        assert!(matches!(result, Ok(Err(BootError::Readiness(_)))));
        Ok(())
    })
}

#[test]
fn readiness_withdrawal_precedes_scheduled_holder_work()
-> crate::bestiary_postgres_harness::TestResult {
    use super::{NodeConfig, Readiness, SHUTDOWN_BUDGET};
    use crate::bestiary_postgres_harness as fixture;
    use crate::durability::{CheckoutOutcome, DurabilityRoot};
    use std::future::{Future, poll_fn};
    use std::task::Poll;

    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            fixture::runtime()
                .map_err(fixture::debug)?
                .block_on(async {
                    let h = fixture::Harness::create(admin, "withdrawal_holder", false).await?;
                    let result: fixture::TestResult = async {
                        let mut config =
                            NodeConfig::parse(super::super::config::tests::NODE.as_bytes())?;
                        config.readiness.source_authority = "game-runtime-publisher".into();
                        let readiness = Readiness {
                            root: &h.root,
                            proof: &h.node,
                            scope: fixture::scope()?,
                            generation: 1,
                            activation_sequence: 1,
                            config: &config,
                        };
                        seed_readiness_issuance(&h, readiness.scope).await?;
                        h.root.await_ready().await?;
                        let CheckoutOutcome::Acquired(occupied) =
                            h.root.checkout_semantic_pass().checkout_outcome()
                        else {
                            return Err("expected the ready holder for the fixture".into());
                        };
                        let deadline = tokio::time::Instant::now() + SHUTDOWN_BUDGET;
                        let mut withdrawal =
                            std::pin::pin!(readiness.publish(false, Some(deadline)));
                        poll_fn(|context| {
                            assert!(withdrawal.as_mut().poll(context).is_pending());
                            Poll::Ready(())
                        })
                        .await;
                        occupied.run(|_, _| Box::pin(async { Ok(()) })).await?;
                        assert!(h.root.is_ready(), "occupied holder returned");
                        let background = DurabilityRoot::with_background_holder(async {
                            matches!(
                                h.root.checkout_semantic_pass().checkout_outcome(),
                                CheckoutOutcome::Busy(_)
                            )
                        })
                        .await;
                        assert!(background, "background checkout must yield to withdrawal");
                        withdrawal.await.map_err(fixture::debug)?;
                        let ready: bool = sqlx::query_scalar(
                            "SELECT ready FROM game_durability_admission_runtime_guards",
                        )
                        .fetch_one(&h.pool)
                        .await?;
                        assert!(!ready);
                        Ok(())
                    }
                    .await;
                    h.cleanup().await?;
                    result
                })
                .map_err(fixture::debug)
        })?
        .join()
        .map_err(|_| "readiness withdrawal test thread failed")??;
    Ok(())
}

/// A node with two Channels is ready with both or with none.
#[test]
fn readiness_of_two_channels_is_published_and_withdrawn_together()
-> crate::bestiary_postgres_harness::TestResult {
    use crate::bestiary_postgres_harness::{self as fixture, Harness, TestResult, debug};
    use crate::durability::runtime_scope_assignment::{
        AssignmentCommand, AssignmentOutcome, AssignmentRequest, ControlActor, OperationKey,
    };
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            fixture::runtime().map_err(debug)?.block_on(async {
                let h = Harness::create_with_admission_seed(
                    admin, "readiness_two_channels", false, false,
                ).await?;
                let result: TestResult = async {
                    let first = fixture::scope()?;
                    let mut other = *first.channel_id().ok_or("expected Channel scope")?.as_bytes();
                    other[15] ^= 0x80;
                    let second = RuntimeScopeRefV1::channel(
                        first.world_id(), ChannelId::decode(&other).map_err(debug)?,
                    );
                    sqlx::query(
                        "INSERT INTO game_control_scope_grants
                         VALUES (session_user, encode($1, 'hex')::uuid, encode($2, 'hex')::uuid, 1)",
                    )
                    .bind(first.world_id().as_bytes().as_slice())
                    .bind(other.as_slice())
                    .execute(&h.pool).await?;
                    let assigned = h.writer.submit(&AssignmentRequest {
                        operation_key: OperationKey::from_bytes([84; 32]),
                        actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
                        command: AssignmentCommand::Assign { scope: second, target: h.node.fact() },
                    }).await.map_err(debug)?;
                    assert!(matches!(assigned, AssignmentOutcome::Committed(_)), "{assigned:?}");

                    let mut config = NodeConfig::parse(super::super::config::tests::NODE.as_bytes())?;
                    config.readiness.source_authority = "game-runtime-publisher".into();
                    let channels = [first, second].map(|scope| BootReadiness {
                        channel: Readiness {
                            root: &h.root, proof: &h.node, scope, generation: 1,
                            activation_sequence: 1, config: &config,
                        },
                        activity: None,
                    });
                    let ready = async || -> TestResult<i64> {
                        Ok(sqlx::query_scalar(
                            "SELECT count(*) FROM game_durability_admission_runtime_guards WHERE ready",
                        ).fetch_one(&h.pool).await?)
                    };
                    let budget = || tokio::time::Instant::now() + SHUTDOWN_BUDGET;

                    // The second Channel cannot be published, so the first is taken back.
                    seed_readiness_issuance(&h, first).await?;
                    channels[0].publish().await.map_err(debug)?;
                    assert_eq!(ready().await?, 1);
                    assert!(channels[1].publish().await.is_err());
                    let withdrawn = channel_set::withdraw(channels.iter(), budget()).await;
                    assert_eq!(withdrawn.len(), 2);
                    assert!(withdrawn[0].0.is_ok());
                    assert_eq!(ready().await?, 0);

                    seed_readiness_issuance(&h, second).await?;
                    for channel in &channels {
                        channel.publish().await.map_err(debug)?;
                    }
                    assert_eq!(ready().await?, 2);
                    for (channel, activity) in channel_set::withdraw(channels.iter(), budget()).await {
                        channel.map_err(debug)?;
                        activity.map_err(debug)?;
                    }
                    assert_eq!(ready().await?, 0);
                    Ok(())
                }.await;
                h.cleanup().await?;
                result
            }).map_err(debug)
        })?
        .join().map_err(|_| "two Channel readiness scenario panicked")?
        .map_err(Into::into)
}
