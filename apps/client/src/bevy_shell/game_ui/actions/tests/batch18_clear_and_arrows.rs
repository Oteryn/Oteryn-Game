//! The player empties a slot and walks along a bar that is longer than the window.
use super::player_assignment::{show_bar, spells};
use super::*;
use crate::{
    bevy_shell::click_harness::{
        Client, SIZES, TestResult,
        player_keys::{PlayerKey, button_captioned},
        scenario,
    },
    combat_input::{CombatCommand, PlayCommand},
};

/// OTClient's "Clear Action" of a slot (`game_actionbar`, `clearButton`): the key of the slot does
/// nothing after it, so the first cast of the session is the one of the other slot.
#[test]
fn a_cleared_slot_no_longer_casts_with_its_key() -> TestResult {
    scenario(|| {
        for size in SIZES {
            for (clear, expected) in [(false, 72_u32), (true, 73)] {
                let mut client = Client::new(size, |owner, outbox| {
                    show_bar(owner)?;
                    spells(outbox)
                })?;
                let link = client.link()?;
                assert!(link.assign_spell_slot(1, Some(72)));
                assert!(link.assign_spell_slot(2, Some(73)));
                assert!(link.bind_action_key(1, "F5"));
                client.drain();
                if clear {
                    client.player_right_click("slot 2", |app| slot(app, 1).ok())?;
                    client.click("Clear Action", |app| button_captioned(app, "Clear Action"))?;
                    client.wait("the menu closed", |app| {
                        button_captioned(app, "Clear Action").is_none()
                    })?;
                    let tooltips = client.link()?.spell_slot_tooltips();
                    let shown = tooltips.get(1).ok_or("slot 2")?;
                    assert!(!shown.contains("Haste"), "{shown}");
                }
                client.player_key(PlayerKey::F5)?;
                if clear {
                    client.click("slot 3", |app| slot(app, 2).ok())?;
                }
                let cast = client.command("combat", |command| match command {
                    PlayCommand::Combat(command) => Some(command),
                    _ => None,
                })?;
                assert_eq!(cast, CombatCommand::Cast(expected.try_into()?));
            }
        }
        Ok(())
    })
}

/// The arrow of the first bar.
fn arrow(app: &mut App, wanted: fn(&ActionControl) -> bool) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &ActionControl)>()
        .iter(world)
        .find_map(|(entity, control)| wanted(control).then_some(entity))
}

/// The slots of the first bar that the player sees.
fn slots(app: &mut App) -> Vec<usize> {
    let world = app.world_mut();
    let mut slots: Vec<usize> = world
        .query::<(&ActionControl, &Node)>()
        .iter(world)
        .filter_map(|(control, node)| match control {
            ActionControl::Slot(slot) if *slot < ROW_SLOTS && node.display != Display::None => {
                Some(*slot)
            }
            _ => None,
        })
        .collect();
    slots.sort_unstable();
    slots
}

/// 50 slots do not fit in 1280 pixels: `moveActionButtons` moves the bar by one slot with an
/// arrow and to its end with the double arrow.
#[test]
fn the_arrows_reach_the_last_slot_of_a_bar_wider_than_the_window() -> TestResult {
    scenario(|| {
        let last = ROW_SLOTS - 1;
        let mut client = Client::new(SIZES[0], |owner, outbox| {
            show_bar(owner)?;
            spells(outbox)
        })?;
        assert!(client.link()?.assign_spell_slot(last, Some(72)));
        client.drain();
        client.wait("a part of the bar", |app| {
            let slots = slots(app);
            slots.first() == Some(&0) && !slots.contains(&last)
        })?;
        client.click("the next arrow", |app| {
            arrow(app, |control| {
                matches!(control, ActionControl::Scroll(0, 1))
            })
        })?;
        client.wait("the bar one slot further", |app| {
            slots(app).first() == Some(&1)
        })?;
        client.click("the last arrow", |app| {
            arrow(app, |control| matches!(control, ActionControl::Jump(0, 1)))
        })?;
        client.wait("the end of the bar", |app| slots(app).last() == Some(&last))?;
        client.click("the last slot", |app| slot(app, last).ok())?;
        let cast = client.command("combat", |command| match command {
            PlayCommand::Combat(command) => Some(command),
            _ => None,
        })?;
        assert_eq!(cast, CombatCommand::Cast(72.try_into()?));
        Ok(())
    })
}
