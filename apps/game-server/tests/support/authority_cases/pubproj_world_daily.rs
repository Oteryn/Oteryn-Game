//! G-12 World daily snapshots: committed reset, boost and raid facts to the wire
//! body, revision and outbox in one transaction (migration 5240).
use crate::bestiary_postgres_harness::{
    Harness, TestResult, WORLD, configured_admin, debug, id, runtime,
};
use crate::durability::raid_schedule::{self as store, RaidWrite};
use crate::foundation::WorldId;
use crate::native_admission_source::public_projections::v2::{
    Body, Family, Snapshot, encode,
    world_daily::{Daily, RaidState, SLOT_UNAVAILABLE},
};
use oteryn_gameplay_content::content::ProductionKey;
use oteryn_gameplay_encounter_rules::raid::{
    Announcement, AnnouncementKind, CalendarDay, CalendarSelector, RaidAction, RaidDefinition,
    RaidPolicy, RaidSchedule, RaidTransition, Wave, WaveEntry,
};
use sqlx::{Postgres, Transaction};

type Case<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = TestResult> + 'a>>;

fn run_case(tag: &'static str, case: fn(&Harness) -> Case<'_>) -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime()
                .map_err(debug)?
                .block_on(async move {
                    let h = Harness::create(admin, tag, false).await?;
                    let result = case(&h).await;
                    h.cleanup().await?;
                    result
                })
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "World daily case thread failed")?
        .map_err(Into::into)
}

/// The start of the save day `ago` days back, in Unix seconds.
async fn save(h: &Harness, ago: i32) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT extract(epoch FROM game_server_save_at(game_server_save_day(clock_timestamp())-$1))::bigint",
    )
    .bind(ago)
    .fetch_one(&h.pool)
    .await?)
}

async fn epoch(tx: &mut Transaction<'_, Postgres>, epoch: i64, from: i64) -> TestResult {
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,$2::bigint,decode(repeat('07',32),'hex'),'pubproj-daily-map',decode(repeat('08',32),'hex'),decode(repeat('09',32),'hex'),decode(repeat('0a',32),'hex'),'TIBIA_SERVER_SAVE_BERLIN_06',1,to_timestamp($3::bigint),'2026-01')")
        .bind(id(WORLD).as_slice()).bind(epoch).bind(from).execute(&mut **tx).await?;
    sqlx::query("INSERT INTO game_world_daily_boosts(world_id,reset_epoch,creature_key,boss_key) VALUES(encode($1,'hex')::uuid,$2::bigint,'monster:dragon','boss:morgaroth')")
        .bind(id(WORLD).as_slice()).bind(epoch).execute(&mut **tx).await?;
    Ok(())
}

/// Epoch 0 began 31 save days ago, epoch 1 one day ago, epoch 2 is active.
async fn seed(h: &Harness, tx: &mut Transaction<'_, Postgres>) -> TestResult {
    for (number, ago) in [(0, 31), (1, 1), (2, 0)] {
        epoch(tx, number, save(h, ago).await?).await?;
    }
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,2)")
        .bind(id(WORLD).as_slice())
        .execute(&mut **tx)
        .await?;
    Ok(())
}

async fn next(h: &Harness) -> TestResult<Option<Snapshot>> {
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    h.root
        .next_public_v2(&authority, Family::WorldDaily, &[])
        .await
        .map_err(|error| debug(error).into())
}

/// The deliverable record; it must also pass the wire codec.
async fn daily(h: &Harness) -> TestResult<(u64, Daily)> {
    let snapshot = next(h).await?.ok_or("a deliverable World daily")?;
    encode("oteryn:game:primary", &snapshot).map_err(debug)?;
    let Body::WorldDaily(mut rows) = snapshot.body else {
        return Err("World daily body".into());
    };
    Ok((
        snapshot.projection_revision,
        rows.pop().ok_or("one daily record")?,
    ))
}

async fn ack(h: &Harness, snapshot: &Snapshot) -> TestResult {
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    h.root
        .ack_public_v2(&authority, snapshot)
        .await
        .map_err(|error| debug(error).into())
}

async fn assert_withheld(h: &Harness) -> TestResult {
    assert!(next(h).await?.is_none(), "nothing may be delivered");
    let payload: serde_json::Value =
        sqlx::query_scalar("SELECT payload FROM game_public_v2_heads WHERE family='world_daily'")
            .fetch_one(&h.pool)
            .await?;
    assert!(payload.is_null(), "unavailable is not the [] withdrawal");
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let facts = h
        .root
        .public_v2_facts(&authority, Family::WorldDaily)
        .await
        .map_err(debug)?;
    assert!(
        facts
            .oldest_undelivered_ms
            .is_some_and(|at| at <= facts.now_ms),
        "completeness cannot pass an undescribed World"
    );
    Ok(())
}

fn definition(policy: RaidPolicy) -> TestResult<RaidDefinition> {
    Ok(RaidDefinition {
        policy,
        despawn_after_ms: Some(1000),
        announcements: vec![Announcement {
            delay_ms: 1000,
            text: "A raid approaches.".into(),
            kind: AnnouncementKind::Warning,
        }],
        waves: vec![Wave {
            delay_ms: 2000,
            entries: vec![WaveEntry {
                creature: ProductionKey::new("creature:rat").map_err(debug)?,
                count: 1,
                area_anchor: ProductionKey::new("area:raid").map_err(debug)?,
            }],
        }],
    })
}

/// A daily fixed slot `offset_ms` after the save that started epoch 2.
fn fixed(offset_ms: u32) -> TestResult<RaidDefinition> {
    definition(RaidPolicy::Fixed {
        selector: CalendarSelector::Weekday(1),
        offset_after_reset_ms: offset_ms,
    })
}

async fn write(h: &Harness, transition: &RaidTransition) -> TestResult {
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let recovery = authority.record_for(&h.root).map_err(debug)?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
        .execute(&mut *tx)
        .await?;
    assert_eq!(
        store::compare_and_set(&mut tx, &recovery, transition).await?,
        RaidWrite::Applied
    );
    tx.commit().await?;
    Ok(())
}

/// Store the schedule of `key` and plan its check at `at_ms`.
async fn check(
    h: &Harness,
    key: &str,
    rule: &RaidDefinition,
    reset_ms: i64,
    at_ms: i64,
    firing: u8,
) -> TestResult<RaidTransition> {
    let world = WorldId::decode(&id(WORLD)).map_err(debug)?;
    let key = ProductionKey::new(key).map_err(debug)?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let recovery = authority.record_for(&h.root).map_err(debug)?;
    let before = reset_ms - 60_000;
    let mut tx = h.pool.begin().await?;
    store::initialize(&mut tx, &recovery, world, &key, 2, before).await?;
    tx.commit().await?;
    let calendar = matches!(rule.policy, RaidPolicy::Fixed { .. }).then_some(CalendarDay {
        reset_at_ms: reset_ms,
        weekday: 1,
        month_day: 1,
    });
    Ok(RaidSchedule::initial(2, before)?.plan(
        world,
        &key,
        rule,
        RaidAction::Check {
            now_ms: at_ms,
            eligible: true,
            calendar,
            firing_id: id(firing),
            bundle_digest: [7; 32],
        },
    )?)
}

/// A committed firing of epoch 2 with the class its writer recorded.
async fn fire(h: &Harness, key: &str, at_ms: i64, firing: u8, class: i16) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("INSERT INTO game_world_raid_schedules(world_id,raid_key,revision,reset_epoch,check_ordinal,next_firing_ordinal,next_check_at_ms,retired) VALUES(encode($1,'hex')::uuid,$2,1,2,0,2,$3,false)")
        .bind(id(WORLD).as_slice()).bind(key).bind(at_ms + 60_000).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_world_raid_firings(world_id,raid_key,ordinal,firing_id,reset_epoch,fired_at_ms,deadline_ms,bundle_digest,state,public_daily_policy) VALUES(encode($1,'hex')::uuid,$2,1,encode($3,'hex')::uuid,2,$4,$5,decode(repeat('07',32),'hex'),1,$6)")
        .bind(id(WORLD).as_slice()).bind(key).bind(id(firing).as_slice()).bind(at_ms)
        .bind(at_ms + 1000).bind(class).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

#[test]
fn world_daily_interval_follows_the_active_save_calendar() -> TestResult {
    run_case("world_daily_calendar", |h| {
        Box::pin(async move {
            let hours: Vec<i64> = sqlx::query_scalar(
                "SELECT (game_public_world_daily_until(at,legacy,successor,'TIBIA_SERVER_SAVE_BERLIN_06',1)-extract(epoch FROM at)::bigint)/3600
                 FROM (VALUES
                   (1,timestamptz '2026-03-28 10:00 Europe/Berlin',false,NULL::boolean),
                   (2,'2026-10-24 10:00 Europe/Berlin',false,NULL),
                   (3,'2026-06-01 10:00 Europe/Berlin',false,false),
                   (4,'2026-06-01 06:00 Europe/Berlin',true,true),
                   (5,'2026-06-01 06:00 Europe/Berlin',true,false)
                 ) v(n,at,legacy,successor) ORDER BY n",
            )
            .fetch_all(&h.pool)
            .await?;
            assert_eq!(hours, [23, 25, 24, 24, 28]);
            assert!(
                sqlx::query_scalar::<_, Option<i64>>(
                    "SELECT game_public_world_daily_until(now(),false,NULL,'ANOTHER_CALENDAR',1)"
                )
                .fetch_one(&h.pool)
                .await?
                .is_none()
            );
            Ok(())
        })
    })
}

#[test]
fn world_daily_source_commit_revision_ack_and_resync() -> TestResult {
    run_case("world_daily_revision", |h| {
        Box::pin(async move {
            let mut tx = h.pool.begin().await?;
            seed(h, &mut tx).await?;
            let pending: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_public_v2_outbox WHERE family='world_daily'",
            )
            .fetch_one(&mut *tx)
            .await?;
            assert!(pending > 0, "the source transaction carries its outbox row");
            tx.rollback().await?;
            assert!(next(h).await?.is_none(), "a rolled-back source leaves none");
            let mut tx = h.pool.begin().await?;
            seed(h, &mut tx).await?;
            tx.commit().await?;

            let (from, previous) = (save(h, 0).await?, save(h, 1).await?);
            let until = save(h, -1).await?;
            let (_, record) = daily(h).await?;
            assert_eq!(record.reset_epoch, "2");
            assert_eq!(record.effective_from, from.to_string());
            assert_eq!(record.effective_until, until.to_string());
            assert_eq!(record.history.len(), 1, "epoch 0 is older than 30 days");
            assert_eq!(record.history[0].effective_until, from.to_string());
            assert_eq!(record.history_complete_from, previous.to_string());
            assert!(record.raids.is_empty());

            let rule = fixed(0)?;
            let running =
                check(h, "raid:public-fixed", &rule, from * 1000, from * 1000, 150).await?;
            write(h, &running).await?;
            let sent = next(h).await?.ok_or("the running raid")?;
            let (revision, record) = daily(h).await?;
            assert_eq!(record.raids.len(), 1);
            assert_eq!(record.raids[0].started_at, from.to_string());
            assert_eq!(record.raids[0].scheduled_at, from.to_string());
            assert_eq!(record.raids[0].state, RaidState::Running);

            let done = running.after().plan(
                running.world(),
                running.key(),
                &rule,
                RaidAction::Close {
                    now_ms: from * 1000 + 60_000,
                },
            )?;
            write(h, &done).await?;
            ack(h, &sent).await?;
            let later = next(h).await?.ok_or("an ACK keeps the newer revision")?;
            assert!(later.projection_revision > revision);
            assert_eq!(daily(h).await?.1.raids[0].state, RaidState::Done);
            ack(h, &later).await?;
            assert!(next(h).await?.is_none());

            sqlx::query("SELECT game_public_projection_resync('world_daily',false)")
                .execute(&h.pool)
                .await?;
            let (replayed, _) = daily(h).await?;
            assert!(replayed > later.projection_revision);

            // The World leaves the exported inventory: an explicit withdrawal.
            sqlx::query("DELETE FROM game_world_reset_active")
                .execute(&h.pool)
                .await?;
            let withdrawn = next(h).await?.ok_or("the withdrawal")?;
            assert_eq!(withdrawn.body, Body::WorldDaily(Vec::new()));
            Ok(())
        })
    })
}

#[test]
fn world_daily_raids_carry_an_exact_slot_or_none() -> TestResult {
    run_case("world_daily_slots", |h| {
        Box::pin(async move {
            let mut tx = h.pool.begin().await?;
            seed(h, &mut tx).await?;
            tx.commit().await?;
            let from_ms = save(h, 0).await? * 1000;
            let (before, _) = daily(h).await?;
            fire(h, "raid:private", from_ms, 151, 1).await?;
            assert_eq!(daily(h).await?.0, before, "a private raid changes nothing");
            fire(h, "raid:season", from_ms, 152, 2).await?;
            let subsecond =
                check(h, "raid:Subsecond", &fixed(1)?, from_ms, from_ms + 1, 153).await?;
            write(h, &subsecond).await?;
            let slot: (i16, Option<i64>) = sqlx::query_as(
                "SELECT public_daily_policy,public_fixed_slot_ms-$1 FROM game_world_raid_firings WHERE raid_key='raid:Subsecond'",
            )
            .bind(from_ms)
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(slot, (2, Some(1)));
            let (_, record) = daily(h).await?;
            let raids: Vec<_> = record
                .raids
                .iter()
                .map(|raid| (raid.raid_key.as_str(), raid.scheduled_at.as_str()))
                .collect();
            assert_eq!(
                raids,
                [
                    ("raid:Subsecond", SLOT_UNAVAILABLE),
                    ("raid:season", SLOT_UNAVAILABLE)
                ],
                "byte order, and a subsecond slot is never rounded"
            );
            Ok(())
        })
    })
}

#[test]
fn world_daily_withholds_what_it_cannot_describe() -> TestResult {
    run_case("world_daily_withheld", |h| {
        Box::pin(async move {
            let from = save(h, 0).await?;
            let mut tx = h.pool.begin().await?;
            epoch(&mut tx, 1, save(h, 1).await?).await?;
            sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
                .bind(id(WORLD).as_slice())
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            // Epoch 1 ended at the current save and its reset never came.
            assert_withheld(h).await?;
            let mut tx = h.pool.begin().await?;
            epoch(&mut tx, 2, from).await?;
            sqlx::query("UPDATE game_world_reset_active SET reset_epoch=2")
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            assert!(daily(h).await?.1.raids.is_empty());

            // A firing without a recorded class.
            let rule = definition(RaidPolicy::Random {
                mean_interval_s: 1,
                min_gap_s: 0,
            })?;
            let random =
                check(h, "raid:unclassified", &rule, from * 1000, from * 1000, 154).await?;
            assert!(random.after().latest_firing.is_some());
            write(h, &random).await?;
            assert_withheld(h).await
        })
    })
}
