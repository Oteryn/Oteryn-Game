//! OTClient's separate assignment windows, over the whole client.
use super::player_assignment::{POTION, backpack, show_bar, spells};
use super::*;
use crate::{
    bevy_shell::click_harness::{
        Client, SIZES, TestResult, one_to_one,
        player_keys::{PlayerKey, button_captioned},
        scenario,
    },
    combat_input::{CombatCommand, PlayCommand},
    play::BarAction,
};
use bevy::{
    ui::{InteractionDisabled, UiGlobalTransform},
    window::{PrimaryWindow, WindowCloseRequested},
};

/// Whether the player can read these words anywhere on the screen.
fn reads(app: &mut App, words: &str) -> bool {
    let world = app.world_mut();
    world
        .query::<(&Text, &InheritedVisibility, &ComputedNode)>()
        .iter(world)
        .any(|(text, visible, node)| {
            visible.get() && node.size().cmpgt(Vec2::ZERO).all() && text.0.contains(words)
        })
}

fn open(client: &mut Client, entry: &'static str) -> TestResult {
    client.player_right_click("slot 1", |app| slot(app, 0).ok())?;
    client.click(entry, |app| button_captioned(app, entry))?;
    client.wait("the window", |app| {
        app.world().resource::<editor::EditorState>().active()
    })
}

fn closed(client: &mut Client) -> TestResult {
    client.wait("the closed window", |app| {
        !app.world().resource::<editor::EditorState>().active()
    })
}

fn saved(client: &mut Client) -> TestResult<Option<BarAction>> {
    // The client's own settings take the assignment over with its next frame.
    let mut owner = client.app.world_mut().non_send_mut::<HostOwner>();
    let owner = &mut *owner;
    let link = &owner.play.as_ref().ok_or("play")?.link;
    owner.settings.sync_bar_actions(link);
    Ok(owner.settings.preferences.bar_actions.0.get(&0).cloned())
}

#[test]
fn each_menu_entry_opens_its_own_small_window() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |owner, outbox| {
            one_to_one(owner, SIZES[0]);
            show_bar(owner)?;
            spells(outbox)
        })?;
        for (entry, title, own, foreign, wide) in [
            (
                "Assign Spell",
                "Assign Spell to Action Button 1.01",
                "Light Healing",
                "Send automatically",
                374.,
            ),
            (
                "Assign Text",
                "Assign Text to Action Button 1.01",
                "Send automatically",
                "Light Healing",
                274.,
            ),
            (
                "Edit Hotkey",
                "Edit Hotkey for \"Action Button 1.01\"",
                "Clear",
                "Send automatically",
                398.,
            ),
            (
                "Assign Passive Ability",
                "Assign Passive to Action Button 1.01",
                "Instinct",
                "Light Healing",
                274.,
            ),
            (
                "Assign Action",
                "Assign Action to Action Button 1.01",
                "Attack next battle target",
                "Instinct",
                298.,
            ),
            (
                "Assign Multi-Action",
                "Assign Multi-Action to Action Button 1.01",
                "Multiaction",
                "Send automatically",
                530.,
            ),
        ] {
            open(&mut client, entry)?;
            client.wait(title, |app| {
                reads(app, title) && button_captioned(app, own).is_some()
            })?;
            let (_, window) = client.shown(entry, |app| {
                let world = app.world_mut();
                world
                    .query_filtered::<Entity, With<editor::Panel>>()
                    .iter(world)
                    .next()
            })?;
            assert_eq!(window.width(), wide, "{entry}");
            assert!(
                button_captioned(&mut client.app, foreign).is_none(),
                "{entry} also shows {foreign}"
            );
            // Only this client's own windows close with "Close".
            let own = matches!(entry, "Assign Action" | "Assign Multi-Action");
            let close = if own { "Close" } else { "Cancel" };
            client.option_press(close, |app| button_captioned(app, close))?;
            closed(&mut client)?;
        }
        Ok(())
    })
}

#[test]
fn assign_object_takes_the_clicked_item_and_refuses_an_empty_place() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |owner, outbox| {
            show_bar(owner)?;
            backpack(owner, outbox)
        })?;
        client.wait("the backpack", |app| potion(app).is_some())?;
        open(&mut client, "Assign Object")?;
        client.wait("the crosshair instead of the window", |app| {
            button_captioned(app, "Select Object").is_none()
        })?;
        let point = potion(&mut client.app).ok_or("the potion")?;
        client.player_click_at(point)?;
        client.wait("the object window", |app| {
            button_captioned(app, "With crosshair").is_some() && reads(app, "Object 43")
        })?;
        assert_eq!(saved(&mut client)?, None, "picking alone assigns nothing");
        client.click("Use on yourself", |app| {
            button_captioned(app, "Use on yourself")
        })?;
        client.click("Ok", |app| button_captioned(app, "Ok"))?;
        closed(&mut client)?;
        assert!(matches!(
            saved(&mut client)?,
            Some(BarAction::Use { definition, mode: crate::play::ItemUseMode::SelfActor, .. })
                if definition.get() == 43
        ));

        // "Edit Object" shows the saved item; a click on nothing cancels the new choice.
        open(&mut client, "Edit Object")?;
        client.click("Select Object", |app| {
            button_captioned(app, "Select Object")
        })?;
        client.wait("the crosshair", |app| {
            button_captioned(app, "Select Object").is_none()
        })?;
        client.player_click_at(Vec2::new(2., 2.))?;
        closed(&mut client)?;
        assert!(matches!(
            saved(&mut client)?,
            Some(BarAction::Use { definition, .. }) if definition.get() == 43
        ));
        Ok(())
    })
}

/// The middle of the potion's place in the backpack.
fn potion(app: &mut App) -> Option<Vec2> {
    let world = app.world_mut();
    world
        .query::<(
            &crate::bevy_shell::game_ui::ItemDragSource,
            &ComputedNode,
            &UiGlobalTransform,
        )>()
        .iter(world)
        .find(|(source, node, _)| source.item.handle.get() == POTION && !node.is_empty())
        .map(|(_, _, transform)| transform.translation)
}

#[test]
fn a_key_of_another_button_is_taken_with_a_warning_and_clear_removes_it() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |owner, outbox| {
            let link = show_bar(owner)?;
            spells(outbox)?;
            assert!(link.assign_spell_slot(0, Some(71)));
            Ok(())
        })?;
        open(&mut client, "Edit Hotkey")?;
        client.wait("the hotkey window", |app| reads(app, "Press the new key."))?;
        client.player_key(PlayerKey::F2)?;
        client.wait("the warning", |app| {
            reads(
                app,
                "This hotkey is already in use in Action Bar and will be overwritten.",
            )
        })?;
        client.click("Ok", |app| button_captioned(app, "Ok"))?;
        closed(&mut client)?;
        client.drain();
        client.player_key(PlayerKey::F2)?;
        let cast = client.command("combat", |command| match command {
            PlayCommand::Combat(command) => Some(command),
            _ => None,
        })?;
        assert_eq!(
            cast,
            CombatCommand::Cast(71.try_into()?),
            "F2 is slot 1 now"
        );

        // Enter is "Ok" and never the new key.
        open(&mut client, "Edit Hotkey")?;
        client.wait("the hotkey window", |app| reads(app, "Press the new key."))?;
        client.player_key(PlayerKey::ENTER)?;
        closed(&mut client)?;
        open(&mut client, "Edit Hotkey")?;
        client.click("Clear", |app| button_captioned(app, "Clear"))?;
        closed(&mut client)?;
        client.drain();
        client.player_key(PlayerKey::F2)?;
        for _ in 0..5 {
            client.app.update();
        }
        while let Ok(command) = client.commands.try_recv() {
            assert!(
                !matches!(command, PlayCommand::Combat(_)),
                "a cleared key still sent {command:?}"
            );
        }
        Ok(())
    })
}

#[test]
fn a_locked_bar_answers_an_assignment_with_a_message() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |owner, outbox| {
            let link = show_bar(owner)?;
            assert!(link.bar_gesture(BarGesture::Configure {
                bar: 0,
                dock: crate::play::BarDock::Bottom,
                enabled: true,
                locked: true,
            }));
            spells(outbox)
        })?;
        client.player_right_click("slot 1", |app| slot(app, 0).ok())?;
        let entry = button_captioned(&mut client.app, "Assign Spell").ok_or("Assign Spell")?;
        assert!(
            client
                .app
                .world()
                .get::<InteractionDisabled>(entry)
                .is_none()
        );
        client.click("Assign Spell", |app| button_captioned(app, "Assign Spell"))?;
        client.wait("the message", |app| reads(app, "Action bar is locked"))?;
        assert!(
            !client
                .app
                .world()
                .resource::<editor::EditorState>()
                .active()
        );
        Ok(())
    })
}

#[test]
fn escape_answers_the_exit_question_and_leaves_the_crosshair_below_it() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |owner, outbox| {
            owner.settings.preferences.miscellaneous.confirm_exit = true;
            show_bar(owner)?;
            backpack(owner, outbox)
        })?;
        open(&mut client, "Assign Object")?;
        client.wait("the crosshair", |app| {
            app.world().resource::<editor::EditorState>().picking
        })?;
        let question = |app: &mut App| {
            let world = app.world_mut();
            world
                .query::<&Name>()
                .iter(world)
                .any(|name| name.as_str() == "exit.panel")
        };
        let world = client.app.world_mut();
        let window = world
            .query_filtered::<Entity, With<PrimaryWindow>>()
            .single(world)?;
        world.write_message(WindowCloseRequested { window });
        client.wait("the exit question", question)?;
        client.player_key(PlayerKey::ESCAPE)?;
        client.wait("the answered question", |app| !question(app))?;
        assert!(
            client.app.world().resource::<editor::EditorState>().picking,
            "the same Escape also put the crosshair away"
        );
        client.player_key(PlayerKey::ESCAPE)?;
        closed(&mut client)
    })
}
