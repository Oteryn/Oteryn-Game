//! A background poll and a player's look need neither the write connection nor the World lock.
use super::fixture::{Harness, debug, run};
use super::{TestResult, prepare_current_session};
use crate::domain::character_name::CharacterName;
use crate::durability::DurabilityRoot;
use crate::foundation::WorldId;

#[test]
fn looks_answer_while_the_write_connection_and_the_relations_are_taken() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("looks-beside-writes", || {
        run(async |admin| scenario(admin).await)
    })
}

async fn scenario(admin: String) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, "looks_beside_writes", true, false).await?;
    prepare_current_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let pooled = h.root.clone().with_test_read_connections(1);
    let (world, name): (Vec<u8>, String) =
        sqlx::query_as("SELECT uuid_send(world_id), name FROM game_character_roots LIMIT 1")
            .fetch_one(&h.pool)
            .await?;
    let world_id = WorldId::decode(&world).map_err(debug)?;
    let names = vec![CharacterName::parse(&name).map_err(debug)?];

    // Another session writes an admission relation, so the World lock has to wait for it.
    let mut writer = h.pool.begin().await?;
    sqlx::query("LOCK TABLE game_durability_reconnect_sessions IN ROW EXCLUSIVE MODE")
        .execute(&mut *writer)
        .await?;
    let mut other = h.pool.begin().await?;
    let refused =
        sqlx::query("LOCK TABLE game_durability_reconnect_sessions IN EXCLUSIVE MODE NOWAIT")
            .execute(&mut *other)
            .await;
    let code = refused.err().and_then(|error| {
        error
            .as_database_error()?
            .code()
            .map(|code| code.into_owned())
    });
    assert_eq!(code.as_deref(), Some("55P03"), "the relation is not held");
    other.rollback().await?;

    let held =
        crate::gameplay_transport::fixture_checkout(h.root.checkout_ready()).map_err(debug)?;
    let poll = DurabilityRoot::with_background_holder(pooled.cake_world_bonus(world_id)).await;
    assert!(matches!(poll, Ok(None)), "the background poll: {poll:?}");
    let levels = pooled
        .read_console_levels(&authority, *world_id.as_bytes(), names.clone())
        .await
        .map_err(debug)?;
    assert!(matches!(levels.as_slice(), [Some(_)]), "{levels:?}");
    // The same look needs the write connection where the root has no read connections.
    let refused = h
        .root
        .read_console_levels(&authority, *world_id.as_bytes(), names)
        .await;
    assert!(refused.is_err(), "the write connection is not held");

    drop(held);
    writer.rollback().await?;
    drop(authority);
    drop(seal);
    h.cleanup().await?;
    Ok(())
}
