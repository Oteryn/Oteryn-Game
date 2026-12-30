//! The player assigns a spell and an item to the bar, over the whole client.
use super::*;
use crate::{
    bevy_shell::click_harness::{
        Client, SIZES, TestResult,
        player_keys::{PlayerKey, button_captioned, creature},
        scenario,
    },
    combat_input::{CombatCommand, PlayCommand},
    play::{Outbox, PlayLink},
};
use oteryn_client_runtime::{
    container_tree::{ContainerView, ContainerViews},
    world_interaction::{Action, Command, Selection, Target},
};
use oteryn_session::{
    CharacterInventory, ItemEntry,
    spell_catalog::{SpellCatalogEntry, encode_catalog},
};

/// The carried item the player drags; another item lies before it.
pub(super) const POTION: u64 = 8;
const BACKPACK: u64 = 50;

pub(super) fn show_bar(owner: &HostOwner) -> TestResult<&PlayLink> {
    let link = &owner.play.as_ref().ok_or("play")?.link;
    assert!(link.bar_gesture(BarGesture::Configure {
        bar: 0,
        dock: crate::play::BarDock::Bottom,
        enabled: true,
        locked: false,
    }));
    Ok(link)
}

pub(super) fn spells(outbox: &Outbox) -> TestResult {
    let entries = [
        (71, "Light Healing", "exura"),
        (72, "Haste", "utani hur"),
        (73, "Light", "utevo lux"),
    ]
    .map(|(cast_index, name, words)| SpellCatalogEntry {
        cast_index,
        name: name.into(),
        words: words.into(),
        level: 8,
        mana: 20,
        mana_percent: false,
        soul: 0,
        learned: true,
        available: true,
        cooldown_groups: vec![2],
        rune_item: None,
        needs_direction: None,
        target_or_direction: None,
    });
    let payload = encode_catalog(&entries).map_err(|error| format!("{error:?}"))?;
    outbox.bevy_journal_catalogue(payload)?;
    Ok(())
}

/// An open backpack with two carried items; the potion is the second.
pub(super) fn backpack(owner: &mut HostOwner, outbox: &Outbox) -> TestResult {
    backpack_with(owner, outbox, [(7, 42, 0), (POTION, 43, 0)])
}

/// An open backpack with these items: handle, definition and subtype.
fn backpack_with(
    owner: &mut HostOwner,
    outbox: &Outbox,
    [first, second]: [(u64, u32, u32); 2],
) -> TestResult {
    // The battle list would share the sidebar's height with the container.
    owner
        .settings
        .preferences
        .visible_panels
        .retain(|panel| panel != "battle");
    let item = |(handle, definition, sub_type): (u64, u32, u32)| -> TestResult<ItemEntry> {
        Ok(ItemEntry {
            appearance_id: 0,
            handle: handle.try_into()?,
            item_definition_ref: definition.try_into()?,
            count: 1.try_into()?,
            sub_type,
        })
    };
    PlayLink::bevy_items_fixture(
        outbox,
        Some(CharacterInventory {
            // The open container is this backpack, so its items are carried.
            main_backpack: Some(item((BACKPACK, 44, 0))?),
            entries: Vec::new(),
            equipment: Vec::new(),
        }),
        Some(ContainerViews {
            views: vec![ContainerView {
                view_id: 0,
                container_handle: BACKPACK.try_into()?,
                parent_handle: None,
                capacity: 8,
                entries: vec![item(first)?, item(second)?],
                browse: None,
            }],
        }),
        false,
        true,
    );
    Ok(())
}

#[test]
fn spell_picked_from_the_slot_menu_is_shown_and_cast_only_by_its_slot() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |owner, outbox| {
                show_bar(owner)?;
                spells(outbox)
            })?;
            client.drain();
            client.player_right_click("slot 2", |app| slot(app, 1).ok())?;
            client.click("Assign Spell", |app| button_captioned(app, "Assign Spell"))?;
            client.click("the Haste row", |app| button_captioned(app, "Haste"))?;
            assert!(
                !client.link()?.spell_slot_tooltips()[1].contains("Haste"),
                "the row alone already assigned the spell"
            );
            client.click("Ok", |app| button_captioned(app, "Ok"))?;
            client.wait("the editor closed", |app| {
                !app.world().resource::<editor::EditorState>().active()
            })?;
            let tooltips = client.link()?.spell_slot_tooltips();
            let shown = tooltips.get(1).ok_or("slot 2")?;
            assert!(shown.contains("Haste"), "{shown}");
            while let Ok(command) = client.commands.try_recv() {
                assert!(
                    !matches!(command, PlayCommand::Combat(_)),
                    "the assignment cast {command:?}"
                );
            }

            client.click("slot 2", |app| slot(app, 1).ok())?;
            let cast = client.command("combat", |command| match command {
                PlayCommand::Combat(command) => Some(command),
                _ => None,
            })?;
            assert_eq!(cast, CombatCommand::Cast(72.try_into()?));
        }
        Ok(())
    })
}

#[test]
fn item_dragged_to_a_slot_stays_carried_and_is_used_by_the_slot_key() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |owner, outbox| {
            assert!(show_bar(owner)?.bind_action_key(4, "F5"));
            backpack(owner, outbox)
        })?;
        client.drain();
        client.drag(
            ("the potion", |app: &mut App| {
                let world = app.world_mut();
                world
                    .query::<(Entity, &super::super::super::ItemDragSource)>()
                    .iter(world)
                    .find(|(_, source)| source.item.handle.get() == POTION)
                    .map(|(entity, _)| entity)
            }),
            ("slot 5", |app: &mut App| slot(app, 4).ok()),
        )?;
        client.wait("the object window", |app| {
            button_captioned(app, "With crosshair").is_some()
        })?;
        assert!(
            !client.link()?.spell_slot_tooltips()[4].contains("43"),
            "the drop alone already assigned the potion"
        );
        client.click("With crosshair", |app| {
            button_captioned(app, "With crosshair")
        })?;
        client.click("Ok", |app| button_captioned(app, "Ok"))?;
        client.wait("the closed window", |app| {
            !app.world().resource::<editor::EditorState>().active()
        })?;
        let outbox = client.outbox.clone();
        while let Ok(command) = client.commands.try_recv() {
            assert!(
                outbox.fixture_item_move(&command).is_none()
                    && !matches!(command, PlayCommand::WorldContext(_)),
                "the drop sent {command:?}"
            );
        }
        assert!(client.link()?.item_movement().prompt.is_none());

        let target = creature(5, 102, 99);
        {
            let mut owner = client.app.world_mut().non_send_mut::<HostOwner>();
            let view = &mut owner.play.as_mut().ok_or("play")?.view;
            *view = view.clone().with_entities(vec![target])?;
        }
        client.player_key(PlayerKey::F5)?;
        assert!(client.link()?.use_with_armed(), "F5 did not use the slot");
        client.player_tile_click(target.position.x, target.position.y)?;
        let used = client.command("world context", |command| match command {
            PlayCommand::WorldContext(command) => Some(command),
            _ => None,
        })?;
        assert_eq!(
            used,
            Command {
                target: Target::Creature(target.entity),
                action: Action::UseOn(POTION.try_into()?),
                selection: Some(Selection {
                    position: target.position,
                    binding: None,
                }),
            }
        );
        Ok(())
    })
}

/// Two mugs of one definition: the slot uses the drink that was dropped last.
#[test]
fn another_subtype_dropped_on_a_slot_replaces_the_one_it_had() -> TestResult {
    const BEER: u64 = 7;
    const WATER: u64 = 8;
    scenario(|| {
        let mut client = Client::new(SIZES[0], |owner, outbox| {
            assert!(show_bar(owner)?.bind_action_key(4, "F5"));
            backpack_with(owner, outbox, [(BEER, 43, 3), (WATER, 43, 1)])
        })?;
        for mug in [BEER, WATER] {
            client.drag(
                ("the mug", |app: &mut App| {
                    let world = app.world_mut();
                    world
                        .query::<(Entity, &super::super::super::ItemDragSource)>()
                        .iter(world)
                        .find(|(_, source)| source.item.handle.get() == mug)
                        .map(|(entity, _)| entity)
                }),
                ("slot 5", |app: &mut App| slot(app, 4).ok()),
            )?;
            client.click("With crosshair", |app| {
                button_captioned(app, "With crosshair")
            })?;
            client.click("Ok", |app| button_captioned(app, "Ok"))?;
            client.wait("the closed window", |app| {
                !app.world().resource::<editor::EditorState>().active()
            })?;
        }
        let target = creature(5, 102, 99);
        {
            let mut owner = client.app.world_mut().non_send_mut::<HostOwner>();
            let view = &mut owner.play.as_mut().ok_or("play")?.view;
            *view = view.clone().with_entities(vec![target])?;
        }
        client.drain();
        client.player_key(PlayerKey::F5)?;
        client.player_tile_click(target.position.x, target.position.y)?;
        let used = client.command("world context", |command| match command {
            PlayCommand::WorldContext(command) => Some(command.action),
            _ => None,
        })?;
        assert_eq!(used, Action::UseOn(WATER.try_into()?));
        Ok(())
    })
}
