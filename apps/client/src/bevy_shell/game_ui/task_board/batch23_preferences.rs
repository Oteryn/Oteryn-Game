//! One creature list set by the pointer over a real session; the other list keeps its creatures.
use super::{Action, Kind, Tab, extras};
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
        Bounty, KillTask, ListSlot, Reply, Request, Weekly, catalogue, decode_request,
        encode_reply, encode_request,
    },
};

const RAT: &str = "oteryn:creature.rat";
const WOLF: &str = "oteryn:creature.wolf";
const BEAR: &str = "oteryn:creature.bear";
const SPIDER: &str = "oteryn:creature.spider";

fn kill(race: &str) -> KillTask {
    KillTask {
        race: race.into(),
        required: 10,
        current: 3,
    }
}

/// A board with two named kill tasks and two open creature lists.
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
            kills: vec![kill(RAT), kill(SPIDER)],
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
/// answers it: a list takes a creature for free, and the next locked list costs 300 bounty
/// points for each list before it.
fn serve(board: &mut Reply, asked: &Request) -> Option<Vec<u8>> {
    board.refusal = 0;
    if matches!(asked.action, 13 | 14) {
        let list = board.bounty.lists.get_mut(usize::from(asked.selection))?;
        let place = if asked.action == 13 {
            &mut list.preferred
        } else {
            &mut list.unwanted
        };
        place.clone_from(&asked.race);
    }
    if asked.action == 15 {
        let lists = &mut board.bounty.lists;
        let index = lists.iter().position(|list| !list.unlocked)?;
        board.bounty_points = board
            .bounty_points
            .checked_sub(u64::try_from(index).ok()? * 300)?;
        lists.get_mut(index)?.unlocked = true;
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
    // The tab asks for the list of all creatures by itself.
    sent.retain(|payload| {
        *payload != query
            && !decode_request(payload).is_ok_and(|request| request.action == catalogue::ACTION)
    });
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

/// Clicks the assignment, which costs nothing and is sent at once.
fn assign(live: &mut Answered, what: &str, wanted: impl Fn(&extras::Action) -> bool) -> TestResult {
    live.client.click_scrolled(what, |app| {
        control(
            app,
            |kind| matches!(kind, Kind::Extra(action) if wanted(action)),
        )
    })
}

#[test]
fn setting_the_first_creature_list_leaves_the_second_one_alone() -> TestResult {
    const SECOND: &str = "preferred Wolf · unwanted Bear";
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
                "the rat as preferred",
                |action| matches!(action, extras::Action::Preferred(0, race) if race == RAT),
            )?;
            live.until("the preferred rat", |app| {
                lists(app, "preferred Rat · unwanted ", SECOND)
            })?;
            assign(
                &mut live,
                "the spider as unwanted",
                |action| matches!(action, extras::Action::Unwanted(0, race) if race == SPIDER),
            )?;
            live.until("the unwanted spider", |app| {
                lists(app, "preferred Rat · unwanted Spider", SECOND)
            })?;

            // Creatures of a list are not offered for another place, and nobody clears a place
            // without the ten bounty points it costs.
            let offered = |app: &mut App| {
                control(app, |kind| {
                    matches!(
                        kind,
                        Kind::Extra(extras::Action::Preferred(..) | extras::Action::Unwanted(..))
                    )
                })
            };
            assert!(offered(&mut live.client.app).is_none());
            for shown in [
                "Preferred: Clear (10 bounty points)",
                "Unwanted: Clear (10 bounty points)",
            ] {
                assert!(text_where(&mut live.client.app, |text| text == shown).is_some());
            }
            assert_eq!(changes(&live)?, [asks(13, RAT)?, asks(14, SPIDER)?]);
        }
        Ok(())
    })
}

/// The tab with the lists, the second of which is locked.
fn locked(size: [u32; 2], bounty_points: u64) -> TestResult<Answered> {
    let mut served = board();
    served.bounty_points = bounty_points;
    served.bounty.lists[1] = ListSlot {
        unlocked: false,
        preferred: String::new(),
        unwanted: String::new(),
    };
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
    live.until("the locked second list", |app| {
        text_where(app, |text| text == "Unlock list 2 · 300 bounty points").is_some()
    })?;
    Ok(live)
}

#[test]
fn a_locked_creature_list_is_unlocked_for_its_bounty_points_after_a_question() -> TestResult {
    const QUESTION: &str = "Unlock the next list for 300 bounty points?";
    let unlock = |app: &mut App| {
        control(app, |kind| {
            matches!(kind, Kind::Extra(extras::Action::Unlock))
        })
    };
    let confirm = |app: &mut App| {
        control(app, |kind| {
            matches!(kind, Kind::ConfirmExtra(extras::Action::Unlock))
        })
    };
    scenario(move || {
        for size in SIZES {
            let mut live = locked(size, 300)?;
            live.client.click_scrolled("Unlock list 2", unlock)?;
            live.until("the question", |app| {
                text_where(app, |text| text.contains(QUESTION)).is_some()
            })?;
            assert!(changes(&live)?.is_empty(), "nothing is spent before Yes");
            live.client.click_scrolled("Yes", confirm)?;
            live.until("the unlocked list", |app| {
                let none = "preferred  · unwanted ";
                lists(app, none, none)
            })?;
            assert!(unlock(&mut live.client.app).is_none());
            // `TaskBoardAction::UnlockList` takes the next locked list by itself.
            assert_eq!(changes(&live)?, [asks(15, "")?]);

            // Without the points the line has no button.
            let mut poor = locked(size, 299)?;
            assert!(unlock(&mut poor.client.app).is_none());
            assert!(changes(&poor)?.is_empty());
        }
        Ok(())
    })
}
