//! A second battle list, added by the player, with filters of its own.
use super::super::battle::Filter;
use super::{
    batch11_filters::{KINDS, Kind, client, rows},
    *,
};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, player_keys::button_captioned, scenario},
    game_ui::hud_panes::{BattlePage, OfList, Side, SidebarWidgets},
};

/// The kinds in the window of each list, in the order of `KINDS`.
fn lists(app: &mut App) -> Vec<Vec<Kind>> {
    let kinds = rows();
    let owner = app.world().non_send::<HostOwner>();
    let count = owner.settings.preferences.battle_lists.len();
    let world = app.world_mut();
    let mut pages: Vec<BattlePage> = world.query::<&BattlePage>().iter(world).copied().collect();
    pages.retain(|page| page.list < count);
    pages.sort_by_key(|page| page.list);
    pages
        .into_iter()
        .map(|page| {
            let targets: Vec<EntityRef> = world
                .get::<Children>(page.rows)
                .into_iter()
                .flatten()
                .filter_map(|row| match world.get::<HudAction>(*row)?.command {
                    Command::Attack(target) => Some(target),
                    _ => None,
                })
                .collect();
            kinds
                .iter()
                .filter(|(_, row)| targets.contains(&row.entity))
                .map(|(kind, _)| *kind)
                .collect()
        })
        .collect()
}

/// This filter button in the window of this list.
fn button(app: &mut App, list: usize, wanted: Filter) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &HudAction, &OfList)>()
        .iter(world)
        .find_map(|(entity, action, of)| {
            (of.0 == list
                && matches!(action.command, Command::BattleFilter(filter) if filter == wanted))
            .then_some(entity)
        })
}

fn without(hidden: &[Kind]) -> Vec<Kind> {
    KINDS
        .into_iter()
        .filter(|kind| !hidden.contains(kind))
        .collect()
}

fn command_button(app: &mut App, wanted: impl Fn(&Command) -> bool) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &HudAction)>()
        .iter(world)
        .find_map(|(entity, action)| wanted(&action.command).then_some(entity))
}

/// `game_battle/battle.lua` keeps the filters of each battle list window apart.
#[test]
fn a_filter_of_the_second_battle_list_leaves_the_first_list_alone() -> TestResult {
    scenario(|| {
        let mut client = client(SIZES[1])?;
        // Both windows have room in two sidebars.
        client
            .app
            .world_mut()
            .resource_mut::<SidebarWidgets>()
            .set_sidebar(Side::Left, true);
        client.click("the list menu", |app| {
            command_button(app, |command| matches!(command, Command::BattleMenu))
        })?;
        client.click_scrolled("Edit Lists", |app| {
            command_button(app, |command| matches!(command, Command::BattleListEditor))
        })?;
        client.option_press("Add list", |app| button_captioned(app, "Add list"))?;
        client.wait("the second list", |app| {
            let owner = app.world().non_send::<HostOwner>();
            owner.settings.preferences.battle_lists.len() == 2
        })?;
        client.option_press("Close", |app| button_captioned(app, "Close"))?;
        client.wait("the editor closed", |app| {
            button_captioned(app, "Add list").is_none()
        })?;

        let all = without(&[]);
        let mut seen = Vec::new();
        client
            .wait("two full lists", |app| {
                seen = lists(app);
                seen == [all.clone(), all.clone()]
            })
            .map_err(|error| format!("{error}; {seen:?}"))?;

        let hide_npcs = |app: &mut App| button(app, 1, Filter::Npcs);
        client.scroll_sidebar_to("Hide NPCs", hide_npcs)?;
        client.click("Hide NPCs", hide_npcs)?;
        let second = without(&[Kind::Npc]);
        client
            .wait("the second list without the NPC", |app| {
                seen = lists(app);
                seen.get(1) == Some(&second)
            })
            .map_err(|error| format!("{error}; {seen:?}"))?;
        assert_eq!(seen, [all, second.clone()]);

        // No list has to be chosen before its buttons work.
        let hide_monsters = |app: &mut App| button(app, 0, Filter::Monsters);
        client.scroll_sidebar_to("Hide monsters", hide_monsters)?;
        client.click("Hide monsters", hide_monsters)?;
        let first = without(&[Kind::Monster, Kind::Summon]);
        client
            .wait("the first list without the monsters", |app| {
                seen = lists(app);
                seen.first() == Some(&first)
            })
            .map_err(|error| format!("{error}; {seen:?}"))?;
        assert_eq!(seen, [first, second]);
        Ok(())
    })
}
