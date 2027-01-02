//! The names of the battle lists and what the menus save (`BattleListInstance` of
//! game_battle/battle.lua).
use super::{batch11_filters::client, *};
use crate::{
    bevy_shell::{
        click_harness::{
            Client, SIZES, TestResult,
            player_keys::{PlayerKey, button_captioned},
            scenario,
        },
        game_ui::hud_panes::{BattleTitle, OfList, Side, SidebarWidgets},
    },
    play::feature_0017_attack::view::BattleListPreferences,
};
use bevy::{input_focus::InputFocus, text::EditableText};

fn names(app: &App) -> Vec<String> {
    saved(app).into_iter().map(|list| list.name).collect()
}

fn saved(app: &App) -> Vec<BattleListPreferences> {
    let owner = app.world().non_send::<HostOwner>();
    owner.settings.preferences.battle_lists.clone()
}

fn menu(app: &mut App, list: usize) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &HudAction, &OfList)>()
        .iter(world)
        .find_map(|(entity, action, of)| {
            (of.0 == list && matches!(action.command, Command::BattleMenu)).then_some(entity)
        })
}

fn choose(client: &mut Client, list: usize, entry: &str) -> TestResult {
    client.scroll_sidebar_to("the list menu", |app| menu(app, list))?;
    client.click("the list menu", |app| menu(app, list))?;
    client.choose(entry)
}

fn field(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<&super::super::battle::rename::NameDialog>()
        .iter(world)
        .next()
        .map(|dialog| dialog.field)
}

/// Opens the question for the name of this list and waits until the field takes the keys.
fn ask(client: &mut Client, list: usize) -> TestResult<String> {
    choose(client, list, "Edit Name")?;
    client.wait("the field with the focus", |app| {
        let field = field(app);
        field.is_some() && app.world().resource::<InputFocus>().get() == field
    })?;
    let field = field(&mut client.app).ok_or("field")?;
    let text = client.app.world().get::<EditableText>(field);
    Ok(text.ok_or("text")?.value().to_string())
}

fn title(app: &mut App, list: usize) -> Option<String> {
    let world = app.world_mut();
    world
        .query::<(&BattleTitle, &Text)>()
        .iter(world)
        .find_map(|(title, text)| (title.0 == list).then(|| text.0.clone()))
}

fn closed(client: &mut Client) -> TestResult {
    client.wait("the question closed", |app| field(app).is_none())
}

#[test]
fn a_list_takes_any_name_and_an_empty_one_gives_the_first_name_back() -> TestResult {
    scenario(|| {
        let mut client = client(SIZES[1])?;
        client
            .app
            .world_mut()
            .resource_mut::<SidebarWidgets>()
            .set_sidebar(Side::Left, true);
        choose(&mut client, 0, "Open secondary battle list")?;
        client.wait("the second list", |app| names(app).len() == 2)?;
        client.wait("its title", |app| {
            title(app, 1).as_deref() == Some("Battle List")
        })?;

        // Two lists may share a name, which Enter and Ok save.
        for list in [0, 1] {
            assert_eq!(ask(&mut client, list)?, "");
            client.option_type("the name", field, "Łowy")?;
            if list == 0 {
                client.player_key(PlayerKey::ENTER)?;
            } else {
                client.click("Ok", |app| button_captioned(app, "Ok"))?;
            }
            closed(&mut client)?;
            client.wait("the new title", |app| {
                title(app, list).as_deref() == Some("Łowy")
            })?;
        }
        assert_eq!(names(&client.app), ["Łowy", "Łowy"]);

        // Cancel and Escape keep the name.
        for cancel in [true, false] {
            assert_eq!(ask(&mut client, 1)?, "Łowy");
            client.option_type("the name", field, "Smoki")?;
            if cancel {
                client.click("Cancel", |app| button_captioned(app, "Cancel"))?;
            } else {
                client.player_key(PlayerKey::ESCAPE)?;
            }
            closed(&mut client)?;
            assert_eq!(names(&client.app), ["Łowy", "Łowy"]);
        }

        ask(&mut client, 1)?;
        client.option_type("the name", field, " ")?;
        client.click("Ok", |app| button_captioned(app, "Ok"))?;
        closed(&mut client)?;
        client.wait("the first title again", |app| {
            title(app, 1).as_deref() == Some("Battle List")
        })?;
        assert_eq!(names(&client.app), ["Łowy", "Battle List"]);
        Ok(())
    })
}

#[test]
fn four_lists_are_the_most_a_player_can_open() -> TestResult {
    scenario(|| {
        let mut client = client(SIZES[1])?;
        for count in 2..=4 {
            choose(&mut client, 0, "Open secondary battle list")?;
            client.wait("one more list", |app| names(app).len() == count)?;
        }
        choose(&mut client, 0, "Open secondary battle list")?;
        client.wait("the refusal", |app| {
            let world = app.world_mut();
            world
                .query::<&Text>()
                .iter(world)
                .any(|text| text.0 == "At most four battle lists")
        })?;
        assert_eq!(names(&client.app).len(), 4);
        Ok(())
    })
}
