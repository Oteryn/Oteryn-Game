use super::super::fixture::{Harness, debug, id, pvp_source_death_fixture};
use super::TestResult;
use super::support::{self, runtime as client};
use crate::durability::account_achievement::{
    AchievementGrantOutcome, AchievementGrantRequest, AchievementSourceEvent,
};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_ui::cyclopedia_character::{self as ui, CyclopediaCharacterPanel, Intent};

const KEY: &str = "oteryn:achievement/here_fishy_fishy";

#[test]
fn client_e2e_p11_private_achievement_page() -> TestResult {
    support::scenario(support::Case::P11)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let fence = super::super::death_ml_loss_composed_fixtures::current_fence(
        owner,
        admitted.game_session_id,
    )
    .await?;
    let grants = h
        .root
        .commit_test_achievement_grants(
            owner.character,
            &h.node,
            fence,
            vec![AchievementGrantRequest {
                catalogue: owner.achievements.lookup(KEY),
                achievement_key: KEY.into(),
                source: AchievementSourceEvent {
                    kind: "oteryn:client-e2e-p11".into(),
                    event_id: id(83).to_vec(),
                },
            }],
        )
        .await
        .map_err(debug)?;
    let [AchievementGrantOutcome::Granted(grant)] = grants.as_slice() else {
        return Err("fixture achievement grant was refused".into());
    };
    assert_eq!(grant.achievement_key, KEY);
    // A real second character, sharing the granted achievement, that gave no VIP consent.
    pvp_source_death_fixture::seed_root(&h.pool, 41, 60, 42).await?;
    support::with_step_peer(owner, admitted, async |mut session| {
        let mut panel = CyclopediaCharacterPanel {
            selected: true,
            ..Default::default()
        };
        let query = ui::request(&mut panel, Intent::Achievements).ok_or("achievement query")?;
        let result = client::raw_feature::send(&mut session, &query).await?;
        assert_eq!(result.status, client::CommandStatus::Accepted);
        assert!(ui::apply_result(&mut panel, &result));
        let page = panel
            .achievements
            .page
            .as_ref()
            .ok_or("achievements page")?;
        assert!(page.rows.iter().any(
            |row| row.name == "Here, Fishy Fishy!" && row.earned_at == grant.earned_at_unix_ms
        ));

        panel.change_target(Some(id(60)));
        let query =
            ui::request(&mut panel, Intent::Achievements).ok_or("foreign achievement query")?;
        let result = client::raw_feature::send(&mut session, &query).await?;
        assert_eq!(result.status, client::CommandStatus::Rejected);
        assert!(!ui::apply_result(&mut panel, &result));
        assert!(panel.achievements.page.is_none());
        assert!(panel.feedback.is_some());
        let keys: Vec<String> = sqlx::query_scalar(
            "SELECT achievement_key FROM game_account_achievements ORDER BY achievement_key",
        )
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(keys, [KEY]);
        Ok(())
    })
    .await
}
