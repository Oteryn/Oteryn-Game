//! The second owned familiar is chosen and saved with the mouse over a real session.
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, player_keys::button_captioned, scenario},
    game_ui::live_client_tests::Live,
};
use oteryn_protocol_oteryn::appearance::familiar::{
    CAPABILITY_FAMILIAR_APPEARANCE_V1, CHANGE, Change, Choice, QUERY, View,
};
use oteryn_session::test_support::wire::CommandStatus;

const KEYS: [(&str, u32); 2] = [
    ("oteryn:creature.knight_familiar", 991),
    ("oteryn:creature.paladin_familiar", 992),
];
const SAVED: &str = "Knight Familiar (saved)";
const CHOSEN: &str = "Paladin Familiar (selected)";

/// `appearance_change/familiar.rs` of the items dispatch: the granted looks and the saved one.
fn view(root_revision: u64, selected: usize) -> TestResult<Vec<u8>> {
    let choice = |(key, look_type): (&str, u32)| Choice {
        key: key.into(),
        look_type,
    };
    let view = View {
        root_revision,
        choices: KEYS.map(choice).into(),
        selected: KEYS.get(selected).copied().map(choice),
    };
    view.encode().ok_or_else(|| "familiar view".into())
}

fn press(live: &mut Live, caption: &str) -> TestResult {
    live.client
        .click_scrolled(caption, |app| button_captioned(app, caption))
}

/// Clicks Save and returns the number of the change, which names the second familiar.
fn save(live: &mut Live) -> TestResult<u64> {
    press(live, "Save familiar")?;
    let (id, payload) = live.request(CHANGE)?;
    let change = Change {
        root_revision: 4,
        key: KEYS[1].0.into(),
    };
    assert_eq!(Change::decode(&payload), Some(change));
    // The server has not answered: the old familiar is still the saved one.
    live.shows("Saving familiar…")?;
    assert!(live.says(SAVED) && live.says(CHOSEN));
    Ok(id)
}

#[test]
fn the_second_familiar_is_saved_only_by_the_answer_of_the_server() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = Live::new(size, &[6, CAPABILITY_FAMILIAR_APPEARANCE_V1], &[])?;
            live.client.press_chord("Ctrl+Alt+A")?;
            let (id, payload) = live.request(QUERY)?;
            assert!(payload.is_empty());
            live.reply(id, CommandStatus::Accepted, &view(4, 0)?)?;
            live.shows(SAVED)?;
            assert!(!live.says("Save familiar"));

            press(&mut live, "Paladin Familiar")?;
            live.shows(CHOSEN)?;
            let id = save(&mut live)?;
            live.reply(id, CommandStatus::Rejected, &[])?;
            live.shows("The server refused the familiar change")?;
            assert!(!live.says(CHOSEN));

            press(&mut live, "Reload familiars")?;
            let (id, payload) = live.request(QUERY)?;
            assert!(payload.is_empty());
            live.reply(id, CommandStatus::Accepted, &view(4, 0)?)?;
            live.shows(SAVED)?;
            press(&mut live, "Paladin Familiar")?;
            live.shows(CHOSEN)?;
            let id = save(&mut live)?;
            live.reply(id, CommandStatus::Accepted, &view(5, 1)?)?;
            live.shows("Paladin Familiar (saved)")?;
            assert!(!live.says(SAVED) && !live.says("Save familiar"));
        }
        Ok(())
    })
}
