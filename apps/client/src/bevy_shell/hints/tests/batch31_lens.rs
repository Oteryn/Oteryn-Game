//! The help lens over parts of the whole client: the text, and no action from its click.
use super::*;
use crate::{
    bevy_shell::click_harness::{Client, SIZES, TestResult, actor, scenario, show_actors},
    combat_input::{CombatCommand, PlayCommand},
    play::{MouseScheme, Outbox, feature_0007_chat::protocol::bevy_chat_fixture},
};
use oteryn_renderer::TileCoord;
use oteryn_session::{ChatRoomSet, EntityKind, EntityRef};

const RAT: EntityRef = EntityRef {
    identity: [2; 16],
    generation: 3,
};
const RAT_TILE: TileCoord = TileCoord { x: 101, y: 100 };
const FREE_TILE: TileCoord = TileCoord { x: 98, y: 101 };

fn meet(owner: &mut HostOwner, outbox: &Outbox) -> TestResult {
    owner.settings.preferences.controls.scheme = MouseScheme::LeftSmart;
    bevy_chat_fixture(outbox, ChatRoomSet::default(), Vec::new());
    let rows = vec![actor(
        EntityKind::Creature,
        RAT,
        "Rat",
        [RAT_TILE.x, RAT_TILE.y],
    )];
    outbox.bevy_hud_fixture(&rows, None);
    outbox.bevy_target_walk_selected();
    show_actors(owner, rows)
}

fn tooltip(app: &mut App) -> Option<String> {
    let world = app.world_mut();
    let shown = world
        .query_filtered::<&Node, With<HintRoot>>()
        .iter(world)
        .any(|node| node.display == Display::Flex);
    world
        .query_filtered::<&Text, With<HintText>>()
        .iter(world)
        .next()
        .map(|text| text.0.clone())
        .filter(|_| shown)
}

/// Whether this text is on the screen outside the hint.
fn line_shown(app: &mut App, line: &str) -> bool {
    let world = app.world_mut();
    world
        .query_filtered::<(&Text, &Node, &ComputedNode, &InheritedVisibility), Without<HintText>>()
        .iter(world)
        .any(|(text, node, computed, visible)| {
            text.0 == line
                && node.display != Display::None
                && computed.size().min_element() > 0.
                && visible.get()
        })
}

/// The commands of a click on the map, the minimap or the battle list.
fn acted(client: &mut Client) -> Vec<String> {
    let mut found = Vec::new();
    for _ in 0..30 {
        client.app.update();
        while let Ok(command) = client.commands.try_recv() {
            if matches!(
                command,
                PlayCommand::Combat(_)
                    | PlayCommand::Battle(_)
                    | PlayCommand::BarCast(..)
                    | PlayCommand::StopAttacking(_)
                    | PlayCommand::TargetWalk(_)
                    | PlayCommand::WorldContext(_)
            ) {
                found.push(format!("{command:?}"));
            }
        }
    }
    found
}

enum Part {
    Tile(TileCoord),
    Region(fn(&World) -> Entity),
}

/// The part of the window and the beginning of its help.
const PARTS: [(Part, &str); 5] = [
    (Part::Tile(RAT_TILE), "A creature or player:"),
    (Part::Tile(FREE_TILE), "Game window:"),
    (
        Part::Region(|world| world.resource::<GameRegions>().minimap),
        "Minimap:",
    ),
    (
        Part::Region(|world| world.resource::<crate::bevy_shell::game_ui::StatusBar>().0),
        "Status panel:",
    ),
    (
        Part::Region(|world| world.resource::<GameRegions>().battle),
        "Combat panel:",
    ),
];

#[test]
fn the_lens_explains_five_parts_and_its_click_neither_attacks_nor_walks() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[1], meet)?;
        for (part, help) in PARTS {
            let point = match part {
                Part::Tile(tile) => client.tile_pixel(tile)?,
                Part::Region(region) => {
                    let (_, place) = client.shown(help, |app| Some(region(app.world())))?;
                    place.center().round()
                }
            };
            client.drain();
            client.press_chord("CTRL+ALT+SHIFT+G")?;
            client.app.update();
            assert!(
                client.link()?.lens_active(),
                "{help} the lens key did nothing"
            );
            client.point_at(point)?;
            client.wait(help, |app| {
                tooltip(app).is_some_and(|text| text.starts_with(help))
            })?;
            client.player_click_at(point)?;
            assert_eq!(acted(&mut client), Vec::<String>::new(), "{help}");
            assert!(!client.link()?.lens_active(), "{help} the lens stays on");
            let feedback = client.link()?.chat_panel().feedback.unwrap_or_default();
            assert!(feedback.starts_with(help), "{help} missing in {feedback:?}");
            assert!(
                line_shown(&mut client.app, &feedback),
                "{feedback:?} is not above the input"
            );
        }

        // The same click without the lens is an attack.
        let point = client.tile_pixel(RAT_TILE)?;
        client.drain();
        client.click_world(point)?;
        client.command("attack", |command| {
            matches!(command, PlayCommand::Combat(CombatCommand::Attack(target)) if target == RAT)
                .then_some(())
        })
    })
}
