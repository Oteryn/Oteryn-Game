//! The mouse schemes, chosen with the pointer in the whole client.
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, actor, scenario, show_actors},
        owner::HostOwner,
    },
    combat_input::{CombatCommand, PlayCommand},
    play::{MouseScheme, Outbox},
};
use oteryn_client_runtime::world_interaction::{Action, Target};
use oteryn_renderer::TileCoord;
use oteryn_session::{EntityDetail, EntityKind, EntityRef, WorldSpatialEntity};
use std::num::NonZeroU64;

const MONSTER: EntityRef = EntityRef {
    identity: [2; 16],
    generation: 3,
};
const MONSTER_TILE: TileCoord = TileCoord { x: 101, y: 100 };
const CORPSE_TILE: TileCoord = TileCoord { x: 100, y: 101 };
/// The dead rat of the pinned appearances: a container that lies on the ground.
const DEAD_RAT: u16 = 3994;

#[derive(Debug, PartialEq)]
enum Sent {
    Attack(EntityRef),
    World(Action, Target),
}

fn corpse_handle() -> TestResult<NonZeroU64> {
    Ok(7.try_into()?)
}

fn meet(owner: &mut HostOwner, outbox: &Outbox) -> TestResult {
    let monster = actor(
        EntityKind::Creature,
        MONSTER,
        "Rat",
        [MONSTER_TILE.x, MONSTER_TILE.y],
    );
    let corpse = WorldSpatialEntity {
        detail: EntityDetail::ObjectWithAppearance {
            item_definition_ref: 42,
            quantity: 1,
            item_handle: Some(corpse_handle()?),
            appearance_id: DEAD_RAT.try_into()?,
        },
        display_name: None,
        ..actor(
            EntityKind::Corpse,
            EntityRef {
                identity: [5; 16],
                generation: 0,
            },
            "",
            [CORPSE_TILE.x, CORPSE_TILE.y],
        )
    };
    let rows = vec![corpse, monster];
    outbox.bevy_hud_fixture(&rows, None);
    outbox.bevy_target_walk_selected();
    outbox.bevy_world_look_selected();
    show_actors(owner, rows)?;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let play = owner.play.as_mut().ok_or("play")?;
    play.view.prime_icon_assets(root);
    Ok(())
}

/// The client after the player changed one scheme for another in the Options window.
fn chosen(from: MouseScheme, to: usize) -> TestResult<Client> {
    let mut client = Client::new(SIZES[0], |owner, outbox| {
        owner.settings.preferences.controls.scheme = from;
        meet(owner, outbox)
    })?;
    let choice = format!("controls.scheme.{to}");
    client.open_options(&["controls.scheme", &choice])?;
    client.close_options()?;
    client.drain();
    Ok(client)
}

fn sent(client: &mut Client) -> TestResult<Sent> {
    client.command("click", |command| match command {
        PlayCommand::Combat(CombatCommand::Attack(target)) => Some(Sent::Attack(target)),
        PlayCommand::WorldContext(command) => Some(Sent::World(command.action, command.target)),
        _ => None,
    })
}

/// `gameinterface.lua`, `processMouseAction`: the classic right button and the smart left button
/// attack a monster and open a container; the plain right button opens the menu for both.
#[test]
fn each_mouse_scheme_of_the_options_acts_on_a_monster_and_a_corpse() -> TestResult {
    scenario(|| {
        let opened = Sent::World(Action::Open, Target::Item(corpse_handle()?));
        for (tile, expected, entry) in [
            (MONSTER_TILE, Sent::Attack(MONSTER), "Attack"),
            (CORPSE_TILE, opened, "Open"),
        ] {
            let mut client = chosen(MouseScheme::Regular, 1)?;
            client.right_click_tile(tile)?;
            assert_eq!(sent(&mut client)?, expected, "classic");

            let mut client = chosen(MouseScheme::Regular, 2)?;
            let point = client.tile_pixel(tile)?;
            client.click_world(point)?;
            assert_eq!(sent(&mut client)?, expected, "smart left");

            let mut client = chosen(MouseScheme::Classic, 0)?;
            client.right_click_tile(tile)?;
            client.choose(entry)?;
            assert_eq!(sent(&mut client)?, expected, "the menu");
        }
        Ok(())
    })
}
