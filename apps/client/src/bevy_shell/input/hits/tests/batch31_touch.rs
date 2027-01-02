//! Taps on the touch bar and the map of the whole client, beside the same action by mouse.
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, actor, scenario, show_actors},
        game_ui::viewport::WorldViewport,
        owner::HostOwner,
    },
    combat_input::{CombatCommand, PlayCommand},
    play::{MouseScheme, Outbox},
};
use bevy::prelude::*;
use oteryn_client_runtime::world_interaction::{Action, Target};
use oteryn_renderer::TileCoord;
use oteryn_session::{
    EntityDetail, EntityKind, EntityRef, WorldSpatialEntity,
    target_move::{
        CAPABILITY_TARGET_MOVE_V1, COMMAND_TYPE_TARGET_MOVE_INTENT, TargetMoveIntent,
        encode_target_move_intent,
    },
};
use std::num::NonZeroU64;

const MONSTER: EntityRef = EntityRef {
    identity: [2; 16],
    generation: 3,
};
const MONSTER_TILE: TileCoord = TileCoord { x: 101, y: 100 };
const CORPSE_TILE: TileCoord = TileCoord { x: 100, y: 101 };
/// The dead rat of the pinned appearances.
const DEAD_RAT: u16 = 3994;

/// What a click or a tap may ask of the game server.
#[derive(Debug, PartialEq)]
enum Asked {
    Attack(EntityRef),
    World(Action, Target),
    Follow(Vec<u8>),
    Other(String),
}

fn corpse_handle() -> TestResult<NonZeroU64> {
    Ok(7.try_into()?)
}

fn meet(owner: &mut HostOwner, outbox: &Outbox, scheme: MouseScheme) -> TestResult {
    owner.settings.preferences.controls.scheme = scheme;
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
    let monster = actor(
        EntityKind::Creature,
        MONSTER,
        "Rat",
        [MONSTER_TILE.x, MONSTER_TILE.y],
    );
    let rows = vec![corpse, monster];
    outbox.bevy_hud_fixture(&rows, None);
    outbox.bevy_target_walk_selected();
    outbox.bevy_world_look_selected();
    show_actors(owner, rows)?;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    owner
        .play
        .as_mut()
        .ok_or("play")?
        .view
        .prime_icon_assets(root);
    Ok(())
}

fn client(size: [u32; 2], scheme: MouseScheme) -> TestResult<Client> {
    let mut client = Client::new(size, |owner, outbox| meet(owner, outbox, scheme))?;
    client.drain();
    Ok(client)
}

/// The world commands of the first answer and of the frames after it.
fn asked(client: &mut Client) -> Vec<Asked> {
    let mut found = Vec::new();
    for _ in 0..30 {
        client.app.update();
        while let Ok(command) = client.commands.try_recv() {
            found.push(match command {
                PlayCommand::Combat(CombatCommand::Attack(target)) => Asked::Attack(target),
                PlayCommand::WorldContext(command) => Asked::World(command.action, command.target),
                PlayCommand::ServerMechanic(command)
                    if command.capability == CAPABILITY_TARGET_MOVE_V1
                        && command.command_type == COMMAND_TYPE_TARGET_MOVE_INTENT =>
                {
                    Asked::Follow(command.payload)
                }
                command @ (PlayCommand::Combat(_)
                | PlayCommand::TargetWalk(_)
                | PlayCommand::StopAttacking(_)) => Asked::Other(format!("{command:?}")),
                _ => continue,
            });
        }
    }
    found
}

/// The middle of one of the four mode buttons that the scene draws in its lower right corner.
fn mode_button(client: &Client, index: u8) -> TestResult<Vec2> {
    let world = client.app.world();
    let viewport = *world.resource::<WorldViewport>();
    let owner = world.non_send::<HostOwner>();
    let play = owner.play.as_ref().ok_or("the session ended")?;
    let (width, height) = play.view.scene().view().viewport_px();
    let size = UVec2::new(width, height);
    let extent = size.as_vec2();
    let scale = (extent.x / 480.).min(extent.y / 352.);
    let local = Vec2::new(
        extent.x + (f32::from(index) * 70. + 34. - 288.) * scale,
        extent.y - 32. * scale,
    );
    Ok(viewport.origin.as_vec2() + viewport.scene_offset(size) + local)
}

/// The mode that is chosen before the tap; none is an ordinary tap.
const TAPS: [(Option<u8>, TileCoord); 5] = [
    (None, MONSTER_TILE),
    (Some(0), MONSTER_TILE),
    (Some(1), MONSTER_TILE),
    (Some(2), MONSTER_TILE),
    (Some(3), CORPSE_TILE),
];

/// The same action by mouse: a click, or the entry of the menu under the right button.
fn by_mouse(size: [u32; 2], mode: Option<u8>, tile: TileCoord) -> TestResult<Vec<Asked>> {
    let entry = match mode {
        Some(1) => "Look",
        // The menu calls the use of a corpse Open, as OTClient's `createThingMenu`.
        Some(3) => "Open",
        _ => {
            let mut client = client(size, MouseScheme::LeftSmart)?;
            let point = client.tile_pixel(tile)?;
            client.click_world(point)?;
            return Ok(asked(&mut client));
        }
    };
    let mut client = client(size, MouseScheme::Regular)?;
    client.right_click_tile(tile)?;
    client.choose(entry)?;
    Ok(asked(&mut client))
}

/// Taps in these modes, each with a client of its own.
fn taps(size: [u32; 2], modes: std::ops::Range<usize>) -> TestResult {
    scenario(move || {
        for (mode, tile) in TAPS.into_iter().take(modes.end).skip(modes.start) {
            let expected = match mode {
                None | Some(0) => Asked::Attack(MONSTER),
                Some(1) => Asked::World(Action::Look, Target::Creature(MONSTER)),
                Some(2) => Asked::Follow(
                    encode_target_move_intent(TargetMoveIntent::Follow(MONSTER))
                        .map_err(|error| format!("{error:?}"))?,
                ),
                _ => Asked::World(Action::Use, Target::Item(corpse_handle()?)),
            };
            let mut client = client(size, MouseScheme::LeftSmart)?;
            let point = client.tile_pixel(tile)?;
            if let Some(index) = mode {
                let button = mode_button(&client, index)?;
                client.tap(1, button)?;
                let early = asked(&mut client);
                assert!(early.is_empty(), "the button of mode {index}: {early:?}");
            }
            client.tap(2, point)?;
            let tapped = [expected];
            assert_eq!(
                asked(&mut client),
                tapped,
                "{size:?}: a tap in mode {mode:?}"
            );
            // The mouse has no button of its own for the follow mode; its key is Ctrl+F.
            if mode != Some(2) {
                // Open and Use of an item are the same message to the server.
                let clicked = match mode {
                    Some(3) => [Asked::World(Action::Open, Target::Item(corpse_handle()?))],
                    _ => tapped,
                };
                assert_eq!(
                    by_mouse(size, mode, tile)?,
                    clicked,
                    "mode {mode:?} by mouse"
                );
            }
        }
        Ok(())
    })
}

#[test]
fn an_ordinary_tap_and_an_attack_send_what_the_mouse_sends_in_a_small_window() -> TestResult {
    taps(SIZES[0], 0..2)
}

#[test]
fn a_tap_to_look_follow_or_use_sends_what_the_mouse_sends_in_a_small_window() -> TestResult {
    taps(SIZES[0], 2..TAPS.len())
}

#[test]
fn an_ordinary_tap_and_an_attack_send_what_the_mouse_sends_in_a_large_window() -> TestResult {
    taps(SIZES[1], 0..2)
}

#[test]
fn a_tap_to_look_follow_or_use_sends_what_the_mouse_sends_in_a_large_window() -> TestResult {
    taps(SIZES[1], 2..TAPS.len())
}
