//! The window of each battle list in the whole client, as `createWindowForInstance` of
//! game_battle/battle.lua.
use super::{batch11_filters::client, *};
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, scenario},
    game_ui::hud_panes::{
        BattlePage, BattleTitle, Dock, OfList, Side, SidebarWidgets, TitleButton, Widget,
        WidgetFrame,
    },
};
use crate::play::feature_0017_attack::view::{BattleListPreferences, BattleSort};

/// The client with two sidebars, which have room for each window.
fn wide() -> TestResult<Client> {
    let mut client = client(SIZES[1])?;
    client
        .app
        .world_mut()
        .resource_mut::<SidebarWidgets>()
        .set_sidebar(Side::Left, true);
    Ok(client)
}

fn lists(app: &App) -> Vec<BattleListPreferences> {
    let owner = app.world().non_send::<HostOwner>();
    owner.settings.preferences.battle_lists.clone()
}

/// The menu button in the title bar of this list.
fn menu(app: &mut App, list: usize) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &HudAction, &OfList)>()
        .iter(world)
        .find_map(|(entity, action, of)| {
            (of.0 == list && matches!(action.command, Command::BattleMenu)).then_some(entity)
        })
}

fn open_menu(client: &mut Client, list: usize) -> TestResult {
    client.scroll_sidebar_to("the list menu", |app| menu(app, list))?;
    client.click("the list menu", |app| menu(app, list))
}

/// Opens one more list from the menu of the first one.
fn open_list(client: &mut Client) -> TestResult {
    let before = lists(&client.app).len();
    open_menu(client, 0)?;
    client.choose("Open secondary battle list")?;
    client.wait("one more list", |app| lists(app).len() == before + 1)
}

fn close(client: &mut Client, widget: Widget) -> TestResult {
    let button = |app: &mut App| {
        let world = app.world_mut();
        world
            .query::<(Entity, &TitleButton)>()
            .iter(world)
            .find_map(|(entity, button)| (*button == TitleButton::Close(widget)).then_some(entity))
    };
    client.scroll_sidebar_to("the close button", button)?;
    client.click("the close button", button)
}

/// The titles of the battle windows on the screen, by the number of the list.
fn windows(app: &mut App) -> Vec<(usize, String)> {
    let world = app.world_mut();
    let mut open: Vec<usize> = world
        .query::<(&WidgetFrame, &Node)>()
        .iter(world)
        .filter(|(_, node)| node.display == Display::Flex)
        .filter_map(|(frame, _)| frame.0.battle())
        .collect();
    open.sort_unstable();
    let titles: Vec<(usize, String)> = world
        .query::<(&BattleTitle, &Text)>()
        .iter(world)
        .map(|(title, text)| (title.0, text.0.clone()))
        .collect();
    open.into_iter()
        .filter_map(|list| titles.iter().find(|(of, _)| *of == list).cloned())
        .collect()
}

/// The creature rows in the window of this list, from top to bottom.
fn targets(app: &mut App, list: usize) -> Vec<(Entity, EntityRef)> {
    let world = app.world_mut();
    let Some(page) = world
        .query::<&BattlePage>()
        .iter(world)
        .find(|page| page.list == list)
        .copied()
    else {
        return Vec::new();
    };
    world
        .get::<Children>(page.rows)
        .into_iter()
        .flatten()
        .filter_map(|row| match world.get::<HudAction>(*row)?.command {
            Command::Attack(target) => Some((*row, target)),
            _ => None,
        })
        .collect()
}

fn named(list: usize, title: &str) -> (usize, String) {
    (list, title.to_owned())
}

#[test]
fn an_added_list_opens_a_window_with_its_own_title_rows_and_order() -> TestResult {
    scenario(|| {
        let mut client = wide()?;
        assert_eq!(windows(&mut client.app), [named(0, "Battle List")]);
        open_list(&mut client)?;
        client.wait("two windows", |app| {
            windows(app) == [named(0, "Battle List"), named(1, "Battle List")]
        })?;
        client.wait("the rows of both windows", |app| {
            let first = targets(app, 0);
            !first.is_empty() && first.len() == targets(app, 1).len()
        })?;

        // The menu of a window orders the list of that window.
        open_menu(&mut client, 1)?;
        client.choose("Sort Descending by Display Time")?;
        client.wait("the order of the second list", |app| {
            lists(app)[1].sort == BattleSort::AppearanceDescending
        })?;
        assert_eq!(lists(&client.app)[0].sort, BattleSort::Appearance);
        let only = |rows: Vec<(Entity, EntityRef)>| -> Vec<EntityRef> {
            rows.into_iter().map(|(_, target)| target).collect()
        };
        let first = only(targets(&mut client.app, 0));
        client.wait("the second window upside down", |app| {
            let mut second = only(targets(app, 1));
            second.reverse();
            second == first
        })?;
        assert_eq!(only(targets(&mut client.app, 0)), first);
        Ok(())
    })
}

#[test]
fn a_row_of_the_second_window_attacks_and_a_health_change_keeps_it() -> TestResult {
    scenario(|| {
        let target = row(7);
        let mut client = Client::new(SIZES[1], |owner, outbox| {
            outbox.bevy_hud_fixture(&[row(7)], None);
            let play = owner.play.as_mut().ok_or("play")?;
            play.view = play.view.clone().with_entities(vec![row(7)])?;
            Ok(())
        })?;
        client
            .app
            .world_mut()
            .resource_mut::<SidebarWidgets>()
            .set_sidebar(Side::Left, true);
        open_list(&mut client)?;
        client.wait("a row in both windows", |app| {
            targets(app, 0).len() == 1 && targets(app, 1).len() == 1
        })?;
        let before = [targets(&mut client.app, 0), targets(&mut client.app, 1)];

        let mut wounded = target;
        wounded.detail = EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 11,
        };
        client.outbox.bevy_hud_fixture(&[wounded], None);
        client.wait("the lower health in both windows", |app| {
            let world = app.world_mut();
            let widths: Vec<Val> = world
                .query::<(&super::super::battle::HealthFill, &Node)>()
                .iter(world)
                .map(|(_, node)| node.width)
                .collect();
            widths == [percent(11.), percent(11.)]
        })?;
        assert_eq!(
            [targets(&mut client.app, 0), targets(&mut client.app, 1)],
            before,
            "a health change keeps the rows"
        );

        client.drain();
        let second = |app: &mut App| targets(app, 1).first().map(|(entity, _)| *entity);
        client.scroll_sidebar_to("the row of the second window", second)?;
        client.click("the row of the second window", second)?;
        client.command("attack", |command| {
            matches!(command, PlayCommand::Battle(CombatCommand::Attack(id)) if id == target.entity)
                .then_some(())
        })
    })
}

#[test]
fn closing_an_added_window_removes_its_list_and_the_first_one_only_hides() -> TestResult {
    scenario(|| {
        let mut client = wide()?;
        open_list(&mut client)?;
        open_list(&mut client)?;
        client.wait("three windows", |app| {
            windows(app)
                == [
                    named(0, "Battle List"),
                    named(1, "Battle List"),
                    named(2, "Battle List"),
                ]
        })?;
        client
            .app
            .world_mut()
            .resource_mut::<SidebarWidgets>()
            .place(Widget::BattleExtra(2), Dock::Left, None);
        for _ in 0..3 {
            client.app.update();
        }

        open_menu(&mut client, 2)?;
        client.choose("Sort Descending by Name")?;
        client.wait("the order of the third window", |app| {
            lists(app)[2].sort == BattleSort::NameDescending
        })?;

        close(&mut client, Widget::BattleExtra(1))?;
        client.wait("two windows", |app| {
            windows(app) == [named(0, "Battle List"), named(1, "Battle List")]
        })?;
        let left: Vec<BattleSort> = lists(&client.app)
            .into_iter()
            .map(|list| list.sort)
            .collect();
        assert_eq!(left, [BattleSort::Appearance, BattleSort::NameDescending]);
        assert_eq!(
            client
                .app
                .world()
                .resource::<SidebarWidgets>()
                .entry(Widget::BattleExtra(1))
                .map(|entry| entry.dock),
            Some(Dock::Left),
            "the list that is left stays in its sidebar"
        );

        close(&mut client, Widget::BattleList)?;
        client.wait("the second window alone", |app| {
            windows(app) == [named(1, "Battle List")]
        })?;
        assert_eq!(lists(&client.app).len(), 2, "the first list is only hidden");
        Ok(())
    })
}

/// A new list has a name in the language of the player, and no line about it stays in the window.
#[test]
fn a_list_added_in_polish_has_a_polish_name() -> TestResult {
    use oteryn_client_ui::localization::{Language, with_language};
    scenario(|| {
        with_language(Language::Pl, || {
            let mut client = wide()?;
            let before = lists(&client.app).len();
            open_menu(&mut client, 0)?;
            client.choose("Otwórz dodatkową listę walki")?;
            client.wait("one more list", |app| lists(app).len() == before + 1)?;
            client.wait("the Polish name", |app| {
                windows(app).contains(&named(1, "Lista walki"))
            })?;
            let world = client.app.world_mut();
            let said = world
                .query::<&Text>()
                .iter(world)
                .any(|text| ["List updated", "Zaktualizowano listę"].contains(&text.0.as_str()));
            assert!(!said);
            Ok(())
        })
    })
}
