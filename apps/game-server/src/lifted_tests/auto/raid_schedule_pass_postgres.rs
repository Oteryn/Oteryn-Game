//! One scheduler pass talks to PostgreSQL a fixed number of times, however many
//! raids the catalogue holds, and keeps the row rules of a raid-by-raid pass.
use crate::bestiary_postgres_harness::{CHANNEL, Harness, TestResult, WORLD, debug, id, runtime};
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::raid_schedule::{
    CalendarRaidCadence, CalendarRaidScheduleCandidate, LuaRaidScheduleCandidate,
    RaidActivitySnapshot, RaidScheduleCandidate, RaidSchedulerCheck, RaidSchedulerOutcome,
};
use crate::foundation::{ChannelId, ScopeOwnershipGeneration, WorldId};
use oteryn_gameplay_content::content::ProductionKey;
use oteryn_gameplay_encounter_rules::raid::{
    LuaRaidPolicy, RaidCalendarWindow, RaidDefinition, RaidPolicy, Wave, WaveEntry,
};
use sqlx::postgres::PgQueryProfile;
use std::future::{Future, poll_fn};
use std::sync::Arc;

/// Fence, reset, reservation and running-raid reads, one lock and one load of
/// the candidates, the calendar and activity facts, and one flush.
const MAX_PASS_STATEMENTS: u64 = 60;
/// A mean interval so long that no check in these cases draws a firing.
const NEVER_S: u32 = u32::MAX;

type CaseFuture<'a> = std::pin::Pin<Box<dyn Future<Output = TestResult> + 'a>>;

fn case(tag: &'static str, exercise: for<'a> fn(&'a Harness) -> CaseFuture<'a>) -> TestResult {
    let Some(admin) = crate::bestiary_postgres_harness::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let run = || -> TestResult {
                runtime()?.block_on(async {
                    let h = Harness::create(admin, tag, false).await?;
                    let result = exercise(&h).await;
                    let cleanup = h.cleanup().await;
                    result?;
                    cleanup
                })
            };
            run().map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "raid pass case thread")?
        .map_err(Box::<dyn std::error::Error>::from)?;
    eprintln!("RAID_PASS POSTGRES_CASE_COMPLETED {tag}");
    Ok(())
}

async fn activate(h: &Harness, epoch: i32) -> TestResult {
    let world = WorldId::decode(&id(WORLD)).map_err(debug)?;
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,$3::int,$2,'map-'||$3::int::text,$2,$2,$2,'TIBIA_SERVER_SAVE_BERLIN_06',1,to_timestamp($3::int),'1970-01')")
        .bind(world.as_bytes().as_slice()).bind([7_u8; 32].as_slice()).bind(epoch).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_reset_active(world_id,reset_epoch) VALUES(encode($1,'hex')::uuid,$2::int) ON CONFLICT(world_id) DO UPDATE SET reset_epoch=EXCLUDED.reset_epoch")
        .bind(world.as_bytes().as_slice()).bind(epoch).execute(&h.pool).await?;
    Ok(())
}

fn request(candidates: Vec<RaidScheduleCandidate>) -> TestResult<RaidSchedulerCheck> {
    Ok(RaidSchedulerCheck {
        world: WorldId::decode(&id(WORLD)).map_err(debug)?,
        channel: ChannelId::decode(&id(CHANNEL)).map_err(debug)?,
        generation: ScopeOwnershipGeneration::new(1).map_err(debug)?,
        reset_epoch: 1,
        now_ms: 0,
        bundle_digest: [7; 32],
        candidates,
    })
}

fn definition(policy: RaidPolicy) -> TestResult<RaidDefinition> {
    Ok(RaidDefinition {
        policy,
        despawn_after_ms: Some(1_000),
        announcements: Vec::new(),
        waves: vec![Wave {
            delay_ms: 2_000,
            entries: vec![WaveEntry {
                creature: ProductionKey::new("creature:rat").map_err(debug)?,
                count: 1,
                area_anchor: ProductionKey::new("area:raid").map_err(debug)?,
            }],
        }],
    })
}

fn legacy(key: &str, tag: u8, mean_interval_s: u32) -> TestResult<RaidScheduleCandidate> {
    Ok(RaidScheduleCandidate {
        key: ProductionKey::new(key).map_err(debug)?,
        definition: definition(RaidPolicy::Random {
            mean_interval_s,
            min_gap_s: 0,
        })?,
        eligible: true,
        calendar: None,
        firing_id: id(tag),
        global_margin_ms: 0,
        lua: None,
        calendar_window: None,
        defeat_gate: None,
    })
}

fn lua(key: &str, tag: u8) -> TestResult<RaidScheduleCandidate> {
    let mut candidate = legacy(key, tag, 60)?;
    candidate.definition.policy = RaidPolicy::SourceScheduled;
    candidate.lua = Some(LuaRaidScheduleCandidate {
        policy: LuaRaidPolicy {
            initial_chance: Some(0.0),
            target_chance_per_day: 0.0,
            max_chance_per_check: 0.0,
            min_gap_ms: 0,
            allowed_weekdays: Vec::new(),
            min_active_players: 1,
            max_checks_per_day: None,
        },
    });
    Ok(candidate)
}

/// A calendar raid whose window never contains January 1970.
fn calendar(key: &str, tag: u8) -> TestResult<RaidScheduleCandidate> {
    let mut candidate = legacy(key, tag, 60)?;
    candidate.definition.policy = RaidPolicy::SourceScheduled;
    candidate.calendar_window = Some(CalendarRaidScheduleCandidate {
        window: RaidCalendarWindow {
            start_month: 7,
            start_day: 1,
            end_month: 7,
            end_day: 2,
        },
        cadence: CalendarRaidCadence::Interval {
            interval_ms: 60_000,
            repeat: false,
        },
    });
    Ok(candidate)
}

/// `size` raids of each kind the scheduler checks, none of which fires.
fn catalogue(size: usize) -> TestResult<Vec<RaidScheduleCandidate>> {
    let mut candidates = Vec::with_capacity(size * 3);
    for n in 0..size {
        candidates.push(legacy(&format!("raid:pass-legacy-{n}"), 80, NEVER_S)?);
        candidates.push(lua(&format!("raid:pass-lua-{n}"), 81)?);
        candidates.push(calendar(&format!("raid:pass-calendar-{n}"), 82)?);
    }
    Ok(candidates)
}

/// Run one pass and count the statements it issued.
async fn counted(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    request: &RaidSchedulerCheck,
) -> TestResult<(RaidSchedulerOutcome, u64)> {
    let profile = Arc::<PgQueryProfile>::default();
    let mut pass = std::pin::pin!(
        h.root
            .check_raid_schedules(authority, &h.node, request.clone())
    );
    let outcome = poll_fn(|cx| profile.in_poll(|| pass.as_mut().poll(cx))).await?;
    Ok((outcome, profile.totals().0))
}

#[test]
fn raid_pass_statement_count_does_not_grow_with_the_catalogue() -> TestResult {
    case("raid_pass_statements", |h| Box::pin(statement_count(h)))
}

async fn statement_count(h: &Harness) -> TestResult {
    const SMALL: usize = 2;
    const LARGE: usize = 80;
    activate(h, 1).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut counts = Vec::new();
    for (size, reset_epoch, boot_ms) in [(SMALL, 2, 600_000), (LARGE, 3, 1_200_000)] {
        activate(h, reset_epoch).await?;
        let mut request = request(catalogue(size)?)?;
        // The large catalogue also carries the small one's rows into a
        // new epoch, so its first pass inserts and resets together.
        request.reset_epoch = u64::try_from(reset_epoch)?;
        request.now_ms = boot_ms;
        let (first, first_count) = counted(h, &authority, &request).await?;
        assert!(first.firings.is_empty());
        let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM game_world_raid_schedules WHERE reset_epoch=$1 AND next_check_at_ms=$2")
            .bind(reset_epoch).bind(request.now_ms + 60_000).fetch_one(&h.pool).await?;
        assert_eq!(stored, i64::try_from(size * 3)?);

        request.now_ms += 60_000;
        let activity = RaidActivitySnapshot {
            world: request.world,
            scope: crate::bestiary_postgres_harness::scope()?,
            generation: request.generation,
            reset_epoch: request.reset_epoch,
            observed_at_ms: request.now_ms,
            players: Some(Vec::new()),
        };
        assert!(
            h.root
                .publish_raid_activity_snapshot(&h.node, activity)
                .await?
        );
        let (due, due_count) = counted(h, &authority, &request).await?;
        assert!(due.firings.is_empty() && !due.retry_activity);
        let checked: i64 = sqlx::query_scalar("SELECT count(*) FROM game_world_raid_schedules WHERE reset_epoch=$1 AND check_ordinal>0 AND next_check_at_ms=$2")
            .bind(reset_epoch).bind(request.now_ms + 60_000).fetch_one(&h.pool).await?;
        assert_eq!(
            checked,
            i64::try_from(size * 3)?,
            "every due raid is checked"
        );
        let lua_checked: i64 = sqlx::query_scalar("SELECT count(*) FROM game_world_raid_lua_states WHERE (state->>'next_check_at_ms')::bigint=$1")
            .bind(request.now_ms + 60_000).fetch_one(&h.pool).await?;
        assert_eq!(lua_checked, i64::try_from(size)?);
        counts.push([first_count, due_count]);
    }
    assert_eq!(h.count("game_world_raid_firings").await?, 0);
    for [first, due] in &counts {
        assert!(*first > 0 && *due > 0, "the profile saw the pass");
        assert!(
            *first <= MAX_PASS_STATEMENTS,
            "first or reset pass: {first}"
        );
        assert!(*due <= MAX_PASS_STATEMENTS, "due pass: {due}");
    }
    let [small_due, large_due] = [counts[0][1], counts[1][1]];
    assert_eq!(small_due, large_due, "a due pass does not grow");
    Ok(())
}

#[test]
fn legacy_firing_leaves_later_legacy_raids_without_rows() -> TestResult {
    case("raid_pass_first_winner", |h| Box::pin(first_winner(h)))
}

async fn first_winner(h: &Harness) -> TestResult {
    activate(h, 1).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let winner = legacy("raid:pass-winner", 80, 60)?;
    let mut request = request(vec![winner.clone()])?;
    assert!(counted(h, &authority, &request).await?.0.firings.is_empty());
    // A raid seen for the first time (not due yet) ahead of the winner, and new ones behind it.
    request.candidates = vec![
        calendar("raid:pass-calendar", 82)?,
        winner.clone(),
        legacy("raid:pass-late", 81, 60)?,
        lua("raid:pass-after", 83)?,
    ];
    request.now_ms = 60_000;
    let (outcome, _) = counted(h, &authority, &request).await?;
    assert_eq!(
        outcome.firings,
        vec![(winner.firing_id, winner.key.clone())]
    );
    let keys: Vec<String> = sqlx::query_scalar(
        "SELECT raid_key FROM game_world_raid_schedules ORDER BY raid_key COLLATE \"C\"",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        keys,
        ["raid:pass-after", "raid:pass-calendar", "raid:pass-winner"]
    );
    assert_eq!(h.count("game_world_raid_schedule_sources").await?, 3);
    assert_eq!(h.count("game_world_raid_firings").await?, 1);
    let fired: (String, String, i64) = sqlx::query_as("SELECT revision::text,next_firing_ordinal::text,last_fired_at_ms FROM game_world_raid_schedules WHERE raid_key='raid:pass-winner'")
        .fetch_one(&h.pool).await?;
    assert_eq!(fired, ("2".into(), "2".into(), 60_000));
    Ok(())
}

/// A firing is planned from its row as stored. The checks recorded before it in the same pass
/// must reach PostgreSQL first, and the check that fires must be counted once.
#[test]
fn firing_flushes_the_earlier_checks_and_counts_its_own_once() -> TestResult {
    case("raid_pass_flush", |h| Box::pin(flush_before_firing(h)))
}

async fn flush_before_firing(h: &Harness) -> TestResult {
    activate(h, 1).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut winner = lua("raid:pass-lua-winner", 84)?;
    winner
        .lua
        .as_mut()
        .ok_or("Lua candidate without a policy")?
        .policy = LuaRaidPolicy {
        initial_chance: Some(100.0),
        target_chance_per_day: 100.0,
        max_chance_per_check: 100.0,
        min_gap_ms: 0,
        allowed_weekdays: Vec::new(),
        min_active_players: 0,
        max_checks_per_day: None,
    };
    let mut request = request(vec![
        calendar("raid:pass-due", 82)?,
        winner.clone(),
        legacy("raid:pass-behind", 81, NEVER_S)?,
    ])?;
    assert!(counted(h, &authority, &request).await?.0.firings.is_empty());
    request.now_ms = 60_000;
    let (outcome, _) = counted(h, &authority, &request).await?;
    assert_eq!(
        outcome.firings,
        vec![(winner.firing_id, winner.key.clone())]
    );
    let rows: Vec<(String, String, String, i64)> = sqlx::query_as(
        "SELECT raid_key,check_ordinal::text,next_firing_ordinal::text,next_check_at_ms FROM game_world_raid_schedules ORDER BY raid_key COLLATE \"C\"",
    )
    .fetch_all(&h.pool)
    .await?;
    let row = |key: &str, firing: &str| (key.into(), "1".into(), firing.into(), 120_000);
    assert_eq!(
        rows,
        [
            row("raid:pass-behind", "1"),
            row("raid:pass-due", "1"),
            row("raid:pass-lua-winner", "2"),
        ]
    );
    let lua_checks: Vec<String> =
        sqlx::query_scalar("SELECT state->>'check_ordinal' FROM game_world_raid_lua_states")
            .fetch_all(&h.pool)
            .await?;
    assert_eq!(lua_checks, ["1"]);
    assert_eq!(h.count("game_world_raid_firings").await?, 1);
    Ok(())
}

#[test]
fn raid_pass_refuses_a_schedule_owned_by_another_source_class() -> TestResult {
    case("raid_pass_source_class", |h| Box::pin(source_class(h)))
}

async fn source_class(h: &Harness) -> TestResult {
    activate(h, 1).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut request = request(vec![legacy("raid:pass-class", 80, NEVER_S)?])?;
    counted(h, &authority, &request).await?;
    request.candidates = vec![
        legacy("raid:pass-new", 81, NEVER_S)?,
        lua("raid:pass-class", 80)?,
    ];
    request.now_ms = 60_000;
    let refused = h
        .root
        .check_raid_schedules(&authority, &h.node, request)
        .await;
    assert!(matches!(
        refused,
        Err(crate::durability::DurabilityError::InvalidStoredState)
    ));
    assert_eq!(
        h.count("game_world_raid_schedules").await?,
        1,
        "a refused pass writes nothing"
    );
    Ok(())
}
