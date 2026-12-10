use super::super::{TestResult, client_e2e_runtime as support};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};

#[test]
fn client_e2e_c20c_death_notice_names_the_consumed_blessing() -> TestResult {
    super::client_case(
        super::ClientDeathCase::Blessings,
        false,
        stringify!(client_e2e_c20c_death_notice_names_the_consumed_blessing),
    )
}

pub(super) async fn exercise(
    pool: &sqlx::PgPool,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let report = support::death_report(owner, admitted).await?;
    assert_eq!(
        report.protection.consumed,
        ["oteryn:blessing.spiritual_shielding"]
    );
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
    assert_eq!(before, ["spiritual_shielding"]);
    assert!(after.is_empty());
    let held: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_blessings")
        .fetch_one(pool)
        .await?;
    assert_eq!(held, 0);
    Ok(())
}
