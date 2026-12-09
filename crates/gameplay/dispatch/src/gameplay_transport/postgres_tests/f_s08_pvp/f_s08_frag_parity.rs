use super::fixture::{Harness, debug, fence, id, pvp_source_death_fixture, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::domain::CharacterId;
use crate::durability::pvp_death_consequences::{PvpContributorKind, PvpDeathContributor};
use crate::gameplay_transport::death_ml_loss_postgres::death as death_request;

#[test]
fn f_s08_death_splits_points_and_applies_rolling_skull_thresholds() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async |admin| {
                reset();
                let harness =
                    Harness::create_with_admission_seed(admin, "s08_frag_parity", true, false)
                        .await?;
                let result = check_frag_parity(&harness).await;
                harness.cleanup().await?;
                result?;
                eprintln!("POSTGRES_CASE_COMPLETED f_s08_death_splits_points_and_applies_rolling_skull_thresholds");
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "S08 frag parity thread panicked")?
        .map_err(Into::into)
}

async fn check_frag_parity(harness: &Harness) -> TestResult {
    prepare_current_session(harness).await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let dependencies = Dependencies::new()?;
    let owner = dependencies.owner(harness, &authority);

    // Crystal 201189f8 config.lua.dist:47-57 pins the 3/5/10 red thresholds
    // and seven-day orange skull. Tibia's Skull System page documents the
    // 30/45-day durations: https://tibia.fandom.com/wiki/Skull_System.
    // The 5/N and assist milli-point policy is Oteryn's
    // provisional reference in rulesets/pvp/skulls/skull-policy.json.
    // Character tag, full historical points, remainder, age in days,
    // expected skull, new points, and skull expiry relative to kill block.
    let cases = [
        (60, 2, 445, 0, 1, 555, Some(2_591_100)),
        (61, 5, 445, 0, 2, 555, Some(3_887_100)),
        (62, 4, 445, 2, 1, 555, Some(2_591_100)),
        (63, 2, 444, 0, 0, 555, None),
        (64, 9, 445, 31, 0, 555, None),
        (65, 0, 0, 0, 0, 0, None),
        (66, 0, 0, 0, 0, 500, None),
        (67, 9, 445, 2, 2, 555, Some(3_887_100)),
        (68, 9, 445, 8, 1, 555, Some(2_591_100)),
        (69, 19, 445, 8, 2, 555, Some(3_887_100)),
    ];
    let mut request = death_request(90)?;
    request.public_cause = Some(
        crate::durability::character_death::PublicDeathCause::Player {
            character_id: id(60),
        },
    );
    sqlx::query("INSERT INTO game_character_pvp_state (character_id, world_id) VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid)")
        .bind(id(41).as_slice()).bind(id(42).as_slice()).execute(&harness.pool).await?;
    for (tag, _, _, _, _, points, _) in cases {
        let (kind, compact_kind) = if tag == 66 {
            (PvpContributorKind::Assist, 2)
        } else {
            (PvpContributorKind::Damage, 1)
        };
        pvp_source_death_fixture::seed_root(&harness.pool, 41, tag, 42).await?;
        pvp_source_death_fixture::seed_ledger(
            &harness.pool,
            41,
            tag,
            true,
            Some(compact_kind),
            "0 seconds",
        )
        .await?;
        request.pvp_contributors.push(PvpDeathContributor {
            character_id: CharacterId::from_bytes(id(tag)).map_err(debug)?,
            kind,
            unjustified: points != 0,
        });
    }

    // Seed historical points independently of the current death. Their age is
    // safely inside or outside each window and never relies on elapsed test time.
    let mut history = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *history)
        .await?;
    for (tag, rows, last, age, _, _, _) in cases {
        sqlx::query("INSERT INTO game_character_pvp_state (character_id, world_id) VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid)")
            .bind(id(tag).as_slice()).bind(id(42).as_slice()).execute(&mut *history).await?;
        for index in 0..=rows {
            let points = if index == rows { last } else { 1000 };
            if points == 0 {
                continue;
            }
            sqlx::query(
                "INSERT INTO game_character_unjustified_points
                 (character_id, death_occurrence_id, victim_character_id, points_milli, committed_at)
                 VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid, encode($3,'hex')::uuid,
                         $4, clock_timestamp() - make_interval(days => $5))",
            )
            .bind(id(tag).as_slice())
            .bind(id(100 + index).as_slice())
            .bind(id(41).as_slice())
            .bind(points)
            .bind(age)
            .execute(&mut *history)
            .await?;
        }
    }
    sqlx::query(
        "UPDATE game_character_pvp_state SET skull = 2, skull_until = clock_timestamp() - interval '1 second'
         WHERE character_id = encode($1,'hex')::uuid",
    )
    .bind(id(64).as_slice())
    .execute(&mut *history)
    .await?;
    history.commit().await?;

    let mut current = fence(1)?;
    current.character_lease_generation = 2;
    owner
        .settle_source_player_death(current, request, None, None)
        .await
        .map_err(debug)?;
    for (tag, _, _, _, skull, points, skull_seconds_after_block) in cases {
        let actual: (i16, i32, Option<i64>, Option<i64>, Option<i64>) = sqlx::query_as(
            "SELECT s.skull, COALESCE(p.points_milli, 0),
                    extract(epoch FROM s.skull_until - s.kill_block_until)::bigint,
                    extract(epoch FROM s.white_skull_until - s.kill_block_until)::bigint,
                    extract(epoch FROM r.expires_at - r.created_at)::bigint
               FROM game_character_pvp_state s
               LEFT JOIN game_character_unjustified_points p ON p.character_id = s.character_id
                      AND p.death_occurrence_id = encode($2,'hex')::uuid
               LEFT JOIN game_character_revenge_marks r ON r.killer_character_id = s.character_id
                      AND r.death_occurrence_id = encode($2,'hex')::uuid
              WHERE s.character_id = encode($1,'hex')::uuid",
        )
        .bind(id(tag).as_slice())
        .bind(id(90).as_slice())
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(
            actual,
            (
                skull,
                points,
                skull_seconds_after_block,
                (points != 0).then_some(0),
                (points != 0).then_some(604_800)
            ),
            "contributor {tag}"
        );
    }
    Ok(())
}
