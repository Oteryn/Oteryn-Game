//! The results of the past week on a real session: shown once, closed by the player's click.
use super::{Action, Kind};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, player_keys::button_captioned, scenario},
    game_ui::live_client_tests::{
        Live,
        batch23_answers::{join, text_where, toolbar},
    },
};
use bevy::prelude::*;
use oteryn_session::task_board::{
    COMMAND_TYPE_TASK_BOARD,
    full::{
        Bounty, COMMAND_WEEKLY_RESULTS, ListSlot, Reply, Request, Weekly, WeeklyResults,
        encode_reply, encode_request,
    },
};

const RESULTS: &str = "Week 41 rewards already paid: 8 points, 2 soulseals";

/// The board of a new week the character has not started, with the paid week before it, as
/// `task_board_projection.rs` of dispatch-progression builds it.
fn monday() -> Reply {
    Reply {
        refusal: 0,
        period: 42,
        points: 8,
        bounty_points: 0,
        soulseals: 2,
        weekly: Weekly {
            started: false,
            difficulty: 0,
            expanded: false,
            multiplier: 1,
            kill_experience: 0,
            delivery_experience: 0,
            pending_points: 0,
            pending_soulseals: 0,
            kills: Vec::new(),
            deliveries: Vec::new(),
        },
        weekly_results: Some(WeeklyResults {
            period: 41,
            points: 8,
            soulseals: 2,
        }),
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

/// The Refresh button only the Task Board itself has.
fn refresh(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Action)>()
        .iter(world)
        .find_map(|(entity, action)| matches!(action.kind, Kind::Refresh).then_some(entity))
}

fn results(app: &mut App) -> bool {
    text_where(app, |text| text == RESULTS).is_some()
}

#[test]
fn the_weekly_results_close_and_stay_closed_when_the_board_repeats_them() -> TestResult {
    scenario(|| {
        let reply = encode_reply(&monday()).map_err(|error| format!("{error:?}"))?;
        let query = encode_request(&Request::query()).map_err(|error| format!("{error:?}"))?;
        for size in SIZES {
            let reply = reply.clone();
            let mut live = join(size, &[6, 72, 474], &[], "tasks")?.answered(move |kind, _| {
                [COMMAND_WEEKLY_RESULTS, COMMAND_TYPE_TASK_BOARD]
                    .contains(&kind)
                    .then(|| reply.clone())
            });
            live.until("the weekly results", results)?;
            assert_eq!(
                live.sent(COMMAND_WEEKLY_RESULTS),
                std::slice::from_ref(&query)
            );
            assert!(
                refresh(&mut live.client.app).is_none(),
                "the results opened the board"
            );

            live.client
                .click("Close", |app| button_captioned(app, "Close"))?;
            live.until("the results closed", |app| !results(app))?;

            // The opened board asks again, and its answer still carries the paid week.
            live.client
                .click("the Task Board button", |app| toolbar(app, "tasks"))?;
            live.until("the settled Task Board", |app| {
                refresh(app).is_some()
                    && Live::play(app).is_some_and(|play| !play.link.task_board_panel().pending)
            })?;
            let mut asked = live.sent(COMMAND_WEEKLY_RESULTS).split_off(1);
            asked.extend(live.sent(COMMAND_TYPE_TASK_BOARD));
            assert!(
                !asked.is_empty() && asked.iter().all(|sent| *sent == query),
                "{asked:?}"
            );
            for _ in 0..5 {
                live.client.app.update();
            }
            assert!(
                !results(&mut live.client.app),
                "the results came back with the board"
            );
        }
        Ok(())
    })
}
