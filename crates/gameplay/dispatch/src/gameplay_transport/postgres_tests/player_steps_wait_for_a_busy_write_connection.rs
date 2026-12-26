//! Steps of a player's command that asked once for the write connection wait for it to come back.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::DurabilityRoot;
use crate::foundation::WorldId;
use std::time::Duration;

/// Longer than one moment of another pass, shorter than the turn of a player's step.
const BUSY: Duration = Duration::from_millis(120);

#[test]
fn a_busy_write_connection_neither_forgets_the_speaker_nor_the_potion_bonus() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("steps-wait-for-writes", || {
        run(async |admin| scenario(admin).await)
    })
}

/// Runs `step` while another owner has the write connection for [`BUSY`].
async fn beside_a_write<T>(root: &DurabilityRoot, step: impl Future<Output = T>) -> TestResult<T> {
    let held = crate::gameplay_transport::fixture_checkout(root.checkout_ready()).map_err(debug)?;
    let other = async {
        tokio::time::sleep(BUSY).await;
        drop(held);
    };
    let ((), answer) = tokio::join!(other, DurabilityRoot::with_holder_owner(step));
    Ok(answer)
}

async fn scenario(admin: String) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, "steps_wait_writes", true, false).await?;
    super::reset();
    prepare_current_session(&h).await?;
    // The fixture changes the stored sex below, so the recovery proof comes first.
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE game_character_roots SET sex=1 WHERE character_id=encode($1,'hex')::uuid")
        .bind(id(41).as_slice())
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    let closes: i64 = sqlx::query_scalar(
        "SELECT (extract(epoch FROM timestamptz '2026-03-23 10:00 Europe/Berlin')*1000)::bigint",
    )
    .fetch_one(&h.pool)
    .await?;
    sqlx::query(
        "INSERT INTO game_world_competition_tallies(world_id,competition_key,opens_at_ms,entrant,votes)
         VALUES (encode($1,'hex')::uuid,'colours_of_magic',
                 (extract(epoch FROM timestamptz '2026-03-15 10:00 Europe/Berlin')*1000)::bigint,1,2)",
    )
    .bind(id(42).as_slice())
    .execute(&h.pool)
    .await?;
    let deps = Dependencies::new()?;
    let owner = deps.owner(&h, &authority);
    deps.initialize(&owner).await;

    // A conversation opened at a busy moment still knows whom it addresses.
    let session = deps.admitted.game_session_id;
    beside_a_write(&h.root, owner.open_npc_session(session)).await?;
    assert!(owner.states.chat.female_npc_speaker(session));

    // A potion drunk at a busy moment keeps the bonus of the World.
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let bonus = beside_a_write(&h.root, h.root.colours_potion_bonus(world, closes)).await?;
    assert!(matches!(bonus, Ok(true)), "{bonus:?}");

    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await?;
    Ok(())
}
