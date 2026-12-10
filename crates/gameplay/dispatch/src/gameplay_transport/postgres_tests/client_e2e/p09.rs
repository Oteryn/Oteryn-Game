use super::super::fixture::Harness;
use super::TestResult;
use super::support::{self, runtime as client};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use client::daily_reward::{self, DailyRewardCommand};
use oteryn_client_ui::daily_reward::{self as ui, DailyRewardPanel, Intent};

#[test]
fn client_e2e_p09_remote_daily_reward() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    support::scenario(support::Case::P09)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let character = admitted
        .item_fence
        .ok_or("daily reward fence")?
        .character_id;
    support::with_step_peer(owner, admitted, async |mut session| {
        let mut panel = DailyRewardPanel {
            selected: session.is_selected(daily_reward::daily_reward::CAPABILITY_DAILY_REWARD_V2),
            access_selected: session.is_selected(
                daily_reward::daily_reward::CAPABILITY_DAILY_REWARD_ACCESS_V1,
            ),
            ..Default::default()
        };
        let refused = daily_reward::send(&mut session, &DailyRewardCommand::RemoteClaim).await?;
        assert_eq!(refused.status, client::CommandStatus::Rejected);
        assert!(!ui::apply_result(&mut panel, &refused));
        assert_eq!(panel.feedback, Some("The daily reward cannot be claimed now"));
        assert_eq!(support::count(h, "SELECT count(*) FROM game_character_daily_reward_claims").await?, 0);

        sqlx::query("INSERT INTO game_character_daily_reward_access(character_id,tokens) VALUES(encode($1,'hex')::uuid,2)")
            .bind(character.as_bytes().as_slice()).execute(&h.pool).await?;
        let refresh = ui::request(&mut panel, Intent::Refresh).ok_or("daily reward refresh")?;
        assert!(ui::apply_result(&mut panel, &daily_reward::send(&mut session, &refresh).await?));
        assert!(panel.remote_claim_available());
        let claim = ui::request(&mut panel, Intent::RemoteClaim).ok_or("daily reward claim")?;
        let response = daily_reward::send(&mut session, &claim).await?;
        assert_eq!(response.status, client::CommandStatus::Accepted);
        assert!(ui::apply_result(&mut panel, &response));
        let wall = panel.wall.ok_or("daily reward wall")?;
        assert!(wall.claimed);
        assert!(!wall.claim_enabled);
        assert_eq!(panel.feedback, Some("Daily reward claimed"));
        let durable: (i64, i64, i64) = sqlx::query_as("SELECT (SELECT tokens FROM game_character_daily_reward_access), (SELECT count(*) FROM game_character_daily_reward_claims), (SELECT count(*) FROM game_character_daily_reward_lines)")
            .fetch_one(&h.pool).await?;
        assert_eq!(durable, (1, 1, 1));
        Ok(())
    }).await
}
