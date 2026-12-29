//! The battle list editor: what its buttons save, and the values it refuses.
use super::{batch11_filters::client, *};
use crate::{
    bevy_shell::click_harness::{
        Client, SIZES, TestResult, player_keys::button_captioned, scenario,
    },
    bevy_shell::game_ui::GameModal,
    play::feature_0017_attack::view::{BattleListPreferences, BattleSort},
};

const REFUSED: &str = "Enter HP from 0 to 100, yes or no, and one of the listed words";

fn saved(app: &App) -> Vec<BattleListPreferences> {
    let owner = app.world().non_send::<HostOwner>();
    owner.settings.preferences.battle_lists.clone()
}

fn command_button(app: &mut App, wanted: impl Fn(&Command) -> bool) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &HudAction)>()
        .iter(world)
        .find_map(|(entity, action)| wanted(&action.command).then_some(entity))
}

/// The field below this label.
fn field(app: &mut App, label: &str) -> Option<Entity> {
    let world = app.world_mut();
    let (label, parent) = world
        .query::<(Entity, &Text, &ChildOf)>()
        .iter(world)
        .find_map(|(entity, text, parent)| {
            (text.0 == label).then_some((entity, parent.parent()))
        })?;
    let children = world.get::<Children>(parent)?;
    let place = children.iter().position(|child| child == label)?;
    children.get(place + 1).copied()
}

fn fill(client: &mut Client, label: &str, text: &str) -> TestResult {
    client.option_type(label, |app| field(app, label), text)
}

fn press(client: &mut Client, caption: &str) -> TestResult {
    client.option_press(caption, |app| button_captioned(app, caption))
}

/// Waits until the editor shows this part. The battle list behind it repeats the feedback, out of
/// the pointer's reach.
fn reads(client: &mut Client, part: &str) -> TestResult {
    client.option_reach(part, |app| {
        let world = app.world_mut();
        let texts: Vec<Entity> = world
            .query::<(Entity, &Text, &ComputedNode, &InheritedVisibility)>()
            .iter(world)
            .filter(|(_, text, node, visibility)| {
                text.0.contains(part) && visibility.get() && node.size().cmpgt(Vec2::ZERO).all()
            })
            .map(|(entity, ..)| entity)
            .collect();
        texts.into_iter().find(|text| {
            let mut current = Some(*text);
            while let Some(entity) = current {
                if world.get::<GameModal>(entity).is_some() {
                    return true;
                }
                current = world.get::<ChildOf>(entity).map(ChildOf::parent);
            }
            false
        })
    })
}

/// Waits until the preferences hold these lists.
fn holds(client: &mut Client, wanted: &[BattleListPreferences]) -> TestResult {
    let mut last = Vec::new();
    client
        .wait("the saved battle lists", |app| {
            last = saved(app);
            last == wanted
        })
        .map_err(|error| format!("{error}: {last:?} for {wanted:?}").into())
}

fn list(name: &str) -> BattleListPreferences {
    BattleListPreferences {
        name: name.into(),
        ..Default::default()
    }
}

#[test]
fn the_battle_list_editor_saves_adds_clears_and_removes_only_the_active_list() -> TestResult {
    scenario(|| {
        let mut client = client(SIZES[1])?;
        let first = saved(&client.app);
        assert_eq!(first.len(), 1);
        client.click("the list menu", |app| {
            command_button(app, |command| matches!(command, Command::BattleMenu))
        })?;
        client.click_scrolled("Edit Lists", |app| {
            command_button(app, |command| matches!(command, Command::BattleListEditor))
        })?;
        press(&mut client, "Remove list")?;
        reads(&mut client, "Keep at least one battle list")?;

        press(&mut client, "Add list")?;
        let mut wanted = first.clone();
        wanted.push(list("List 1"));
        holds(&mut client, &wanted)?;
        reads(&mut client, "• List 1")?;

        for (label, value) in [
            ("List name", "Hunt"),
            ("Name filter", "dragon"),
            ("Maximum HP %", "all"),
            ("Players (yes/no)", "no"),
            (
                "Order (appearance, newest, nearest, farthest, name, name-desc, low, high, identity)",
                "low",
            ),
            ("Hide NPCs (yes/no)", "yes"),
        ] {
            fill(&mut client, label, value)?;
        }
        press(&mut client, "Save list")?;
        reads(&mut client, REFUSED)?;
        assert_eq!(saved(&client.app), wanted, "a refused value saves nothing");

        fill(&mut client, "Maximum HP %", "60")?;
        press(&mut client, "Save list")?;
        wanted[1] = BattleListPreferences {
            search: "dragon".into(),
            max_health: 60,
            players: false,
            sort: BattleSort::HealthAscending,
            hide_npcs: true,
            ..list("Hunt")
        };
        holds(&mut client, &wanted)?;
        reads(&mut client, "• Hunt")?;

        press(&mut client, "Clear configurations")?;
        wanted[1] = BattleListPreferences {
            sort: BattleSort::Name,
            ..list("List 1")
        };
        holds(&mut client, &wanted)?;

        for name in ["List 2", "List 3"] {
            press(&mut client, "Add list")?;
            wanted.push(list(name));
            holds(&mut client, &wanted)?;
        }
        press(&mut client, "Add list")?;
        reads(&mut client, "At most four battle lists")?;
        assert_eq!(saved(&client.app), wanted);

        while wanted.len() > 1 {
            press(&mut client, "Remove list")?;
            wanted.pop();
            holds(&mut client, &wanted)?;
        }
        assert_eq!(wanted, first);
        Ok(())
    })
}
