//! The status tables as the player sees them: opened by their keys, one row for each value.
use super::{fits, press, reads, row_reads};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::batch17_script::{Answer, Played},
};
use oteryn_session::{
    battle_instinct_status::BattleInstinctStatus,
    condition_status::{ActiveCondition, ConditionStatus},
    mechanics_status::{EffectTimer, MechanicsStatus},
    rest_status::RestStatus,
};

/// Capability, command, key, width and the rows the answer must show.
type Case = (
    u32,
    u32,
    &'static str,
    f32,
    Vec<u8>,
    &'static [(&'static str, &'static str)],
);

fn cases() -> TestResult<[Case; 4]> {
    let condition = |icon, remaining_ms| ActiveCondition {
        icon,
        sub_id: 0,
        remaining_ms,
    };
    let conditions = ConditionStatus {
        conditions: vec![condition(1, 5_000), condition(13, 125_000)],
    };
    let rest = RestStatus {
        inside_resting_area: true,
        streak: 5,
        food_remaining_ms: 4_200,
        health_multiplier: 2,
        mana_multiplier: 1,
        stamina: true,
        soul: false,
    };
    let battle = BattleInstinctStatus {
        active: true,
        melee: 4,
        shielding: 24,
    };
    let character = MechanicsStatus {
        observed_unix_ms: 10_000,
        dust: 75,
        dust_limit: 100,
        deaths: Vec::new(),
        timers: vec![EffectTimer {
            key: "wealth_duplex".into(),
            remaining_ms: 4_200,
            online_only: true,
        }],
        members: Vec::new(),
    };
    Ok([
        (
            276,
            492,
            "CTRL+ALT+SHIFT+C",
            320.,
            conditions.encode().ok_or("conditions")?,
            &[("Poison", "5s"), ("Haste", "02:05")],
        ),
        (
            277,
            493,
            "CTRL+ALT+SHIFT+R",
            380.,
            rest.encode().ok_or("rest")?,
            &[
                ("Inside resting area", ""),
                ("Daily streak", "5"),
                ("Food", "5 s"),
                ("Rest health bonus", "double"),
                ("Soul regeneration", "inactive"),
            ],
        ),
        (
            278,
            494,
            "CTRL+ALT+SHIFT+B",
            320.,
            battle.encode().ok_or("battle")?,
            &[
                ("Battle Instinct", "Active"),
                ("Melee", "+4"),
                ("Shielding", "+24"),
            ],
        ),
        (
            384,
            669,
            "CTRL+ALT+SHIFT+U",
            480.,
            character.encode().ok_or("effects")?,
            &[
                ("Dust", "75 / 100"),
                ("No recorded deaths", ""),
                ("Wealth Duplex", "5s (online time)"),
                ("No party", ""),
            ],
        ),
    ])
}

#[test]
fn each_status_key_opens_a_table_with_a_row_for_every_value() -> TestResult {
    scenario(|| {
        for (capability, kind, key, width, payload, rows) in cases()? {
            let mut played = Played::new(SIZES[1], &[capability], &[], move |asked, _| {
                Ok(if asked == kind {
                    Answer::accept(payload.clone())
                } else {
                    Answer::reject(Vec::new())
                })
            })?;
            played.client.press_chord(key)?;
            for (name, value) in rows {
                row_reads(&mut played.client, name, &[*value])?;
            }
            fits(&mut played.client, width)?;
            press(&mut played.client, "Refresh")?;
            press(&mut played.client, "Close")?;
            played
                .client
                .wait("the window gone", |app| super::window(app).is_none())?;
        }
        Ok(())
    })
}

#[test]
fn a_character_without_a_condition_reads_that_there_is_none() -> TestResult {
    scenario(|| {
        let none = ConditionStatus::default().encode().ok_or("conditions")?;
        let mut played = Played::new(SIZES[0], &[276], &[], move |_, _| {
            Ok(Answer::accept(none.clone()))
        })?;
        played.client.press_chord("CTRL+ALT+SHIFT+C")?;
        reads(&mut played.client, "No active conditions")
    })
}
