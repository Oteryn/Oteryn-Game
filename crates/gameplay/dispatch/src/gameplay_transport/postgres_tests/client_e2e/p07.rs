use super::TestResult;
use super::support::{self, runtime as client};
use oteryn_client_ui::wheel_allocation::Intent;
use oteryn_gameplay_progression::atelier::AtelierState;

#[test]
fn client_e2e_p07_atelier_lock_and_stale_refusal() -> TestResult {
    support::wheel_scenario(async |h, mut session, mut panel| {
        let gem = panel.selected_gem().ok_or("Gem Atelier selection")?;
        assert!(!gem.locked);
        let gem_id = gem.id;
        let mut stale_panel = panel.clone();
        assert_eq!(
            support::wheel_action(&mut session, &mut panel, Intent::ToggleLock, 170).await?,
            client::CommandStatus::Accepted
        );
        assert_eq!(panel.feedback, Some("The server confirmed the request"));
        assert_eq!(
            panel.selected_gem().map(|gem| (gem.id, gem.locked)),
            Some((gem_id, true))
        );
        let committed = panel.confirmed_atelier.ok_or("locked Atelier")?;

        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        assert_eq!(
            support::wheel_action(&mut session, &mut stale_panel, Intent::ToggleLock, 171).await?,
            client::CommandStatus::Accepted
        );
        assert_eq!(
            stale_panel.feedback,
            Some("The server refused the change; check Premium, points, location and resources")
        );
        assert_eq!(
            stale_panel.selected_gem().map(|gem| (gem.id, gem.locked)),
            Some((gem_id, true))
        );
        let state: AtelierState = serde_json::from_value(
            sqlx::query_scalar("SELECT state_json FROM game_character_atelier_state")
                .fetch_one(&h.pool)
                .await?,
        )?;
        assert_eq!(state.revision, committed.revision);
        assert_eq!(
            state
                .gems
                .get(&u128::from_be_bytes(gem_id))
                .map(|gem| gem.locked),
            Some(true)
        );
        assert_eq!(
            support::count(
                h,
                "SELECT count(*) FROM game_character_atelier_receipts WHERE kind='SET_LOCK'"
            )
            .await?,
            1
        );
        Ok(())
    })
}
