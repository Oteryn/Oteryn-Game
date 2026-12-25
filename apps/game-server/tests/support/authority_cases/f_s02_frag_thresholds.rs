//! Open PvP frag thresholds through the durable death owner and its receipt replay.
use crate::bestiary_postgres_harness::{
    CHARACTER, Harness, TestResult, WORLD, configured_admin, debug, fence, id, runtime,
};
use crate::character_progression_postgres_cases::pvp_death_request;
use crate::domain::CharacterId;
use crate::durability::character_death::CharacterDeathOutcome;
use crate::durability::character_revision_sequencer::CharacterRevisionSequencer;
use crate::durability::pvp_death_consequences::{PvpContributorKind, PvpDeathContributor};
use crate::durability::pvp_state::{PvpDeadlineKinds, PvpWriteAhead};

const KILLER: u8 = 60;

// Tibia's Open PvP values use full frags at 3/5/10 for red and 6/10/20
// for black, with 30/45-day durations.
// https://tibia.fandom.com/wiki/Skull_System#Red_Skull
// https://tibia.fandom.com/wiki/Skull_System#Black_Skull
#[test]
fn s02_daily_frags_award_red_then_black_and_replay_counts_once() -> TestResult {
    run_thresholds(
        "s02_daily_frags_award_red_then_black_and_replay_counts_once",
        6,
        3,
        6,
    )
}

#[test]
fn s02_weekly_frags_award_red_then_black() -> TestResult {
    run_thresholds("s02_weekly_frags_award_red_then_black", 48, 5, 10)
}

#[test]
fn s02_monthly_frags_award_red_then_black() -> TestResult {
    run_thresholds("s02_monthly_frags_award_red_then_black", 192, 10, 20)
}

fn run_thresholds(name: &'static str, hours: i32, red: u8, black: u8) -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime()
                .map_err(debug)?
                .block_on(async {
                    let h = Harness::create(admin, "s02_frag_threshold", false).await?;
                    let outcome = settle_thresholds(&h, hours, red, black).await;
                    h.cleanup().await?;
                    outcome?;
                    println!("POSTGRES_CASE_COMPLETED {name}");
                    TestResult::Ok(())
                })
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "PvP threshold thread panicked")??;
    Ok(())
}

async fn settle_thresholds(h: &Harness, hours: i32, red: u8, black: u8) -> TestResult {
    let killer = CharacterId::from_bytes(id(KILLER)).map_err(debug)?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let owner = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    sqlx::query(
        "INSERT INTO game_character_roots
         (character_id, account_id, world_id, lifecycle, character_revision,
          profile_revision, ruleset_revision, content_revision, starter_template_revision, name)
         SELECT encode($2,'hex')::uuid, account_id, encode($3,'hex')::uuid, lifecycle, 1,
                profile_revision, ruleset_revision, content_revision, starter_template_revision,
                'Threshold Killer'
         FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(CHARACTER).as_slice())
    .bind(id(KILLER).as_slice())
    .bind(id(WORLD).as_slice())
    .execute(&h.pool)
    .await?;
    h.root
        .write_ahead_pvp_deadlines(
            &owner,
            &h.node,
            fence(1)?,
            vec![PvpWriteAhead {
                character_id: CharacterId::from_bytes(id(CHARACTER)).map_err(debug)?,
                kinds: PvpDeadlineKinds {
                    logout_block: true,
                    ..PvpDeadlineKinds::default()
                },
            }],
        )
        .await
        .map_err(|error| format!("write ahead victim combat state: {error:?}"))?;
    let sequencer = CharacterRevisionSequencer::new();

    for count in 1..=black {
        // Compact damage evidence qualifies the contributor in the real death transaction.
        sqlx::query(
            "INSERT INTO game_character_pvp_ledger
             (victim_character_id, contributor_character_id, buckets, last_at, compact, compact_kind)
             VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid, '[]', clock_timestamp(), true, 1)",
        )
        .bind(id(CHARACTER).as_slice())
        .bind(id(KILLER).as_slice())
        .execute(&h.pool)
        .await?;
        let mut request = pvp_death_request(89 + count)?;
        request.pvp_contributors = vec![PvpDeathContributor {
            character_id: killer,
            kind: PvpContributorKind::Damage,
            unjustified: true,
        }];
        let before = database_micros(h).await?;
        let settled = h
            .root
            .settle_player_pvp_death(&sequencer, &owner, &h.node, fence(1)?, request.clone())
            .await
            .map_err(|error| format!("settle frag {count}: {error:?}"))?;
        let after = database_micros(h).await?;
        let replay = h
            .root
            .commit_character_death(
                &owner,
                &h.node,
                fence(settled.original_character_revision.get())?,
                request,
            )
            .await
            .map_err(|error| format!("replay frag {count}: {error:?}"))?;
        assert_eq!(replay, CharacterDeathOutcome::AlreadyCommitted(settled));
        let state: (i16, Option<i64>, i64, i64) = sqlx::query_as(
            "SELECT s.skull,
                    (extract(epoch FROM s.skull_until)*1000000)::bigint,
                    sum(p.points_milli)::bigint,
                    count(*)
             FROM game_character_pvp_state s
             JOIN game_character_unjustified_points p USING (character_id)
             WHERE s.character_id=encode($1,'hex')::uuid
             GROUP BY s.skull,s.skull_until",
        )
        .bind(id(KILLER).as_slice())
        .fetch_one(&h.pool)
        .await?;
        let (skull, duration_seconds) = if count == black {
            (2, Some(45 * 86_400))
        } else if count >= red {
            (1, Some(30 * 86_400))
        } else {
            (0, None)
        };
        let (actual_skull, until, points, rows) = state;
        assert_eq!(
            actual_skull, skull,
            "frag {count}, with history {hours} hours old"
        );
        assert_eq!((points, rows), (i64::from(count) * 1000, i64::from(count)));
        if let Some(seconds) = duration_seconds {
            let duration = seconds * 1_000_000;
            assert!(
                (before + duration..=after + duration)
                    .contains(&until.ok_or("skull deadline missing")?),
                "skull deadline {until:?} is outside its {seconds}s window",
            );
        } else {
            assert_eq!(until, None);
        }
        // Age the committed history into the chosen window without waiting on wall time.
        let mut age = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role = replica")
            .execute(&mut *age)
            .await?;
        sqlx::query(
            "UPDATE game_character_unjustified_points
             SET committed_at=clock_timestamp()-$2*interval '1 hour'
             WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(id(KILLER).as_slice())
        .bind(hours)
        .execute(&mut *age)
        .await?;
        age.commit().await?;
    }
    Ok(())
}

async fn database_micros(h: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT (extract(epoch FROM clock_timestamp())*1000000)::bigint")
            .fetch_one(&h.pool)
            .await?,
    )
}
