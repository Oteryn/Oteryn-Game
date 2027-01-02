//! S074: the consent to be shown in casts, clicked in the Cast settings. A change names the
//! revision the server gave last, and the window keeps the old value until the answer.
use super::*;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::Live,
};
use oteryn_client_runtime::cast::Message;

/// CAST_CONSENT_V1's command.
const CONSENT: u32 = 503;
const OFF: &str = "Allow me to be shown in casts: off";
const ON: &str = "Allow me to be shown in casts: on";

/// Clicks the button of the form with this index.
fn point(live: &mut Live, name: &str, index: usize) -> TestResult {
    live.client.click(name, |app| {
        let world = app.world_mut();
        world
            .query::<(Entity, &Control)>()
            .iter(world)
            .find_map(|(entity, control)| (control.action == Some(index)).then_some(entity))
    })
}

fn state(revision: u64, allowed: bool) -> TestResult<Vec<u8>> {
    let message = Message::ConsentState { revision, allowed };
    message
        .encode()
        .map_err(|error| format!("{error:?}").into())
}

fn change(revision: u64, allowed: bool) -> TestResult<Vec<u8>> {
    let message = Message::ConsentSet { revision, allowed };
    message
        .encode()
        .map_err(|error| format!("{error:?}").into())
}

// Server caller of every answer: `CombatOwner::cast_wire` (gameplay_transport/cast.rs), which
// gives the state with the next revision, or no payload when the revision is an old one.
#[test]
fn cast_consent_changes_with_the_answer_and_names_the_last_revision() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let query = Message::ConsentQuery
                .encode()
                .map_err(|error| format!("{error:?}"))?;
            let mut live = Live::new(size, &[6, 292], &[])?;
            live.client.press_chord("CTRL+ALT+SHIFT+S")?;
            let id = live.asks_for("the consent on opening", CONSENT, &query)?;
            live.server.accept(id, &state(5, false)?)?;
            live.shows(OFF)?;

            // Allowed: nothing changes before the answer, and one request goes out.
            point(&mut live, "Allow shown", 3)?;
            let id = live.asks_for("allow at revision 5", CONSENT, &change(5, true)?)?;
            for _ in 0..5 {
                live.client.app.update();
                assert!(live.says(OFF), "the consent changed before the answer");
                assert!(!live.says(ON), "the consent changed before the answer");
            }
            live.server.accept(id, &state(6, true)?)?;
            live.shows(ON)?;

            // Another session of the account moved the revision on: refused, and still on.
            point(&mut live, "Hide me", 4)?;
            let id = live.asks_for("hide at revision 6", CONSENT, &change(6, false)?)?;
            live.server.refuse(id, &[])?;
            live.shows("Character consent unavailable; refresh and try again")?;
            assert!(live.says(ON), "a refused change showed as done");

            // Read again, the next change names the new revision.
            point(&mut live, "Read consent", 2)?;
            let id = live.asks_for("the consent again", CONSENT, &query)?;
            live.server.accept(id, &state(9, true)?)?;
            live.client.wait("the refusal to go", |app| {
                !has_summary(app, "Character consent unavailable; refresh and try again")
            })?;
            point(&mut live, "Hide me", 4)?;
            let id = live.asks_for("hide at revision 9", CONSENT, &change(9, false)?)?;
            assert!(live.says(ON), "the consent changed before the answer");
            live.server.accept(id, &state(10, false)?)?;
            live.shows(OFF)?;
        }
        Ok(())
    })
}
