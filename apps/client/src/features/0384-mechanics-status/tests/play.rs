#[cfg(bevy_shell)]
#[test]
fn mechanics_shortcut_opens_character_effects()
-> Result<(), crate::play::feature_0276_condition_status::protocol::test_support::Error> {
    use crate::play::feature_0276_condition_status::protocol::test_support::{
        StatusWindowTest, scenario,
    };
    use oteryn_session::{
        CommandStatus,
        condition_status::ConditionStatus,
        mechanics_status::{DeathConsumption, EffectTimer, MechanicsStatus, MemberEffects},
    };

    scenario(|| {
        let mut fixture = StatusWindowTest::new(384, false)?;
        fixture.press(24)?;
        assert!(StatusWindowTest::tells(
            &fixture.app,
            &["Character effects"]
        ));
        let status = MechanicsStatus {
            observed_unix_ms: 10_000,
            dust: 75,
            dust_limit: 100,
            deaths: vec![DeathConsumption {
                at_unix_ms: 5_000,
                consumed: vec!["oteryn:blessing.twist_of_fate".into()],
            }],
            timers: vec![EffectTimer {
                key: "wealth_duplex".into(),
                remaining_ms: 4_200,
                online_only: true,
            }],
            members: vec![MemberEffects {
                character: [7; 16],
                name: "Ariadne".into(),
                conditions: Some(ConditionStatus { conditions: vec![] }),
                party_spell_remaining_ms: [0, 3_000, 0, 0, 0],
                bonuses: [6, 0, 0, 0, 0],
            }],
        };
        fixture.reply(
            669,
            1,
            CommandStatus::Accepted,
            &status.encode().ok_or("mechanics payload")?,
        )?;
        fixture.wait_for(|app| {
            StatusWindowTest::tells(
                app,
                &[
                    "Dust | 75 / 100",
                    "Twist of Fate | consumed",
                    "Wealth Duplex | 5s (online time)",
                    "Ariadne",
                    "Damage reduction | 6%",
                    "Protect Party | 3s",
                ],
            )
        })
    })
}
