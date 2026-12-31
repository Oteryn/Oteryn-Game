//! The map menu against the reference's `createThingMenu` (`gameinterface.lua`), driven with a
//! real pointer in the whole client.
use super::HostOwner;
use crate::{
    bevy_shell::click_harness::{Client, SIZES, TestResult, actor, scenario, show_actors},
    combat_input::{CombatCommand, PlayCommand},
    play::{MouseScheme, Outbox},
};
use oteryn_client_runtime::{
    party::{PartyResponse, party},
    world_interaction::{Action, Target},
};
use oteryn_renderer::TileCoord;
use oteryn_session::{
    EntityDetail, EntityKind, EntityRef, VipPresenceBatch, WorldSpatialEntity,
    quick_loot::{
        QuickLootFilterMode, QuickLootFilterSnapshot, decode_quick_loot_request,
        encode_quick_loot_filter_snapshot,
    },
};

const FRIEND: EntityRef = entity(2);
const FRIEND_TILE: TileCoord = TileCoord { x: 101, y: 100 };
const MOVED_TILE: TileCoord = TileCoord { x: 102, y: 101 };
const ITEM_TILE: TileCoord = TileCoord { x: 99, y: 100 };
/// Appearances of the pinned client: a sword and a rope are used on something, a backpack and a
/// rat's corpse open, a magical watch is only used.
const SWORD: u16 = 3264;
const BACKPACK: u16 = 2854;
const CORPSE: u16 = 3994;
const WATCH: u16 = 112;

const fn entity(identity: u8) -> EntityRef {
    EntityRef {
        identity: [identity; 16],
        generation: 3,
    }
}

fn thing(kind: EntityKind, look: u16) -> TestResult<WorldSpatialEntity> {
    Ok(WorldSpatialEntity {
        display_name: None,
        detail: EntityDetail::ObjectWithAppearance {
            item_definition_ref: 42,
            quantity: 1,
            item_handle: Some(9.try_into()?),
            appearance_id: look.try_into()?,
        },
        ..actor(kind, entity(9), "", [ITEM_TILE.x, ITEM_TILE.y])
    })
}

fn friend(kind: EntityKind, tile: TileCoord) -> WorldSpatialEntity {
    actor(kind, FRIEND, "Friend", [tile.x, tile.y])
}

fn show(owner: &mut HostOwner, outbox: &Outbox, rows: Vec<WorldSpatialEntity>) -> TestResult {
    outbox.battle_publish(None, Some(7), &rows);
    show_actors(owner, rows)?;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let play = owner.play.as_mut().ok_or("play")?;
    play.view.prime_icon_assets(root);
    Ok(())
}

/// A client whose player sees `rows`, with looking, use with and following admitted.
fn client(
    size: [u32; 2],
    rows: Vec<WorldSpatialEntity>,
    more: impl FnOnce(&mut HostOwner, &Outbox) -> TestResult,
) -> TestResult<Client> {
    let mut client = Client::new(size, |owner, outbox| {
        outbox.bevy_hud_fixture(&rows, None);
        outbox.bevy_target_walk_selected();
        outbox.bevy_world_look_selected();
        outbox.bevy_use_with_selected();
        show(owner, outbox, rows)?;
        more(owner, outbox)
    })?;
    client.drain();
    Ok(client)
}

fn captions(client: &mut Client) -> Vec<String> {
    client
        .menu_rows()
        .into_iter()
        .filter(|row| row != "-")
        .collect()
}

fn has(client: &mut Client, caption: &str) -> bool {
    captions(client).iter().any(|row| row == caption)
}

fn world(client: &mut Client) -> TestResult<(Action, Target)> {
    client.command("world", |command| match command {
        PlayCommand::WorldContext(command) => Some((command.action, command.target)),
        _ => None,
    })
}

#[test]
fn a_creature_that_walked_while_its_menu_was_open_is_attacked_and_looked_at() -> TestResult {
    scenario(|| {
        for size in SIZES {
            for caption in ["Attack", "Look"] {
                let rows = vec![friend(EntityKind::Creature, FRIEND_TILE)];
                let mut client = client(size, rows, |_, _| Ok(()))?;
                client.right_click_tile(FRIEND_TILE)?;
                let walked = vec![friend(EntityKind::Creature, MOVED_TILE)];
                let outbox = client.outbox.clone();
                show(
                    &mut client.app.world_mut().non_send_mut::<HostOwner>(),
                    &outbox,
                    walked,
                )?;
                client.choose(caption)?;
                if caption == "Attack" {
                    let target = client.command("attack", |command| match command {
                        PlayCommand::Combat(CombatCommand::Attack(target)) => Some(target),
                        _ => None,
                    })?;
                    assert_eq!(target, FRIEND);
                } else {
                    assert_eq!(
                        world(&mut client)?,
                        (Action::Look, Target::Creature(FRIEND))
                    );
                }
            }
        }
        Ok(())
    })
}

#[test]
fn an_item_on_the_map_offers_exactly_one_use_entry() -> TestResult {
    scenario(|| {
        for (kind, look, expected) in [
            (EntityKind::GroundItem, SWORD, "Use with ..."),
            (EntityKind::GroundItem, BACKPACK, "Open"),
            (EntityKind::Corpse, CORPSE, "Open"),
            (EntityKind::GroundItem, WATCH, "Use"),
        ] {
            let mut client = client(SIZES[0], vec![thing(kind, look)?], |_, _| Ok(()))?;
            client.right_click_tile(ITEM_TILE)?;
            let offered: Vec<_> = captions(&mut client)
                .into_iter()
                .filter(|row| row.starts_with("Use") || row.starts_with("Open"))
                .collect();
            assert_eq!(offered, [expected], "{look}");
        }
        Ok(())
    })
}

fn loot(outbox: &Outbox, accepted: &[u32]) -> TestResult {
    outbox.bevy_quick_loot_selected(true);
    let snapshot = encode_quick_loot_filter_snapshot(&QuickLootFilterSnapshot {
        active_mode: QuickLootFilterMode::Accept,
        skipped_definition_refs: Default::default(),
        accepted_definition_refs: accepted.iter().copied().collect(),
    })
    .map_err(|error| format!("{error:?}"))?;
    outbox.bevy_quick_loot_filter_snapshot(&snapshot)?;
    Ok(())
}

#[test]
fn an_item_on_the_ground_reaches_inspect_cyclopedia_and_the_loot_list() -> TestResult {
    scenario(|| {
        for (accepted, listed) in [
            (vec![], "Add to Loot List"),
            (vec![42], "Remove from Loot List"),
        ] {
            let mut client = client(
                SIZES[0],
                vec![thing(EntityKind::GroundItem, BACKPACK)?],
                |owner, outbox| {
                    loot(outbox, &accepted)?;
                    let play = owner.play.as_ref().ok_or("play")?;
                    play.link.bevy_item_details_selected(true);
                    Ok(())
                },
            )?;
            client.right_click_tile(ITEM_TILE)?;
            let rows = client.menu_rows();
            assert_eq!(
                rows.iter().take(4).collect::<Vec<_>>(),
                ["Look", "Inspect", "Cyclopedia", "Open"]
            );
            assert!(
                rows.ends_with(&["-".into(), "Manage Loot Containers".into(), listed.into()]),
                "{rows:?}"
            );
            if accepted.is_empty() {
                client.choose("Manage Loot Containers")?;
                assert!(client.link()?.quick_loot_panel().open);
                continue;
            }
            client.choose("Inspect")?;
            let command = client.command("inspection", |command| match command {
                PlayCommand::ServerMechanic(command) if command.capability == 132 => Some(command),
                _ => None,
            })?;
            assert_eq!(command.command_type, 153);
            assert!(client.link()?.inspection_panel().open);
        }
        Ok(())
    })
}

#[test]
fn a_corpse_offers_loot_corpse_and_names_that_corpse() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let corpse = thing(EntityKind::Corpse, CORPSE)?;
            let mut client = client(size, vec![corpse], |_, outbox| {
                outbox.bevy_quick_loot_selected(true);
                Ok(())
            })?;
            client.right_click_tile(ITEM_TILE)?;
            client.choose("Loot corpse")?;
            let command = client.command("quick loot", |command| match command {
                PlayCommand::ServerMechanic(command) if command.capability == 98 => Some(command),
                _ => None,
            })?;
            let request = decode_quick_loot_request(&command.payload)
                .map_err(|error| format!("{error:?}"))?;
            assert_eq!(request.corpse, Some([9; 16]));
        }
        Ok(())
    })
}

#[test]
fn a_player_on_the_vip_and_ignore_lists_is_not_added_twice() -> TestResult {
    scenario(|| {
        let rows = vec![friend(EntityKind::Player, FRIEND_TILE)];
        let mut client = client(SIZES[0], rows, |_, outbox| {
            outbox.bevy_vip_fixture(
                r#"{"entries":[],"groups":[],"next_entry":0}"#,
                7,
                VipPresenceBatch::default(),
            );
            Ok(())
        })?;
        client.right_click_tile(FRIEND_TILE)?;
        assert!(has(&mut client, "Add to VIP list"));
        client.choose("Ignore Friend")?;
        client.outbox.bevy_vip_fixture(
            r#"{"entries":[{"entry":73,"name":"Friend","description":"","icon":2,"notify":true,"groups":[]}],"groups":[],"next_entry":0}"#,
            8,
            VipPresenceBatch::default(),
        );
        client.right_click_tile(FRIEND_TILE)?;
        assert!(!has(&mut client, "Add to VIP list"));
        assert!(!has(&mut client, "Ignore Friend"));
        client.choose("Unignore Friend")?;
        let ignored = client.link()?.chat_panel().console.communication.ignored;
        assert!(ignored.is_empty());
        Ok(())
    })
}

/// A party view of the own character, who leads it unless it is empty.
fn party_of(owner: &HostOwner, outbox: &Outbox, members: &[&str]) -> TestResult {
    outbox.bevy_party_selected(true, true, "Self");
    let link = &owner.play.as_ref().ok_or("play")?.link;
    link.open_party();
    let entry = |(index, name): (usize, &&str)| party::PartyEntry {
        channel: None,
        list: Vec::new(),
        handle: index as u64 + 1,
        name: (*name).into(),
        leader: index == 0,
        expires_at: 0,
        party_spell_remaining_ms: None,
    };
    let bytes = party::encode_party_result(&party::PartyResult {
        disposition: party::PartyDisposition::Ok,
        shared_xp_enabled: false,
        members: members.iter().enumerate().map(entry).collect(),
        invitations: Vec::new(),
    })
    .map_err(|_| "party view")?;
    outbox.bevy_party_response(&PartyResponse {
        status: oteryn_session::CommandStatus::Accepted,
        operation: bytes.clone(),
        view: Some(bytes),
    });
    link.party_close();
    Ok(())
}

#[test]
fn the_player_block_has_one_party_entry_chosen_by_the_party() -> TestResult {
    scenario(|| {
        for (members, expected) in [
            (&[][..], Some("Invite to Party")),
            (&["Self"][..], Some("Invite to Party")),
            (&["Self", "Friend"][..], Some("Pass leadership to Friend")),
            (&["Other", "Self"][..], None),
        ] {
            let rows = vec![friend(EntityKind::Player, FRIEND_TILE)];
            let mut client = client(SIZES[0], rows, |owner, outbox| {
                party_of(owner, outbox, members)
            })?;
            client.right_click_tile(FRIEND_TILE)?;
            let rows = client.menu_rows();
            let party: Vec<_> = rows
                .iter()
                .filter(|row| row.contains("arty") || row.contains("leadership"))
                .map(String::as_str)
                .collect();
            assert_eq!(party, expected.into_iter().collect::<Vec<_>>());
            if let Some(expected) = expected {
                let at = rows.iter().position(|row| row == "Ignore Friend");
                assert_eq!(
                    at.and_then(|at| rows.get(at + 1)).map(String::as_str),
                    Some(expected),
                    "in the player block"
                );
            }
        }
        Ok(())
    })
}

/// The click hints next to the captions of the open menu.
fn hints(client: &mut Client) -> Vec<String> {
    use bevy::prelude::{Children, Text, With};
    let world = client.app.world_mut();
    let rows: Vec<Vec<_>> = world
        .query_filtered::<&Children, With<super::popup::PopupEntry>>()
        .iter(world)
        .map(|children| children.iter().copied().collect())
        .collect();
    let mut hints: Vec<_> = rows
        .into_iter()
        .flatten()
        .filter_map(|child| world.get::<Text>(child))
        .map(|text| text.0.clone())
        .filter(|text| ["Shift", "Ctrl", "Alt"].contains(&text.as_str()))
        .collect();
    hints.sort();
    hints
}

#[test]
fn the_click_hints_follow_the_control_scheme() -> TestResult {
    scenario(|| {
        for (scheme, expected) in [
            (MouseScheme::Regular, &["Alt", "Shift"][..]),
            (MouseScheme::Classic, &[][..]),
            (MouseScheme::LeftSmart, &["Alt"][..]),
        ] {
            let rows = vec![friend(EntityKind::Creature, FRIEND_TILE)];
            let mut client = client(SIZES[0], rows, |owner, _| {
                owner.settings.preferences.controls.scheme = scheme;
                Ok(())
            })?;
            client.right_click_tile_held(
                FRIEND_TILE,
                if scheme == MouseScheme::Classic {
                    winit::keyboard::ModifiersState::CONTROL
                } else {
                    winit::keyboard::ModifiersState::empty()
                },
            )?;
            assert!(has(&mut client, "Look"));
            assert_eq!(hints(&mut client), expected, "{scheme:?}");
        }
        Ok(())
    })
}

#[test]
fn every_creature_ends_with_copy_name() -> TestResult {
    scenario(|| {
        for kind in [EntityKind::Creature, EntityKind::Npc, EntityKind::Player] {
            let rows = vec![friend(kind, FRIEND_TILE)];
            let mut client = client(SIZES[0], rows, |_, _| Ok(()))?;
            client.right_click_tile(FRIEND_TILE)?;
            let rows = client.menu_rows();
            assert!(
                rows.ends_with(&["-".into(), "Copy Name".into()]),
                "{kind:?}: {rows:?}"
            );
            assert_eq!(rows.iter().filter(|row| *row == "Copy Name").count(), 1);
            if kind == EntityKind::Npc {
                assert!(!has(&mut client, "Attack"), "the server refuses it");
            }
        }
        Ok(())
    })
}

/// `battle.lua` passes the creature alone, also when another one stands on it.
#[test]
fn a_battle_row_menu_is_about_that_creature_and_not_its_tile() -> TestResult {
    scenario(|| {
        let above = actor(EntityKind::Player, entity(3), "Rival", [101, 100]);
        let rows = vec![friend(EntityKind::Player, FRIEND_TILE), above];
        let mut client = client(SIZES[0], rows, |_, outbox| {
            outbox.bevy_browse_field_supported();
            Ok(())
        })?;
        client
            .app
            .world_mut()
            .non_send_mut::<HostOwner>()
            .request_creature_context(FRIEND);
        client.app.update();
        client.app.update();
        for caption in ["Look", "Attack", "Follow", "Message to Friend", "Copy Name"] {
            assert!(has(&mut client, caption), "{caption}");
        }
        assert!(!has(&mut client, "Browse Field"));
        assert!(!has(&mut client, "Add marker on this tile"));
        client.choose("Attack")?;
        let target = client.command("attack", |command| match command {
            PlayCommand::Combat(CombatCommand::Attack(target)) => Some(target),
            _ => None,
        })?;
        assert_eq!(target, FRIEND);
        Ok(())
    })
}

#[test]
fn the_menu_keeps_its_entries_while_the_last_use_waits_for_the_server() -> TestResult {
    scenario(|| {
        let watch = thing(EntityKind::GroundItem, WATCH)?;
        let mut client = client(SIZES[0], vec![watch], |_, outbox| {
            outbox.bevy_browse_field_supported();
            Ok(())
        })?;
        client.right_click_tile(ITEM_TILE)?;
        let first = client.menu_rows();
        client.choose("Look")?;
        assert_eq!(world(&mut client)?.0, Action::Look);
        // The server has not answered.
        client.right_click_tile(ITEM_TILE)?;
        assert_eq!(client.menu_rows(), first);
        assert!(has(&mut client, "Use") && has(&mut client, "Browse Field"));
        Ok(())
    })
}

#[test]
fn the_own_character_offers_the_prey_window_and_sharing_before_leaving() -> TestResult {
    scenario(|| {
        let own = actor(EntityKind::Player, entity(1), "Self", [100, 100]);
        // As a session tells it: the own character is no creature around the player.
        let mut client = client(SIZES[0], Vec::new(), |owner, outbox| {
            let play = owner.play.as_mut().ok_or("play")?;
            play.view.set_own_identity([1; 16]);
            play.view
                .set_presentations(vec![oteryn_session::VisibleAppearance {
                    entity: own,
                    look: None,
                    light: None,
                    forge_stacks: None,
                }])?;
            outbox.bevy_prey_initialize(true);
            party_of(owner, outbox, &["Self", "Friend"])
        })?;
        client.right_click_tile(TileCoord::new(100, 100))?;
        let rows = client.menu_rows();
        let at = |caption: &str| rows.iter().position(|row| row == caption);
        assert!(at("Enable Shared Experience").is_some(), "{rows:?}");
        assert!(at("Enable Shared Experience") < at("Leave Party"));
        assert!(at("Copy Name").is_some(), "{rows:?}");
        // The background read of the trackers is over, so only the window asks now.
        client
            .outbox
            .bevy_prey_result(&oteryn_client_ui::prey::PreyResponse {
                request: oteryn_client_ui::prey::prey::Request::Query,
                status: oteryn_client_ui::prey::CommandStatus::Rejected,
                payload: Vec::new(),
                current: None,
            });
        client.drain();
        client.choose("Prey Dialog")?;
        assert!(client.link()?.prey_panel().open);
        client.command("the read of the prey", |command| {
            use oteryn_client_ui::prey::prey::Request;
            matches!(command, PlayCommand::Prey(Request::Query)).then_some(())
        })?;
        Ok(())
    })
}

#[test]
fn the_menu_opens_at_the_click_while_the_window_knows_no_cursor() -> TestResult {
    use super::popup::PopupMenu;
    use bevy::prelude::*;
    scenario(|| {
        for size in SIZES {
            let rows = vec![thing(EntityKind::GroundItem, WATCH)?];
            let mut client = client(size, rows, |_, _| Ok(()))?;
            client
                .app
                .add_systems(First, |mut windows: Query<&mut Window>| {
                    for mut window in &mut windows {
                        window.set_physical_cursor_position(None);
                    }
                });
            let point = client.tile_pixel(ITEM_TILE)?;
            client.right_click_tile(ITEM_TILE)?;
            let menu = |app: &mut App| {
                let world = app.world_mut();
                world
                    .query_filtered::<Entity, With<PopupMenu>>()
                    .iter(world)
                    .next()
            };
            let (_, place) = client.shown("the menu", menu)?;
            assert!(
                place.min.distance(point) < 2.,
                "{size:?}: the menu is at {place:?}, the click was at {point:?}"
            );
        }
        Ok(())
    })
}
