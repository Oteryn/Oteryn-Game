use super::super::{TestResult, client_e2e_runtime as support};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};

#[test]
fn client_e2e_c20a_death_report_shows_the_committed_experience_loss() -> TestResult {
    super::client_case(
        super::ClientDeathCase::Experience,
        false,
        stringify!(client_e2e_c20a_death_report_shows_the_committed_experience_loss),
    )
}

pub(super) async fn exercise(
    pool: &sqlx::PgPool,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let report = support::death_report(owner, admitted).await?;
    let notice = oteryn_client_ui::death_protection::receipt_notice(
        &report.protection,
        Some((report.death_type, report.experience_lost)),
        None,
    );
    let (before, after, lost): (i64, i64, i64) = sqlx::query_as(
        "SELECT experience_before, experience_after, experience_lost FROM game_character_death_receipts
         WHERE death_occurrence_id=encode($1,'hex')::uuid",
    ).bind(report.protection.occurrence.as_slice()).fetch_one(pool).await?;
    assert!(lost > 0);
    assert_eq!(lost, before - after);
    assert_eq!(report.experience_lost, u64::try_from(lost)?);
    assert!(
        notice
            .lines()
            .any(|line| line == format!("Experience lost: {lost}"))
    );
    Ok(())
}
