#[cfg(bevy_shell)]
#[test]
fn rest_shortcut_opens_rest_window_with_streak_and_bonuses()
-> Result<(), crate::play::feature_0276_condition_status::protocol::test_support::Error> {
    use crate::play::feature_0276_condition_status::protocol::test_support::{
        StatusWindowTest, scenario,
    };
    use oteryn_session::{CommandStatus, rest_status::RestStatus};

    scenario(|| {
        let mut fixture = StatusWindowTest::new(277, false)?;
        fixture.press(21)?;
        assert!(StatusWindowTest::shows(
            &mut fixture.app,
            &["Rest and stamina"]
        ));
        let status = RestStatus {
            inside_resting_area: true,
            streak: 5,
            food_remaining_ms: 4_200,
            health_multiplier: 2,
            mana_multiplier: 1,
            stamina: true,
            soul: true,
        };
        fixture.reply(
            493,
            1,
            CommandStatus::Accepted,
            &status.encode().ok_or("rest payload")?,
        )?;
        fixture.wait_for(|app| {
            StatusWindowTest::shows(
                app,
                &[
                    "Daily streak: 5",
                    "Rest health bonus: double",
                    "Rest mana bonus: normal",
                ],
            )
        })
    })
}
