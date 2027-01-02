//! The menu of a right click on the world, driven with a real pointer in the whole client.
use super::{Content, HostOwner, Reply, popup::PopupMenu};
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, scenario},
        owner::{ActivePlay, Phase},
    },
    combat_input::{CombatCommand, PlayCommand},
    play::{MouseScheme, Outbox, PlayView, play_channel},
};
use bevy::prelude::*;
use oteryn_client_runtime::{
    party::{PartyResponse, party},
    vip::vip,
    world_interaction::{Action, Command, Selection, Target, world_object::WorldObjectTarget},
};
use oteryn_client_ui::chat::ChannelTab;
use oteryn_renderer::TileCoord;
use oteryn_session::{
    ActorPosition, EntityDetail, EntityDisplayName, EntityKind, EntityRef, StepDirection,
    VipPresenceBatch, WorldSpatialEntity,
    target_move::{COMMAND_TYPE_TARGET_MOVE_INTENT, TargetMoveIntent, decode_target_move_intent},
    world_map::{MapDefinition, MapItem, MapOrigin, MapTile, MapViewHeader, WorldMapViewSnapshot},
};
use std::num::NonZeroU32;
use tokio::sync::mpsc::UnboundedReceiver;
use winit::keyboard::ModifiersState;

mod batch10_browse_field;

const FLOOR: i16 = 7;
const FRIEND: EntityRef = entity(2);
/// Another player in view: a command must not name this one.
const RIVAL: EntityRef = entity(3);
const FRIEND_TILE: TileCoord = TileCoord { x: 101, y: 100 };
const RIVAL_TILE: TileCoord = TileCoord { x: 99, y: 100 };
const NO_VIPS: &str = r#"{"entries":[],"groups":[],"next_entry":0}"#;

const CONTENT: [u8; 32] = [1; 32];
const BUNDLE: [u8; 32] = [2; 32];
const ITEM_ORDINAL: u8 = 1;
const ITEM_REVISION: u64 = 9;

const fn entity(identity: u8) -> EntityRef {
    EntityRef {
        identity: [identity; 16],
        generation: 3,
    }
}

const fn position(tile: TileCoord) -> ActorPosition {
    ActorPosition {
        x: tile.x,
        y: tile.y,
        floor: FLOOR,
    }
}

fn player(entity: EntityRef, name: &str, tile: TileCoord) -> WorldSpatialEntity {
    WorldSpatialEntity {
        motion: None,
        display_name: EntityDisplayName::new(name).ok(),
        entity,
        kind: EntityKind::Player,
        position: position(tile),
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
    }
}

/// Two players in view, and a server that offers combat, following, looking, parties and VIPs.
fn meet(owner: &mut HostOwner, outbox: &Outbox) -> TestResult {
    let players = vec![
        player(FRIEND, "Friend", FRIEND_TILE),
        player(RIVAL, "Rival", RIVAL_TILE),
    ];
    outbox.bevy_hud_fixture(&players, None);
    outbox.bevy_target_walk_selected();
    outbox.bevy_world_look_selected();
    outbox.bevy_party_selected(true, true, "Self");
    let play = owner.play.as_mut().ok_or("play")?;
    play.view = play.view.clone().with_entities(players)?;
    // The player is in no party: the server's answer to the first party query.
    play.link.open_party();
    let no_party = party::encode_party_result(&party::PartyResult {
        disposition: party::PartyDisposition::Ok,
        shared_xp_enabled: false,
        members: Vec::new(),
        invitations: Vec::new(),
    })
    .map_err(|_| "party view")?;
    outbox.bevy_party_response(&PartyResponse {
        status: oteryn_session::CommandStatus::Accepted,
        operation: no_party.clone(),
        view: Some(no_party),
    });
    play.link.party_close();
    Ok(())
}

/// Puts an item under the player's feet: a rug-like map object on the friend's tile.
fn furnish(view: &mut PlayView, revision: u64) -> TestResult {
    let item = |definition, ordinal, object_revision| MapItem {
        definition,
        count: 1,
        sub_type: 0,
        origin: MapOrigin::BaseOrdinal {
            ordinal,
            object_revision,
        },
        appearance_id: 0,
    };
    let object = NonZeroU32::new(42).ok_or("object")?;
    view.set_live_map(&WorldMapViewSnapshot {
        header: MapViewHeader {
            content_generation: CONTENT,
            bundle_digest: BUNDLE,
            reset_epoch: 5,
            origin: position(TileCoord::new(100, 100)),
            first_visible_floor: FLOOR,
        },
        tiles: vec![MapTile {
            position: position(FRIEND_TILE),
            items: vec![
                item(MapDefinition::Terrain(NonZeroU32::MIN), 0, 0),
                item(MapDefinition::Item(object), ITEM_ORDINAL, revision),
            ],
            more: false,
            ground_speed: 150,
        }],
    })?;
    Ok(())
}

/// Classic controls, where Ctrl and a click open the menu, over a player who stands on an item.
fn meet_on_an_item(owner: &mut HostOwner, outbox: &Outbox) -> TestResult {
    meet(owner, outbox)?;
    owner.settings.preferences.controls.scheme = MouseScheme::Classic;
    furnish(&mut owner.play.as_mut().ok_or("play")?.view, ITEM_REVISION)
}

/// The same meeting without a window; the commands sent so far are forgotten.
fn headless() -> TestResult<(HostOwner, UnboundedReceiver<PlayCommand>, Outbox)> {
    let mut owner = HostOwner::new(None)?;
    let (link, mut commands, outbox) = play_channel();
    owner.play = Some(ActivePlay {
        view: PlayView::new(TileCoord::new(100, 100), FLOOR, &[])?,
        link,
    });
    owner.phase = Phase::Playing;
    meet_on_an_item(&mut owner, &outbox)?;
    while commands.try_recv().is_ok() {}
    Ok((owner, commands, outbox))
}

/// The command that names the item below the friend.
fn on_the_item(action: Action) -> TestResult<Command> {
    let mut placement = BUNDLE.to_vec();
    placement.extend_from_slice(&u32::try_from(FRIEND_TILE.x)?.to_be_bytes());
    placement.extend_from_slice(&u16::try_from(FRIEND_TILE.y)?.to_be_bytes());
    placement.push(u8::try_from(FLOOR)?);
    placement.push(ITEM_ORDINAL);
    Ok(Command {
        target: Target::Object(WorldObjectTarget {
            placement,
            expected_revision: ITEM_REVISION,
        }),
        action,
        selection: Some(Selection {
            position: position(FRIEND_TILE),
            binding: Some((CONTENT, BUNDLE, 5)),
        }),
    })
}

/// The menu entry with this caption.
fn entry(app: &mut App, caption: &str) -> Option<Entity> {
    let mut entries = app
        .world_mut()
        .query_filtered::<(Entity, &Children), With<Reply>>();
    let world = app.world();
    entries
        .iter(world)
        .find(|(_, children)| {
            children.iter().any(|child| {
                world
                    .get::<Text>(child)
                    .is_some_and(|text| text.0 == caption)
            })
        })
        .map(|(entity, _)| entity)
}

/// Opens the menu over the friend, clicks the entry and waits until the menu is gone.
fn choose(client: &mut Client, held: ModifiersState, caption: &str) -> TestResult {
    client.drain();
    client.right_click_tile_held(FRIEND_TILE, held)?;
    client.click(caption, |app| entry(app, caption))?;
    client.wait("the menu closed", |app| {
        let world = app.world_mut();
        world
            .query_filtered::<(), With<PopupMenu>>()
            .iter(world)
            .next()
            .is_none()
    })
}

/// The creature that the next follow command names.
fn followed(client: &mut Client) -> TestResult<EntityRef> {
    client.command("follow", |command| match command {
        PlayCommand::ServerMechanic(command)
            if command.command_type == COMMAND_TYPE_TARGET_MOVE_INTENT =>
        {
            match decode_target_move_intent(&command.payload) {
                Ok(TargetMoveIntent::Follow(target)) => Some(target),
                _ => None,
            }
        }
        _ => None,
    })
}

fn attacked(client: &mut Client) -> TestResult<EntityRef> {
    client.command("attack", |command| match command {
        PlayCommand::Combat(CombatCommand::Attack(target)) => Some(target),
        _ => None,
    })
}

fn invited(client: &mut Client) -> TestResult<EntityRef> {
    let outbox = client.outbox.clone();
    client.command("party invitation", |command| {
        let command = outbox.fixture_party_command(command)?;
        match party::decode_party_intent(&command.payload) {
            Ok(party::PartyIntent::Invite(target)) => Some(target),
            _ => None,
        }
    })
}

fn world_command(client: &mut Client) -> TestResult<Command> {
    client.command("world", |command| match command {
        PlayCommand::WorldContext(command) => Some(command),
        _ => None,
    })
}

#[test]
fn control_right_click_entries_name_the_player_who_stands_on_the_item() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, meet_on_an_item)?;
            choose(&mut client, ModifiersState::CONTROL, "Attack")?;
            assert_eq!(attacked(&mut client)?, FRIEND);
            choose(&mut client, ModifiersState::CONTROL, "Follow")?;
            assert_eq!(followed(&mut client)?, FRIEND);
            choose(&mut client, ModifiersState::CONTROL, "Invite to Party")?;
            assert_eq!(invited(&mut client)?, FRIEND);
            choose(&mut client, ModifiersState::CONTROL, "Look")?;
            let look = world_command(&mut client)?;
            assert_eq!(look.action, Action::Look);
            assert_eq!(look.target, Target::Creature(FRIEND));
            assert_eq!(
                look.selection.map(|selection| selection.position),
                Some(position(FRIEND_TILE))
            );
        }
        Ok(())
    })
}

/// The reference offers Look on the player and Use on the item below in one menu: a click passes
/// `lookThing`, `useThing` and `creatureThing` apart (`gameinterface.lua`, `createThingMenu`).
#[test]
fn control_right_click_on_a_player_still_offers_to_use_the_item_below() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], meet_on_an_item)?;
        choose(&mut client, ModifiersState::CONTROL, "Use")?;
        assert_eq!(world_command(&mut client)?, on_the_item(Action::Use)?);
        Ok(())
    })
}

/// The creature and the item below it are checked apart when an entry is chosen.
#[test]
fn a_menu_over_a_player_on_an_item_checks_the_target_of_the_chosen_entry() -> TestResult {
    scenario(|| {
        for item_changed in [true, false] {
            let (mut owner, mut commands, _outbox) = headless()?;
            let play = owner.play.as_mut().ok_or("play")?;
            let menu = play
                .view
                .world_context(FRIEND_TILE, &play.link)
                .ok_or("menu")?;
            assert_eq!(menu.target, Target::Creature(FRIEND));
            let (stale, valid): (&[Action], _) = if item_changed {
                furnish(&mut play.view, ITEM_REVISION + 1)?;
                (&[Action::Use, Action::Open], Action::Look)
            } else {
                play.view = play.view.clone().with_entities(Vec::new())?;
                (&[Action::Look], Action::Open)
            };
            for action in stale {
                assert!(
                    !play.view.world_context_choose(&play.link, &menu, *action),
                    "{action:?}"
                );
                assert_eq!(
                    play.link.world_context_feedback().as_deref(),
                    Some("Target changed")
                );
                assert!(commands.try_recv().is_err());
            }
            assert!(play.view.world_context_choose(&play.link, &menu, valid));
            let PlayCommand::WorldContext(command) = commands.try_recv()? else {
                return Err("no world command".into());
            };
            if item_changed {
                assert_eq!(command.action, Action::Look);
                assert_eq!(command.target, Target::Creature(FRIEND));
            } else {
                assert_eq!(command, on_the_item(Action::Open)?);
            }
        }
        Ok(())
    })
}

/// The reference's battle list passes no `useThing` to `createThingMenu`.
#[test]
fn a_battle_row_menu_offers_nothing_for_the_item_below() -> TestResult {
    scenario(|| {
        let (mut owner, _commands, _outbox) = headless()?;
        owner.request_creature_context(FRIEND);
        let request = owner.dialogs.pending.as_ref().ok_or("row menu")?;
        let Content::Context {
            menu: Some(menu), ..
        } = &request.content
        else {
            return Err("no context menu".into());
        };
        let actions: Vec<Action> = menu.entries.iter().map(|(_, action)| *action).collect();
        assert_eq!(actions, [Action::Look]);
        Ok(())
    })
}

#[test]
fn each_social_entry_of_a_right_clicked_player_acts_on_that_player() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, meet)?;
            let plain = ModifiersState::empty();
            choose(&mut client, plain, "Attack")?;
            assert_eq!(attacked(&mut client)?, FRIEND);
            choose(&mut client, plain, "Follow")?;
            assert_eq!(followed(&mut client)?, FRIEND);
            choose(&mut client, plain, "Invite to Party")?;
            assert_eq!(invited(&mut client)?, FRIEND);

            // The server's answer to the list's first read: no request is in flight.
            client
                .outbox
                .bevy_vip_fixture(NO_VIPS, 7, VipPresenceBatch::default());
            choose(&mut client, plain, "Add to VIP list")?;
            let added = client.command("VIP", |command| match command {
                PlayCommand::Vip(command) => vip::decode_request(command.kind, &command.payload)
                    .ok()
                    .filter(|request| request.operation == vip::Operation::Add),
                _ => None,
            })?;
            assert_eq!(added.text, "Friend");

            // A conversation and the ignore list are kept by the client itself.
            choose(&mut client, plain, "Message to Friend")?;
            assert_eq!(
                client.link()?.chat_panel().console.current,
                Some(ChannelTab::Conversation("Friend".into()))
            );
            assert!(
                client
                    .link()?
                    .chat_panel()
                    .console
                    .communication
                    .ignored
                    .is_empty()
            );
            choose(&mut client, plain, "Ignore Friend")?;
            let ignored = client.link()?.chat_panel().console.communication.ignored;
            assert_eq!(ignored.iter().collect::<Vec<_>>(), ["Friend"]);
        }
        Ok(())
    })
}

/// The top left corners of the plain green bars that frame a followed creature.
fn green_bars(app: &App) -> Vec<([f32; 2], [f32; 2])> {
    let owner = app.world().non_send::<HostOwner>();
    let Some(play) = &owner.play else {
        return Vec::new();
    };
    let scene = play.view.scene();
    let side = scene.view().tile_px() as f32;
    let atlas = scene.atlas();
    let green = |uv: [f32; 4]| {
        let x = (uv[0] * atlas.width() as f32) as usize;
        let y = (uv[1] * atlas.height() as f32) as usize;
        let at = (y * atlas.width() as usize + x) * 4;
        atlas
            .rgba()
            .get(at..at + 4)
            .is_some_and(|rgba| rgba == [0, 0xFF, 0, 0xFF])
    };
    scene
        .sprites()
        .instances()
        .iter()
        .filter(|quad| {
            [[side, side / 16.], [side / 16., side]].contains(&quad.size) && green(quad.uv)
        })
        .map(|quad| (quad.position, quad.size))
        .collect()
}

/// `uicreaturebutton.lua`: the static square of a followed creature is `#00FF00`.
#[test]
fn follow_from_the_menu_is_sent_and_the_answer_frames_that_player_green() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |owner, outbox| {
                meet(owner, outbox)?;
                let mut preferences = owner.settings.preferences.clone();
                preferences.game_window.combat_frames = true;
                let play = owner.play.as_mut().ok_or("play")?;
                play.view.set_preferences(preferences.clone())?;
                owner.settings.preferences = preferences;
                Ok(())
            })?;
            assert!(green_bars(&client.app).is_empty(), "nobody is followed");
            choose(&mut client, ModifiersState::empty(), "Follow")?;
            let target = followed(&mut client)?;
            assert_eq!(target, FRIEND);

            client.outbox.bevy_follow_target(target);
            client.wait("the green frame", |app| !green_bars(app).is_empty())?;
            let (corner, side) = {
                let owner = client.app.world().non_send::<HostOwner>();
                let view = owner.play.as_ref().ok_or("play")?.view.scene().view();
                (view.tile_to_screen(FRIEND_TILE), view.tile_px() as f32)
            };
            let [x, y] = corner;
            // The frame is two pixels of the artwork wide.
            let edge = side / 16.;
            assert_eq!(
                green_bars(&client.app),
                [
                    ([x, y], [side, edge]),
                    ([x, y + side - edge], [side, edge]),
                    ([x, y], [edge, side]),
                    ([x + side - edge, y], [edge, side]),
                ]
            );
        }
        Ok(())
    })
}
