#[cfg(bevy_shell)]
#[test]
fn conditions_shortcut_opens_detail_window_with_refresh()
-> Result<(), crate::play::feature_0276_condition_status::protocol::test_support::Error> {
    use crate::play::feature_0276_condition_status::protocol::test_support::{
        StatusWindowTest, scenario,
    };
    use oteryn_session::{
        CommandStatus,
        condition_status::{ActiveCondition, ConditionStatus},
    };

    scenario(|| {
        let mut fixture = StatusWindowTest::new(276, false)?;
        let opened = std::time::Instant::now();
        fixture.press(6)?;
        // The control panel has a button "Conditions" as well; the window has its key.
        assert!(StatusWindowTest::shows(
            &mut fixture.app,
            &["Conditions —"]
        ));
        assert!(StatusWindowTest::shows(&mut fixture.app, &["Refresh"]));
        let mut status = ConditionStatus {
            conditions: vec![ActiveCondition {
                icon: 1,
                sub_id: 0,
                remaining_ms: 4_001,
            }],
        };
        fixture.reply(
            492,
            1,
            CommandStatus::Accepted,
            &status.encode().ok_or("conditions payload")?,
        )?;
        fixture.wait_for(|app| StatusWindowTest::shows(app, &["Poison: 5s"]))?;

        status.conditions[0].remaining_ms = 3_000;
        // The only path that can enqueue the next request here is the open form's tick.
        fixture.wait_for(|app| {
            StatusWindowTest::link(app).is_some_and(|link| link.condition_status_panel().pending)
        })?;
        assert!(opened.elapsed() >= std::time::Duration::from_secs(1));
        fixture.reply(
            492,
            2,
            CommandStatus::Accepted,
            &status.encode().ok_or("conditions payload")?,
        )?;
        fixture.wait_for(|app| StatusWindowTest::shows(app, &["Poison: 3s"]))?;
        fixture.click("Refresh")?;
        fixture.reply(492, 3, CommandStatus::Rejected, &[])?;
        fixture
            .wait_for(|app| StatusWindowTest::shows(app, &["Conditions could not be refreshed"]))?;
        fixture.click("Close")?;
        assert!(!StatusWindowTest::shows(
            &mut fixture.app,
            &["Conditions —"]
        ));
        Ok(())
    })
}
