//! The quick loot click, chosen with the pointer in the whole client.
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, actor, scenario, show_actors},
        gameplay_dialogs::popup::PopupEntry,
        owner::HostOwner,
    },
    combat_input::PlayCommand,
    play::Outbox,
};
use bevy::prelude::*;
use oteryn_client_runtime::world_interaction::Action;
use oteryn_client_ui::quick_loot::decode_quick_loot_request;
use oteryn_renderer::TileCoord;
use oteryn_session::{EntityDetail, EntityKind, EntityRef, WorldSpatialEntity};
use winit::keyboard::ModifiersState;

const CORPSE: [u8; 16] = [1, 144, 0, 0, 0, 0, 112, 0, 128, 0, 0, 0, 0, 0, 0, 1];
const CORPSE_TILE: TileCoord = TileCoord { x: 102, y: 102 };
/// The dead rat of the pinned appearances.
const DEAD_RAT: u16 = 3994;
/// Capability 98, quick loot.
const QUICK_LOOT: u32 = 98;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Click {
    Right,
    ShiftRight,
    Left,
}

/// What the client did with the click.
#[derive(Debug, PartialEq)]
enum Did {
    Loot([u8; 16]),
    Look,
    Walk,
    /// The corpse is the selected item of the map and no command went out.
    Select,
    Menu,
}

fn meet(owner: &mut HostOwner, outbox: &Outbox) -> TestResult {
    let corpse = WorldSpatialEntity {
        detail: EntityDetail::ObjectWithAppearance {
            item_definition_ref: 42,
            quantity: 1,
            item_handle: Some(7.try_into()?),
            appearance_id: DEAD_RAT.try_into()?,
        },
        display_name: None,
        ..actor(
            EntityKind::Corpse,
            EntityRef {
                identity: CORPSE,
                generation: 0,
            },
            "",
            [CORPSE_TILE.x, CORPSE_TILE.y],
        )
    };
    let rows = vec![corpse];
    outbox.bevy_hud_fixture(&rows, None);
    outbox.bevy_target_walk_selected();
    outbox.bevy_world_look_selected();
    outbox.bevy_quick_loot_selected(true);
    show_actors(owner, rows)?;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let play = owner.play.as_mut().ok_or("play")?;
    play.view.prime_icon_assets(root);
    Ok(())
}

/// The client after the player chose the quick loot click of this place in the list. The plain
/// right click loots only in Classic; it is the menu elsewhere, as in OTClient.
fn chosen(choice: usize) -> TestResult<Client> {
    let mut client = Client::new(SIZES[0], |owner, outbox| {
        if choice == 1 {
            owner.settings.preferences.controls.scheme = crate::play::MouseScheme::Classic;
        }
        meet(owner, outbox)
    })?;
    let choice = format!("gameplay.loot_click.{choice}");
    client.open_options(&[
        "options.advanced",
        "options.page.Misc",
        "options.page.Gameplay",
        "gameplay.loot_click",
        &choice,
    ])?;
    client.close_options()?;
    client.drain();
    Ok(client)
}

/// The tile of the selected thing on the map.
fn selected(client: &Client) -> TestResult<Option<TileCoord>> {
    let owner = client.app.world().non_send::<HostOwner>();
    let play = owner.play.as_ref().ok_or("the session ended")?;
    Ok(play.view.scene().target().map(|target| target.tile))
}

/// Clicks the corpse and waits for the first thing that the client does about it.
fn does(client: &mut Client, click: Click) -> TestResult<Did> {
    match click {
        Click::Right => client.right_click_tile(CORPSE_TILE)?,
        Click::ShiftRight => client.right_click_tile_held(CORPSE_TILE, ModifiersState::SHIFT)?,
        Click::Left => {
            let point = client.tile_pixel(CORPSE_TILE)?;
            client.click_world(point)?;
        }
    }
    let mut did = None;
    for frame in 0..200 {
        while let Ok(command) = client.commands.try_recv() {
            let seen = match command {
                PlayCommand::ServerMechanic(command) if command.capability == QUICK_LOOT => {
                    let request = decode_quick_loot_request(&command.payload)
                        .map_err(|error| format!("{error:?}"))?;
                    Some(Did::Loot(request.corpse.ok_or("no corpse in the request")?))
                }
                PlayCommand::WorldContext(command) if command.action == Action::Look => {
                    Some(Did::Look)
                }
                PlayCommand::TargetWalk(_) => Some(Did::Walk),
                _ => None,
            };
            did = did.or(seen);
        }
        let world = client.app.world_mut();
        let mut entries = world.query::<&PopupEntry>();
        if did.is_none() && entries.iter(world).next().is_some() {
            did = Some(Did::Menu);
        }
        // The selection sends nothing, so the other effects get their frames first.
        if did.is_none() && frame >= 20 && selected(client)? == Some(CORPSE_TILE) {
            did = Some(Did::Select);
        }
        if let Some(did) = did {
            return Ok(did);
        }
        client.app.update();
    }
    let selected = selected(client)?;
    Err(format!("the client did nothing about {click:?}; selected tile {selected:?}").into())
}

/// `gameinterface.lua`, `lootControlMode`: Right, SHIFT+Right or Left loots the corpse, and the
/// other two clicks keep what they do without quick loot. OTClient's plain left click walks to
/// the corpse; this client selects a ground item instead, which
/// `live_ground_item_identity_reaches_click_and_is_removed_with_tile` holds.
#[test]
fn each_quick_loot_choice_loots_with_its_own_click_only() -> TestResult {
    scenario(|| {
        for (choice, looting) in [(1, Click::Right), (2, Click::ShiftRight), (3, Click::Left)] {
            for (click, usual) in [
                (Click::Right, Did::Menu),
                (Click::ShiftRight, Did::Look),
                (Click::Left, Did::Select),
            ] {
                let expected = if click == looting {
                    Did::Loot(CORPSE)
                } else {
                    usual
                };
                let mut client = chosen(choice)?;
                let did = does(&mut client, click)
                    .map_err(|error| format!("choice {choice}, {click:?}: {error}"))?;
                assert_eq!(did, expected, "choice {choice}, {click:?}");
            }
        }
        Ok(())
    })
}
