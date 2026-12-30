#[cfg(bevy_shell)]
#[test]
fn battle_instinct_shortcut_opens_detail_panel()
-> Result<(), crate::play::feature_0276_condition_status::protocol::test_support::Error> {
    use crate::play::feature_0276_condition_status::protocol::test_support::{
        StatusWindowTest, scenario,
    };
    use oteryn_session::{CommandStatus, battle_instinct_status::BattleInstinctStatus};

    scenario(|| {
        let mut fixture = StatusWindowTest::new(278, true)?;
        fixture.press(5)?;
        assert!(StatusWindowTest::tells(
            &fixture.app,
            &["Battle Instinct"]
        ));
        let status = BattleInstinctStatus {
            active: true,
            melee: 4,
            shielding: 24,
        };
        fixture.reply(
            494,
            1,
            CommandStatus::Accepted,
            &status.encode().ok_or("Battle Instinct payload")?,
        )?;
        fixture.wait_for(|app| StatusWindowTest::tells(app, &["Melee | +4", "Shielding | +24"]))?;
        fixture.click("Refresh")?;
        fixture.reply(494, 2, CommandStatus::Rejected, &[])?;
        fixture.wait_for(|app| {
            StatusWindowTest::tells(app, &["Battle Instinct could not be refreshed. Try Refresh."])
        })
    })
}
