//! The drying chain of a watered pot is authored twice: the server writes it and the database
//! admits it. Both tables must stay the same.
use super::TestResult;
use super::fixture::{Harness, run};
use oteryn_gameplay_items::event_planting::pot_decays;

#[test]
fn the_database_dries_a_watered_pot_as_the_server_does() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "watered_pots", true, false).await?;
        let rows: Vec<(i64, i64, i64)> = sqlx::query_as(
            "SELECT pot::bigint,coalesce(d.target_item,0),d.after_ms FROM generate_series(1,20000) pot
              CROSS JOIN LATERAL game_watered_pot_dries(pot::bigint) d ORDER BY pot",
        )
        .fetch_all(&harness.pool)
        .await?;
        let authored: Vec<(i64, i64, i64)> = (1..=20_000_u32)
            .filter_map(|pot| {
                let step = pot_decays(pot).first().copied()?;
                Some((i64::from(pot), i64::from(step.target), step.after_ms))
            })
            .collect();
        assert_eq!(authored.len(), 38);
        assert_eq!(rows, authored);
        harness.cleanup().await
    })
}
