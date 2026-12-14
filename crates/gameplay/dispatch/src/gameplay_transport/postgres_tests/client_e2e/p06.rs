use super::TestResult;
use super::support::{self, runtime as client};
use oteryn_client_ui::wheel_allocation::Intent;

#[test]
fn client_e2e_p06_wheel_save_and_budget_refusal() -> TestResult {
    support::wheel_scenario(async |h, mut session, mut panel| {
        assert_eq!(panel.points, [0; 36]);
        let mut points = [0; 36];
        points[20] = 1;
        panel.points = points;
        assert_eq!(
            support::wheel_action(&mut session, &mut panel, Intent::Save, 160).await?,
            client::CommandStatus::Accepted
        );
        assert_eq!(panel.feedback, Some("The server confirmed the request"));
        assert_eq!(panel.points, points);
        let committed = panel.confirmed_wheel.clone().ok_or("saved Wheel")?;
        assert_eq!((committed.revision, committed.points), (1, points));

        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        panel.points[21] = 1;
        assert_eq!(
            support::wheel_action(&mut session, &mut panel, Intent::Save, 161).await?,
            client::CommandStatus::Accepted
        );
        assert_eq!(
            panel.feedback,
            Some("The server refused the change; check Premium, points, location and resources")
        );
        assert_eq!(panel.confirmed_wheel, Some(committed));
        assert_eq!(panel.points, points);
        let slots: Vec<(i16, i16)> =
            sqlx::query_as("SELECT slot,points FROM game_character_wheel_slots ORDER BY slot")
                .fetch_all(&h.pool)
                .await?;
        assert_eq!(slots, [(21, 1)]);
        assert_eq!(
            support::count(h, "SELECT count(*) FROM game_character_wheel_receipts").await?,
            1
        );
        Ok(())
    })
}
