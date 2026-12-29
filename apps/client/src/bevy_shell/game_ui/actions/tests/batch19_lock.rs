//! The option that locks the bars, set with the pointer in the whole client.
use super::*;
use crate::{
    bevy_shell::click_harness::{Client, SIZES, TestResult, scenario},
    play::BarAction,
};

const WORDS: &str = "exura";
const LOCK: &str = "action_bars.bottom_lock";

/// The slots of the first bar that show the words.
fn slots_with_words(app: &mut App) -> Vec<usize> {
    let world = app.world_mut();
    let mut slots: Vec<usize> = world
        .query::<(&SlotCaption, &Text)>()
        .iter(world)
        .filter(|(caption, text)| caption.0 < ROW_SLOTS && text.0.lines().any(|line| line == WORDS))
        .map(|(caption, _)| caption.0)
        .collect();
    slots.sort_unstable();
    slots
}

fn drag_slot(client: &mut Client, from: usize, to: usize) -> TestResult {
    client.drag(
        ("the slot with the words", |app| slot(app, from).ok()),
        ("the other slot", |app| slot(app, to).ok()),
    )
}

/// OTClient's "Lock Action Bar" options (`game_actionbar.lua`) take the drag off each button.
#[test]
fn a_slot_moves_with_the_pointer_only_while_its_bar_is_unlocked() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |owner, _| {
                owner.settings.preferences.bar_actions.0.insert(
                    0,
                    BarAction::Text {
                        text: WORDS.into(),
                        send_automatically: true,
                    },
                );
                Ok(())
            })?;
            client.wait("the words on the first slot", |app| {
                slots_with_words(app) == [0]
            })?;
            // The bars start locked, so the first click on the option unlocks them.
            client.open_options(&[
                "options.advanced",
                "options.page.Interface",
                "options.page.ActionBars",
                LOCK,
            ])?;
            client.close_options()?;
            drag_slot(&mut client, 0, 1)?;
            client.wait("the words on the second slot", |app| {
                slots_with_words(app) == [1]
            })?;

            // The window opens on the same page again.
            client.open_options(&[LOCK])?;
            client.close_options()?;
            drag_slot(&mut client, 1, 2)?;
            for _ in 0..5 {
                client.app.update();
            }
            assert_eq!(
                slots_with_words(&mut client.app),
                [1],
                "{size:?}: a locked slot moved"
            );
        }
        Ok(())
    })
}

#[test]
fn enter_on_a_focused_bar_lock_unlocks_the_bar_and_leaves_the_chat_off() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, _| Ok(()))?;
        let locked = client.link()?.bar_layout().rows[0].locked;
        client.enter_on("the lock of the first bar", |app| {
            let world = app.world_mut();
            world
                .query::<(Entity, &ActionControl)>()
                .iter(world)
                .find_map(|(entity, control)| {
                    matches!(control, ActionControl::Lock(0)).then_some(entity)
                })
        })?;
        assert_ne!(client.link()?.bar_layout().rows[0].locked, locked);
        client.enter_opens_chat()
    })
}
