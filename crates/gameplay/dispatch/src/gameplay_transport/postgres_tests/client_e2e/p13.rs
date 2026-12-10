use super::super::{
    f_p13_loyalty::{seed_build, set_points},
    fixture::Harness,
};
use super::TestResult;
use super::support::{self, client};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_ui::loyalty_skills::{self as ui, LoyaltySkillsPanel};

#[test]
fn client_e2e_p13_loyalty_skill_projection() -> TestResult {
    support::scenario(support::Case::P13)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    seed_build(h, "druid", 1600).await?;
    set_points(h, 3600).await?;
    support::with_client(owner, admitted, async |mut session| {
        let mut panel = LoyaltySkillsPanel { selected: true, ..Default::default() };
        let mut command = client::raw_feature::FeatureCommand {
            capability: ui::CAPABILITY_LOYALTY_SKILLS_V1, kind: ui::COMMAND_TYPE_LOYALTY_SKILLS_QUERY,
            payload: ui::request(&mut panel).ok_or("loyalty query")?,
        };
        let result = client::raw_feature::send(&mut session, &command).await?;
        assert_eq!(result.status, client::CommandStatus::Accepted);
        assert!(panel.finish(true, &result.payload));
        let confirmed = panel.snapshot.clone().ok_or("loyalty panel snapshot")?;
        assert_eq!((confirmed.points, confirmed.bonus_percent, confirmed.title.as_deref()),
            (3600, 50, Some("Keeper of Tibia")));
        assert_eq!(confirmed.skills[0].base, 1);
        assert!(confirmed.skills[0].with_loyalty > 1);

        command.payload.push(0);
        let result = client::raw_feature::send(&mut session, &command).await?;
        assert_eq!(result.status, client::CommandStatus::Rejected);
        assert!(!panel.finish(false, &result.payload));
        assert_eq!(panel.snapshot, Some(confirmed));
        assert_eq!(panel.error, Some("Skills could not be refreshed. Try Refresh."));
        let stored: (i64, i64) = sqlx::query_as("SELECT (SELECT loyalty_points FROM game_account_loyalty_projections), (SELECT mana_spent::bigint FROM game_character_build_state)")
            .fetch_one(&h.pool).await?;
        assert_eq!(stored, (3600, 1600));
        Ok(())
    }).await
}
