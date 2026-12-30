//! The VIP list's menus in the whole client, opened with a real right click.
use super::{tests::CONTACTS, *};
use crate::bevy_shell::click_harness::{Client, SIZES, TestResult, scenario};
use bevy::input::{ButtonState, keyboard::Key};
use oteryn_session::{VipPresenceBatch, VipPresenceEntry, VipPresenceStatus};

fn publish(outbox: &crate::play::Outbox) {
    let online = |entry, name: &str, status| VipPresenceEntry {
        channel: None,
        entry,
        name: name.into(),
        status,
        announce: false,
        confirmed_for_ms: 60_000,
    };
    outbox.bevy_vip_fixture(
        CONTACTS,
        4,
        VipPresenceBatch {
            entries: vec![
                online(73, "Alice", VipPresenceStatus::Online),
                online(91, "Bob", VipPresenceStatus::Offline),
            ],
        },
    );
}

/// The list of Alice, who is online, and Bob, who is not, next to an own private channel or not.
fn client(size: [u32; 2], channel: bool) -> TestResult<Client> {
    let mut client = Client::new(size, |owner, outbox| {
        let mut preferences = owner.settings.preferences.clone();
        preferences
            .visible_panels
            .retain(|panel| panel != "battle" && panel != "skills");
        preferences.visible_panels.push("vip".into());
        owner.settings.apply(preferences);
        publish(outbox);
        if channel {
            outbox.bevy_vip_owned_channel();
        }
        Ok(())
    })?;
    client.wait("the contacts", |app| row(app, 73).is_some())?;
    // The answer to the list's own first query; until then its entries wait.
    publish(&client.outbox);
    client.app.update();
    client.app.update();
    Ok(client)
}

fn row(app: &mut App, entry: u64) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Row)>()
        .iter(world)
        .find_map(|(entity, row)| (row.entry == entry).then_some(entity))
}

fn group(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Control)>()
        .iter(world)
        .find_map(|(entity, control)| {
            matches!(control.command, Action::GroupRename(1)).then_some(entity)
        })
}

#[test]
fn a_contact_menu_names_the_contact_and_offers_a_message_only_online() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = client(size, false)?;
            super::batch13_edit_wire::reveal(&mut client, "Alice", |app| row(app, 73))?;
            client.player_right_click("Alice", |app| row(app, 73))?;
            assert_eq!(
                client.menu_rows(),
                [
                    "Edit Alice",
                    "Remove Alice",
                    "Message to Alice",
                    "Add new VIP",
                    "-",
                    "Add new group",
                    "-",
                    "Hide offline VIPs",
                    "Sort by name",
                    "Sort by type",
                    "Sort by status",
                    "Show groups",
                    "-",
                    "Copy Name",
                    "Withdraw consent",
                ]
            );
            client.choose("Message to Alice")?;
            assert!(client.menu_rows().is_empty(), "a choice closes the menu");
            assert_eq!(
                client.link()?.chat_panel().console.current,
                Some(oteryn_client_ui::chat::ChannelTab::Conversation(
                    "Alice".into()
                ))
            );
            super::batch13_edit_wire::reveal(&mut client, "Bob", |app| row(app, 91))?;
            client.player_right_click("Bob", |app| row(app, 91))?;
            let rows = client.menu_rows();
            assert!(rows.contains(&"Edit Bob".to_owned()), "{rows:?}");
            assert!(!rows.iter().any(|row| row.starts_with("Message to")));
        }
        Ok(())
    })
}

#[test]
fn the_own_private_channel_adds_invite_and_exclude() -> TestResult {
    scenario(|| {
        let mut client = client(SIZES[0], true)?;
        super::batch13_edit_wire::reveal(&mut client, "Alice", |app| row(app, 73))?;
        client.player_right_click("Alice", |app| row(app, 73))?;
        let rows = client.menu_rows();
        assert_eq!(
            rows.get(3..7),
            Some(
                &[
                    "Add new VIP".to_owned(),
                    "-".into(),
                    "Invite to private chat".into(),
                    "Exclude from private chat".into(),
                ][..]
            )
        );
        Ok(())
    })
}

#[test]
fn a_group_menu_edits_and_removes_that_group_and_a_right_click_does_no_more() -> TestResult {
    scenario(|| {
        let mut client = client(SIZES[0], false)?;
        super::batch13_edit_wire::reveal(&mut client, "the group", group)?;
        client.player_right_click("the group", group)?;
        assert!(client.app.world().resource::<State>().draft.is_none());
        let rows = client.menu_rows();
        assert_eq!(
            rows.get(..5),
            Some(
                &[
                    "Add new VIP".to_owned(),
                    "-".into(),
                    "Edit group Friends".into(),
                    "Remove group Friends".into(),
                    "Add new group".into(),
                ][..]
            )
        );
        client.choose("Remove group Friends")?;
        // The client reads the list on its own as well.
        let command = client.command("the removal", |command| match command {
            crate::combat_input::PlayCommand::Vip(command) => {
                oteryn_client_runtime::vip::vip::decode_request(command.kind, &command.payload)
                    .ok()
                    .filter(|command| {
                        command.operation != oteryn_client_runtime::vip::vip::Operation::Query
                    })
            }
            _ => None,
        })?;
        assert_eq!(
            (command.operation, command.number),
            (oteryn_client_runtime::vip::vip::Operation::GroupRemove, 1)
        );
        Ok(())
    })
}

#[test]
fn the_list_menu_hides_the_current_order_and_closes_on_escape_and_on_a_press_outside() -> TestResult
{
    scenario(|| {
        for size in SIZES {
            let mut client = client(size, false)?;
            let list = |app: &mut App| {
                let world = app.world_mut();
                world
                    .query_filtered::<Entity, With<List>>()
                    .iter(world)
                    .next()
            };
            super::batch13_edit_wire::reveal(&mut client, "the list", list)?;
            client.player_right_click_low("the list", list)?;
            assert_eq!(
                client.menu_rows(),
                [
                    "Add new VIP",
                    "-",
                    "Add new group",
                    "-",
                    "Sort by name",
                    "Sort by type",
                    "Hide offline VIPs",
                    "Show groups",
                    "-",
                    "Refresh",
                ]
            );
            client.key(KeyCode::Escape, Key::Escape, ButtonState::Pressed)?;
            client.key(KeyCode::Escape, Key::Escape, ButtonState::Released)?;
            assert!(client.menu_rows().is_empty());
            client.player_right_click_low("the list", list)?;
            assert!(!client.menu_rows().is_empty());
            client.player_click_at(Vec2::new(200., 200.))?;
            assert!(client.menu_rows().is_empty());
        }
        Ok(())
    })
}
