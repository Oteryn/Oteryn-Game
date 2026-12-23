//! One scheduler pass costs the same number of statements for one raid and for a full
//! catalogue, and the rows it writes together are the rows it wrote one by one before.
use crate::bestiary_postgres_harness::{CHANNEL, Harness, TestResult, WORLD, debug, id, runtime};
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::raid_schedule::{
    RaidScheduleCandidate, RaidSchedulerCheck, RaidSchedulerOutcome,
};
use crate::durability::{DurabilityError, observe_pass_ledger};
use crate::foundation::{ChannelId, ScopeOwnershipGeneration, WorldId};
use oteryn_gameplay_content::content::ProductionKey;
use oteryn_gameplay_encounter_rules::raid::{
    Announcement, AnnouncementKind, RaidDefinition, RaidPolicy, Wave, WaveEntry,
};

const CATALOGUE: usize = 300;
const DIGEST: [u8; 32] = [7; 32];

type Case = for<'a> fn(
    &'a Harness,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = TestResult> + 'a>>;

fn run(name: &'static str, database: &'static str, case: Case) -> TestResult {
    let Some(admin) = crate::bestiary_postgres_harness::configured_admin() else {
        eprintln!("POSTGRES_CASE_COMPLETED {name} route_less=true");
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let run = || -> TestResult {
                runtime()?.block_on(async {
                    let h = Harness::create(admin, database, false).await?;
                    let result = case(&h).await;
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
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

/// Raids that take part in every check and never start.
fn request(raids: usize) -> TestResult<RaidSchedulerCheck> {
    let definition = RaidDefinition {
        // One chance per minute: an eligible due check always starts the raid.
        policy: RaidPolicy::Random {
            mean_interval_s: 60,
            min_gap_s: 0,
        },
        despawn_after_ms: Some(1_000),
        announcements: vec![Announcement {
            delay_ms: 1_000,
            text: "A raid approaches.".into(),
            kind: AnnouncementKind::Warning,
        }],
        waves: vec![Wave {
            delay_ms: 2_000,
            entries: vec![WaveEntry {
                creature: ProductionKey::new("creature:rat").map_err(debug)?,
                count: 1,
                area_anchor: ProductionKey::new("area:raid").map_err(debug)?,
            }],
        }],
    };
    let candidates = (0..raids)
        .map(|index| {
            Ok(RaidScheduleCandidate {
                key: ProductionKey::new(&format!("raid:pass_cost_{index:03}")).map_err(debug)?,
                definition: definition.clone(),
                eligible: false,
                calendar: None,
                firing_id: id(80),
                global_margin_ms: 0,
                lua: None,
                calendar_window: None,
                defeat_gate: None,
            })
        })
        .collect::<TestResult<Vec<_>>>()?;
    Ok(RaidSchedulerCheck {
        world: WorldId::decode(&id(WORLD)).map_err(debug)?,
        channel: ChannelId::decode(&id(CHANNEL)).map_err(debug)?,
        generation: ScopeOwnershipGeneration::new(1).map_err(debug)?,
        reset_epoch: 1,
        now_ms: 0,
        bundle_digest: DIGEST,
        candidates,
    })
}

async fn activate_reset(h: &Harness) -> TestResult {
    let world = WorldId::decode(&id(WORLD)).map_err(debug)?;
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,1,$2,'raid-test-map',$2,$2,$2,'TIBIA_SERVER_SAVE_BERLIN_06',1,to_timestamp(0),'1970-01')")
        .bind(world.as_bytes().as_slice()).bind(DIGEST.as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(world.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
    Ok(())
}

/// The outcome of one pass at `now_ms` and the statements it sent.
async fn pass(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    mut request: RaidSchedulerCheck,
    now_ms: i64,
) -> TestResult<(Result<RaidSchedulerOutcome, DurabilityError>, u64)> {
    request.now_ms = now_ms;
    let raids = request.candidates.len();
    let (outcome, ledger) =
        observe_pass_ledger(h.root.check_raid_schedules(authority, &h.node, request)).await;
    assert_eq!((ledger.overflow, ledger.open), (0, 0));
    let [pass] = ledger.passes.as_slice() else {
        return Err(format!("one check is one pass, not {}", ledger.passes.len()).into());
    };
    eprintln!(
        "PG_EXECUTED raid_pass raids={raids} now_ms={now_ms} statements={} held_us={}",
        pass.statements,
        pass.held.as_micros()
    );
    Ok((outcome, pass.statements))
}

/// How many schedules are in exactly this state.
async fn schedules_in(
    h: &Harness,
    revision: i64,
    check_ordinal: i64,
    next_check_at_ms: i64,
) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT count(*) FROM game_world_raid_schedules JOIN game_world_raid_schedule_sources USING(world_id,raid_key) WHERE revision=$1 AND check_ordinal=$2 AND next_check_at_ms=$3 AND source_kind=1 AND NOT retired")
        .bind(revision).bind(check_ordinal).bind(next_check_at_ms).fetch_one(&h.pool).await?)
}

#[test]
fn a_scheduler_pass_costs_the_same_for_one_raid_and_for_the_catalogue() -> TestResult {
    run(
        "a_scheduler_pass_costs_the_same_for_one_raid_and_for_the_catalogue",
        "raid_pass_cost",
        |h| Box::pin(same_cost(h)),
    )
}

async fn same_cost(h: &Harness) -> TestResult {
    activate_reset(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let single = request(1)?;
    let mut catalogue = request(CATALOGUE + 1)?;
    // The single raid keeps its own rows, so both sides start without rows.
    catalogue.candidates.remove(0);
    let all = i64::try_from(CATALOGUE)? + 1;
    // The first check creates the rows, the second finds nothing due and the third is due
    // for every raid.
    for (now_ms, state) in [
        (0, (1, 0, 60_000)),
        (30_000, (1, 0, 60_000)),
        (60_000, (2, 1, 120_000)),
    ] {
        let (one, one_statements) = pass(h, &authority, single.clone(), now_ms).await?;
        let (many, many_statements) = pass(h, &authority, catalogue.clone(), now_ms).await?;
        assert!(one?.firings.is_empty() && many?.firings.is_empty());
        assert_eq!(
            one_statements, many_statements,
            "statements at {now_ms} grow with the raids"
        );
        let (revision, check_ordinal, next_check_at_ms) = state;
        assert_eq!(
            schedules_in(h, revision, check_ordinal, next_check_at_ms).await?,
            all,
            "stored state after {now_ms}"
        );
    }
    Ok(())
}

#[test]
fn a_raid_that_starts_is_stored_beside_the_raids_that_only_checked() -> TestResult {
    run(
        "a_raid_that_starts_is_stored_beside_the_raids_that_only_checked",
        "raid_pass_start",
        |h| Box::pin(one_start(h)),
    )
}

async fn one_start(h: &Harness) -> TestResult {
    activate_reset(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut request = request(5)?;
    assert!(
        pass(h, &authority, request.clone(), 0)
            .await?
            .0?
            .firings
            .is_empty()
    );
    let winner = &mut request.candidates[3];
    winner.eligible = true;
    let expected = (winner.firing_id, winner.key.clone());
    let outcome = pass(h, &authority, request.clone(), 60_000).await?.0?;
    assert_eq!(outcome.firings, [expected.clone()]);
    // Raids after the winner are not checked while it runs: the first winner rule.
    assert_eq!(schedules_in(h, 2, 1, 120_000).await?, 4);
    assert_eq!(schedules_in(h, 1, 0, 60_000).await?, 1);
    let stored: (String, i64, String) = sqlx::query_as("SELECT f.raid_key,(SELECT count(*) FROM game_world_raid_targets t WHERE t.firing_id=f.firing_id),s.next_firing_ordinal::text FROM game_world_raid_firings f JOIN game_world_raid_schedules s USING(world_id,raid_key)")
        .fetch_one(&h.pool).await?;
    assert_eq!(stored, (expected.1.as_str().to_owned(), 1, "2".into()));
    Ok(())
}

#[test]
fn a_stored_source_of_another_kind_stops_the_whole_pass() -> TestResult {
    run(
        "a_stored_source_of_another_kind_stops_the_whole_pass",
        "raid_pass_source",
        |h| Box::pin(wrong_source(h)),
    )
}

async fn wrong_source(h: &Harness) -> TestResult {
    activate_reset(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let request = request(3)?;
    let world = request.world;
    let last = request.candidates[2].key.as_str().to_owned();
    sqlx::query("INSERT INTO game_world_raid_schedules(world_id,raid_key,revision,reset_epoch,check_ordinal,next_firing_ordinal,next_check_at_ms,retired) VALUES(encode($1,'hex')::uuid,$2,1,1,0,1,60000,false)")
        .bind(world.as_bytes().as_slice()).bind(&last).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_world_raid_schedule_sources(world_id,raid_key,source_kind) VALUES(encode($1,'hex')::uuid,$2,2)")
        .bind(world.as_bytes().as_slice()).bind(&last).execute(&h.pool).await?;
    let (outcome, _) = pass(h, &authority, request, 0).await?;
    assert!(
        matches!(outcome, Err(DurabilityError::InvalidStoredState)),
        "{outcome:?}"
    );
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM game_world_raid_schedules")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(rows, 1, "a refused pass leaves nothing behind");
    Ok(())
}
