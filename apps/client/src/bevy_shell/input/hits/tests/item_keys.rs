//! Item keys: equip, loot nearby corpses, and use an item on oneself, the target or the crosshair.
use super::{
    gestures::{Checked, actor, position, press, release, sent, sent_at_once},
    *,
};
use crate::play::{BarAction, CustomAction, ItemUseMode, ObjectTarget};
use oteryn_client_runtime::{
    raw_feature::{CommandStatus, GatedCommandResult},
    world_interaction::{Action, Command, Selection, Target},
};
use oteryn_input_actions::{Modifier, Modifiers};
use oteryn_session::{EntityDetail, EntityKind, EntityRef, WorldSpatialEntity};
use std::num::NonZeroU32;

/// The ring the equip key names.
const RING: u32 = 3031;

fn equip_known(
    outbox: &crate::play::Outbox,
    _: &crate::play::PlayLink,
    _: &mut PlayView,
) -> TestResult {
    outbox.bevy_equip_capabilities(false);
    outbox.bevy_hotkey_equip_items(vec![RING]);
    Ok(())
}

/// The one server mechanic sent: its capability, command and payload.
fn only_mechanic(f: &mut Fixture) -> Checked<(u32, u32, Vec<u8>)> {
    let mut commands = sent_at_once(f).into_iter();
    match (commands.next(), commands.next()) {
        (Some(PlayCommand::ServerMechanic(command)), None) => {
            Ok((command.capability, command.command_type, command.payload))
        }
        other => Err(format!("not exactly one server mechanic: {other:?}").into()),
    }
}

/// The server decides between putting on and taking off, so every press sends the same request.
#[test]
fn the_equip_key_sends_one_equip_request_for_each_press() -> TestResult {
    let mut f = fixture_with(1., false, false, equip_known)?;
    bind_hotkey(
        &mut f,
        CustomAction::Object {
            definition: RING,
            sub_type: 0,
            target: ObjectTarget::Equip,
        },
    )?;
    for command_id in 1..=2 {
        press_hotkey(&mut f)?;
        assert_eq!(
            only_mechanic(&mut f)?,
            (179, 348, RING.to_be_bytes().to_vec()),
            "press {command_id}"
        );
        f.outbox.bevy_hotkey_equip_result(&GatedCommandResult {
            command_id,
            server_sequence: command_id,
            status: CommandStatus::Accepted,
            payload: vec![8, 1],
        });
    }
    Ok(())
}

fn corpses_beside_the_player(
    _: &crate::play::Outbox,
    _: &crate::play::PlayLink,
    view: &mut PlayView,
) -> TestResult {
    let corpse = |id: u8, x, y| WorldSpatialEntity {
        entity: EntityRef {
            identity: [id; 16],
            generation: 1,
        },
        detail: EntityDetail::Object {
            item_definition_ref: 42,
            quantity: 1,
            item_handle: None,
        },
        ..actor(EntityKind::Corpse, x, y)
    };
    *view = view
        .clone()
        .with_entities(vec![corpse(1, 101, 100), corpse(2, 99, 101)])?;
    Ok(())
}

/// The server knows which corpses are near: one request loots them all.
#[test]
fn the_loot_key_asks_once_for_everything_nearby() -> TestResult {
    use oteryn_protocol_oteryn::quick_loot::{QuickLootAction, decode_quick_loot_request};
    const Q: u16 = 20;
    let mut f = fixture_with(1., false, false, corpses_beside_the_player)?;
    let alt = Modifiers::one(Modifier::Alt);
    for (pressed, repeat) in [(true, false), (true, true), (false, false)] {
        press_key(&mut f, chord(Q, alt, pressed, repeat))?;
    }
    let (capability, command_type, payload) = only_mechanic(&mut f)?;
    assert_eq!((capability, command_type), (98, 114));
    let request =
        decode_quick_loot_request(&payload).map_err(|error| format!("request: {error:?}"))?;
    assert_eq!(request.action, QuickLootAction::LootAll);
    assert_eq!(request.corpse, None);
    Ok(())
}

/// The intense healing rune, by its number in the item data.
const HEALING_RUNE: u32 = 3152;
const RUNE_HANDLE: u64 = 8;
const TARGET_TILE: (i32, i32) = (102, 99);
/// The three slots and the key of each: Super+Alt+F9, F10 and F11.
const MODES: [(ItemUseMode, &str, u16); 3] = [
    (ItemUseMode::SelfActor, "SUPER+ALT+F9", 66),
    (ItemUseMode::Target, "SUPER+ALT+F10", 67),
    (ItemUseMode::Cursor, "SUPER+ALT+F11", 68),
];

fn me() -> WorldSpatialEntity {
    let mut me = actor(EntityKind::Player, 100, 100);
    me.entity.identity = [1; 16];
    me
}
fn target() -> WorldSpatialEntity {
    actor(EntityKind::Creature, TARGET_TILE.0, TARGET_TILE.1)
}

/// The player carries healing runes, fights the target and has one slot for each way to use them.
fn three_rune_slots(
    outbox: &crate::play::Outbox,
    link: &crate::play::PlayLink,
    view: &mut PlayView,
) -> TestResult {
    let definition = crate::play::Outbox::bevy_item_definition(HEALING_RUNE)
        .and_then(NonZeroU32::new)
        .ok_or("the item data has no such rune")?;
    let carried = oteryn_session::ItemEntry {
        appearance_id: 0,
        handle: RUNE_HANDLE.try_into()?,
        item_definition_ref: definition,
        count: NonZeroU32::MIN,
        sub_type: 0,
    };
    crate::play::PlayLink::bevy_items_fixture(
        outbox,
        Some(oteryn_session::CharacterInventory {
            main_backpack: None,
            entries: vec![carried],
            equipment: vec![],
        }),
        Some(Default::default()),
        false,
        true,
    );
    outbox.bevy_target_walk_selected();
    outbox.bevy_own_actor(me());
    outbox.bevy_hud_fixture(&[target()], None);
    outbox.bevy_hud_target(target().entity);
    gestures::place(view, target())?;
    for (slot, (mode, chord, _)) in MODES.into_iter().enumerate() {
        let action = BarAction::Use {
            definition,
            sub_type: None,
            mode,
        };
        if !link.assign_bar_action(slot, action) || !link.bind_action_key(slot, chord) {
            return Err(format!("slot {slot} was not set").into());
        }
    }
    Ok(())
}

/// The fixture after one press and release of the key of `MODES[slot]`.
fn slot_pressed(slot: usize) -> Checked<Fixture> {
    let mut f = fixture_with(1., false, false, three_rune_slots)?;
    let held = Modifiers::one(Modifier::Super).with(Modifier::Alt);
    for pressed in [true, false] {
        press_key(&mut f, chord(MODES[slot].2, held, pressed, false))?;
    }
    Ok(f)
}

fn rune_on(creature: &WorldSpatialEntity) -> Checked<Vec<PlayCommand>> {
    Ok(vec![PlayCommand::WorldContext(Command {
        target: Target::Creature(creature.entity),
        action: Action::UseOn(RUNE_HANDLE.try_into()?),
        selection: Some(Selection {
            position: creature.position,
            binding: None,
        }),
    })])
}

#[test]
fn a_healing_rune_slot_for_oneself_heals_the_player_not_the_target() -> TestResult {
    let mut f = slot_pressed(0)?;
    assert_eq!(sent(&mut f)?, rune_on(&me())?);
    assert!(!armed(f.app.world().non_send::<HostOwner>())?);
    Ok(())
}

#[test]
fn a_healing_rune_slot_for_the_target_heals_the_target_not_the_player() -> TestResult {
    let mut f = slot_pressed(1)?;
    assert_eq!(sent(&mut f)?, rune_on(&target())?);
    assert!(!armed(f.app.world().non_send::<HostOwner>())?);
    Ok(())
}

#[test]
fn a_healing_rune_slot_with_the_crosshair_waits_for_the_clicked_creature() -> TestResult {
    let mut f = slot_pressed(2)?;
    let early = sent(&mut f)?;
    assert!(early.is_empty(), "the key alone used the rune: {early:?}");
    assert!(armed(f.app.world().non_send::<HostOwner>())?);
    assert_eq!(target().position, position(TARGET_TILE.0, TARGET_TILE.1));
    press(&mut f, TARGET_TILE, MouseButton::Left)?;
    release(&mut f, TARGET_TILE, MouseButton::Left)?;
    assert_eq!(sent(&mut f)?, rune_on(&target())?);
    assert!(!armed(f.app.world().non_send::<HostOwner>())?);
    Ok(())
}

/// Slot 1 moved to Ctrl+F1 and its old key F1 went to slot 5.
#[test]
fn a_moved_slot_key_casts_its_own_slot_and_not_the_new_owner_of_the_old_key() -> TestResult {
    let mut f = fixture_with(1., false, false, |_, link, _| {
        let mut fields = vec![String::new(); 12];
        fields[0] = "71".into();
        fields[4] = "72".into();
        if !link.spell_bar_bind(&fields) {
            return Err("the slots were not set".into());
        }
        Ok(())
    })?;
    {
        let mut owner = f.app.world_mut().non_send_mut::<HostOwner>();
        let owner = &mut *owner;
        let mut preferences = owner.settings.preferences.clone();
        preferences.rebind("local-spell-action-bar-spell-1", "CTRL+F1")?;
        preferences.take_chord("local-spell-action-bar-spell-5", "F1")?;
        owner.settings.apply(preferences);
        let link = &owner.play.as_ref().ok_or("play")?.link;
        owner.settings.sync_bar_actions(link);
    }
    let ctrl = Modifiers::one(Modifier::Control);
    for (held, spell) in [(ctrl, 71_u32), (Modifiers::NONE, 72)] {
        for pressed in [true, false] {
            press_key(&mut f, chord(58, held, pressed, false))?;
        }
        assert_eq!(
            sent(&mut f)?,
            [PlayCommand::Combat(
                crate::combat_input::CombatCommand::Cast(spell.try_into()?)
            )]
        );
    }
    Ok(())
}

#[test]
fn a_cursor_spell_is_put_down_when_the_window_loses_the_focus() -> TestResult {
    let mut f = fixture_with(1., false, false, arm_cursor_spell)?;
    assert!(armed(f.app.world().non_send::<HostOwner>())?);
    f.app.world_mut().write_message(RawWinitWindowEvent {
        window_id: WindowId::dummy(),
        event: WindowEvent::Focused(false),
    });
    f.app.update();
    assert!(!armed(f.app.world().non_send::<HostOwner>())?);
    Ok(())
}
