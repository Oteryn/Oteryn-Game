//! PostgreSQL proof of a login on a root with several write connections: what it waits for, what
//! it does not wait for, and that an old session writes nothing once a newer one has committed.
use super::*;
use crate::durability::character_progression::observe_session_fence;
use crate::durability::db::pass_locks::{PassKey, PassKeys};
use crate::durability::db::{
    begin_semantic_transaction, commit_semantic_transaction, lock_admission_relations,
    with_holder_deadline,
};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::{SqlxFailureClass, WriteSettings};
use crate::foundation::{ConnectionGeneration, ScopeOwnershipGeneration};
use std::time::Duration;
use tokio::sync::oneshot;
use tokio::time::Instant;

const STAY: Duration = Duration::from_millis(400);

async fn lanes(login: &Login) -> TestResult<DurabilityRoot> {
    let root = DurabilityRoot::connect_test_runtime(&login.h.database.url)?.with_test_writes(
        WriteSettings {
            connections: 3,
            member_lock: true,
            ..WriteSettings::default()
        },
    )?;
    assert!(root.maintain_ready_once().await?);
    Ok(root)
}

fn character(raw: [u8; 16]) -> PassKeys {
    PassKeys::new([PassKey::Character(raw)])
}

/// A pass of `owner` that keeps its locks until `release` answers.
async fn hold(
    root: &DurabilityRoot,
    owner: PassKeys,
    locked: oneshot::Sender<()>,
    release: oneshot::Receiver<()>,
) -> TestResult {
    let pass = root.issue_owned_pass(owner).await?;
    pass.run(move |holder, deadline| {
        Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            lock_admission_relations(&mut tx).await?;
            let _ = locked.send(());
            let _ = release.await;
            commit_semantic_transaction(tx, deadline).await
        })
    })
    .await?;
    Ok(())
}

#[test]
fn login_runs_beside_another_player_and_waits_for_a_pass_of_its_own_character() -> TestResult {
    run("login_lanes", async |login: &Login| {
        let now = clock(&login.h.pool).await?;
        login.accept(login.trusted(OLD_KEY, 10, now)).await?;
        let prepared = login.prepare(OLD_KEY, 1).await?;
        let root = lanes(login).await?;
        let seal = login.h.recovery.seal_current().map_err(debug)?;
        let authority = root.open_character_authority(&seal).await.map_err(debug)?;

        let (locked, wait) = oneshot::channel();
        let (release, released) = oneshot::channel();
        let (held, committed) =
            tokio::join!(hold(&root, character(id(44)), locked, released), async {
                let _ = wait.await;
                let outcome = login.commit_on(&root, &authority, &prepared, || {}).await;
                let _ = release.send(());
                outcome
            });
        held?;
        let committed = committed?;
        assert!(
            matches!(committed, FreshAdmissionDurableOutcomeV1::Committed(_)),
            "another character's pass must not keep a login out: {committed:?}"
        );

        let (locked, wait) = oneshot::channel();
        let (release, released) = oneshot::channel();
        let (held, again) = tokio::join!(
            hold(&root, character(id(fixture::CHARACTER)), locked, released),
            async {
                let _ = wait.await;
                let mut retry =
                    std::pin::pin!(login.commit_on(&root, &authority, &prepared, || {}));
                let early = tokio::time::timeout(STAY, retry.as_mut()).await;
                assert!(early.is_err(), "a pass of the same character still runs");
                let _ = release.send(());
                retry.await
            }
        );
        held?;
        let again = again?;
        assert!(
            matches!(again, FreshAdmissionDurableOutcomeV1::ExistingCommitted(_)),
            "{again:?}"
        );
        root.close_test_pools().await;
        Ok(())
    })
}

/// 13.5: the value, "not now" and "wrong" are three answers, and a connection that is not free
/// gives only the second one.
#[test]
fn login_that_finds_no_free_connection_is_busy_and_not_refused() -> TestResult {
    run("login_three_answers", async |login: &Login| {
        let now = clock(&login.h.pool).await?;
        login.accept(login.trusted(OLD_KEY, 10, now)).await?;
        let prepared = login.prepare(OLD_KEY, 1).await?;
        let root = lanes(login).await?;
        let seal = login.h.recovery.seal_current().map_err(debug)?;
        let authority = root.open_character_authority(&seal).await.map_err(debug)?;

        let alone = root.issue_ready_semantic_pass().await?;
        let busy = with_holder_deadline(
            Instant::now() + Duration::from_millis(100),
            login.commit_on(&root, &authority, &prepared, || {}),
        )
        .await;
        assert!(
            matches!(&busy, Err(error) if error.is_holder_unavailable()),
            "{busy:?}"
        );
        alone.run(|_, _| Box::pin(async { Ok(()) })).await?;

        let value = login.commit_on(&root, &authority, &prepared, || {}).await?;
        assert!(
            matches!(value, FreshAdmissionDurableOutcomeV1::Committed(_)),
            "{value:?}"
        );
        root.close_test_pools().await;
        Ok(())
    })?;
    run("login_wrong_answer", async |login: &Login| {
        let now = clock(&login.h.pool).await?;
        login.accept(login.trusted(OLD_KEY, 10, now)).await?;
        let prepared = login.prepare(OLD_KEY, 1).await?;
        login
            .accept(Trust {
                trusted: false,
                ..login.trusted(OLD_KEY, 11, now)
            })
            .await?;
        let root = lanes(login).await?;
        let seal = login.h.recovery.seal_current().map_err(debug)?;
        let authority = root.open_character_authority(&seal).await.map_err(debug)?;
        let wrong = login.commit_on(&root, &authority, &prepared, || {}).await?;
        assert!(
            matches!(
                wrong,
                FreshAdmissionDurableOutcomeV1::RejectedStaleAuthority
            ),
            "{wrong:?}"
        );
        root.close_test_pools().await;
        Ok(())
    })
}

/// A write of the session `fence`, stopped between its check and its insert when `stopped` is
/// given. The check reads without a row lock, so only the locks of the owners protect it.
async fn write_as(
    root: &DurabilityRoot,
    login: &Login,
    fence: CurrentCharacterItemFence,
    stopped: Option<oneshot::Sender<()>>,
) -> Result<bool> {
    let node = login.h.node.clone();
    let pass = root
        .issue_owned_pass(character(id(fixture::CHARACTER)))
        .await?;
    pass.run(move |holder, deadline| {
        Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            lock_admission_relations(&mut tx).await?;
            if observe_session_fence(&mut tx, &fence, &node)
                .await?
                .is_err()
            {
                return Ok(false);
            }
            if let Some(stopped) = stopped {
                let _ = stopped.send(());
                tokio::time::sleep(STAY).await;
            }
            sqlx::query("INSERT INTO session_probe DEFAULT VALUES")
                .execute(&mut *tx)
                .await?;
            commit_semantic_transaction(tx, deadline).await?;
            Ok(true)
        })
    })
    .await
}

/// The next connection of the player takes over the session. It returns the writes that were
/// there when it had its locks.
async fn take_over(root: &DurabilityRoot, stays: Option<oneshot::Sender<()>>) -> Result<i64> {
    let pass = root
        .issue_owned_pass(character(id(fixture::CHARACTER)))
        .await?;
    pass.run(move |holder, deadline| {
        Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            lock_admission_relations(&mut tx).await?;
            let seen: i64 = sqlx::query_scalar("SELECT count(*) FROM session_probe")
                .fetch_one(&mut *tx)
                .await?;
            if let Some(stays) = stays {
                let _ = stays.send(());
                tokio::time::sleep(STAY).await;
            }
            sqlx::query(
                "UPDATE game_durability_reconnect_sessions \
                 SET current_generation = current_generation + 1",
            )
            .execute(&mut *tx)
            .await?;
            commit_semantic_transaction(tx, deadline).await?;
            Ok(seen)
        })
    })
    .await
}

/// 13.4: a pass of the old connection is finished before the change of the generation, or it
/// finds the new generation and writes nothing.
#[test]
fn an_old_session_writes_before_its_successor_or_not_at_all() -> TestResult {
    run("login_old_session", async |login: &Login| {
        let now = clock(&login.h.pool).await?;
        login.accept(login.trusted(OLD_KEY, 10, now)).await?;
        let prepared = login.prepare(OLD_KEY, 1).await?;
        let committed = login.commit(&prepared).await?;
        assert!(
            matches!(committed, FreshAdmissionDurableOutcomeV1::Committed(_)),
            "{committed:?}"
        );
        sqlx::query("CREATE TABLE session_probe (id bigint GENERATED ALWAYS AS IDENTITY)")
            .execute(&login.h.pool)
            .await?;
        let session = prepared
            .request
            .operation()
            .authorization
            .initial_commit()
            .map_err(debug)?;
        let fence = |generation: u64| -> TestResult<CurrentCharacterItemFence> {
            Ok(CurrentCharacterItemFence {
                character_id: crate::domain::CharacterId::from_bytes(
                    *session.character_id().as_bytes(),
                )
                .map_err(debug)?,
                game_session_id: session.game_session_id(),
                connection_generation: ConnectionGeneration::new(generation).map_err(debug)?,
                character_lease_generation: session.character_lease_generation(),
                runtime_scope: RuntimeScopeRefV1::channel(session.world_id(), session.channel_id()),
                scope_ownership_generation: ScopeOwnershipGeneration::new(
                    session.scope_ownership_generation(),
                )
                .map_err(debug)?,
            })
        };
        let (first, second, third) = (fence(1)?, fence(2)?, fence(3)?);
        let root = lanes(login).await?;

        // The old session checked first: its successor waits for the write.
        let (stopped, wait) = oneshot::channel();
        let (wrote, seen) = tokio::join!(write_as(&root, login, first, Some(stopped)), async {
            let _ = wait.await;
            take_over(&root, None).await
        });
        assert!(wrote?);
        assert_eq!(seen?, 1, "the successor starts after the write it follows");

        // The successor was first: the old session reads the new generation after its wait.
        let (stays, wait) = oneshot::channel();
        let (seen, wrote) = tokio::join!(take_over(&root, Some(stays)), async {
            let _ = wait.await;
            write_as(&root, login, second, None).await
        });
        assert_eq!(seen?, 1);
        assert!(!wrote?, "the old session wrote after its successor");
        assert_eq!(login.h.count("session_probe").await?, 1);
        assert!(write_as(&root, login, third, None).await?);
        root.close_test_pools().await;
        Ok(())
    })
}

#[test]
fn a_lost_deadlock_is_busy_only_beside_other_write_connections() -> TestResult {
    run("login_deadlock", async |login: &Login| {
        let deadlock = || Err::<(), _>(DurabilityError::Database(SqlxFailureClass::Deadlock));
        assert!(matches!(
            login.h.root.busy_after_deadlock(deadlock()),
            Err(DurabilityError::Database(SqlxFailureClass::Deadlock))
        ));
        let root = lanes(login).await?;
        assert!(matches!(
            root.busy_after_deadlock(deadlock()),
            Err(DurabilityError::HolderBusy(_))
        ));
        assert!(matches!(root.busy_after_deadlock(Ok(1)), Ok(1)));
        root.close_test_pools().await;
        Ok(())
    })
}
