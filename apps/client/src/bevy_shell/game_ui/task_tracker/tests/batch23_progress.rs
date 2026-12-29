//! Kill progress of the server reaches the task rows in the sidebar.
use super::board;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::batch23_answers::{join, text_where, toolbar},
};
use bevy::prelude::*;
use oteryn_session::task_board::{
    COMMAND_TYPE_TASK_BOARD,
    full::{Request, encode_reply, encode_request},
};
use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
};

/// The board after `kills` of ten, as `gameplay_transport/task_board.rs` of dispatch-progression
/// answers a query.
fn answer(kills: u32) -> Option<Vec<u8>> {
    let mut reply = board(kills).weekly?;
    for task in &mut reply.weekly.kills {
        task.race = "oteryn:creature.rat".into();
    }
    reply.bounty.state = 2;
    if let Some(active) = &mut reply.bounty.active {
        active.race = "oteryn:creature.dragon".into();
    }
    encode_reply(&reply).ok()
}

fn rows(app: &mut App) -> Vec<String> {
    let Some(entity) = text_where(app, |text| text.starts_with("Task tracker")) else {
        return Vec::new();
    };
    app.world()
        .get::<Text>(entity)
        .map(|text| text.0.lines().map(str::to_owned).collect())
        .unwrap_or_default()
}

#[test]
fn a_kill_of_the_server_moves_the_counts_of_the_task_tracker() -> TestResult {
    scenario(|| {
        assert!(answer(3).is_some(), "the server's board does not encode");
        let kills = Arc::new(AtomicU32::new(3));
        let served = Arc::clone(&kills);
        let mut live =
            join(SIZES[0], &[6, 72], &[], "tibia.task_tracker")?.answered(move |kind, _| {
                (kind == COMMAND_TYPE_TASK_BOARD)
                    .then(|| answer(served.load(Ordering::Relaxed)))
                    .flatten()
            });
        assert!(rows(&mut live.client.app).is_empty(), "nobody opened it");
        live.client.click("the task tracker button", |app| {
            toolbar(app, "tibia.task_tracker")
        })?;
        for (killed, end) in [(3, "3/10"), (4, "4/10"), (10, "10/10 (complete)")] {
            kills.store(killed, Ordering::Relaxed);
            live.until(end, |app| {
                let rows = rows(app);
                ["Bounty · dragon", "rat"]
                    .iter()
                    .all(|name| rows.contains(&format!("{name}: {end}")))
            })
            .map_err(|error| format!("{error}, the tracker: {:?}", rows(&mut live.client.app)))?;
        }
        // The player sees it, and only read-only queries asked for it.
        live.client.scroll_sidebar_to("the task tracker", |app| {
            text_where(app, |text| text.starts_with("Task tracker"))
        })?;
        let query = encode_request(&Request::query()).map_err(|error| format!("{error:?}"))?;
        let sent = live.sent(COMMAND_TYPE_TASK_BOARD);
        assert!(
            sent.len() >= 3 && sent.iter().all(|payload| *payload == query),
            "{sent:?}"
        );
        live.client.click("the task tracker button", |app| {
            toolbar(app, "tibia.task_tracker")
        })?;
        live.until("the closed tracker", |app| rows(app).is_empty())
    })
}
