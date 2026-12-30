//! The menu of a carried item against OTClient's `createThingMenu`, by the pointer in the whole
//! client.
use super::*;
use crate::{
    bevy_shell::click_harness::{
        Client, SIZES, TestResult, player_keys::button_captioned, scenario,
    },
    combat_input::PlayCommand,
};
use bevy::input::{ButtonState, keyboard::Key};
use oteryn_client_runtime::{
    container_tree::{ContainerView, ContainerViews},
    raw_feature::{CommandStatus, GatedCommandResult},
    stash::stash::StashAction,
};

const WORN: u64 = 40;
const BAG: u64 = 50;
const ITEM: u64 = 8;
/// Appearances of the pinned client.
const COIN: u16 = 3031;
const ROPE: u16 = 3003;
const BACKPACK: u16 = 2854;
const LETTER: u16 = 3505;
const RING: u16 = 3049;

/// The official appearances, which say what an item is.
pub(super) fn prime(owner: &mut HostOwner) -> TestResult {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let play = owner.play.as_mut().ok_or("play")?;
    play.view.prime_icon_assets(root);
    Ok(())
}

/// A worn backpack and an open bag with `count` of an item, in a session whose server serves
/// every window of the item menu.
fn client(size: [u32; 2], appearance_id: u16, count: u32) -> TestResult<Client> {
    let worn = ItemEntry {
        appearance_id: BACKPACK,
        ..entry(WORN, 1)?
    };
    let item = ItemEntry {
        appearance_id,
        ..entry(ITEM, count)?
    };
    let mut client = Client::new(size, move |owner, outbox| {
        let preferences = &mut owner.settings.preferences;
        preferences.visible_panels.retain(|panel| panel != "battle");
        PlayLink::bevy_items_fixture(
            outbox,
            Some(CharacterInventory {
                main_backpack: Some(worn),
                entries: Vec::new(),
                equipment: Vec::new(),
            }),
            Some(ContainerViews {
                views: vec![ContainerView {
                    view_id: 0,
                    container_handle: BAG.try_into()?,
                    parent_handle: Some(WORN.try_into()?),
                    capacity: 8,
                    entries: vec![entry(7, 1)?, item],
                    browse: None,
                }],
            }),
            false,
            true,
        );
        outbox.bevy_property_items_selected();
        outbox.bevy_stash_initialize(true);
        outbox.bevy_stash_actions_selected();
        outbox.bevy_stash_carried(item.handle, false);
        outbox.bevy_quick_loot_selected(true);
        let play = owner.play.as_ref().ok_or("play")?;
        play.link.bevy_item_details_selected(true);
        prime(owner)
    })?;
    // The client asks for the bag's name by itself; its answer frees the inspection again.
    client.wait("the question for the name of the bag", |app| {
        let owner = app.world().non_send::<HostOwner>();
        owner
            .play
            .as_ref()
            .is_some_and(|play| play.link.inspection_panel().pending)
    })?;
    client
        .link()?
        .bevy_item_details_response(&GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Rejected,
            payload: Vec::new(),
        });
    client.app.update();
    assert!(!client.link()?.inspection_panel().pending);
    client.drain();
    Ok(client)
}

fn cell(app: &mut App, handle: u64) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Slot)>()
        .iter(world)
        .find(|(_, slot)| slot.item.is_some_and(|item| item.handle.get() == handle))
        .map(|(entity, _)| entity)
}

fn menu(client: &mut Client, handle: u64) -> TestResult<Vec<String>> {
    client.scroll_sidebar_to("the item", |app| cell(app, handle))?;
    client.player_right_click("the item", |app| cell(app, handle))?;
    Ok(client.menu_rows())
}

#[test]
fn the_menu_lists_each_item_s_own_entries_in_the_reference_order() -> TestResult {
    scenario(|| {
        const HEAD: [&str; 3] = ["Look", "Inspect", "Cyclopedia"];
        for (appearance, rest) in [
            (
                COIN,
                &[
                    "Use",
                    "Use with ...",
                    "-",
                    "Move up",
                    "-",
                    "Stow",
                    "Stow all items of this type",
                ][..],
            ),
            (ROPE, &["Use with ...", "-", "Move up"]),
            (
                BACKPACK,
                &[
                    "Open",
                    "Open in New Window",
                    "-",
                    "Move up",
                    "-",
                    "Manage Loot Containers",
                ],
            ),
            (LETTER, &["Use", "-", "Move up", "-", "Write ..."]),
            (RING, &["Use", "-", "Move up", "-", "Timed item ..."]),
        ] {
            let mut client = client(SIZES[0], appearance, 1)?;
            let wanted: Vec<_> = HEAD.iter().chain(rest).map(|row| row.to_string()).collect();
            assert_eq!(menu(&mut client, ITEM)?, wanted, "{appearance}");
        }
        Ok(())
    })
}

#[test]
fn the_worn_backpack_opens_and_is_inspected_like_any_container() -> TestResult {
    scenario(|| {
        let mut client = client(SIZES[1], COIN, 1)?;
        // The worn items stand over the scrolled column.
        client.player_right_click("the worn backpack", |app| cell(app, WORN))?;
        let rows = client.menu_rows();
        assert_eq!(
            rows,
            [
                "Look",
                "Inspect",
                "Cyclopedia",
                "Open",
                "-",
                "Manage Loot Containers"
            ]
        );
        client.choose("Inspect")?;
        client.command("inspection", |command| match command {
            PlayCommand::ServerMechanic(command) if command.capability == 132 => Some(()),
            _ => None,
        })?;
        assert!(client.link()?.inspection_panel().open);
        Ok(())
    })
}

#[test]
fn stow_of_a_stack_asks_for_the_amount_and_one_item_is_stowed_at_once() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = client(size, COIN, 3)?;
            let outbox = client.outbox.clone();
            menu(&mut client, ITEM)?;
            client.choose("Stow")?;
            client.shown("the amount window", |app| button_captioned(app, "All"))?;
            while let Ok(command) = client.commands.try_recv() {
                assert!(
                    outbox.stash_fixture_request(command).is_none(),
                    "stowed before the answer"
                );
            }
            // Escape leaves the stack alone.
            client.key(KeyCode::Escape, Key::Escape, ButtonState::Pressed)?;
            client.key(KeyCode::Escape, Key::Escape, ButtonState::Released)?;
            client.wait("the closed amount window", |app| {
                button_captioned(app, "All").is_none()
            })?;

            menu(&mut client, ITEM)?;
            client.choose("Stow")?;
            client.click("one less", |app| {
                // The amount window's own button, beside All; the minimap has one as well.
                let all = button_captioned(app, "All")?;
                let world = app.world_mut();
                let row = world.get::<ChildOf>(all)?.parent();
                world
                    .query::<(&Text, &ChildOf)>()
                    .iter(world)
                    .filter(|(text, _)| text.0 == "−")
                    .map(|(_, button)| button.parent())
                    .find(|button| {
                        world
                            .get::<ChildOf>(*button)
                            .is_some_and(|parent| parent.parent() == row)
                    })
            })?;
            client.click("the answer", |app| button_captioned(app, "Stow"))?;
            let request =
                client.command("stash", |command| outbox.stash_fixture_request(command))?;
            assert_eq!(
                request.intent.action,
                StashAction::StowQuantity {
                    handle: ITEM.try_into()?,
                    amount: 2,
                }
            );
            client.wait("the closed amount window", |app| {
                button_captioned(app, "All").is_none()
            })?;
        }
        let mut client = client(SIZES[0], COIN, 1)?;
        let outbox = client.outbox.clone();
        menu(&mut client, ITEM)?;
        client.choose("Stow")?;
        let request = client.command("stash", |command| outbox.stash_fixture_request(command))?;
        assert_eq!(request.intent.action, StashAction::Stow(ITEM.try_into()?));
        Ok(())
    })
}

#[test]
fn a_press_outside_and_a_new_window_size_close_the_menu() -> TestResult {
    scenario(|| {
        let mut client = client(SIZES[0], COIN, 1)?;
        assert!(!menu(&mut client, ITEM)?.is_empty());
        client.point_at(Vec2::new(300., 300.))?;
        client.hold(ButtonState::Pressed)?;
        assert!(client.menu_rows().is_empty(), "the release closes nothing");
        client.hold(ButtonState::Released)?;
        assert!(!menu(&mut client, ITEM)?.is_empty());
        client.resize(SIZES[1])?;
        assert!(client.menu_rows().is_empty());
        Ok(())
    })
}

/// The server changes coins on a plain use; a quest still takes one with a target.
#[test]
fn a_coin_stack_is_used_plainly_and_can_still_be_aimed() -> TestResult {
    use crate::play::MouseScheme;
    use oteryn_client_runtime::world_interaction::{Action, Command, Target};
    scenario(|| {
        for coin in [COIN, 3035, 3043] {
            for scheme in [MouseScheme::Regular, MouseScheme::Classic] {
                let mut client = client(SIZES[0], coin, 100)?;
                client
                    .app
                    .world_mut()
                    .non_send_mut::<HostOwner>()
                    .settings
                    .preferences
                    .controls
                    .scheme = scheme;
                client.drain();
                if scheme == MouseScheme::Classic {
                    client.scroll_sidebar_to("the coins", |app| cell(app, ITEM))?;
                    client.player_right_click("the coins", |app| cell(app, ITEM))?;
                } else {
                    menu(&mut client, ITEM)?;
                    client.choose("Use")?;
                }
                let asked = client.command("world context", |command| match command {
                    PlayCommand::WorldContext(command) => Some(command),
                    _ => None,
                })?;
                assert_eq!(
                    asked,
                    Command {
                        target: Target::Item(ITEM.try_into()?),
                        action: Action::Use,
                        selection: None,
                    },
                    "{coin} {scheme:?}"
                );
                assert!(!client.link()?.use_with_armed());
            }
        }
        let mut client = client(SIZES[0], COIN, 1)?;
        menu(&mut client, ITEM)?;
        client.choose("Use with ...")?;
        assert!(client.link()?.use_with_armed());
        Ok(())
    })
}
