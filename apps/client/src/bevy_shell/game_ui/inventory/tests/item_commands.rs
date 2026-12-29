//! What a player's click on a carried item asks the server for, over the whole client.
use super::*;
use crate::{
    bevy_shell::click_harness::{
        Client, SIZES, TestResult,
        player_keys::{button_captioned, creature},
        scenario,
    },
    combat_input::PlayCommand,
};
use oteryn_client_runtime::{
    container_tree::{ContainerView, ContainerViews},
    world_interaction::{Action, Command, Selection, Target},
};
use oteryn_session::{container_tree::ContainerViewIntent, item_movement::MoveRequest};

const BACKPACK: u64 = 40;
const BAG: u64 = 50;
/// The item the player clicks; another one lies before it.
const ITEM: u64 = 8;
/// The official appearance of a tool that is used with a target.
const ROPE: u16 = 3003;

fn bag() -> TestResult<ContainerViews> {
    bag_with(entry(ITEM, 1)?)
}

fn bag_with(item: ItemEntry) -> TestResult<ContainerViews> {
    Ok(ContainerViews {
        views: vec![ContainerView {
            view_id: 0,
            container_handle: BAG.try_into()?,
            parent_handle: Some(BACKPACK.try_into()?),
            capacity: 8,
            entries: vec![entry(7, 1)?, item],
            browse: None,
        }],
    })
}

/// A bag inside the backpack, with two items; the server allows Use, Use with, Look and Stow.
fn client(size: [u32; 2], scheme: crate::play::MouseScheme) -> TestResult<Client> {
    client_with(size, scheme, bag()?)
}

fn client_with(
    size: [u32; 2],
    scheme: crate::play::MouseScheme,
    bag: ContainerViews,
) -> TestResult<Client> {
    let clicked = ITEM.try_into()?;
    Client::new(size, move |owner, outbox| {
        let preferences = &mut owner.settings.preferences;
        // The battle list would share the sidebar's height with the container.
        preferences.visible_panels.retain(|panel| panel != "battle");
        preferences.controls.scheme = scheme;
        PlayLink::bevy_items_fixture(
            outbox,
            Some(CharacterInventory {
                main_backpack: None,
                entries: Vec::new(),
                equipment: Vec::new(),
            }),
            Some(bag),
            false,
            true,
        );
        outbox.bevy_stash_initialize(true);
        outbox.bevy_stash_carried(clicked, false);
        super::item_menu::prime(owner)
    })
}

/// The container cell that shows the item.
fn item(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Slot)>()
        .iter(world)
        .find(|(_, slot)| {
            matches!(slot.location, Location::Container { .. })
                && slot.item.is_some_and(|item| item.handle.get() == ITEM)
        })
        .map(|(entity, _)| entity)
}

/// A client on which the player opened the item's menu and clicked the entry.
fn chosen(caption: &'static str) -> TestResult<Client> {
    chosen_of(caption, entry(ITEM, 1)?)
}

fn chosen_of(caption: &'static str, clicked: ItemEntry) -> TestResult<Client> {
    let scheme = crate::play::MouseScheme::Regular;
    let mut client = client_with(SIZES[0], scheme, bag_with(clicked)?)?;
    client.drain();
    client.player_right_click("the item", item)?;
    client.click(caption, |app| button_captioned(app, caption))?;
    Ok(client)
}

fn context(client: &mut Client) -> TestResult<Command> {
    client.command("world context", |command| match command {
        PlayCommand::WorldContext(command) => Some(command),
        _ => None,
    })
}

fn on_the_item(action: Action) -> TestResult<Command> {
    Ok(Command {
        target: Target::Item(ITEM.try_into()?),
        action,
        selection: None,
    })
}

#[test]
fn classic_right_click_uses_the_clicked_container_item() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = client(size, crate::play::MouseScheme::Classic)?;
            client.drain();
            client.player_right_click("the item", item)?;
            assert_eq!(context(&mut client)?, on_the_item(Action::Use)?);
        }
        Ok(())
    })
}

#[test]
fn item_menu_looks_at_and_uses_the_clicked_item() -> TestResult {
    scenario(|| {
        for (caption, action) in [("Look", Action::Look), ("Use", Action::Use)] {
            let mut client = chosen(caption)?;
            assert_eq!(context(&mut client)?, on_the_item(action)?, "{caption}");
        }
        Ok(())
    })
}

#[test]
fn item_menu_open_shows_the_clicked_container_in_the_same_window() -> TestResult {
    scenario(|| {
        let intent = chosen("Open")?.command("container", |command| match command {
            PlayCommand::ContainerView(intent) => Some(intent),
            _ => None,
        })?;
        assert_eq!(
            intent,
            ContainerViewIntent::Open {
                handle: ITEM.try_into()?,
                replace_view: Some(0),
            }
        );
        Ok(())
    })
}

#[test]
fn item_menu_move_up_puts_the_clicked_item_into_the_parent_container() -> TestResult {
    scenario(|| {
        let mut client = chosen("Move up")?;
        let outbox = client.outbox.clone();
        assert_eq!(
            client.command("item move", |command| outbox.fixture_item_move(&command))?,
            MoveRequest {
                source: ITEM.try_into()?,
                destination: ItemMoveDestination::Container(BACKPACK.try_into()?, None),
                count: None,
            }
        );
        Ok(())
    })
}

#[test]
fn item_menu_stow_puts_the_clicked_item_into_the_stash() -> TestResult {
    use oteryn_client_runtime::stash::stash::StashAction;
    scenario(|| {
        let mut client = chosen("Stow")?;
        let outbox = client.outbox.clone();
        let command = client.command("stash", |command| outbox.stash_fixture_request(command))?;
        assert_eq!(command.intent.action, StashAction::Stow(ITEM.try_into()?));
        Ok(())
    })
}

/// `stashItem` in the reference's `gameinterface.lua`: one piece goes at once, more ask first.
#[test]
fn stow_asks_how_many_of_a_stack_and_sends_that_amount() -> TestResult {
    use oteryn_client_runtime::stash::stash::StashAction;
    scenario(|| {
        for (count, keys, expected) in [
            (1, &[][..], StashAction::Stow(ITEM.try_into()?)),
            (
                5,
                &[KeyCode::ArrowDown, KeyCode::ArrowDown, KeyCode::Enter][..],
                StashAction::StowQuantity {
                    handle: ITEM.try_into()?,
                    amount: 3,
                },
            ),
        ] {
            let mut views = bag()?;
            views.views[0].entries[1] = entry(ITEM, count)?;
            let mut client = client_with(SIZES[0], crate::play::MouseScheme::Regular, views)?;
            client.outbox.bevy_stash_actions_selected();
            client.drain();
            client.player_right_click("the item", item)?;
            client.click("Stow", |app| button_captioned(app, "Stow"))?;
            if !keys.is_empty() {
                client.wait("the amount window", |app| {
                    let world = app.world_mut();
                    world
                        .query_filtered::<(), With<super::super::amount::Field>>()
                        .iter(world)
                        .next()
                        .is_some()
                })?;
            }
            for key in keys {
                for state in [
                    bevy::input::ButtonState::Pressed,
                    bevy::input::ButtonState::Released,
                ] {
                    let logical = match key {
                        KeyCode::Enter => bevy::input::keyboard::Key::Enter,
                        _ => bevy::input::keyboard::Key::ArrowDown,
                    };
                    client.key(*key, logical, state)?;
                }
            }
            let outbox = client.outbox.clone();
            let command =
                client.command("stash", |command| outbox.stash_fixture_request(command))?;
            assert_eq!(command.intent.action, expected);
        }
        Ok(())
    })
}

/// The item's open menu in a session whose server supports trades between players.
fn trading() -> TestResult<Client> {
    let mut client = client(SIZES[0], crate::play::MouseScheme::Regular)?;
    client.outbox.bevy_trade_initialize(None);
    client
        .outbox
        .push(vec![SessionEvent::ContainerViews(AppliedDelta {
            server_sequence: 1,
            base_revision: 0,
            new_revision: 1,
            value: bag()?,
        })]);
    client.player_right_click("the item", item)?;
    Ok(client)
}

/// The reference offers "Trade with ..." for every item that can be picked up.
#[test]
fn item_menu_offers_a_trade_of_the_clicked_item() -> TestResult {
    scenario(|| {
        let mut client = trading()?;
        client.shown("the Look entry", |app| button_captioned(app, "Look"))?;
        client.shown("the trade entry", |app| {
            button_captioned(app, "Trade with ...")
        })?;
        Ok(())
    })
}

/// The reference then takes the clicked player as the partner and requests the trade at once.
#[test]
fn item_menu_trade_with_offers_the_clicked_item_to_the_clicked_player() -> TestResult {
    use oteryn_client_runtime::player_trade::player_trade::Intent;
    scenario(|| {
        let mut client = trading()?;
        client.click("Trade with ...", |app| {
            button_captioned(app, "Trade with ...")
        })?;
        let mut partner = creature(5, 102, 99);
        partner.kind = oteryn_session::EntityKind::Player;
        {
            let mut owner = client.app.world_mut().non_send_mut::<HostOwner>();
            let view = &mut owner.play.as_mut().ok_or("play")?.view;
            *view = view.clone().with_entities(vec![partner])?;
        }
        assert!(client.link()?.use_with_armed(), "no crosshair");
        client.drain();
        client.player_tile_click(partner.position.x, partner.position.y)?;
        let command = client.command("player trade", |command| match command {
            PlayCommand::PlayerTrade(command) => Some(command),
            _ => None,
        })?;
        assert_eq!(
            command.intent,
            Intent::Offer {
                partner: partner.entity,
                item: ITEM,
            }
        );
        assert!(!client.link()?.use_with_armed());
        Ok(())
    })
}

#[test]
fn item_menu_use_with_sends_the_clicked_item_and_the_clicked_creature() -> TestResult {
    scenario(|| {
        let mut client = chosen_of(
            "Use with ...",
            ItemEntry {
                appearance_id: ROPE,
                ..entry(ITEM, 1)?
            },
        )?;
        let target = creature(5, 102, 99);
        {
            let mut owner = client.app.world_mut().non_send_mut::<HostOwner>();
            let view = &mut owner.play.as_mut().ok_or("play")?.view;
            *view = view
                .clone()
                .with_entities(vec![creature(4, 98, 100), target])?;
        }
        assert!(client.link()?.use_with_armed());
        client.player_tile_click(target.position.x, target.position.y)?;
        assert_eq!(
            context(&mut client)?,
            Command {
                target: Target::Creature(target.entity),
                action: Action::UseOn(ITEM.try_into()?),
                selection: Some(Selection {
                    position: target.position,
                    binding: None,
                }),
            }
        );
        assert!(!client.link()?.use_with_armed());
        Ok(())
    })
}
