//! A tutorial hint of the server: read as a step, closed, and still listed in the Compendium.
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, player_keys::button_captioned, scenario},
    game_ui::live_client_tests::batch17_script::{Answer, Played, fault},
};
use oteryn_session::test_support::wire::{
    DomainSnapshot,
    tutorial_notices::{
        CAPABILITY_TUTORIAL_NOTICES_V1, STATE_DOMAIN_TUTORIAL_NOTICES, TUTORIAL_NOTICES_SNAPSHOT,
        TutorialNotice, encode_tutorial_notice,
    },
};

const KNIGHT: &str = "Knight tutorial: approach a creature and attack with your melee weapon.";
const PALADIN: &str = "Paladin tutorial: equip your distance weapon and attack a creature.";

/// The delta `emit_notice` of `crates/gameplay/dispatch` sends for a hint of the tutorial rules.
fn hint(played: &mut Played, revision: u64, id: u8) -> TestResult {
    let notice = encode_tutorial_notice(&TutorialNotice::Hint(id)).map_err(fault)?;
    played.push(STATE_DOMAIN_TUTORIAL_NOTICES, revision, 1, notice)
}

/// Waits until this step is the only one on the screen.
fn step(played: &mut Played, number: &str, text: &str) -> TestResult {
    let wanted = format!("Tutorial — {number}\n\n{text}");
    played.texts(number, |texts| {
        texts
            .iter()
            .filter(|text| text.starts_with("Tutorial — Step"))
            .eq([&wanted])
    })
}

/// Waits until no step is on the screen.
fn no_step(played: &mut Played) -> TestResult {
    played.texts("no tutorial step", |texts| {
        !texts.iter().any(|text| text.starts_with("Tutorial — Step"))
    })
}

fn compendium(texts: &[String]) -> Option<&String> {
    texts
        .iter()
        .find(|text| text.contains("Tutorial and server save (Ctrl+Shift+N)"))
}

#[test]
fn a_closed_tutorial_step_does_not_return_and_the_compendium_keeps_its_text() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = Played::new(
                size,
                &[6, CAPABILITY_TUTORIAL_NOTICES_V1],
                &[DomainSnapshot {
                    domain_id: STATE_DOMAIN_TUTORIAL_NOTICES,
                    revision: 0,
                    snapshot_type: 1,
                    payload: TUTORIAL_NOTICES_SNAPSHOT,
                }],
                |_, _| Ok(Answer::reject(Vec::new())),
            )?;
            hint(&mut played, 0, 3)?;
            step(&mut played, "Step 1 of 1", KNIGHT)?;
            played.press("Close")?;
            no_step(&mut played)?;

            // The next hint shows alone: the closed one does not return with it.
            hint(&mut played, 1, 4)?;
            step(&mut played, "Step 2 of 2", PALADIN)?;
            played.press("Next")?;
            no_step(&mut played)?;

            played.client.press_chord("CTRL+SHIFT+N")?;
            played.texts("both hints in the Compendium", |texts| {
                compendium(texts).is_some_and(|text| {
                    text.matches(KNIGHT).count() == 1 && text.matches(PALADIN).count() == 1
                })
            })?;
            played
                .client
                .click("Close", |app| button_captioned(app, "Close"))?;
            played.texts("the closed Compendium", |texts| compendium(texts).is_none())?;
            no_step(&mut played)?;
        }
        Ok(())
    })
}
