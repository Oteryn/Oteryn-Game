//! Unusable slots, worn items and the picture of a dragged button, over the whole client.
use super::player_assignment::{backpack, show_bar, spells};
use super::*;
use crate::{
    bevy_shell::click_harness::{Client, SIZES, TestResult, scenario},
    play::{BarAction, ItemUseMode, Outbox, PlayLink},
};
use oteryn_session::{
    ActorVitals, AppliedDelta, CharacterInventory, ItemEntry, SessionEvent,
    item_movement::{EquipmentSlot, EquippedItem},
};

fn greyed(app: &mut App, wanted: usize) -> bool {
    let world = app.world_mut();
    world
        .query::<(&SlotGrey, &Node)>()
        .iter(world)
        .any(|(slot, node)| slot.0 == wanted && node.display == Display::Flex)
}

fn held_down(app: &mut App, wanted: usize) -> bool {
    slot(app, wanted).is_ok_and(|slot| app.world().get::<bevy::ui::Checked>(slot).is_some())
}

fn mana(outbox: &Outbox, revision: u64, mana: u32) {
    outbox.push(vec![SessionEvent::ActorVitals(AppliedDelta {
        server_sequence: revision,
        base_revision: revision - 1,
        new_revision: revision,
        value: ActorVitals {
            health: 100,
            max_health: 100,
            mana,
            max_mana: 100,
            ..default()
        },
    })]);
}

/// The dots of the veil stay one screen pixel at every size of the bars.
#[test]
fn the_veil_of_an_unusable_slot_is_tiled_and_never_stretched() {
    let mut world = World::new();
    let shade = world.spawn_empty().id();
    let mut queue = bevy::ecs::world::CommandQueue::default();
    let picture = Handle::default();
    docks::veil(
        &mut Commands::new(&mut queue, &world),
        shade,
        Some(&picture),
    );
    queue.apply(&mut world);
    assert!(world.get::<ImageNode>(shade).is_some_and(|image| matches!(
        image.image_mode,
        bevy::ui::widget::NodeImageMode::Tiled {
            tile_x: true,
            tile_y: true,
            stretch_value: 1.,
        }
    )));
}

/// `updateButtonState`: Light Healing costs 20 mana.
#[test]
fn a_spell_slot_is_grey_only_while_the_mana_is_too_low() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |owner, outbox| {
            spells(outbox)?;
            assert!(show_bar(owner)?.assign_spell_slot(0, Some(71)));
            Ok(())
        })?;
        for (revision, points, grey) in [(1, 19, true), (2, 20, false), (3, 0, true)] {
            mana(&client.outbox, revision, points);
            client.wait(&format!("{points} mana"), |app| greyed(app, 0) == grey)?;
        }
        assert!(!greyed(&mut client.app, 1), "an empty slot is grey");
        Ok(())
    })
}

fn carry(outbox: &Outbox, worn: bool, carried: bool) -> TestResult {
    let ring = |handle: u64| -> TestResult<ItemEntry> {
        Ok(ItemEntry {
            appearance_id: 266,
            handle: handle.try_into()?,
            item_definition_ref: 42.try_into()?,
            count: 1.try_into()?,
            sub_type: 0,
        })
    };
    PlayLink::bevy_items_fixture(
        outbox,
        Some(CharacterInventory {
            main_backpack: None,
            entries: if carried { vec![ring(7)?] } else { Vec::new() },
            equipment: if worn {
                vec![EquippedItem {
                    slot: EquipmentSlot::Ring,
                    item: ring(8)?,
                }]
            } else {
                Vec::new()
            },
        }),
        None,
        false,
        true,
    );
    Ok(())
}

#[test]
fn an_item_slot_greys_at_no_items_and_stays_down_while_the_item_is_worn() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |owner, outbox| {
            carry(outbox, false, true)?;
            outbox.bevy_hotkey_equip_items(vec![42]);
            let link = show_bar(owner)?;
            assert!(link.assign_bar_action(
                0,
                BarAction::Equip {
                    definition: 42.try_into()?,
                    upgrade_tier: 0,
                }
            ));
            assert!(link.assign_bar_action(
                1,
                BarAction::Use {
                    definition: 42.try_into()?,
                    sub_type: None,
                    mode: ItemUseMode::Use,
                }
            ));
            Ok(())
        })?;
        for (worn, carried, grey) in [
            (false, true, false),
            (true, false, false),
            (false, false, true),
        ] {
            carry(&client.outbox, worn, carried)?;
            client.wait(&format!("worn {worn}, carried {carried}"), |app| {
                greyed(app, 0) == grey
                    && greyed(app, 1) == grey
                    && held_down(app, 0) == worn
                    && !held_down(app, 1)
            })?;
        }
        Ok(())
    })
}

fn picture(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query_filtered::<Entity, With<drag_picture::SlotPicture>>()
        .iter(world)
        .next()
}

fn bordered(app: &mut App) -> Vec<usize> {
    let world = app.world_mut();
    world
        .query_filtered::<&ActionControl, With<Outline>>()
        .iter(world)
        .filter_map(|control| match control {
            ActionControl::Slot(slot) => Some(*slot),
            _ => None,
        })
        .collect()
}

/// `onDragMove` of `ActionButtonLogic.lua`.
#[test]
fn a_dragged_slot_follows_the_pointer_and_its_target_has_a_white_border() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |owner, outbox| {
            backpack(owner, outbox)?;
            // A new bar starts with a spell in slot 4.
            assert!(show_bar(owner)?.assign_spell_slot(3, None));
            assert!(show_bar(owner)?.assign_bar_action(
                0,
                BarAction::Text {
                    text: "hello".into(),
                    send_automatically: true,
                }
            ));
            Ok(())
        })?;
        client.hold_drag(
            ("slot 1", |app: &mut App| slot(app, 0).ok()),
            ("slot 4", |app: &mut App| slot(app, 3).ok()),
        )?;
        client.wait("the picture and the border", |app| {
            picture(app).is_some() && bordered(app) == [3]
        })?;
        client.drop_held()?;
        client.wait("the swap without a picture", |app| {
            picture(app).is_none()
                && bordered(app).is_empty()
                && app
                    .world()
                    .non_send::<HostOwner>()
                    .play
                    .as_ref()
                    .is_some_and(|play| play.link.slot_filled(3) && !play.link.slot_filled(0))
        })?;

        // An empty button cannot be dragged.
        client.hold_drag(
            ("slot 1", |app: &mut App| slot(app, 0).ok()),
            ("slot 4", |app: &mut App| slot(app, 3).ok()),
        )?;
        client.app.update();
        assert!(picture(&mut client.app).is_none());
        client.drop_held()?;
        client.app.update();
        assert!(client.link()?.slot_filled(3));
        Ok(())
    })
}
