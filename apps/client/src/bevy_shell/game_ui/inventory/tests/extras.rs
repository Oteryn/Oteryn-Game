use super::super::InventoryUi;
use super::super::actions::choose;
use super::super::dialogs::{menu_entries, menu_height};
use super::super::extras::ItemExtras;
use super::*;
use crate::bevy_shell::gameplay_dialogs::popup;
use crate::combat_input::PlayCommand;
use oteryn_client_runtime::{
    raw_feature::GatedCommandResult,
    stash::stash,
    weapon_proficiency::{
        ProficiencyCatalogueEntry, ProficiencyCatalogueLevel, ProficiencyCataloguePage,
    },
};
use oteryn_session::CommandStatus;
use oteryn_session::container_tree::{ContainerView, ContainerViews};

type Receiver = tokio::sync::mpsc::UnboundedReceiver<PlayCommand>;
type Fixture = (HostOwner, Receiver, crate::play::Outbox, Slot, Slot);

/// An open main backpack holding one item; returns the item's slot and the backpack's.
fn fixture() -> Result<Fixture, Box<dyn std::error::Error>> {
    let (link, commands, outbox) = play_channel();
    let item = entry(7, 3)?;
    let backpack = entry(9, 1)?;
    PlayLink::bevy_items_fixture(
        &outbox,
        Some(CharacterInventory {
            main_backpack: Some(backpack),
            entries: vec![item],
            equipment: vec![],
        }),
        Some(ContainerViews {
            views: vec![ContainerView {
                view_id: 0,
                container_handle: backpack.handle,
                parent_handle: None,
                capacity: 8,
                entries: vec![item],
                browse: None,
            }],
        }),
        false,
        true,
    );
    let owner = host(link)?;
    let slot = Slot {
        generation: owner.generation(),
        location: Location::Container {
            view: 0,
            handle: backpack.handle,
        },
        item: Some(item),
        destination: None,
    };
    let container = Slot {
        location: Location::Inventory,
        item: Some(backpack),
        destination: Some(ItemMoveDestination::MainBackpack),
        ..slot
    };
    Ok((owner, commands, outbox, slot, container))
}

fn captions(slot: Slot, owner: &HostOwner) -> Vec<String> {
    let more = ItemExtras::of(slot, owner);
    menu_entries(slot, (false, false, false), None, more)
        .into_iter()
        .filter_map(|(item, _)| match item {
            popup::Item::Entry { label, .. } => Some(label),
            popup::Item::Separator => None,
        })
        .collect()
}

const NEW: [&str; 7] = [
    "Add to Loot List",
    "Remove from Loot List",
    "Stow",
    "Stow all items of this type",
    "Stow container's content",
    "Cyclopedia",
    "Weapon Proficiency",
];

fn offered(slot: Slot, owner: &HostOwner) -> Vec<&'static str> {
    let shown = captions(slot, owner);
    NEW.into_iter()
        .filter(|caption| shown.iter().any(|label| label == caption))
        .collect()
}

fn catalogue(definition: u32) -> ProficiencyCataloguePage {
    ProficiencyCataloguePage {
        offset: 0,
        total: 1,
        entries: vec![ProficiencyCatalogueEntry {
            definition,
            weapon: "sword".into(),
            name: "Sword".into(),
            experience: 0,
            thresholds: [100, 200, 300, 400, 500, 600, 700, 800, 900],
            levels: vec![ProficiencyCatalogueLevel {
                selected: None,
                perks: vec!["Damage +3%".into()],
            }],
        }],
    }
}

/// Request the weapon catalogue as the HUD does and answer it with one weapon.
fn load_catalogue(
    owner: &HostOwner,
    commands: &mut Receiver,
    outbox: &crate::play::Outbox,
    definition: u32,
) -> TestResult {
    let link = &owner.play.as_ref().ok_or("play")?.link;
    while commands.try_recv().is_ok() {}
    link.weapon_proficiency_request(oteryn_client_ui::weapon_proficiency::Intent::Catalogue);
    outbox
        .fixture_feature_command(commands.try_recv()?)
        .ok_or("catalogue request")?;
    outbox.bevy_proficiency_result(&GatedCommandResult {
        command_id: 1,
        status: CommandStatus::Accepted,
        server_sequence: 1,
        payload: catalogue(definition).encode().ok_or("catalogue")?,
    });
    Ok(())
}

fn filters(
    outbox: &crate::play::Outbox,
    accepted: &[u32],
) -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_session::quick_loot::{
        QuickLootFilterMode, QuickLootFilterSnapshot, encode_quick_loot_filter_snapshot,
    };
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
fn stow_uncarried_stack_requires_a_live_ground_source() -> TestResult {
    let (owner, _commands, outbox, slot, _) = fixture()?;
    let item = entry(7, 3)?;
    let handle = entry(9, 1)?.handle;
    let field = ContainerView {
        view_id: 0,
        container_handle: handle,
        parent_handle: None,
        capacity: 30,
        entries: vec![item],
        browse: Some(oteryn_session::browse_field::BrowseFieldPage {
            position: oteryn_session::item_view::WorldTilePosition {
                x: 101,
                y: 200,
                floor: 7,
            },
            index: 0,
            total: 1,
        }),
    };
    PlayLink::bevy_items_fixture(
        &outbox,
        None,
        Some(ContainerViews { views: vec![field] }),
        false,
        true,
    );
    outbox.bevy_stash_initialize(true);
    outbox.bevy_stash_actions_selected();
    assert_eq!(offered(slot, &owner), ["Stow"]);
    PlayLink::bevy_items_fixture(&outbox, None, Some(ContainerViews::default()), false, true);
    assert!(offered(slot, &owner).is_empty());
    Ok(())
}

#[test]
fn item_menu_window_entries_follow_capability_and_item_state() -> TestResult {
    let (owner, mut commands, outbox, item, backpack) = fixture()?;
    assert!(offered(item, &owner).is_empty());
    assert!(offered(backpack, &owner).is_empty());

    outbox.bevy_stash_initialize(true);
    outbox.bevy_stash_carried(entry(7, 3)?.handle, false);
    assert_eq!(offered(item, &owner), ["Stow"]);
    outbox.bevy_stash_actions_selected();
    assert_eq!(
        offered(item, &owner),
        ["Stow", "Stow all items of this type"]
    );
    outbox.bevy_stash_carried(entry(9, 1)?.handle, true);
    assert!(offered(item, &owner).is_empty(), "not carried any more");
    assert!(
        offered(backpack, &owner).is_empty(),
        "no confirmation without the container capability"
    );
    outbox.bevy_stash_container_selected();
    assert_eq!(offered(backpack, &owner), ["Stow container's content"]);

    let play = owner.play.as_ref().ok_or("play")?;
    outbox.bevy_quick_loot_selected(true);
    assert!(offered(item, &owner).is_empty(), "no active Loot List yet");
    filters(&outbox, &[])?;
    assert_eq!(offered(item, &owner), ["Add to Loot List"]);
    filters(&outbox, &[42])?;
    assert_eq!(offered(item, &owner), ["Remove from Loot List"]);

    play.link.bevy_item_details_selected(true);
    assert_eq!(
        offered(item, &owner),
        ["Remove from Loot List", "Cyclopedia"]
    );

    outbox.bevy_proficiency_initialize();
    for (definition, weapon) in [(43, false), (42, true)] {
        load_catalogue(&owner, &mut commands, &outbox, definition)?;
        assert_eq!(
            offered(item, &owner).contains(&"Weapon Proficiency"),
            weapon
        );
    }
    let more = ItemExtras::of(item, &owner);
    let rows = menu_entries(item, (false, false, false), None, more).len();
    assert_eq!(rows, 6 + usize::from(more.count()));
    let height = |more| menu_height(item, (false, false, false), None, more);
    assert_eq!(
        height(more) - height(ItemExtras::default()),
        f32::from(more.count()) * (popup::ENTRY_HEIGHT + popup::ENTRY_SPACING)
    );
    Ok(())
}

#[test]
fn item_menu_stow_and_loot_choices_send_the_window_commands() -> TestResult {
    let handle = entry(7, 3)?.handle;
    for matching in [false, true] {
        let (owner, mut commands, outbox, item, _) = fixture()?;
        outbox.bevy_stash_initialize(true);
        outbox.bevy_stash_actions_selected();
        outbox.bevy_stash_carried(handle, false);
        while commands.try_recv().is_ok() {}
        let control = if matching {
            Control::StowMatching(item)
        } else {
            Control::Stow(item)
        };
        choose(control, &owner, &mut InventoryUi::default());
        let Some(command) = outbox.stash_fixture_request(commands.try_recv()?) else {
            return Err("stash request".into());
        };
        let expected = if matching {
            stash::StashAction::StowMatching(handle)
        } else {
            stash::StashAction::Stow(handle)
        };
        assert_eq!(command.intent.action, expected);
        assert!(commands.try_recv().is_err());
    }

    let (owner, mut commands, outbox, item, _) = fixture()?;
    outbox.bevy_quick_loot_selected(true);
    filters(&outbox, &[42])?;
    while commands.try_recv().is_ok() {}
    // A row that offered to add it no longer holds.
    choose(
        Control::LootList(item, false),
        &owner,
        &mut InventoryUi::default(),
    );
    assert!(commands.try_recv().is_err());
    choose(
        Control::LootList(item, true),
        &owner,
        &mut InventoryUi::default(),
    );
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::ServerMechanic(_)
    ));
    let play = owner.play.as_ref().ok_or("play")?;
    assert_eq!(
        play.link.quick_loot_panel().pending,
        Some(oteryn_client_ui::quick_loot::Action::Remove {
            mode: oteryn_client_ui::quick_loot::QuickLootFilterMode::Accept,
            definition: 42,
        })
    );
    Ok(())
}

#[test]
fn item_menu_container_stow_keeps_the_confirmation_and_hidden_choices_send_nothing() -> TestResult {
    use oteryn_session::container_batch::Request;
    let (owner, mut commands, outbox, item, backpack) = fixture()?;
    let mut ui = InventoryUi::default();
    for control in [
        Control::Stow(item),
        Control::StowMatching(item),
        Control::StowContents(backpack),
        Control::LootList(item, false),
        Control::LootList(item, true),
        Control::Cyclopedia(item),
        Control::Proficiency(item),
    ] {
        choose(control, &owner, &mut ui);
    }
    assert!(commands.try_recv().is_err());

    let source = entry(9, 1)?.handle;
    outbox.bevy_stash_initialize(true);
    outbox.bevy_stash_container_selected();
    outbox.bevy_stash_carried(source, true);
    choose(Control::StowContents(backpack), &owner, &mut ui);
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("container preview".into());
    };
    assert_eq!(
        Request::decode(&command.payload),
        Some(Request::Preview {
            source,
            recursive: true
        })
    );
    let panel = owner.play.as_ref().ok_or("play")?.link.stash_panel();
    assert!(panel.open, "the stash window shows the confirmation");
    assert!(commands.try_recv().is_err(), "nothing is stowed yet");
    Ok(())
}

#[test]
fn item_menu_cyclopedia_and_proficiency_open_the_items_own_pages() -> TestResult {
    let (owner, mut commands, outbox, item, _) = fixture()?;
    let link = &owner.play.as_ref().ok_or("play")?.link;
    link.bevy_item_details_selected(true);
    while commands.try_recv().is_ok() {}
    choose(
        Control::Cyclopedia(item),
        &owner,
        &mut InventoryUi::default(),
    );
    assert!(commands.try_recv().is_ok());
    let panel = link.inspection_panel();
    assert!(panel.catalogue_open);
    assert_eq!(panel.catalogue_definition, "42");

    outbox.bevy_proficiency_initialize();
    load_catalogue(&owner, &mut commands, &outbox, 42)?;
    choose(
        Control::Proficiency(item),
        &owner,
        &mut InventoryUi::default(),
    );
    assert!(link.weapon_proficiency_is_open());
    assert_eq!(link.weapon_proficiency_panel().weapon, 42);
    Ok(())
}

#[test]
fn item_menu_admits_only_applicable_primary_actions_and_measures_them() -> TestResult {
    use super::super::extras::MenuKind;
    let (_, _, _, slot, _) = fixture()?;
    for (kind, expected) in [
        (
            MenuKind::Container,
            vec!["Look", "Open", "Open in New Window"],
        ),
        (
            MenuKind::Targeted,
            vec!["Look", "Use with ...", "Use rune ..."],
        ),
        (MenuKind::Ordinary, vec!["Look", "Use"]),
        (
            MenuKind::Unknown,
            vec![
                "Look",
                "Use",
                "Use with ...",
                "Use rune ...",
                "Open",
                "Open in New Window",
            ],
        ),
    ] {
        let more = ItemExtras {
            kind,
            ..Default::default()
        };
        let extra = (false, false, false);
        let entries = menu_entries(slot, extra, None, more);
        let names = entries
            .iter()
            .filter_map(|(row, _)| match row {
                popup::Item::Entry { label, .. } => Some(label.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(names, expected);
        let count = names.len() as f32;
        assert_eq!(
            menu_height(slot, extra, None, more),
            8. + count * popup::ENTRY_HEIGHT + (count - 1.) * popup::ENTRY_SPACING
        );
    }
    Ok(())
}
