//! The elite switch of the bounties: refused, on, off, on again, and fixed by the choice.
use super::{REFRESH, board, bounty, card_button, card_reads};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, player_keys::button_captioned, scenario},
    game_ui::live_client_tests::{
        Live,
        batch23_answers::{Answered, text_where},
    },
};
use oteryn_client_ui::task_board::task_board::{
    CAPABILITY_TASK_BOARD_V1, COMMAND_TYPE_TASK_BOARD,
    full::{
        CAPABILITY_WEEKLY_RESULTS_V1, COMMAND_ELITE_BOUNTY, COMMAND_WEEKLY_RESULTS, Reply,
        encode_reply,
    },
};

/// Action 19 with the new value.
const ON: [u8; 6] = [8, 19, 16, 1, 26, 0];
const OFF: [u8; 6] = [8, 19, 16, 0, 26, 0];

/// The board after `quest/task_board_full.rs` has turned elite on or off: the offers double
/// their experience and give dust.
fn set_elite(reply: &mut Reply, enabled: bool) {
    let offers = board().bounty.offers;
    reply.refusal = 0;
    reply.bounty.elite = enabled;
    reply.bounty.offers = offers;
    if enabled {
        for offer in &mut reply.bounty.offers {
            offer.elite = true;
            offer.dust = 8;
            offer.experience *= 2;
        }
    }
}

/// `gameplay_transport/task_board.rs` (`dispatch-progression`) sends the whole board after each
/// action. The first switch is refused.
fn answer(reply: &mut Reply, refused: &mut bool, kind: u32, payload: &[u8]) -> Option<Vec<u8>> {
    match (kind, payload) {
        (COMMAND_WEEKLY_RESULTS | COMMAND_TYPE_TASK_BOARD, query) if query == REFRESH => {}
        (COMMAND_ELITE_BOUNTY, _) if !*refused => {
            *refused = true;
            reply.refusal = 2;
        }
        (COMMAND_ELITE_BOUNTY, value) if value == ON => set_elite(reply, true),
        (COMMAND_ELITE_BOUNTY, value) if value == OFF => set_elite(reply, false),
        (COMMAND_TYPE_TASK_BOARD, [8, 8, 16, 1, 26, 0]) => {
            reply.bounty.state = 2;
            reply.bounty.selected = 2;
            let mut active = bounty("cyclops", 75, 12, 1);
            active.elite = reply.bounty.elite;
            reply.bounty.offers.clear();
            reply.bounty.active = Some(active);
        }
        _ => return None,
    }
    encode_reply(reply).ok()
}

fn press(played: &mut Answered, caption: &str) -> TestResult {
    let find = |app: &mut bevy::prelude::App| button_captioned(app, caption);
    played.client.option_press(caption, find)
}

fn shows(played: &mut Answered, part: &str) -> TestResult {
    played.until(part, |app| {
        text_where(app, |text| text.contains(part)).is_some()
    })
}

/// The switch reads this and can be clicked.
fn offers(played: &mut Answered, caption: &str) -> TestResult {
    played.until(caption, |app| button_captioned(app, caption).is_some())
}

#[test]
fn elite_is_switched_until_a_bounty_is_chosen() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let capabilities = [CAPABILITY_TASK_BOARD_V1, CAPABILITY_WEEKLY_RESULTS_V1];
            let live = Live::opened_by(size, "tasks", &capabilities, &[])?;
            let (mut reply, mut refused) = (board(), false);
            let mut played =
                live.answered(move |kind, payload| answer(&mut reply, &mut refused, kind, payload));

            offers(&mut played, "Elite: Off")?;
            press(&mut played, "Elite: Off")?;
            let refusal = "The server refused: task or bounty is not in the required state";
            shows(&mut played, refusal)?;
            offers(&mut played, "Elite: Off")?;
            assert_eq!(played.sent(COMMAND_ELITE_BOUNTY), [ON]);

            press(&mut played, "Elite: Off")?;
            offers(&mut played, "Elite: On")?;
            press(&mut played, "Elite: On")?;
            offers(&mut played, "Elite: Off")?;
            press(&mut played, "Elite: Off")?;
            offers(&mut played, "Elite: On")?;
            let switched = [ON, ON, OFF, ON];
            assert_eq!(played.sent(COMMAND_ELITE_BOUNTY), switched);

            let cyclops = "cyclops: 0/75 | Silver | Available";
            played
                .client
                .option_press(cyclops, |app| card_button(app, cyclops))?;
            let active = "Active: cyclops: 0/75 | Silver | Active";
            played.until(active, |app| {
                card_reads(
                    app,
                    active,
                    &["cyclops", "0/75 kills", "Elite", "In progress"],
                )
            })?;
            shows(&mut played, "Elite: On")?;
            let switch = button_captioned(&mut played.client.app, "Elite: On");
            assert!(switch.is_none(), "the switch after the choice");
            assert_eq!(played.sent(COMMAND_ELITE_BOUNTY), switched);
        }
        Ok(())
    })
}
