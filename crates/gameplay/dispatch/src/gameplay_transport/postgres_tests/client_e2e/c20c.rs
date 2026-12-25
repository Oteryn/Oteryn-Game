use super::super::{TestResult, client_e2e_runtime as support};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::raw_feature;
use oteryn_session::CommandStatus;

const BLESSING: &str = "oteryn:blessing.spiritual_shielding";

#[test]
fn client_e2e_c20c_death_notice_names_the_consumed_blessing() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::client_case(
        super::ClientDeathCase::Blessings,
        false,
        stringify!(client_e2e_c20c_death_notice_names_the_consumed_blessing),
    )
}

pub(super) async fn seed_blessing(pool: &sqlx::PgPool, character: &[u8; 16]) -> TestResult {
    // Seed a pre-existing holding. The live death runs after normal triggers resume.
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_character_blessings(character_id,blessing_key,provenance)
         VALUES(encode($1,'hex')::uuid,$2,'fixture')",
    )
    .bind(character.as_slice())
    .bind(BLESSING)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

pub(super) async fn exercise(
    pool: &sqlx::PgPool,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let report = super::play_client_death(owner, admitted, async |mut client| {
        let query = oteryn_client_ui::death_and_blessings::request_death_report();
        let mut malformed = query.clone();
        malformed.payload.push(1);
        let refusal = raw_feature::send(&mut client, &malformed).await?;
        assert_eq!(refusal.status, CommandStatus::Rejected);
        assert!(refusal.payload.is_empty());

        support::lethal_hit(owner, admitted).await?;
        super::wait_for_client_state(
            &mut client,
            tokio::time::Instant::now() + super::DEATH_OBSERVATION,
            "committed lethal vitals",
            |client| {
                client.actor_vitals().is_some_and(|vitals| {
                    vitals.health == 0 && vitals.death_occurrence_id.is_some()
                })
            },
        )
        .await?;
        let occurrence = client
            .actor_vitals()
            .and_then(|vitals| vitals.death_occurrence_id)
            .ok_or("lethal occurrence")?;
        // The delta leaves before the settlement; the respawn follows the committed receipt.
        super::wait_for_client_state(
            &mut client,
            tokio::time::Instant::now() + super::DEATH_OBSERVATION,
            "respawn",
            |client| {
                client
                    .actor_vitals()
                    .is_some_and(|vitals| vitals.health > 0)
            },
        )
        .await?;
        let accepted = raw_feature::send(&mut client, &query).await?;
        assert_eq!(accepted.status, CommandStatus::Accepted);
        let (reply, _) = oteryn_client_ui::death_outcome::decode(&accepted.payload, false)
            .ok_or("client death report")?;
        let report = reply.0.ok_or("committed death report")?;
        assert_eq!(report.protection.occurrence, occurrence);
        Ok(report)
    })
    .await?;
    assert_eq!(report.protection.consumed, [BLESSING]);
    assert_eq!(
        oteryn_client_ui::death_protection::notice(&report.protection),
        "Death — consumed: Spiritual Shielding"
    );
    let (before, after): (Vec<String>, Vec<String>) = sqlx::query_as(
        "SELECT blessings_before, blessings_after FROM game_character_death_receipts
         WHERE death_occurrence_id=encode($1,'hex')::uuid",
    )
    .bind(report.protection.occurrence.as_slice())
    .fetch_one(pool)
    .await?;
    assert_eq!(before, [BLESSING]);
    assert!(after.is_empty());
    let held: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_blessings")
        .fetch_one(pool)
        .await?;
    assert_eq!(held, 0);
    Ok(())
}
