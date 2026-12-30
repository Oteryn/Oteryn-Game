//! A second battle list, added by the player, with filters of its own.
use super::super::battle::Filter;
use super::{
    batch11_filters::{KINDS, Kind, button, client, rows},
    *,
};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, player_keys::button_captioned, scenario},
    game_ui::GameRegions,
};

/// The kinds under the header of each list, in the order of `KINDS`.
fn lists(app: &mut App) -> Vec<Vec<Kind>> {
    let kinds = rows();
    let world = app.world();
    let mut open = vec![world.resource::<GameRegions>().battle];
    let mut lists = Vec::new();
    // Depth first and from top to bottom.
    while let Some(entity) = open.pop() {
        match world.get::<HudAction>(entity).map(|action| &action.command) {
            Some(Command::BattleList(_)) => lists.push(Vec::new()),
            Some(Command::Attack(target)) => {
                let kind = kinds
                    .iter()
                    .find_map(|(kind, row)| (row.entity == *target).then_some(*kind));
                if let (Some(list), Some(kind)) = (lists.last_mut(), kind) {
                    list.push(kind);
                }
            }
            _ => {}
        }
        let children = world.get::<Children>(entity).into_iter().flatten();
        open.extend(children.copied().collect::<Vec<_>>().into_iter().rev());
    }
    for list in &mut lists {
        list.sort_by_key(|kind| KINDS.iter().position(|known| known == kind));
    }
    lists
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
        client.click("the list menu", |app| {
            command_button(app, |command| matches!(command, Command::BattleMenu))
        })?;
        // The entry is the last one of the menu, which is longer than the widget's page.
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

        // The new list is the active one.
        client.click("Hide NPCs", |app| button(app, Filter::Npcs))?;
        let second = without(&[Kind::Npc]);
        client
            .wait("the second list without the NPC", |app| {
                seen = lists(app);
                seen.get(1) == Some(&second)
            })
            .map_err(|error| format!("{error}; {seen:?}"))?;
        assert_eq!(seen, [all, second.clone()]);

        client.click_scrolled("the first list", |app| {
            command_button(app, |command| matches!(command, Command::BattleList(0)))
        })?;
        client.wait("the first list is active", |app| {
            let owner = app.world().non_send::<HostOwner>();
            owner
                .play
                .as_ref()
                .is_some_and(|play| play.link.active_battle_list() == 0)
        })?;
        client.click("Hide monsters", |app| button(app, Filter::Monsters))?;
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
