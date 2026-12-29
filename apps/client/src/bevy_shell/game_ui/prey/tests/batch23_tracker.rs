//! The prey tracker in the sidebar follows the time left that the server reports.
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, options_page::named, player_keys::PlayerKey, scenario},
    game_ui::live_client_tests::batch23_answers::{join, toolbar},
    owner::HostOwner,
};
use bevy::prelude::*;
use oteryn_session::prey::{COMMAND_TYPE_PREY, Reply, Request, Slot, encode_reply, encode_request};
use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
};

/// One active slot, as `gameplay_transport/prey.rs` of dispatch-progression answers a query.
fn prey(hunting_seconds: u32) -> Reply {
    Reply {
        status: 0,
        wildcard_balance: 5,
        slots: vec![Slot {
            slot: 1,
            state: 2,
            creatures: Vec::new(),
            selected: "oteryn:creature.rat".into(),
            bonus: 3,
            grade: 5,
            percent: 25,
            hunting_seconds,
            option: 0,
            free_reroll_at: 0,
            chosen_tier: 1,
            allowed_tier: 1,
            selection_epoch: 1,
        }],
        list_size: 9,
        expansion_owned: false,
        offered_today: Vec::new(),
        offered_next: String::new(),
    }
}

fn value(app: &mut App) -> Option<(Entity, String)> {
    let entity = named(app, "prey.tracker.value.1")?;
    Some((entity, app.world().get::<Text>(entity)?.0.clone()))
}

#[test]
fn the_opened_prey_tracker_shows_the_time_left_of_each_reply() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let left = Arc::new(AtomicU32::new(5400));
            let served = Arc::clone(&left);
            let mut live =
                join(size, &[6, 140], &[], "tibia.prey_widget")?.answered(move |kind, _| {
                    (kind == COMMAND_TYPE_PREY)
                        .then(|| encode_reply(&prey(served.load(Ordering::Relaxed))).ok())
                        .flatten()
                });
            assert!(value(&mut live.client.app).is_none());
            live.client.click("the prey tracker button", |app| {
                toolbar(app, "tibia.prey_widget")
            })?;
            live.until("the prey slot", |app| value(app).is_some())?;
            live.client
                .scroll_sidebar_to("the prey slot", |app| value(app).map(|(entity, _)| entity))?;
            let shown = value(&mut live.client.app).map(|(_, text)| text);
            assert_eq!(shown.as_deref(), Some("rat\nExperience +25%\n01:30"));
            let query = encode_request(&Request::Query).map_err(|error| format!("{error:?}"))?;
            let sent = live.sent(COMMAND_TYPE_PREY);
            assert!(
                !sent.is_empty() && sent.iter().all(|payload| *payload == query),
                "{sent:?}"
            );

            // The hunt went on: the next answer reports half an hour.
            left.store(1800, Ordering::Relaxed);
            live.until("the new time left", |app| {
                value(app).is_some_and(|(_, text)| text == "rat\nExperience +25%\n00:30")
            })?;

            // A click on the slot opens the Prey window.
            live.client
                .click_scrolled("the prey slot", |app| value(app).map(|(entity, _)| entity))?;
            live.until("the Prey window", |app| named(app, "prey.frame").is_some())?;
            live.client.player_key(PlayerKey::ESCAPE)?;
            live.until("the closed Prey window", |app| {
                named(app, "prey.frame").is_none()
            })?;

            live.client.click("the prey tracker button", |app| {
                toolbar(app, "tibia.prey_widget")
            })?;
            live.until("the closed tracker", |app| value(app).is_none())?;
        }
        Ok(())
    })
}

#[test]
fn the_prey_tracker_comes_back_at_the_next_login_of_its_character() -> TestResult {
    fn enter(app: &mut App, character: u8) {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        owner.enter_character(Some([character; 16]));
        for _ in 0..2 {
            app.update();
        }
    }
    let shown = |app: &mut App| named(app, "prey.tracker").is_some();
    let (mut app, _commands) = super::fixture()?;
    enter(&mut app, 1);
    assert!(!shown(&mut app), "a tracker nobody opened");
    super::click(&mut app, super::Kind::ToggleTracker)?;
    app.update();
    app.update();
    assert!(shown(&mut app));
    enter(&mut app, 2);
    assert!(!shown(&mut app), "the tracker of another character");
    enter(&mut app, 1);
    assert!(shown(&mut app));
    Ok(())
}
