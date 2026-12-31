//! A carried item put on a function key: the key equips it, also after a restart.
use super::{fits, pick, press, reads, window};
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, scenario},
        game_ui::{
            item_facts,
            live_client_tests::{Live, Server, batch17_script::fault},
        },
        owner::HostOwner,
    },
    play::SettingsState,
};
use oteryn_client_runtime::container_tree::{ContainerView, ContainerViews};
use oteryn_session::{
    ItemEntry,
    test_support::wire::{
        DomainSnapshot,
        container_tree::{STATE_DOMAIN_CONTAINER_VIEWS, encode_container_views},
        item_view,
    },
};
use std::{num::NonZeroU32, path::Path};

const COMMAND: u32 = 348;
/// The main backpack, itself an item that a key can equip.
const BACKPACK: u32 = 2854;
const FIRST: u32 = 3351;
const SECOND: u32 = 3366;

/// The second item as the form calls it while the server has not named it.
fn second() -> String {
    item_facts::label(&item_facts::Names::default(), SECOND)
}

fn item(handle: u64, definition: u32) -> TestResult<ItemEntry> {
    Ok(ItemEntry {
        handle: handle.try_into()?,
        item_definition_ref: definition.try_into()?,
        count: NonZeroU32::MIN,
        sub_type: 0,
        appearance_id: 0,
    })
}

/// The client on this settings file, with two items in the open backpack.
fn started(size: [u32; 2], settings: &Path) -> TestResult<Live> {
    let entries = vec![item(2, SECOND)?, item(3, FIRST)?];
    let inventory = item_view::encode_character_inventory_with_equip_drop(
        &item_view::CharacterInventory {
            main_backpack: Some(item(100, BACKPACK)?),
            entries: entries.clone(),
            equipment: Vec::new(),
        },
        true,
    )
    .map_err(fault)?;
    let corpse =
        item_view::encode_open_container(&item_view::OpenContainer::default()).map_err(fault)?;
    let views = encode_container_views(&ContainerViews {
        views: vec![ContainerView {
            view_id: 0,
            container_handle: 100.try_into()?,
            parent_handle: None,
            capacity: 20,
            entries,
            browse: None,
        }],
    })
    .map_err(fault)?;
    let domains = [
        (item_view::STATE_DOMAIN_CHARACTER_INVENTORY, &inventory),
        (item_view::STATE_DOMAIN_OPEN_CONTAINER, &corpse),
        (STATE_DOMAIN_CONTAINER_VIEWS, &views),
    ]
    .map(|(domain_id, payload)| DomainSnapshot {
        domain_id,
        revision: 1,
        snapshot_type: 1,
        payload,
    });
    let (play, server) = Server::admit(&[4, 6, 12, 14, 179], &domains)?;
    let mut client = Client::new(size, |owner, _| {
        owner.settings = SettingsState::new(Some(settings.into()));
        owner.play = Some(play);
        Ok(())
    })?;
    client.wait("the carried items of the session", |app| {
        Live::play(app).is_some_and(|play| {
            let panel = play.link.hotkey_equip_panel();
            panel.selected && panel.items == [BACKPACK, FIRST, SECOND]
        })
    })?;
    Ok(Live { client, server })
}

fn open(live: &mut Live) -> TestResult {
    live.client.press_chord("CTRL+SHIFT+E")?;
    reads(&mut live.client, &second())
}

fn close(live: &mut Live) -> TestResult {
    press(&mut live.client, "Close")?;
    live.client
        .wait("the form to close", |app| window(app).is_none())
}

/// Presses the key; the server answers command 348 for the second item with this outcome of
/// `hotkey_equip.rs` (`dispatch`), which the form then shows.
fn equips(live: &mut Live, id: u64, outcome: u8, shown: &str) -> TestResult {
    live.client.press_chord("F6")?;
    live.server.command(id, COMMAND, &SECOND.to_be_bytes())?;
    live.server.accept(id, &[8, outcome])?;
    open(live)?;
    reads(&mut live.client, shown)?;
    close(live)
}

#[test]
fn the_second_item_on_a_key_is_equipped_by_it_also_after_a_restart() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let folder = tempfile::tempdir()?;
            let settings = folder.path().join("preferences.json");
            let mut live = started(size, &settings)?;
            open(&mut live)?;
            press(&mut live.client, "Assign item")?;
            reads(&mut live.client, "Enter a key number from 1 to 12")?;
            fits(&mut live.client, 450.)?;
            pick(&mut live.client, "F6:")?;
            pick(&mut live.client, &second())?;
            press(&mut live.client, "Assign item")?;
            let assigned = format!("F6: {}", second());
            for key in ["F5: Unassigned", assigned.as_str(), "F7: Unassigned"] {
                reads(&mut live.client, key)?;
            }
            close(&mut live)?;
            // The key without an item says nothing: the first command is that of F6.
            live.client.press_chord("F5")?;
            equips(&mut live, 1, 5, "There is not enough room")?;
            equips(&mut live, 2, 1, "Equipment updated")?;
            live.client.wait("the settings saved", |app| {
                let settings = &app.world().non_send::<HostOwner>().settings;
                !settings.preference_save_pending()
            })?;
            drop(live);

            let mut live = started(size, &settings)?;
            open(&mut live)?;
            reads(&mut live.client, &assigned)?;
            close(&mut live)?;
            equips(&mut live, 1, 1, "Equipment updated")?;

            // A cleared key is empty again.
            open(&mut live)?;
            pick(&mut live.client, "F6:")?;
            press(&mut live.client, "Clear key")?;
            reads(&mut live.client, "F6: Unassigned")?;
        }
        Ok(())
    })
}
