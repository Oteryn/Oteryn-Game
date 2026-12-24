// Several write connections (`db/write_lanes.rs`, `db/slot_fence.rs`): each guarantee is made to
// fail when the lock or the gate behind it is removed.

use super::channel_save::{ChannelSaveKeys, ChannelSaveOutcome};
use super::pass_locks::{PassKey, PassKeys};

const LOCKED_FOR: Duration = Duration::from_millis(400);

async fn lane_root(url: &str, connections: u32) -> Result<super::DurabilityRoot, Box<dyn Error>> {
    let root = super::DurabilityRoot::connect_test_runtime_with_slot(url, 131)?.with_test_writes(
        super::WriteSettings {
            connections,
            member_lock: connections > 1,
            ..super::WriteSettings::default()
        },
    )?;
    if !root.maintain_ready_once().await? {
        return Err("the holder was not established".into());
    }
    Ok(root)
}

async fn lane_probe(url: &str) -> TestResult {
    let mut admin = PgConnection::connect(url).await?;
    admin
        .execute("CREATE TABLE lane_probe (id bigint NOT NULL)")
        .await?;
    admin.close().await?;
    Ok(())
}

fn owner(raw: u64) -> PassKey {
    PassKey::Character(uuid_v7(raw))
}

type Locked = tokio::sync::oneshot::Sender<()>;

/// Lock the owners of the pass, count the rows, stay for the time given, insert `id`, commit.
/// Two passes that lock out each other cannot both read before the other one writes.
async fn counted(
    pass: super::IssuedSemanticPass,
    id: i64,
    stay: Option<(Locked, Duration)>,
) -> Result<i64, crate::durability::DurabilityError> {
    pass.run(move |holder, deadline| {
        Box::pin(async move {
            let mut tx = super::begin_semantic_transaction(holder, deadline).await?;
            super::lock_admission_relations(&mut tx).await?;
            let seen: i64 = sqlx::query_scalar("SELECT count(*) FROM lane_probe")
                .fetch_one(&mut *tx)
                .await?;
            if let Some((locked, time)) = stay {
                let _ = locked.send(());
                tokio::time::sleep(time).await;
            }
            sqlx::query("INSERT INTO lane_probe (id) VALUES ($1)")
                .bind(id)
                .execute(&mut *tx)
                .await?;
            super::commit_semantic_transaction(tx, deadline).await?;
            Ok(seen)
        })
    })
    .await
}

/// Run a pass of `first` that stays, and a pass of `second` from the moment the first one has its
/// locks. The rows that the second one saw.
async fn seen_beside(
    root: &super::DurabilityRoot,
    first: PassKeys,
    second: PassKeys,
) -> Result<i64, crate::durability::DurabilityError> {
    let (locked, wait) = tokio::sync::oneshot::channel();
    let pass = root.issue_owned_pass(first).await?;
    let (_, seen) = tokio::try_join!(counted(pass, 1, Some((locked, LOCKED_FOR))), async {
        // An error here is the first pass's own, which the join reports.
        let _ = wait.await;
        counted(root.issue_owned_pass(second).await?, 2, None).await
    },)?;
    Ok(seen)
}

#[test]
fn passes_of_two_characters_run_beside_each_other_and_of_one_after_each_other() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("lanes_owner_lock").await?;
        lane_probe(&url).await?;
        let root = lane_root(&url, 3).await?;
        let apart =
            seen_beside(&root, PassKeys::new([owner(1)]), PassKeys::new([owner(2)])).await?;
        assert_eq!(apart, 0, "another character waits for nobody");
        let same = seen_beside(
            &root,
            PassKeys::new([owner(1), owner(3)]),
            PassKeys::new([owner(2), owner(3)]),
        )
        .await?;
        assert_eq!(
            same, 3,
            "the second pass of a character reads what the first one wrote"
        );
        eprintln!("HOLDER_PG lanes_owner_lock");
        root.close_test_pools().await;
        database.cleanup(&root.pool).await
    })
}

#[test]
fn a_pass_without_owners_runs_alone_and_no_later_pass_goes_ahead_of_it() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("lanes_alone").await?;
        lane_probe(&url).await?;
        let root = lane_root(&url, 4).await?;
        let soon = || tokio::time::Instant::now() + Duration::from_millis(100);
        let first = root.issue_owned_pass(PassKeys::new([owner(1)])).await?;
        let second = root.issue_owned_pass(PassKeys::new([owner(2)])).await?;
        assert!(
            root.try_issue_semantic_pass().is_err(),
            "a pass that can touch every row must not run beside the others"
        );
        assert!(
            root.issue_owned_pass_by(
                PassKeys::new([owner(3)]),
                super::LaneUse::CommitFirst,
                soon()
            )
            .await
            .is_err(),
            "a later pass must not keep the refused one out"
        );
        assert_eq!(counted(first, 1, None).await?, 0);
        assert!(
            root.try_issue_semantic_pass().is_err(),
            "one of the group still runs"
        );
        assert_eq!(counted(second, 2, None).await?, 1);
        let alone = root.issue_ready_semantic_pass().await?;
        assert!(
            root.issue_owned_pass_by(
                PassKeys::new([owner(3)]),
                super::LaneUse::CommitFirst,
                soon()
            )
            .await
            .is_err(),
            "nobody runs beside a pass that is alone"
        );
        assert_eq!(counted(alone, 3, None).await?, 2);
        eprintln!("HOLDER_PG lanes_alone");
        root.close_test_pools().await;
        database.cleanup(&root.pool).await
    })
}

/// The COMMIT of one save goes on in the server after its caller has given up. The next pass of
/// an owner of that save runs on the other connection and must wait for the end of the old one.
/// An item has no lock in the database, so only the gate can keep that pass back.
#[test]
fn a_save_after_a_lost_commit_waits_on_the_other_connection_too() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("lanes_lost_commit").await?;
        lane_probe(&url).await?;
        let mut admin = PgConnection::connect(&url).await?;
        sqlx::raw_sql(
            "CREATE FUNCTION lane_probe_slow() RETURNS trigger LANGUAGE plpgsql AS \
             $$ BEGIN IF NEW.id = 99 THEN PERFORM pg_sleep(1.2); END IF; RETURN NULL; END $$; \
             CREATE CONSTRAINT TRIGGER lane_probe_slow AFTER INSERT ON lane_probe \
             DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION lane_probe_slow();",
        )
        .execute(&mut admin)
        .await?;
        admin.close().await?;
        let root = lane_root(&url, 2).await?;
        let scope = RuntimeScopeRefV1::channel(world(12)?, channel(13)?);
        let item = crate::domain::ItemInstanceId::from_bytes(uuid_v7(70)).map_err(|_| "item id")?;
        let keys = ChannelSaveKeys::new(scope, vec![character(11)?], vec![item])?;
        let lost = root
            .run_channel_save(
                &keys,
                tokio::time::Instant::now() + Duration::from_millis(600),
                |tx| {
                    Box::pin(async move {
                        // The server finishes this COMMIT whatever the client's deadline is.
                        sqlx::raw_sql(
                            "SET LOCAL transaction_timeout = 0; SET LOCAL statement_timeout = 0; \
                             INSERT INTO lane_probe (id) VALUES (99)",
                        )
                        .execute(&mut **tx)
                        .await?;
                        Ok(())
                    })
                },
            )
            .await;
        assert!(matches!(lost, ChannelSaveOutcome::Unknown), "{lost:?}");

        let other = root.issue_owned_pass(PassKeys::new([owner(21)])).await?;
        assert_eq!(
            counted(other, 1, None).await?,
            0,
            "the old COMMIT still runs"
        );
        assert!(
            root.try_issue_semantic_pass().is_err(),
            "a pass that names no owner could meet the lost transaction"
        );
        let next = root
            .issue_owned_pass(PassKeys::new([owner(22), PassKey::Item(uuid_v7(70))]))
            .await?;
        assert_eq!(
            counted(next, 2, None).await?,
            2,
            "the next pass of the item reads the final answer of the lost save"
        );
        let repeated = root
            .run_channel_save(
                &keys,
                tokio::time::Instant::now() + Duration::from_secs(2),
                |tx| {
                    Box::pin(async move {
                        let saved: bool = sqlx::query_scalar(
                            "SELECT EXISTS (SELECT FROM lane_probe WHERE id = 99)",
                        )
                        .fetch_one(&mut **tx)
                        .await?;
                        Ok(saved)
                    })
                },
            )
            .await;
        assert!(
            matches!(repeated, ChannelSaveOutcome::Committed(true)),
            "{repeated:?}"
        );
        eprintln!("HOLDER_PG lanes_lost_commit");
        root.close_test_pools().await;
        database.cleanup(&root.pool).await
    })
}

/// Only the holder of the old process is lost. Its slot lock is free, but one of its other
/// connections still writes, so a new process must not start yet.
#[test]
fn a_new_owner_of_the_slot_waits_for_every_connection_of_the_old_one() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("lanes_slot_members").await?;
        lane_probe(&url).await?;
        let old = lane_root(&url, 2).await?;
        let pass = old.issue_owned_pass(PassKeys::new([owner(1)])).await?;
        let new = super::DurabilityRoot::connect_test_runtime_with_slot(&url, 131)?
            .with_test_writes(super::WriteSettings {
                connections: 2,
                member_lock: true,
                ..super::WriteSettings::default()
            })?;
        let (locked, wait) = tokio::sync::oneshot::channel();
        let (_, (ended, early)) = tokio::try_join!(
            counted(pass, 1, Some((locked, Duration::from_millis(1_200)))),
            async {
                let _ = wait.await;
                let mut admin = PgConnection::connect(&url).await?;
                let ended: i64 = sqlx::query_scalar(
                    "SELECT count(*) FILTER (WHERE pg_terminate_backend(pid)) FROM pg_locks \
                     WHERE locktype = 'advisory' AND classid = 1330923602 AND objid = 131 \
                       AND database = (SELECT oid FROM pg_database \
                                        WHERE datname = current_database())",
                )
                .fetch_one(&mut admin)
                .await?;
                admin.close().await?;
                let deadline = tokio::time::Instant::now() + Duration::from_millis(600);
                Ok((ended, new.await_ready_by(deadline).await.is_ok()))
            },
        )?;
        assert_eq!(ended, 1, "the holder of the old process has the slot lock");
        assert!(!early, "the old process still had an open transaction");
        old.close_test_pools().await;
        new.await_ready().await?;
        let after = new.issue_owned_pass(PassKeys::new([owner(1)])).await?;
        assert_eq!(counted(after, 2, None).await?, 1);
        eprintln!("HOLDER_PG lanes_slot_members");
        new.close_test_pools().await;
        database.cleanup(&new.pool).await
    })
}

#[test]
fn one_write_connection_keeps_every_pass_on_the_holder() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("lanes_default").await?;
        lane_probe(&url).await?;
        let root = lane_root(&url, 1).await?;
        let first = root.issue_owned_pass(PassKeys::new([owner(1)])).await?;
        assert!(first.lane.is_none());
        let refused = root.issue_owned_pass(PassKeys::new([owner(2)])).await;
        assert!(
            matches!(&refused, Err(error) if error.is_holder_unavailable()),
            "a busy holder still refuses at once"
        );
        assert_eq!(counted(first, 1, None).await?, 0);
        eprintln!("HOLDER_PG lanes_default");
        root.close_test_pools().await;
        database.cleanup(&root.pool).await
    })
}
