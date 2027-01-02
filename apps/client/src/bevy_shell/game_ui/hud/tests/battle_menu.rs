//! The menus of the battle list under the mouse in the whole client.
use super::{batch11_filters::client, *};
use crate::bevy_shell::{
    click_harness::{
        Client, SIZES, TestResult,
        player_keys::{PlayerKey, button_captioned},
        scenario,
    },
    game_ui::{GameRegions, hud_panes::BattlePage},
};
use crate::play::feature_0017_attack::view::BattleSort;

const SORTS: [&str; 8] = [
    "Sort Ascending by Display Time",
    "Sort Descending by Display Time",
    "Sort Ascending by Distance",
    "Sort Descending by Distance",
    "Sort Ascending by % Hit Points",
    "Sort Descending by % Hit Points",
    "Sort Ascending by Name",
    "Sort Descending by Name",
];

fn command_button(app: &mut App, wanted: impl Fn(&Command) -> bool) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &HudAction)>()
        .iter(world)
        .find_map(|(entity, action)| wanted(&action.command).then_some(entity))
}

fn header_menu(client: &mut Client) -> TestResult {
    client.click("the list menu", |app| {
        command_button(app, |command| matches!(command, Command::BattleMenu))
    })?;
    client.wait("the open menu", |app| {
        command_button(app, |command| matches!(command, Command::BattleListNew)).is_some()
    })
}

/// The names and orders of the saved lists.
fn lists(app: &App) -> Vec<(String, BattleSort)> {
    let owner = app.world().non_send::<HostOwner>();
    owner
        .settings
        .preferences
        .battle_lists
        .iter()
        .map(|list| (list.name.clone(), list.sort))
        .collect()
}

/// `BattleListSubMenu`: eight orders of which one has the check, and a choice closes the menu.
#[test]
fn the_header_menu_orders_the_list_and_checks_the_order() -> TestResult {
    scenario(|| {
        let mut client = client(SIZES[1])?;
        let rows = |checked: usize| -> Vec<String> {
            ["Edit Name", "Open secondary battle list", "-"]
                .into_iter()
                .map(str::to_owned)
                .chain(SORTS.iter().enumerate().map(|(index, sort)| {
                    format!("{sort}{}", if index == checked { " [x]" } else { "" })
                }))
                .collect()
        };
        header_menu(&mut client)?;
        assert_eq!(client.menu_rows(), rows(0));
        client.choose(SORTS[5])?;
        client.wait("the order by health", |app| {
            lists(app)[0].1 == BattleSort::HealthDescending
        })?;
        assert!(client.menu_rows().is_empty(), "a choice closes the menu");
        header_menu(&mut client)?;
        assert_eq!(client.menu_rows(), rows(5));
        // The checked order goes off; by name is what remains.
        client.choose(SORTS[5])?;
        client.wait("the order by name", |app| {
            lists(app)[0].1 == BattleSort::Name
        })
    })
}

/// The window's own menu: a list the player added can also be cleared and closed.
#[test]
fn a_right_click_on_a_list_names_clears_and_closes_that_list() -> TestResult {
    scenario(|| {
        // Without a creature the page below the filters is free space of the first list.
        let mut client = Client::new(SIZES[1], |_, outbox| {
            outbox.bevy_hud_fixture(&[], None);
            Ok(())
        })?;
        client.player_right_click("the first list's page", |app| {
            let world = app.world();
            world
                .get::<ChildOf>(world.resource::<GameRegions>().battle)
                .map(ChildOf::parent)
        })?;
        client.wait("the menu of the first list", |app| {
            command_button(app, |command| matches!(command, Command::BattleListName(0))).is_some()
        })?;
        assert_eq!(client.menu_rows(), ["Edit Name"]);
        client.key(
            KeyCode::Escape,
            bevy::input::keyboard::Key::Escape,
            bevy::input::ButtonState::Pressed,
        )?;

        header_menu(&mut client)?;
        client.choose("Open secondary battle list")?;
        client.wait("two lists", |app| lists(app).len() == 2)?;
        assert_eq!(lists(&client.app)[1].0, "Battle List");

        // The menu belongs to the list under the pointer, whichever is active.
        let second = |app: &mut App| {
            let world = app.world_mut();
            world
                .query::<(Entity, &BattlePage)>()
                .iter(world)
                .find_map(|(entity, page)| (page.list == 1).then_some(entity))
        };
        client.scroll_sidebar_to("the second list", second)?;
        client.player_right_click("the second list", second)?;
        client.wait("the menu of the second list", |app| {
            command_button(app, |command| {
                matches!(command, Command::BattleListClose(1))
            })
            .is_some()
        })?;
        assert_eq!(
            client.menu_rows(),
            [
                "Edit Name",
                "Create New Battle List",
                "Clear Configurations",
                "Close Battle List",
            ]
        );
        client.choose("Edit Name")?;
        client.wait("the question for the name of the second list", |app| {
            button_captioned(app, "Ok").is_some()
        })?;
        client.player_key(PlayerKey::ESCAPE)?;
        client.wait("the question closed", |app| {
            button_captioned(app, "Ok").is_none()
        })?;
        assert_eq!(lists(&client.app)[1].0, "Battle List");
        client.scroll_sidebar_to("the second list", second)?;
        client.player_right_click("the second list", second)?;
        client.choose("Close Battle List")?;
        client.wait("one list", |app| lists(app).len() == 1)?;
        assert_eq!(lists(&client.app)[0].0, "Nearby");
        Ok(())
    })
}
