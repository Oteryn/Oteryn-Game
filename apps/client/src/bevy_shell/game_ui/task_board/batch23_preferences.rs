//! One creature list set by the pointer over a real session; the other list keeps its creatures.
use super::{Action, Kind, Tab, extras};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, player_keys::button_captioned, scenario},
    game_ui::live_client_tests::{
        Live,
        batch23_answers::{Answered, join, text_where, toolbar},
    },
};
use bevy::prelude::*;
use oteryn_session::task_board::{
    COMMAND_TYPE_TASK_BOARD,
    full::{
        Bounty, KillTask, ListSlot, Reply, Request, Weekly, decode_request, encode_reply,
        encode_request,
    },
};

const RAT: &str = "oteryn:creature.rat";
const WOLF: &str = "oteryn:creature.wolf";
const BEAR: &str = "oteryn:creature.bear";

/// A board with one named kill task and two open creature lists.
fn board() -> Reply {
    let list = |preferred: &str, unwanted: &str| ListSlot {
        unlocked: true,
        preferred: preferred.into(),
        unwanted: unwanted.into(),
    };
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
                race: RAT.into(),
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
            rerolls: 0,
            daily_reroll_at: 0,
            daily_bounty_claimed_for_committed_reset: false,
            offers: Vec::new(),
            active: None,
            lists: vec![list("", ""), list(WOLF, BEAR)],
        },
        talisman: Default::default(),
        shop: Vec::new(),
    }
}

/// The board after one request, as `gameplay_transport/task_board.rs` of dispatch-progression
/// answers it: a list takes a creature for free, and clearing it costs 10 bounty points, which
/// this character does not have (`TaskBoardRefusal::InsufficientResources`, code 4).
fn serve(board: &mut Reply, asked: &Request) -> Option<Vec<u8>> {
    board.refusal = 0;
    if matches!(asked.action, 13 | 14) {
        let list = board.bounty.lists.get_mut(usize::from(asked.selection))?;
        let place = if asked.action == 13 {
            &mut list.preferred
        } else {
            &mut list.unwanted
        };
        if asked.race.is_empty() {
            board.refusal = 4;
        } else {
            place.clone_from(&asked.race);
        }
    }
    encode_reply(board).ok()
}

fn asks(action: u8, race: &str) -> TestResult<Vec<u8>> {
    Ok(encode_request(&Request {
        action,
        selection: 0,
        race: race.into(),
    })
    .map_err(|error| format!("{error:?}"))?)
}

/// What the client sent apart from the refreshes.
fn changes(live: &Answered) -> TestResult<Vec<Vec<u8>>> {
    let query = encode_request(&Request::query()).map_err(|error| format!("{error:?}"))?;
    let mut sent = live.sent(COMMAND_TYPE_TASK_BOARD);
    sent.retain(|payload| *payload != query);
    Ok(sent)
}

fn control(app: &mut App, wanted: impl Fn(&Kind) -> bool) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Action)>()
        .iter(world)
        .find_map(|(entity, action)| wanted(&action.kind).then_some(entity))
}

/// The settled board shows the two lists in these words.
fn lists(app: &mut App, first: &str, second: &str) -> bool {
    let settled = Live::play(app).is_some_and(|play| !play.link.task_board_panel().pending);
    settled
        && text_where(app, |text| text == format!("List 1: {first}")).is_some()
        && text_where(app, |text| text == format!("List 2: {second}")).is_some()
}

/// Clicks the assignment and then its confirmation.
fn assign(
    live: &mut Answered,
    question: &str,
    wanted: impl Fn(&extras::Action) -> bool,
) -> TestResult {
    let before = changes(live)?;
    live.client.click_scrolled(question, |app| {
        control(
            app,
            |kind| matches!(kind, Kind::Extra(action) if wanted(action)),
        )
    })?;
    live.until(question, |app| {
        text_where(app, |text| text == question).is_some()
    })?;
    assert_eq!(changes(live)?, before, "{question} went out unconfirmed");
    live.client
        .click_scrolled("Confirm", |app| button_captioned(app, "Confirm"))
}

#[test]
fn setting_the_first_creature_list_leaves_the_second_one_alone() -> TestResult {
    const SECOND: &str = "preferred wolf · unwanted bear";
    scenario(|| {
        encode_reply(&board()).map_err(|error| format!("{error:?}"))?;
        for size in SIZES {
            let mut served = board();
            let mut live = join(size, &[6, 72], &[], "tasks")?.answered(move |kind, payload| {
                if kind != COMMAND_TYPE_TASK_BOARD {
                    return None;
                }
                serve(&mut served, &decode_request(payload).ok()?)
            });
            live.client
                .click("the Task Board button", |app| toolbar(app, "tasks"))?;
            live.until("the Task Board", |app| {
                control(app, |kind| matches!(kind, Kind::Refresh)).is_some()
            })?;
            live.client.click_scrolled("Preferred / unwanted", |app| {
                control(app, |kind| matches!(kind, Kind::Tab(Tab::Preferences)))
            })?;
            live.until("the empty first list", |app| {
                lists(app, "preferred  · unwanted ", SECOND)
            })?;

            assign(
                &mut live,
                "Set preferred for list 1 to rat? No assignment cost.",
                |action| matches!(action, extras::Action::Preferred(0, race) if race == RAT),
            )?;
            live.until("the preferred rat", |app| {
                lists(app, "preferred rat · unwanted ", SECOND)
            })?;
            assign(
                &mut live,
                "Set unwanted for list 1 to bear? No assignment cost.",
                |action| matches!(action, extras::Action::Unwanted(0, race) if race == BEAR),
            )?;
            live.until("the unwanted bear", |app| {
                lists(app, "preferred rat · unwanted bear", SECOND)
            })?;

            assign(
                &mut live,
                "Set preferred for list 1 to none? Clearing costs 10 bounty points.",
                |action| matches!(action, extras::Action::Preferred(0, race) if race.is_empty()),
            )?;
            live.until("the refusal", |app| {
                text_where(app, |text| {
                    text == "The server refused: insufficient points, tokens, or rule resources"
                })
                .is_some()
                    && lists(app, "preferred rat · unwanted bear", SECOND)
            })?;
            assert_eq!(
                changes(&live)?,
                [asks(13, RAT)?, asks(14, BEAR)?, asks(13, "")?]
            );
        }
        Ok(())
    })
}
