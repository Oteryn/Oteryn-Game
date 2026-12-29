//! The daily reroll token taken by the pointer over a real session: one token for a double click.
use super::{Action, Kind, Tab};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch23_answers::{Answered, join, text_where, toolbar},
    },
};
use bevy::prelude::*;
use oteryn_session::task_board::{
    COMMAND_TYPE_TASK_BOARD,
    full::{
        Bounty, CAPABILITY_TASK_BOARD_DAILY_BOUNTY_CLAIMED_V1,
        CAPABILITY_TASK_BOARD_DAILY_BOUNTY_V1, COMMAND_CLAIM_DAILY_BOUNTY_TOKEN, KillTask,
        ListSlot, Reply, Weekly, encode_reply_with_extensions,
    },
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// The start of the World's committed reset day and the next one, in seconds.
const TODAY: u64 = 1_800_000_000;
const TOMORROW: u64 = TODAY + 86_400;
/// Action 20 without a selection or a race.
const CLAIM: [u8; 6] = [8, 20, 16, 0, 26, 0];
/// Tokens the board holds at most by the daily claim (`TaskBoardRefusal::Limit`, code 6).
const LIMIT: u64 = 10;

fn board() -> Reply {
    Reply {
        refusal: 0,
        period: 42,
        points: 0,
        bounty_points: 0,
        soulseals: 0,
        weekly: Weekly {
            started: true,
            difficulty: 1,
            expanded: false,
            multiplier: 1,
            kill_experience: 100,
            delivery_experience: 50,
            pending_points: 0,
            pending_soulseals: 0,
            kills: vec![KillTask {
                race: "oteryn:creature.rat".into(),
                required: 10,
                current: 3,
            }],
            deliveries: Vec::new(),
        },
        weekly_results: None,
        bounty: Bounty {
            elite: false,
            state: 0,
            difficulty: 0,
            selected: 0,
            current: 0,
            rerolls: LIMIT - 1,
            daily_reroll_at: TODAY,
            daily_bounty_claimed_for_committed_reset: false,
            offers: Vec::new(),
            active: None,
            lists: vec![ListSlot {
                unlocked: true,
                preferred: String::new(),
                unwanted: String::new(),
            }],
        },
        talisman: Default::default(),
        shop: Vec::new(),
    }
}

/// `task_board.rs` of dispatch-progression: the reply holds the whole board after the command.
/// The character earned a tenth token since the board was read, so the first claim is refused;
/// once it has spent eight, the next claim goes through.
fn serve(
    board: &mut Reply,
    claims: &mut u8,
    spent: &AtomicBool,
    (kind, payload): (u32, &[u8]),
) -> Option<Vec<u8>> {
    board.refusal = 0;
    if spent.swap(false, Ordering::SeqCst) {
        board.bounty.rerolls = 2;
    }
    match kind {
        COMMAND_TYPE_TASK_BOARD => {}
        COMMAND_CLAIM_DAILY_BOUNTY_TOKEN if payload == CLAIM => {
            *claims += 1;
            if *claims == 1 {
                board.refusal = 6;
                board.bounty.rerolls = LIMIT;
            } else if board.bounty.daily_bounty_claimed_for_committed_reset {
                board.refusal = 5;
            } else {
                board.bounty.rerolls += 1;
                board.bounty.daily_reroll_at = TOMORROW;
                board.bounty.daily_bounty_claimed_for_committed_reset = true;
            }
        }
        _ => return None,
    }
    encode_reply_with_extensions(board, Default::default(), true).ok()
}

fn control(app: &mut App, wanted: impl Fn(&Kind) -> bool) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Action)>()
        .iter(world)
        .find_map(|(entity, action)| wanted(&action.kind).then_some(entity))
}

fn claim(app: &mut App) -> Option<Entity> {
    control(app, |kind| matches!(kind, Kind::ClaimDailyBountyToken))
}

fn settled(app: &App) -> bool {
    Live::play(app).is_some_and(|play| !play.link.task_board_panel().pending)
}

/// The settled board reads these lines and offers the claim, or does not.
fn shows(live: &mut Answered, lines: &[&str], offered: bool) -> TestResult {
    live.until(&lines.join(", "), |app| {
        settled(app)
            && claim(app).is_some() == offered
            && lines
                .iter()
                .all(|line| text_where(app, |text| text == *line).is_some())
    })
}

/// Reads the board again by its Refresh button.
fn refresh(live: &mut Answered) -> TestResult {
    let before = live.sent(COMMAND_TYPE_TASK_BOARD).len();
    live.client.click_scrolled("Refresh", |app| {
        control(app, |kind| matches!(kind, Kind::Refresh))
    })?;
    live.until("the board read again", |app| settled(app))?;
    assert!(live.sent(COMMAND_TYPE_TASK_BOARD).len() > before);
    Ok(())
}

#[test]
fn a_double_click_takes_the_daily_token_once() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let (mut served, mut claims) = (board(), 0);
            let spent = Arc::new(AtomicBool::new(false));
            let spending = Arc::clone(&spent);
            let capabilities = [
                6,
                72,
                CAPABILITY_TASK_BOARD_DAILY_BOUNTY_V1,
                CAPABILITY_TASK_BOARD_DAILY_BOUNTY_CLAIMED_V1,
            ];
            let mut live =
                join(size, &capabilities, &[], "tasks")?.answered(move |kind, payload| {
                    serve(&mut served, &mut claims, &spending, (kind, payload))
                });
            live.client
                .click("the Task Board button", |app| toolbar(app, "tasks"))?;
            live.until("the Task Board", |app| {
                control(app, |kind| matches!(kind, Kind::Refresh)).is_some()
            })?;
            live.client.click_scrolled("Bounty Tasks", |app| {
                control(app, |kind| matches!(kind, Kind::Tab(Tab::Bounty)))
            })?;
            shows(&mut live, &["Reroll Tokens: 9 / 10"], true)?;

            live.client
                .click_scrolled("Claim daily reroll token", claim)?;
            let refused = [
                "Reroll Tokens: 10 / 10",
                "The server refused: progression or claim limit reached",
                "Daily token claim unavailable: reroll token limit reached",
            ];
            shows(&mut live, &refused, false)?;

            spent.store(true, Ordering::SeqCst);
            refresh(&mut live)?;
            shows(&mut live, &["Reroll Tokens: 2 / 10"], true)?;
            live.client
                .option_reach("Claim daily reroll token", claim)?;
            let (_, place) = live.client.shown("Claim daily reroll token", claim)?;
            live.client.player_click_at(place.center())?;
            live.client.player_click_at(place.center())?;
            let claimed = [
                "Reroll Tokens: 3 / 10",
                "The daily reroll token is unavailable until the World resets",
            ];
            shows(&mut live, &claimed, false)?;

            // The server answers this read after every claim that was sent.
            refresh(&mut live)?;
            shows(&mut live, &claimed, false)?;
            assert_eq!(live.sent(COMMAND_CLAIM_DAILY_BOUNTY_TOKEN), [CLAIM, CLAIM]);
        }
        Ok(())
    })
}
