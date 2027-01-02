//! The entries of the slot menu, saving a multi-action and clearing the slot.
//! `editor_windows` checks the window of each entry.
use super::player_assignment::{show_bar, spells};
use super::*;
use crate::bevy_shell::click_harness::{
    Client, SIZES, TestResult, player_keys::button_captioned, scenario,
};
use crate::play::BarAction;

#[test]
fn slot_menu_lists_tibia_entries_and_the_bar_lock_state() {
    let labels = |locked, filled| {
        menu_items(locked, filled)
            .into_iter()
            .map(|(item, _)| match item {
                popup::Item::Entry { label, checked, .. } => {
                    format!(
                        "{label}{}",
                        checked.map_or("", |on| if on { " [x]" } else { " [ ]" })
                    )
                }
                popup::Item::Separator => "-".to_owned(),
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        labels(
            true,
            Filled {
                action: Some(MenuChoice::AssignObject),
                hotkey: true,
            }
        ),
        [
            "Assign Spell",
            "Edit Object",
            "Assign Text",
            "Assign Passive Ability",
            "Assign Multi-Action",
            "Assign Action",
            "Edit Hotkey",
            "-",
            "Clear Action",
            "-",
            "Lock Action Bar [x]",
            "Hide Action Bar",
            "-",
            "Reset Zoom",
        ]
    );
    // An empty slot has nothing to edit or clear.
    let empty = labels(false, Filled::default());
    assert_eq!(empty[6], "Assign Hotkey");
    assert!(!empty.contains(&"Clear Action".to_owned()));
    assert_eq!(empty[8], "Lock Action Bar [ ]");
}

#[test]
fn a_saved_multi_action_closes_its_window_and_clear_action_empties_the_slot() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |owner, outbox| {
            show_bar(owner)?;
            spells(outbox)
        })?;
        client.drain();
        // An empty slot has nothing to clear; its composed actions make it a multi-action.
        client.player_right_click("slot 2", |app| slot(app, 1).ok())?;
        assert!(button_captioned(&mut client.app, "Clear Action").is_none());
        client.click("Assign Multi-Action", |app| {
            button_captioned(app, "Assign Multi-Action")
        })?;
        client.option_press("Haste", |app| button_captioned(app, "Haste"))?;
        client.option_press("Multiaction", |app| button_captioned(app, "Multiaction"))?;
        client.wait("the closed window", |app| {
            !app.world().resource::<editor::EditorState>().active()
        })?;
        client.player_right_click("slot 2", |app| slot(app, 1).ok())?;
        client.wait("the edit entry", |app| {
            button_captioned(app, "Edit Multi-Action").is_some()
        })?;
        client.click("Clear Action", |app| button_captioned(app, "Clear Action"))?;
        let saved = client.link()?.slot_snapshot(1).and_then(|slot| slot.action);
        assert_eq!(saved, None);
        Ok(())
    })
}

#[test]
fn a_cleared_multi_action_window_goes_on_collecting_a_multi_action() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |owner, outbox| {
            show_bar(owner)?;
            spells(outbox)
        })?;
        let saved = |client: &mut Client| -> TestResult<_> {
            Ok(client.link()?.slot_snapshot(1).and_then(|slot| slot.action))
        };
        client.player_right_click("slot 2", |app| slot(app, 1).ok())?;
        client.click("Assign Multi-Action", |app| {
            button_captioned(app, "Assign Multi-Action")
        })?;
        client.option_press("Haste", |app| button_captioned(app, "Haste"))?;
        client.option_press("Clear", |app| button_captioned(app, "Clear"))?;
        client.option_press("Light Healing", |app| {
            button_captioned(app, "Light Healing")
        })?;
        assert_eq!(
            saved(&mut client)?,
            None,
            "the choice waits for Multiaction"
        );
        client.option_press("Multiaction", |app| button_captioned(app, "Multiaction"))?;
        client.wait("the closed window", |app| {
            !app.world().resource::<editor::EditorState>().active()
        })?;
        let Some(BarAction::Multi { actions }) = saved(&mut client)? else {
            return Err("the slot holds no multi-action".into());
        };
        assert_eq!(actions.len(), 1, "only the spell chosen after Clear");
        Ok(())
    })
}

#[test]
fn a_filled_button_keeps_its_spell_as_the_first_of_a_new_multi_action() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |owner, outbox| {
            let link = show_bar(owner)?;
            spells(outbox)?;
            assert!(link.assign_spell_slot(1, Some(71)));
            Ok(())
        })?;
        client.player_right_click("slot 2", |app| slot(app, 1).ok())?;
        client.click("Assign Multi-Action", |app| {
            button_captioned(app, "Assign Multi-Action")
        })?;
        client.option_press("Haste", |app| button_captioned(app, "Haste"))?;
        client.option_press("Multiaction", |app| button_captioned(app, "Multiaction"))?;
        client.wait("the closed window", |app| {
            !app.world().resource::<editor::EditorState>().active()
        })?;
        let saved = client.link()?.slot_snapshot(1).and_then(|slot| slot.action);
        let Some(BarAction::Multi { actions }) = saved else {
            return Err("the slot holds no multi-action".into());
        };
        let names: Vec<_> = actions
            .iter()
            .map(|action| match action {
                BarAction::Spell { name, .. } => name.as_str(),
                _ => "another action",
            })
            .collect();
        assert_eq!(names, ["Light Healing", "Haste"]);
        Ok(())
    })
}
