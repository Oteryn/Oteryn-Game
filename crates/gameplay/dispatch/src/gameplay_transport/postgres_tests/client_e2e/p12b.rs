use super::super::fixture::{Harness, id, pvp_source_death_fixture};
use super::TestResult;
use super::support::{self, runtime as client};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use client::{CommandStatus, cyclopedia_character::Badge};
use oteryn_client_ui::cyclopedia_character::{
    self as ui, CyclopediaCharacterPanel, Intent, PreparedRequest,
};

#[test]
fn client_e2e_p12b_badge_visibility() -> TestResult {
    support::scenario(support::Case::P12b)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    sqlx::query("INSERT INTO game_account_loyalty_projections(account_id,loyalty_points,platform_revision) SELECT account_id,101,1 FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
            .bind(admitted.item_fence.ok_or("character fence")?.character_id.as_bytes().as_slice())
            .execute(&h.pool).await?;
    // A real second character, sharing the account data, that gave no VIP consent.
    pvp_source_death_fixture::seed_root(&h.pool, 41, 60, 42).await?;
    support::with_step_peer(owner, admitted, async |mut session| {
        let mut panel = CyclopediaCharacterPanel {
            selected: true,
            ..Default::default()
        };
        let badge = Badge::TibiaLoyalistGrade1;
        for intent in [
            Intent::Badges,
            Intent::SetBadgeVisibility {
                badge: badge.id(),
                public: false,
            },
        ] {
            let command = PreparedRequest::character(&panel, intent).ok_or("badge command")?;
            command.mark_pending(&mut panel);
            let result = client::raw_feature::send(&mut session, command.command()).await?;
            assert_eq!(result.status, CommandStatus::Accepted);
            command.apply_reply(&mut panel, None, &result, false);
            assert_eq!(panel.feedback, None);
        }
        assert!(panel.badge_visibility_known);
        assert!(
            ui::badge_text(&panel).contains("Tibia Loyalist (Grade 1) — earned; hidden publicly")
        );

        let mut other = CyclopediaCharacterPanel {
            selected: true,
            target: Some(id(60)),
            ..Default::default()
        };
        let query =
            PreparedRequest::character(&other, Intent::Badges).ok_or("other badge query")?;
        query.mark_pending(&mut other);
        let result = client::raw_feature::send(&mut session, query.command()).await?;
        assert_eq!(result.status, CommandStatus::Rejected);
        query.apply_reply(&mut other, None, &result, false);
        assert_eq!(
            other.feedback,
            Some("The server refused the character query")
        );
        assert!(other.badges.is_none());

        let visibility: Vec<(i16, bool)> =
            sqlx::query_as("SELECT badge,is_public FROM game_account_badge_visibility")
                .fetch_all(&h.pool)
                .await?;
        assert_eq!(visibility, [(i16::from(badge.id()), false)]);
        assert_eq!(
            support::count(
                h,
                "SELECT count(*) FROM game_account_badge_visibility_receipts"
            )
            .await?,
            1
        );
        Ok(())
    })
    .await
}
