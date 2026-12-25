// Several write connections (`db/write_lanes.rs`, `db/slot_fence.rs`): each guarantee is made to
// fail when the lock or the gate behind it is removed.

use super::channel_save::{ChannelSaveKeys, ChannelSaveOutcome};
use super::pass_locks::{PassKey, PassKeys};

const LOCKED_FOR: Duration = Duration::from_millis(400);

async fn lane_root(url: &str, connections: u32) -> Result<super::DurabilityRoot, Box<dyn Error>> {
    lane_root_of(url, 131, connections).await
}

/// The root of another process on the same database when `slot` differs.
async fn lane_root_of(
    url: &str,
    slot: i32,
    connections: u32,
) -> Result<super::DurabilityRoot, Box<dyn Error>> {
    let root = super::DurabilityRoot::connect_test_runtime_with_slot(url, slot)?.with_test_writes(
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

/// Two Channel processes with one write connection each: a save of the one does not wait for a
/// save of the other, the passes of one Character still do, and so does a pass that locks the
/// relations for itself, as every pass of an older version does.
#[test]
fn two_processes_with_one_connection_each_save_beside_each_other() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("lanes_two_processes").await?;
        lane_probe(&url).await?;
        let (one, two) = (
            lane_root_of(&url, 131, 1).await?,
            lane_root_of(&url, 132, 1).await?,
        );
        // Who comes second, what it is, and what it sees of the two rows of each round.
        for (round, (other, alone, expected)) in [(2, false, 0), (1, false, 3), (2, true, 5)]
            .into_iter()
            .enumerate()
        {
            let round = i64::try_from(round)?;
            let (locked, wait) = tokio::sync::oneshot::channel();
            let first = one.issue_owned_pass(PassKeys::new([owner(1)])).await?;
            let (_, seen) = tokio::try_join!(
                counted(first, 2 * round, Some((locked, LOCKED_FOR))),
                async {
                    let _ = wait.await;
                    let pass = if alone {
                        two.issue_ready_semantic_pass().await?
                    } else {
                        two.issue_owned_pass(PassKeys::new([owner(other)])).await?
                    };
                    counted(pass, 2 * round + 1, None).await
                }
            )?;
            assert_eq!(seen, expected, "round {round}");
        }
        // The other way round: the older process first.
        let (locked, wait) = tokio::sync::oneshot::channel();
        let old = two.issue_ready_semantic_pass().await?;
        let (_, seen) = tokio::try_join!(counted(old, 6, Some((locked, LOCKED_FOR))), async {
            let _ = wait.await;
            let pass = one.issue_owned_pass(PassKeys::new([owner(1)])).await?;
            counted(pass, 7, None).await
        })?;
        assert_eq!(seen, 7, "it waits for the pass that is alone");
        eprintln!("HOLDER_PG lanes_two_processes");
        one.close_test_pools().await;
        two.close_test_pools().await;
        database.cleanup(&one.pool).await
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
        let keys = save_keys(&[70])?;
        let lost = root
            .run_channel_save(
                &keys,
                tokio::time::Instant::now() + Duration::from_millis(600),
                |tx| {
                    Box::pin(async move {
                        super::lock_admission_relations(tx).await?;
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
                        super::lock_admission_relations(tx).await?;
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

/// The same for a process with one write connection and no member lock. It names what it waits
/// for, and after it the old process opens no connection again.
#[test]
fn a_process_without_the_member_lock_waits_for_the_members_too() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("lanes_slot_plain").await?;
        let old = lane_root(&url, 2).await?;
        let side = old.slot_member().pool(side_settings(), url.parse()?);
        let writing = side.acquire().await?;
        let mut admin = PgConnection::connect(&url).await?;
        let ended: i64 = sqlx::query_scalar(
            "SELECT count(*) FILTER (WHERE pg_terminate_backend(pid)) FROM pg_locks \
             WHERE locktype = 'advisory' AND classid = 1330923602 AND objid = 131 \
               AND database = (SELECT oid FROM pg_database WHERE datname = current_database())",
        )
        .fetch_one(&mut admin)
        .await?;
        admin.close().await?;
        assert_eq!(ended, 1, "the holder of the old process has the slot lock");
        let new = super::DurabilityRoot::connect_test_runtime_with_slot(&url, 131)?;
        let deadline = tokio::time::Instant::now() + Duration::from_millis(600);
        assert!(new.await_ready_by(deadline).await.is_err());
        assert_eq!(new.holder_step(), "recovering_slot_members");
        writing.close().await?;
        new.await_ready().await?;
        assert!(side.acquire().await.is_err());
        eprintln!("HOLDER_PG lanes_slot_plain");
        side.close().await;
        old.close_test_pools().await;
        new.close_test_pools().await;
        database.cleanup(&new.pool).await
    })
}

/// Player 1 hits player 2 in one process and player 2 hits player 1 in another one. Each pass
/// writes the row of its own attacker first, so without the common order of their owners the
/// server would end one of them as a deadlock.
#[test]
fn two_players_who_hit_each_other_in_two_processes_do_not_deadlock() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("lanes_both_ways").await?;
        let mut admin = PgConnection::connect(&url).await?;
        sqlx::raw_sql(
            "CREATE TABLE lane_players (id bigint PRIMARY KEY, hits bigint NOT NULL); \
             INSERT INTO lane_players VALUES (1, 0), (2, 0);",
        )
        .execute(&mut admin)
        .await?;
        for (connections, slots) in [(1, [131, 132]), (2, [133, 134])] {
            let one = lane_root_of(&url, slots[0], connections).await?;
            let two = lane_root_of(&url, slots[1], connections).await?;
            for _ in 0..10 {
                tokio::try_join!(hit(&one, 1, 2), hit(&two, 2, 1))?;
            }
            one.close_test_pools().await;
            two.close_test_pools().await;
        }
        let hits: Vec<i64> = sqlx::query_scalar("SELECT hits FROM lane_players ORDER BY id")
            .fetch_all(&mut admin)
            .await?;
        assert_eq!(hits, [40, 40]);
        admin.close().await?;
        eprintln!("HOLDER_PG lanes_both_ways");
        let last = lane_root(&url, 1).await?;
        last.close_test_pools().await;
        database.cleanup(&last.pool).await
    })
}

/// One hit: the row of the attacker, a while, the row of the target.
async fn hit(
    root: &super::DurabilityRoot,
    attacker: i64,
    target: i64,
) -> Result<(), crate::durability::DurabilityError> {
    let players = [attacker, target].map(|id| uuid_v7(id.unsigned_abs()));
    let pass = loop {
        // The pass never waits, and the holder of the last hit may still be on its way back.
        match root
            .checkout_players_pass(&players)
            .await
            .checkout_outcome()
        {
            crate::durability::CheckoutOutcome::Acquired(pass) => break pass,
            crate::durability::CheckoutOutcome::Busy(_) => {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            crate::durability::CheckoutOutcome::Failed(error) => return Err(error),
        }
    };
    pass.run(move |holder, deadline| {
        Box::pin(async move {
            let mut tx = super::begin_semantic_transaction(holder, deadline).await?;
            super::lock_admission_relations(&mut tx).await?;
            for id in [attacker, target] {
                sqlx::query("UPDATE lane_players SET hits = hits + 1 WHERE id = $1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            super::commit_semantic_transaction(tx, deadline).await
        })
    })
    .await
}

/// The chat relay, the analytics spool and the recovery locator write on connections of their own.
/// The next owner of the slot waits for them too, and an old process cannot open one again.
#[test]
fn a_new_owner_of_the_slot_waits_for_a_connection_beside_the_root() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("lanes_slot_side").await?;
        let old = lane_root(&url, 2).await?;
        let member = old.slot_member();
        let side = member.pool(side_settings(), url.parse()?);
        let writing = side.acquire().await?;
        assert!(!member.must_end());
        let mut admin = PgConnection::connect(&url).await?;
        let ended: i64 = sqlx::query_scalar(
            "SELECT count(*) FILTER (WHERE pg_terminate_backend(pid)) FROM pg_locks \
             WHERE locktype = 'advisory' AND classid = 1330923602 AND objid = 131 \
               AND database = (SELECT oid FROM pg_database WHERE datname = current_database())",
        )
        .fetch_one(&mut admin)
        .await?;
        admin.close().await?;
        assert_eq!(ended, 1, "the holder of the old process has the slot lock");
        let new = super::DurabilityRoot::connect_test_runtime_with_slot(&url, 131)?
            .with_test_writes(super::WriteSettings {
                connections: 2,
                member_lock: true,
                ..super::WriteSettings::default()
            })?;
        let deadline = tokio::time::Instant::now() + Duration::from_millis(600);
        assert!(new.await_ready_by(deadline).await.is_err());
        writing.close().await?;
        new.await_ready().await?;
        assert!(side.acquire().await.is_err());
        assert!(member.must_end());
        eprintln!("HOLDER_PG lanes_slot_side");
        side.close().await;
        old.close_test_pools().await;
        new.close_test_pools().await;
        database.cleanup(&new.pool).await
    })
}

fn side_settings() -> sqlx::postgres::PgPoolOptions {
    sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(Duration::from_secs(1))
}

#[test]
fn one_write_connection_keeps_every_pass_on_the_holder() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("lanes_default").await?;
        lane_probe(&url).await?;
        let root = lane_root(&url, 1).await?;
        let first = root.issue_owned_pass(PassKeys::new([owner(1)])).await?;
        assert!(first.lane.is_none());
        assert!(first.keys.is_some(), "it keeps out no other process");
        let refused = root.issue_owned_pass(PassKeys::new([owner(2)])).await;
        assert!(
            matches!(&refused, Err(error) if error.is_holder_unavailable()),
            "a busy holder still refuses at once"
        );
        assert_eq!(counted(first, 1, None).await?, 0);
        let member = root.slot_member();
        let side = member.pool(side_settings(), url.parse()?);
        let locks: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM pg_locks WHERE locktype = 'advisory' AND pid = pg_backend_pid()",
        )
        .fetch_one(&side)
        .await?;
        assert_eq!(locks, 0, "a side connection of one writer takes no lock");
        assert!(!member.must_end());
        side.close().await;
        eprintln!("HOLDER_PG lanes_default");
        root.close_test_pools().await;
        database.cleanup(&root.pool).await
    })
}

fn save_keys(items: &[u64]) -> Result<ChannelSaveKeys, Box<dyn Error>> {
    let items = items
        .iter()
        .map(|raw| crate::domain::ItemInstanceId::from_bytes(uuid_v7(*raw)))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "item id")?;
    let scope = RuntimeScopeRefV1::channel(
        world(12).map_err(|_| "world id")?,
        channel(13).map_err(|_| "channel id")?,
    );
    let character =
        crate::domain::CharacterId::from_bytes(uuid_v7(11)).map_err(|_| "character id")?;
    Ok(ChannelSaveKeys::new(scope, vec![character], items)?)
}

/// Save one row into `lane_probe` and return the rows that were there before it.
async fn counted_save(
    root: &super::DurabilityRoot,
    keys: &ChannelSaveKeys,
    id: i64,
    wait: Duration,
) -> ChannelSaveOutcome<i64> {
    root.run_channel_save(keys, tokio::time::Instant::now() + wait, move |tx| {
        Box::pin(async move {
            super::lock_admission_relations(tx).await?;
            let seen: i64 = sqlx::query_scalar("SELECT count(*) FROM lane_probe")
                .fetch_one(&mut **tx)
                .await?;
            sqlx::query("INSERT INTO lane_probe (id) VALUES ($1)")
                .bind(id)
                .execute(&mut **tx)
                .await?;
            Ok(seen)
        })
    })
    .await
}

/// On one connection a save and a player's action go in the order in which they asked, also when
/// background work started the save: as a background pass it would let the action go first.
#[test]
fn a_save_from_background_work_keeps_its_place_before_a_later_action() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("save_order").await?;
        lane_probe(&url).await?;
        let root = lane_root(&url, 1).await?;
        let running = root.issue_owned_pass(PassKeys::new([owner(1)])).await?;
        let save = tokio::spawn({
            let root = root.clone();
            let keys = save_keys(&[70])?;
            super::DurabilityRoot::with_background_holder(async move {
                counted_save(&root, &keys, 2, Duration::from_secs(4)).await
            })
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        let action = tokio::spawn({
            let root = root.clone();
            async move {
                let by = tokio::time::Instant::now() + Duration::from_secs(4);
                let keys = PassKeys::new([owner(2)]);
                let pass = root
                    .issue_owned_pass_by(keys, super::LaneUse::CommitFirst, by)
                    .await?;
                counted(pass, 3, None).await
            }
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(counted(running, 1, None).await?, 0);
        let save = save.await?;
        assert!(
            matches!(save, ChannelSaveOutcome::Committed(1)),
            "the save asked first: {save:?}"
        );
        assert_eq!(action.await??, 2, "the action follows the save");
        // The holder is free now. A caller whose lock forbids the wait is still refused, though
        // the save has an owner of its own.
        let forbidden = super::NoHolderWait::enter();
        let keys = save_keys(&[70])?;
        let refused = counted_save(&root, &keys, 4, Duration::from_secs(4)).await;
        assert!(
            matches!(
                refused,
                ChannelSaveOutcome::Refused(crate::durability::DurabilityError::HolderBusy(_))
            ),
            "{refused:?}"
        );
        drop(forbidden);
        eprintln!("HOLDER_PG save_order");
        root.close_test_pools().await;
        database.cleanup(&root.pool).await
    })
}

/// Players without a gap do not keep a save out: it is served in its turn, long before the
/// window after which background work would get one pass.
#[test]
fn a_save_is_served_in_its_turn_among_players_without_a_gap() -> TestResult {
    run_holder_postgres_test(async {
        let (database, url) = migrated_database("save_window").await?;
        lane_probe(&url).await?;
        let root = lane_root(&url, 1).await?;
        let _without_a_gap = root.foreground_demand()?;
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let players: Vec<_> = (0..3)
            .map(|_| {
                let root = root.clone();
                let stop = std::sync::Arc::clone(&stop);
                tokio::spawn(async move {
                    while !stop.load(Ordering::Acquire) {
                        root.issue_ready_semantic_pass()
                            .await?
                            .run(|_, _| {
                                Box::pin(async {
                                    tokio::time::sleep(Duration::from_millis(2)).await;
                                    Ok(())
                                })
                            })
                            .await?;
                    }
                    Ok::<(), crate::durability::DurabilityError>(())
                })
            })
            .collect();
        let keys = save_keys(&[70])?;
        let wait = super::ROOT_RECOVERY_WINDOW / 5;
        let mut served = Vec::new();
        for id in 0..3 {
            let save = counted_save(&root, &keys, id, wait);
            served.push(super::DurabilityRoot::with_background_holder(save).await);
        }
        stop.store(true, Ordering::Release);
        for player in players {
            player.await??;
        }
        assert!(
            matches!(
                served[..],
                [
                    ChannelSaveOutcome::Committed(0),
                    ChannelSaveOutcome::Committed(1),
                    ChannelSaveOutcome::Committed(2)
                ]
            ),
            "every save has its turn: {served:?}"
        );
        eprintln!("HOLDER_PG save_window");
        root.close_test_pools().await;
        database.cleanup(&root.pool).await
    })
}

const BATCH: [u64; 3] = [70, 71, 72];

/// Write every item of the batch that is not stored yet, as a repeated save does. The table has
/// no unique key, so an item that two transactions write stays there twice.
async fn save_items(
    root: &super::DurabilityRoot,
    keys: &ChannelSaveKeys,
    wait: Duration,
    marker: Option<i64>,
) -> ChannelSaveOutcome<u64> {
    let ids: Vec<_> = keys
        .items()
        .iter()
        .map(|item| sqlx::types::Uuid::from_bytes(*item.as_bytes()))
        .collect();
    root.run_channel_save(keys, tokio::time::Instant::now() + wait, move |tx| {
        Box::pin(async move {
            super::lock_admission_relations(tx).await?;
            if let Some(marker) = marker {
                sqlx::raw_sql("SET LOCAL transaction_timeout = 0; SET LOCAL statement_timeout = 0")
                    .execute(&mut **tx)
                    .await?;
                sqlx::query("INSERT INTO lane_probe (id) VALUES ($1)")
                    .bind(marker)
                    .execute(&mut **tx)
                    .await?;
            }
            let written = sqlx::query(
                "INSERT INTO lane_item (item_id) SELECT wanted.item_id \
                   FROM unnest($1::uuid[]) AS wanted (item_id) \
                  WHERE NOT EXISTS (SELECT FROM lane_item AS stored \
                                     WHERE stored.item_id = wanted.item_id)",
            )
            .bind(ids)
            .execute(&mut **tx)
            .await?;
            Ok(written.rows_affected())
        })
    })
    .await
}

/// The answer of a COMMIT is lost and the same save is repeated at once. Whatever became of the
/// first one, each item of the batch is stored exactly once, on one and on two connections.
#[test]
fn a_batch_repeated_after_a_lost_commit_stores_every_item_once() -> TestResult {
    run_holder_postgres_test(async {
        for connections in [1, 2] {
            let (database, url) = migrated_database("save_lost_commit").await?;
            lane_probe(&url).await?;
            let mut admin = PgConnection::connect(&url).await?;
            sqlx::raw_sql(
                "CREATE TABLE lane_item (item_id uuid NOT NULL); \
                 CREATE FUNCTION lane_probe_slow() RETURNS trigger LANGUAGE plpgsql AS \
                 $$ BEGIN PERFORM pg_sleep(1.2); RETURN NULL; END $$; \
                 CREATE CONSTRAINT TRIGGER lane_probe_slow AFTER INSERT ON lane_probe \
                 DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION lane_probe_slow();",
            )
            .execute(&mut admin)
            .await?;
            let root = lane_root(&url, connections).await?;
            let keys = save_keys(&BATCH)?;
            let lost = save_items(&root, &keys, Duration::from_millis(600), Some(99)).await;
            assert!(matches!(lost, ChannelSaveOutcome::Unknown), "{lost:?}");

            let until = tokio::time::Instant::now() + Duration::from_secs(15);
            let written = loop {
                match save_items(&root, &keys, Duration::from_secs(3), None).await {
                    ChannelSaveOutcome::Committed(written) => break written,
                    ChannelSaveOutcome::Refused(error) if tokio::time::Instant::now() < until => {
                        assert!(error.permanent_reason().is_none(), "{error:?}");
                        tokio::time::sleep(Duration::from_millis(20)).await;
                    }
                    ended => return Err(format!("the repeated save ended as {ended:?}").into()),
                }
            };
            assert_eq!(written, 0, "the lost COMMIT had stored the whole batch");
            let stored: Vec<(sqlx::types::Uuid, i64)> = sqlx::query_as(
                "SELECT item_id, count(*) FROM lane_item GROUP BY item_id ORDER BY item_id",
            )
            .fetch_all(&mut admin)
            .await?;
            let once: Vec<_> = BATCH
                .iter()
                .map(|raw| (sqlx::types::Uuid::from_bytes(uuid_v7(*raw)), 1))
                .collect();
            assert_eq!(stored, once, "with {connections} write connections");
            admin.close().await?;
            eprintln!("HOLDER_PG save_lost_commit connections={connections}");
            root.close_test_pools().await;
            database.cleanup(&root.pool).await?;
        }
        Ok(())
    })
}
