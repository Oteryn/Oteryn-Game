//! The Arenas window: the pits, their rewards by rank, and the Tibiadrome with its reward list.
use super::{super::services::picks::row, captioned, press, reads, window};
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played, fault},
    },
};
use oteryn_protocol_oteryn::arena::{
    ArenaAction, ArenaDisposition, ArenaResult, ArenaState, CAPABILITY_ARENA_V1,
    COMMAND_TYPE_ARENA_CATALOGUE, COMMAND_TYPE_ARENA_MATCH, DromeAction, DromeResult,
    decode_match_request, encode_catalogue, encode_match_request, encode_match_result,
};
use oteryn_session::test_support::wire::CommandStatus;

/// The lists of the ranks and of the Drome rewards.
const RANKS: usize = 0;
const REWARDS: usize = 1;
/// This character has won the Scrapper arena and taken no reward of it.
const IDLE: ArenaState = ArenaState {
    completed_rank: 2,
    active_rank: 0,
    pit: 0,
    phase: 0,
    remaining_seconds: 0,
    claimed_masks: [15, 0, 0],
};

/// `arena_match_wire` (`dispatch-quests`, `arena_match.rs`) sends the committed state with every
/// disposition of `durability/arena_match.rs`.
fn state(disposition: ArenaDisposition, state: ArenaState) -> Result<Vec<u8>, String> {
    encode_match_result(&ArenaResult { disposition, state }).map_err(fault)
}

fn open(client: &mut Client) -> TestResult {
    client.wait("the arena of the session", |app| {
        Live::play(app).is_some_and(|play| play.link.arena_panel().selected)
    })?;
    client.press_chord("Ctrl+Shift+Z")
}

/// The next arena command that the window's own second-by-second Drome refresh did not send.
fn sent(played: &mut Played, action: ArenaAction) -> TestResult {
    let expected = encode_match_request(action).map_err(fault)?;
    let refresh = encode_match_request(ArenaAction::Drome(DromeAction::Status)).map_err(fault)?;
    loop {
        let payload = played.sent(COMMAND_TYPE_ARENA_MATCH)?;
        if payload == expected || payload != refresh {
            assert_eq!(payload, expected, "{action:?}");
            return Ok(());
        }
    }
}

#[test]
fn a_pit_is_entered_with_enough_gold_and_left() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut poor = true;
            let mut played =
                Played::new(size, &[CAPABILITY_ARENA_V1], &[], move |kind, payload| {
                    if kind == COMMAND_TYPE_ARENA_CATALOGUE {
                        return encode_catalogue().map(Answer::accept).map_err(fault);
                    }
                    let applied = ArenaDisposition::Applied;
                    let reply = match decode_match_request(payload).map_err(fault)? {
                        ArenaAction::Status | ArenaAction::Leave => state(applied, IDLE),
                        ArenaAction::Enter if poor => {
                            poor = false;
                            state(ArenaDisposition::InsufficientGold, IDLE)
                        }
                        ArenaAction::Enter => state(
                            applied,
                            ArenaState {
                                active_rank: 3,
                                pit: 1,
                                phase: 1,
                                remaining_seconds: 360,
                                ..IDLE
                            },
                        ),
                        other => Err(fault(other)),
                    };
                    reply.map(Answer::accept)
                })?;
            open(&mut played.client)?;
            // The fees and pit counts of the reference's arena.
            for rank in [
                "Greenhorn: 1000 gold, 10 pits, 360 seconds per pit",
                "Scrapper: 5000 gold, 10 pits, 360 seconds per pit",
                "Warlord: 10000 gold, 10 pits, 360 seconds per pit",
            ] {
                reads(&mut played.client, rank)?;
            }
            for (button, action, shown) in [
                (
                    "Enter",
                    ArenaAction::Enter,
                    "Insufficient gold\r\nIdle: None, pit 0. Completed: Scrapper",
                ),
                (
                    "Enter",
                    ArenaAction::Enter,
                    "Applied\r\nFighting: Warlord, pit 1. Completed: Scrapper",
                ),
                (
                    "Leave",
                    ArenaAction::Leave,
                    "Applied\r\nIdle: None, pit 0. Completed: Scrapper",
                ),
            ] {
                press(&mut played.client, button)?;
                sent(&mut played, action)?;
                reads(&mut played.client, shown)?;
            }
            assert!(played.unread(COMMAND_TYPE_ARENA_MATCH).is_empty());
        }
        Ok(())
    })
}

#[test]
fn the_axe_of_the_chosen_rank_is_claimed_once() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = Live::new(size, &[CAPABILITY_ARENA_V1], &[])?;
            open(&mut live.client)?;
            let (id, payload) = live.request(COMMAND_TYPE_ARENA_CATALOGUE)?;
            assert!(payload.is_empty());
            let catalogue = encode_catalogue().map_err(fault)?;
            live.reply(id, CommandStatus::Accepted, &catalogue)?;

            row(&mut live.client, RANKS, "Scrapper")?;
            press(&mut live.client, "Axe")?;
            reads(&mut live.client, "Waiting for the server")?;
            let (_, place) = live.client.shown("Axe", |app| captioned(app, "Axe"))?;
            live.client.player_click_at(place.center())?;
            let axe = encode_match_request(ArenaAction::ClaimReward {
                rank: 2,
                category: 3,
                choice: 2,
            })
            .map_err(fault)?;
            let (id, payload) = live.request(COMMAND_TYPE_ARENA_MATCH)?;
            assert_eq!(payload, axe);
            let taken = ArenaState {
                claimed_masks: [15, 0b100, 0],
                ..IDLE
            };
            let reply = state(ArenaDisposition::Applied, taken)?;
            live.reply(id, CommandStatus::Accepted, &reply)?;
            live.reads(
                "Scrapper rewards: Present: unclaimed; Supplies: unclaimed; Weapon: claimed; Trophy: unclaimed;",
                window,
            )?;

            // The next command is this one, so the click on the disabled button sent nothing.
            press(&mut live.client, "Refresh status")?;
            let (id, payload) = live.request(COMMAND_TYPE_ARENA_MATCH)?;
            let status = encode_match_request(ArenaAction::Status).map_err(fault)?;
            assert_eq!(payload, status);
            live.reply(id, CommandStatus::Accepted, &reply)?;

            // The three weapons are one reward.
            press(&mut live.client, "Axe")?;
            let (id, payload) = live.request(COMMAND_TYPE_ARENA_MATCH)?;
            assert_eq!(payload, axe);
            let refused = state(ArenaDisposition::AlreadyClaimed, taken)?;
            live.reply(id, CommandStatus::Accepted, &refused)?;
            live.reads("Reward already claimed", window)?;
        }
        Ok(())
    })
}

/// `drome_command` answers with the disposition codes of `DromeResult`: 1 applied, 4 cooldown,
/// 7 too few points or no potion.
#[test]
fn the_drome_takes_the_third_reward_and_shows_its_points_and_cooldown() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut drome = DromeResult {
                disposition: 1,
                level: 40,
                start: 20,
                points: 500,
                rank: 7,
                potions: 1,
                ..DromeResult::default()
            };
            let mut cooling = true;
            let mut played =
                Played::new(size, &[CAPABILITY_ARENA_V1], &[], move |kind, payload| {
                    if kind == COMMAND_TYPE_ARENA_CATALOGUE {
                        return encode_catalogue().map(Answer::accept).map_err(fault);
                    }
                    let ArenaAction::Drome(action) =
                        decode_match_request(payload).map_err(fault)?
                    else {
                        return Err("no drome command".into());
                    };
                    drome.disposition = 1;
                    match action {
                        DromeAction::Status => {}
                        DromeAction::Enter if cooling => {
                            cooling = false;
                            drome.disposition = 4;
                            drome.cooldown = 90;
                        }
                        DromeAction::Enter => {
                            drome.phase = 1;
                            drome.cooldown = 0;
                        }
                        DromeAction::Leave => drome.phase = 0,
                        DromeAction::LowerStart => drome.start -= 5,
                        DromeAction::ClaimPotion if drome.potions == 0 => drome.disposition = 7,
                        DromeAction::ClaimPotion => drome.potions -= 1,
                        DromeAction::Buy(3) => drome.points -= 100,
                        DromeAction::Buy(_) => drome.disposition = 7,
                    }
                    Ok(Answer::accept(drome.encode()))
                })?;
            open(&mut played.client)?;
            row(&mut played.client, REWARDS, "Brown Pit Demon")?;
            for (button, action, shown) in [
                (
                    "Drome status",
                    DromeAction::Status,
                    "Applied\r\nIdle: wave 0. Rotation level: 40. Starting level: 20",
                ),
                (
                    "Lower start -5",
                    DromeAction::LowerStart,
                    "Starting level: 15",
                ),
                (
                    "Buy Drome reward",
                    DromeAction::Buy(3),
                    "Drome points: 400. Rank: 7. Unclaimed potions: 1",
                ),
                (
                    "Claim potion",
                    DromeAction::ClaimPotion,
                    "Drome points: 400. Rank: 7. Unclaimed potions: 0",
                ),
                (
                    "Claim potion",
                    DromeAction::ClaimPotion,
                    "No earned potion or insufficient drome points",
                ),
                (
                    "Drome enter",
                    DromeAction::Enter,
                    "Re-entry cooldown: 90 seconds",
                ),
                (
                    "Drome enter",
                    DromeAction::Enter,
                    "Preparation: wave 0. Rotation level: 40",
                ),
                (
                    "Drome leave",
                    DromeAction::Leave,
                    "Idle: wave 0. Rotation level: 40",
                ),
            ] {
                press(&mut played.client, button)?;
                sent(&mut played, ArenaAction::Drome(action))?;
                reads(&mut played.client, shown)?;
            }
        }
        Ok(())
    })
}
