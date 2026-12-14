use super::TestResult;
use super::fixture::{Harness, debug, id, run};
use crate::foundation::WorldId;
use oteryn_gameplay_quests::quest::world_callbacks::Position;

#[test]
fn colours_of_magic_yellow_intake_and_nathaniel_claim_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("colours-intake-claim", || {
        super::quest_world_callbacks_fixtures::scenario(
            "authored-colours-intake-claim",
            Position {
                x: 33354,
                y: 31410,
                floor: -8,
            },
            false,
        )
    })
}

#[test]
fn colours_of_magic_winning_bonus_is_world_scoped_and_expires_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("colours-settlement", || {
        run(async |admin| {
            let h = Harness::create(admin, "colours_settlement", true).await?;
            let result = settlement(&h).await;
            h.cleanup().await?;
            result
        })
    })
}

async fn settlement(h: &Harness) -> TestResult {
    let (opens, closes, expires): (i64, i64, i64) = sqlx::query_as(
        "SELECT (extract(epoch FROM timestamptz '2026-03-15 06:00 Europe/Berlin')*1000)::bigint,
                (extract(epoch FROM timestamptz '2026-03-23 06:00 Europe/Berlin')*1000)::bigint,
                (extract(epoch FROM timestamptz '2026-03-30 06:00 Europe/Berlin')*1000)::bigint",
    )
    .fetch_one(&h.pool)
    .await?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let other = WorldId::decode(&id(43)).map_err(debug)?;
    sqlx::query(
        "INSERT INTO game_world_competition_tallies(world_id,competition_key,opens_at_ms,entrant,votes)
         VALUES (encode($1,'hex')::uuid,'colours_of_magic',$3,1,2),
                (encode($1,'hex')::uuid,'colours_of_magic',$3,2,1),
                (encode($2,'hex')::uuid,'colours_of_magic',$3,2,3)",
    ).bind(world.as_bytes().as_slice()).bind(other.as_bytes().as_slice()).bind(opens)
        .execute(&h.pool).await?;
    for (world, at, expected) in [
        (world, closes - 1, false),
        (world, closes, true),
        (other, closes, false),
        (world, expires - 1, true),
        (world, expires, false),
    ] {
        assert_eq!(h.root.colours_potion_bonus(world, at).await?, expected);
    }
    sqlx::query("UPDATE game_world_competition_tallies SET votes=2 WHERE world_id=encode($1,'hex')::uuid AND entrant=2")
        .bind(world.as_bytes().as_slice()).execute(&h.pool).await?;
    assert!(!h.root.colours_potion_bonus(world, closes).await?);
    Ok(())
}
