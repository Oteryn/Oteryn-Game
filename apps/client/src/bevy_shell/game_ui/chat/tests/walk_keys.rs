//! OTClient's `shift-navigation` in the whole client: with the chat on the letters are text and
//! the arrows and Escape are the game's.
use super::super::{Control, Field};
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, player_keys::PlayerKey, scenario},
        game_ui::{
            hud_panes::{SidebarWidgets, float},
            parts::{Cells, List, ListSpec, list},
        },
        owner::HostOwner,
        ui::window_layout::WindowStack,
    },
    combat_input::{CombatCommand, PlayCommand},
    input::StepDir,
    play::feature_0007_chat::protocol::bevy_chat_fixture,
};
use bevy::{
    input_focus::{FocusCause, InputFocus},
    prelude::*,
    text::EditableText,
};
use oteryn_client_ui::chat::ComposerMode;
use oteryn_session::{ActorCombatState, ChatIntent, ChatRoomSet, FightModes};

fn message(app: &mut App) -> Option<(Entity, String)> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Field, &EditableText)>()
        .iter(world)
        .find_map(|(entity, field, text)| {
            (*field == Field::Message).then(|| (entity, text.value().to_string()))
        })
}

fn typed(app: &mut App) -> Option<String> {
    message(app).map(|(_, text)| text)
}

fn mode(app: &App) -> Option<ComposerMode> {
    let play = app.world().non_send::<HostOwner>().play.as_ref()?;
    Some(play.link.chat_panel().console.mode)
}

fn field_has_the_keyboard(client: &mut Client) -> TestResult {
    client.wait("the keyboard at the message field", |app| {
        let field = message(app).map(|(entity, _)| entity);
        field.is_some() && app.world().resource::<InputFocus>().get() == field
    })
}

/// Presses an arrow and expects exactly that step while the text stays as it is.
fn walks(client: &mut Client, key: PlayerKey, wanted: StepDir) -> TestResult {
    let before = typed(&mut client.app);
    client.drain();
    client.player_key(key)?;
    let outbox = client.outbox.clone();
    let step = client.command("step", |command| outbox.fixture_step_command(command))?;
    assert_eq!(step, wanted);
    assert_eq!(typed(&mut client.app), before);
    Ok(())
}

#[test]
fn arrows_walk_while_the_player_writes_and_after_a_sent_line() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, outbox| {
                bevy_chat_fixture(outbox, ChatRoomSet::default(), Vec::new());
                Ok(())
            })?;
            // The chat takes the keyboard at login, without a click.
            field_has_the_keyboard(&mut client)?;
            client.player_key(PlayerKey::W)?;
            walks(&mut client, PlayerKey::UP, StepDir::North)?;
            client.outbox.bevy_step_moved(100, 99, 7);
            client.app.update();
            // The arrow left the caret at the end of the word.
            client.player_key(PlayerKey::O)?;
            assert_eq!(typed(&mut client.app).as_deref(), Some("wo"));

            client.player_key(PlayerKey::ENTER)?;
            let line = client.command("chat", |command| match command {
                PlayCommand::ChatComposer(ChatIntent::Say { text, .. }, _) => Some(text),
                _ => None,
            })?;
            assert_eq!(line, "wo");
            walks(&mut client, PlayerKey::RIGHT, StepDir::East)?;
        }
        Ok(())
    })
}

#[test]
fn a_click_on_a_button_or_the_map_leaves_the_letters_with_the_chat() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, outbox| {
            bevy_chat_fixture(outbox, ChatRoomSet::default(), Vec::new());
            Ok(())
        })?;
        field_has_the_keyboard(&mut client)?;
        client.click("the voice button", |app| {
            let world = app.world_mut();
            world
                .query::<(Entity, &Control)>()
                .iter(world)
                .find_map(|(entity, control)| {
                    matches!(control.action, super::super::Action::Mode).then_some(entity)
                })
        })?;
        field_has_the_keyboard(&mut client)?;
        client.player_key(PlayerKey::W)?;
        // A press on the world clears the focus (`input::route`).
        client.app.world_mut().resource_mut::<InputFocus>().clear();
        client.app.update();
        field_has_the_keyboard(&mut client)?;
        client.player_key(PlayerKey::O)?;
        assert_eq!(typed(&mut client.app).as_deref(), Some("wo"));
        Ok(())
    })
}

#[test]
fn one_escape_stops_the_fight_and_turns_the_chat_off() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, outbox| {
            bevy_chat_fixture(outbox, ChatRoomSet::default(), Vec::new());
            outbox.battle_publish(
                Some(ActorCombatState {
                    target: None,
                    modes: FightModes::DEFAULT,
                    in_fight: true,
                }),
                Some(7),
                &[],
            );
            Ok(())
        })?;
        field_has_the_keyboard(&mut client)?;
        client.player_key(PlayerKey::W)?;
        client.drain();
        client.player_key(PlayerKey::ESCAPE)?;
        client.command("stop", |command| match command {
            PlayCommand::Combat(CombatCommand::Stop) | PlayCommand::Battle(CombatCommand::Stop) => {
                Some(())
            }
            _ => None,
        })?;
        client.wait("the chat off", |app| mode(app) == Some(ComposerMode::Off))?;
        assert_eq!(typed(&mut client.app).as_deref(), Some(""));
        Ok(())
    })
}

#[test]
fn escape_docks_a_floating_pane_and_touches_neither_the_draft_nor_the_fight() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, outbox| {
            bevy_chat_fixture(outbox, ChatRoomSet::default(), Vec::new());
            outbox.battle_publish(
                Some(ActorCombatState {
                    target: None,
                    modes: FightModes::DEFAULT,
                    in_fight: true,
                }),
                Some(7),
                &[],
            );
            Ok(())
        })?;
        field_has_the_keyboard(&mut client)?;
        client
            .app
            .world_mut()
            .resource_mut::<SidebarWidgets>()
            .toggle_region(float::MINIMAP);
        client.wait("the floating minimap in front", |app| {
            let front = app.world().resource::<WindowStack>().front();
            front.is_some_and(|front| app.world().get::<float::FloatRoot>(front).is_some())
        })?;
        client.player_key(PlayerKey::W)?;
        let chat = mode(&client.app);
        client.drain();
        client.player_key(PlayerKey::ESCAPE)?;
        client.wait("the docked minimap", |app| {
            !app.world()
                .resource::<SidebarWidgets>()
                .region_floats(float::MINIMAP)
        })?;
        assert_eq!(typed(&mut client.app).as_deref(), Some("w"));
        assert_eq!(mode(&client.app), chat);
        client.player_key(PlayerKey::RIGHT)?;
        let outbox = client.outbox.clone();
        let next = client.command("step or stop", |command| match command {
            PlayCommand::Combat(CombatCommand::Stop) | PlayCommand::Battle(CombatCommand::Stop) => {
                Some(None)
            }
            command => outbox.fixture_step_command(command).map(Some),
        })?;
        assert_eq!(next, Some(StepDir::East), "Escape stopped the fight too");
        Ok(())
    })
}

#[test]
fn arrows_on_a_focused_list_choose_a_row_and_do_not_walk() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, outbox| {
            bevy_chat_fixture(outbox, ChatRoomSet::default(), Vec::new());
            Ok(())
        })?;
        field_has_the_keyboard(&mut client)?;
        for (cells, key, chosen) in [
            (Cells::Rows(16.), PlayerKey::UP, 2),
            (Cells::Tiles(Vec2::splat(16.)), PlayerKey::RIGHT, 4),
        ] {
            let world = client.app.world_mut();
            let root = world.spawn(Node::default()).id();
            let list = list(
                &mut world.commands(),
                root,
                ListSpec {
                    cells,
                    count: 9,
                    selected: Some(3),
                    remember: None,
                },
            );
            world.flush();
            world
                .resource_mut::<InputFocus>()
                .set(list, FocusCause::Pressed);
            client.drain();
            client.player_key(key)?;
            let selected = client
                .app
                .world()
                .get::<List>(list)
                .and_then(List::selected);
            assert_eq!(selected, Some(chosen));
            // The first step sent afterwards is the one the player asked for.
            client.app.world_mut().entity_mut(root).despawn();
            client.app.world_mut().resource_mut::<InputFocus>().clear();
            client.player_key(PlayerKey::DOWN)?;
            let outbox = client.outbox.clone();
            let step = client.command("step", |command| outbox.fixture_step_command(command))?;
            assert_eq!(step, StepDir::South, "{cells:?}");
            client.outbox.bevy_step_moved(100, 101, 7);
            client.app.update();
        }
        Ok(())
    })
}
