//! The minimised inventory panel, as the player clicks it in the whole client.
use super::*;
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, scenario},
        game_ui::{inventory::view::WidgetButton, shared::EquipmentWidget},
    },
    combat_input::PlayCommand,
};
use bevy::input::{ButtonState, keyboard::Key};
use oteryn_client_runtime::world_interaction::{Action, Command, Response, Target};
use oteryn_session::item_movement::EquippedItem;

const WEAPON: u64 = 21;

fn weapon(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Slot)>()
        .iter(world)
        .find_map(|(entity, slot)| {
            (matches!(slot.location, Location::Equipment(_))
                && slot.item.is_some_and(|item| item.handle.get() == WEAPON))
            .then_some(entity)
        })
}

fn minimise(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &WidgetButton)>()
        .iter(world)
        .find_map(|(entity, button)| (*button == WidgetButton::Minimise).then_some(entity))
}

fn shift(client: &mut Client, state: ButtonState) -> TestResult {
    client.key(KeyCode::ShiftLeft, Key::Shift, state)
}

/// Looks at the weapon with Shift and the left button, which sends the command at once. The
/// server answers it: until then the client sends no other look.
fn look(client: &mut Client) -> TestResult {
    client.drain();
    shift(client, ButtonState::Pressed)?;
    client.click("the weapon", weapon)?;
    shift(client, ButtonState::Released)?;
    let asked = client.command("world context", |command| match command {
        PlayCommand::WorldContext(command) => Some(command),
        _ => None,
    })?;
    assert_eq!(
        asked,
        Command {
            target: Target::Item(WEAPON.try_into()?),
            action: Action::Look,
            selection: None,
        }
    );
    tokio::runtime::Builder::new_current_thread()
        .build()?
        .block_on(
            client
                .outbox
                .bevy_world_context_answer(&asked, Response::Feedback("You see a sword.".into())),
        )?;
    Ok(())
}

/// OTClient's `changeInventorySize` (`game_inventory/inventory.lua`) hides the panel with the
/// slots and shows the small one without them.
#[test]
fn a_minimised_inventory_takes_no_click_where_its_slots_were() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, outbox| {
                PlayLink::bevy_items_fixture(
                    outbox,
                    Some(CharacterInventory {
                        main_backpack: None,
                        entries: Vec::new(),
                        equipment: vec![EquippedItem {
                            slot: EquipmentSlot::LeftHand,
                            item: entry(WEAPON, 1)?,
                        }],
                    }),
                    None,
                    false,
                    true,
                );
                Ok(())
            })?;
            look(&mut client)?;
            let (_, place) = client.shown("the weapon", weapon)?;

            client.click("the minimise button", minimise)?;
            client.wait("the inventory without slots", |app| weapon(app).is_none())?;
            client.shown("the maximise button", minimise)?;
            client.drain();
            shift(&mut client, ButtonState::Pressed)?;
            client.player_click_at(place.center())?;
            shift(&mut client, ButtonState::Released)?;
            for _ in 0..3 {
                client.app.update();
            }
            while let Ok(command) = client.commands.try_recv() {
                assert!(
                    !matches!(command, PlayCommand::WorldContext(_)),
                    "{size:?}: the hidden slot sent {command:?}"
                );
            }

            // The toolbar moves up under the smaller panel, so the click opened the store there.
            // The panel's buttons wait for that window to close.
            client.link()?.store_set_open(false);
            client.click("the maximise button", minimise)?;
            look(&mut client).map_err(|error| {
                let widget = *client.app.world().resource::<EquipmentWidget>();
                let store = client.link().map(|link| link.store_panel().open);
                format!("after maximising: {error}; {widget:?}, store open {store:?}")
            })?;
        }
        Ok(())
    })
}

/// OTClient keeps `mainpanel_shrink_inventory` and reads it when the game starts.
#[test]
fn the_inventory_opens_the_way_the_player_left_it() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[1], |_, _| Ok(()))?;
        client.click("the minimise button", minimise)?;
        client.wait("the saved small panel", |app| {
            app.world()
                .non_send::<HostOwner>()
                .settings
                .preferences
                .inventory_minimised
        })?;

        let mut client = Client::new(SIZES[1], |owner, _| {
            owner.settings.preferences.inventory_minimised = true;
            Ok(())
        })?;
        client.wait("the small panel after the login", |app| {
            app.world().resource::<EquipmentWidget>().minimised
        })?;
        client.click("the maximise button", minimise)?;
        client.wait("the saved full panel", |app| {
            !app.world()
                .non_send::<HostOwner>()
                .settings
                .preferences
                .inventory_minimised
        })
    })
}
