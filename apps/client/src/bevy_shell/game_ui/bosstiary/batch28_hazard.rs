//! The hazard level goes up by one step, and the window shows the level the server confirmed.
use super::{
    batch24_slot::{open, payload, press},
    *,
};
use crate::bevy_shell::click_harness::{Client, SIZES, TestResult, scenario};

const HAZARD: u32 = 169;
const RAISE: Kind = Kind::Request(Intent::HazardRaise);
/// The window's text for a command that it does not send.
const OUT_OF_RANGE: &str = "Enter valid boss, slot (1-2), or hazard level (1-12)";

/// `AdmissionOwners::hazard_wire` of dispatch-core answers a query and a selection with the
/// highest unlocked level and the selected one.
fn levels(client: &Client, unlocked: u8, selected: u8) {
    client
        .outbox
        .bevy_bosstiary_result(&accepted(vec![unlocked, selected]));
}

/// The settled window reads this and not that.
fn shows(client: &mut Client, wanted: &str, other: Option<&str>) -> TestResult {
    client.wait(wanted, |app| {
        let text = window_text(app);
        text.contains(wanted) && other.is_none_or(|other| !text.contains(other))
    })
}

#[test]
fn the_hazard_level_rises_by_one_after_the_answer_and_stops_at_the_unlocked_one() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = open(size)?;
            // The slots the window asked for while it opened are refused.
            let mut refused = accepted(Vec::new());
            refused.status = oteryn_session::CommandStatus::Rejected;
            client.outbox.bevy_bosstiary_result(&refused);
            client.click("the Encounter tab", |app| {
                let world = app.world_mut();
                world
                    .query::<(Entity, &TabButton)>()
                    .iter(world)
                    .find_map(|(entity, tab)| (tab.1 == BossTab::Encounter).then_some(entity))
            })?;

            press(&mut client, "Hazard", Kind::Request(Intent::HazardQuery))?;
            assert!(payload(&mut client, HAZARD)?.is_empty());
            levels(&client, 5, 3);
            shows(&mut client, "Hazard level: 3 (unlocked 5)", None)?;

            press(&mut client, "Raise hazard", RAISE)?;
            assert_eq!(payload(&mut client, HAZARD)?, [4]);
            shows(&mut client, "Hazard level: 3 (unlocked 5)", None)?;
            // A player without control of the character gets a rejection without a payload.
            client.outbox.bevy_bosstiary_result(&refused);
            shows(
                &mut client,
                "The server refused the boss status query",
                None,
            )?;
            shows(&mut client, "Hazard level: 3 (unlocked 5)", None)?;

            for level in [4_u8, 5] {
                press(&mut client, "Raise hazard", RAISE)?;
                assert_eq!(payload(&mut client, HAZARD)?, [level]);
                levels(&client, 5, level);
                shows(
                    &mut client,
                    &format!("Hazard level: {level} (unlocked 5)"),
                    Some("The server refused the boss status query"),
                )?;
            }

            // The next level is locked: the next command is the one of the lower button.
            press(&mut client, "Raise hazard", RAISE)?;
            shows(&mut client, OUT_OF_RANGE, None)?;
            press(
                &mut client,
                "Lower hazard",
                Kind::Request(Intent::HazardLower),
            )?;
            assert_eq!(payload(&mut client, HAZARD)?, [4]);
            levels(&client, 5, 4);
            shows(
                &mut client,
                "Hazard level: 4 (unlocked 5)",
                Some(OUT_OF_RANGE),
            )?;
        }
        Ok(())
    })
}
