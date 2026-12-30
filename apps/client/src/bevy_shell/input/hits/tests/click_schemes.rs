//! What a click does under each control scheme, as in OTClient's `processMouseAction`.
use super::{
    gestures::{Checked, actor, hold, place, position, press, release, scheme, sent, tile_point},
    *,
};
use crate::{combat_input::CombatCommand, play::MouseScheme};
use oteryn_client_runtime::world_interaction::{Action, Target};
use oteryn_client_ui::quick_loot::decode_quick_loot_request;
use oteryn_session::{EntityDetail, EntityKind, EntityRef, WorldSpatialEntity};
use winit::keyboard::ModifiersState;

const TARGET: EntityRef = EntityRef {
    identity: [4; 16],
    generation: 8,
};
/// Where the creature, the NPC or the corpse is.
const THING: (i32, i32) = (102, 100);
const CORPSE: [u8; 16] = [1, 144, 0, 0, 0, 0, 112, 0, 128, 0, 0, 0, 0, 0, 0, 1];

fn monster(
    outbox: &crate::play::Outbox,
    _: &crate::play::PlayLink,
    view: &mut PlayView,
) -> TestResult {
    outbox.bevy_target_walk_selected();
    outbox.bevy_creature_push_selected();
    outbox.bevy_world_look_selected();
    place(view, actor(EntityKind::Creature, THING.0, THING.1))
}
fn player(
    outbox: &crate::play::Outbox,
    _: &crate::play::PlayLink,
    view: &mut PlayView,
) -> TestResult {
    outbox.bevy_target_walk_selected();
    place(view, actor(EntityKind::Player, THING.0, THING.1))
}
fn attacked(
    outbox: &crate::play::Outbox,
    link: &crate::play::PlayLink,
    view: &mut PlayView,
) -> TestResult {
    monster(outbox, link, view)?;
    outbox.bevy_hud_fixture(&[actor(EntityKind::Creature, THING.0, THING.1)], None);
    outbox.bevy_hud_target(TARGET);
    Ok(())
}
fn corpse(
    outbox: &crate::play::Outbox,
    _: &crate::play::PlayLink,
    view: &mut PlayView,
) -> TestResult {
    outbox.bevy_target_walk_selected();
    outbox.bevy_world_look_selected();
    place(
        view,
        WorldSpatialEntity {
            kind: EntityKind::Corpse,
            entity: EntityRef {
                identity: CORPSE,
                generation: 0,
            },
            detail: EntityDetail::Object {
                item_definition_ref: 42,
                quantity: 1,
                item_handle: Some(7.try_into()?),
            },
            ..actor(EntityKind::Creature, THING.0, THING.1)
        },
    )
}
fn near_npc(
    outbox: &crate::play::Outbox,
    _: &crate::play::PlayLink,
    view: &mut PlayView,
) -> TestResult {
    outbox.bevy_npc_dialogue_supported();
    outbox.bevy_world_look_selected();
    place(view, actor(EntityKind::Npc, 103, 100))
}
fn far_npc(
    outbox: &crate::play::Outbox,
    _: &crate::play::PlayLink,
    view: &mut PlayView,
) -> TestResult {
    outbox.bevy_npc_dialogue_supported();
    outbox.bevy_world_look_selected();
    place(view, actor(EntityKind::Npc, 104, 100))
}

/// One click on `tile`; the menu shows whether it opened one.
fn click(
    prepare: Prepare,
    preset: MouseScheme,
    held: ModifiersState,
    which: MouseButton,
    tile: (i32, i32),
) -> Checked<(Vec<PlayCommand>, bool)> {
    let mut f = fixture_with(1., false, false, prepare)?;
    click_in(&mut f, preset, held, which, tile)
}
fn click_in(
    f: &mut Fixture,
    preset: MouseScheme,
    held: ModifiersState,
    which: MouseButton,
    tile: (i32, i32),
) -> Checked<(Vec<PlayCommand>, bool)> {
    scheme(f, preset);
    hold(f, held);
    press(f, tile, which)?;
    release(f, tile, which)?;
    let commands = sent(f)?;
    Ok((
        commands,
        f.app.world().non_send::<HostOwner>().modal_active(),
    ))
}
fn world_action(commands: &[PlayCommand]) -> Checked<Action> {
    let [PlayCommand::WorldContext(command)] = commands else {
        return Err(format!("expected one use, got {commands:?}").into());
    };
    assert_eq!(command.target, Target::Item(7.try_into()?));
    Ok(command.action)
}

/// Presses in the middle of `tile` and releases that many pixels to the right.
fn shaky_click(f: &mut Fixture, tile: (i32, i32), pixels: f32) -> TestResult {
    press(f, tile, MouseButton::Left)?;
    let point = tile_point(f, tile.0, tile.1)? + Vec2::new(pixels, 0.);
    final_pointer(f, point)?;
    cursor(&mut f.app, f64::from(point.x), f64::from(point.y));
    f.app.world_mut().write_message(RawWinitWindowEvent {
        window_id: WindowId::dummy(),
        event: WindowEvent::MouseInput {
            device_id: DeviceId::dummy(),
            state: ElementState::Released,
            button: MouseButton::Left,
        },
    });
    f.app.update();
    Ok(())
}

#[test]
fn a_shaking_hand_still_clicks_and_four_pixels_are_a_drag() -> TestResult {
    let walk = vec![PlayCommand::TargetWalk(position(THING.0, THING.1))];
    for (pixels, expected) in [(3., walk), (5., vec![])] {
        let mut f = fixture_with(1., false, false, monster)?;
        shaky_click(&mut f, THING, pixels)?;
        assert_eq!(sent(&mut f)?, expected, "{pixels} pixels");
    }
    Ok(())
}

#[test]
fn a_drag_over_the_ground_does_not_walk() -> TestResult {
    let mut f = fixture_with(1., false, false, monster)?;
    press(&mut f, (103, 98), MouseButton::Left)?;
    let early = sent(&mut f)?;
    assert!(early.is_empty(), "the press alone acted: {early:?}");
    release(&mut f, (104, 98), MouseButton::Left)?;
    let commands = sent(&mut f)?;
    assert!(commands.is_empty(), "{commands:?}");
    Ok(())
}

#[test]
fn a_click_on_the_attacked_creature_stops_the_attack() -> TestResult {
    for (preset, held, which) in [
        (MouseScheme::Regular, ModifiersState::ALT, MouseButton::Left),
        (
            MouseScheme::Classic,
            ModifiersState::empty(),
            MouseButton::Right,
        ),
        (
            MouseScheme::LeftSmart,
            ModifiersState::empty(),
            MouseButton::Left,
        ),
    ] {
        let (commands, _) = click(attacked, preset, held, which, THING)?;
        assert_eq!(
            commands,
            vec![PlayCommand::StopAttacking(TARGET)],
            "{preset:?}"
        );
    }
    Ok(())
}

#[test]
fn the_smart_left_click_attacks_monsters_and_players() -> TestResult {
    for prepare in [monster as Prepare, player] {
        let (commands, _) = click(
            prepare,
            MouseScheme::LeftSmart,
            ModifiersState::empty(),
            MouseButton::Left,
            THING,
        )?;
        assert_eq!(
            commands,
            vec![PlayCommand::Combat(CombatCommand::Attack(TARGET))]
        );
    }
    Ok(())
}

#[test]
fn the_classic_right_click_and_the_smart_left_click_loot_a_corpse() -> TestResult {
    for (preset, which) in [
        (MouseScheme::Classic, MouseButton::Right),
        (MouseScheme::LeftSmart, MouseButton::Left),
    ] {
        let (commands, _) = click(corpse, preset, ModifiersState::empty(), which, THING)?;
        let [PlayCommand::ServerMechanic(command)] = commands.as_slice() else {
            return Err(format!("{preset:?}: expected quick loot, got {commands:?}").into());
        };
        assert_eq!(command.capability, 98, "{preset:?}");
        let request =
            decode_quick_loot_request(&command.payload).map_err(|error| format!("{error:?}"))?;
        assert_eq!(request.corpse, Some(CORPSE), "{preset:?}");
    }
    Ok(())
}

#[test]
fn a_classic_shift_right_click_opens_the_corpse_instead_of_looting_it() -> TestResult {
    let (commands, _) = click(
        corpse,
        MouseScheme::Classic,
        ModifiersState::SHIFT,
        MouseButton::Right,
        THING,
    )?;
    assert!(matches!(
        world_action(&commands)?,
        Action::Use | Action::Open
    ));
    Ok(())
}

#[test]
fn control_and_shift_open_a_corpse_in_every_scheme() -> TestResult {
    for preset in [
        MouseScheme::Regular,
        MouseScheme::Classic,
        MouseScheme::LeftSmart,
    ] {
        let held = ModifiersState::CONTROL | ModifiersState::SHIFT;
        let (commands, menu) = click(corpse, preset, held, MouseButton::Left, THING)?;
        assert!(
            matches!(world_action(&commands)?, Action::Use | Action::Open),
            "{preset:?}"
        );
        assert!(!menu, "{preset:?}");
    }
    Ok(())
}

#[test]
fn the_smart_control_click_opens_a_corpse_and_shows_the_menu_of_anything_else() -> TestResult {
    let smart = |prepare: Prepare| {
        click(
            prepare,
            MouseScheme::LeftSmart,
            ModifiersState::CONTROL,
            MouseButton::Left,
            THING,
        )
    };
    let (commands, menu) = smart(corpse)?;
    assert!(matches!(
        world_action(&commands)?,
        Action::Use | Action::Open
    ));
    assert!(!menu);
    let (commands, menu) = smart(monster)?;
    assert!(commands.is_empty(), "{commands:?}");
    assert!(menu);
    Ok(())
}

/// "Talk on right click" of the control options; classic controls always talk.
#[test]
fn a_right_click_greets_a_near_npc_only_with_the_option() -> TestResult {
    for (option, prepare, tile, greets) in [
        (false, near_npc as Prepare, (103, 100), false),
        (true, near_npc as Prepare, (103, 100), true),
        (true, far_npc as Prepare, (104, 100), false),
    ] {
        let mut f = fixture_with(1., false, false, prepare)?;
        f.app
            .world_mut()
            .non_send_mut::<HostOwner>()
            .settings
            .preferences
            .controls
            .talk_on_right_click = option;
        let (commands, menu) = click_in(
            &mut f,
            MouseScheme::Regular,
            ModifiersState::empty(),
            MouseButton::Right,
            tile,
        )?;
        let said = commands
            .iter()
            .any(|command| matches!(command, PlayCommand::NpcTalk(talk) if talk.text == "hi"));
        assert_eq!((said, menu), (greets, !greets), "option {option}, {tile:?}");
    }
    Ok(())
}

/// A left click talks to an NPC in reach at once. Out of reach it says so, and nobody walks.
#[test]
fn a_left_click_greets_a_near_npc_and_does_not_walk_to_a_far_one() -> TestResult {
    for preset in [MouseScheme::Regular, MouseScheme::LeftSmart] {
        for (prepare, tile, near) in [
            (near_npc as Prepare, (103, 100), true),
            (far_npc as Prepare, (104, 100), false),
        ] {
            let mut f = fixture_with(1., false, false, prepare)?;
            let none = ModifiersState::empty();
            let (commands, menu) = click_in(&mut f, preset, none, MouseButton::Left, tile)?;
            let said = matches!(
                commands.as_slice(),
                [PlayCommand::NpcTalk(talk)] if talk.text == "hi"
            );
            assert_eq!((said, menu), (near, false), "{preset:?}: {commands:?}");
            assert!(near || commands.is_empty(), "{preset:?}: {commands:?}");
            let owner = f.app.world().non_send::<HostOwner>();
            let notices = owner
                .play
                .as_ref()
                .ok_or("play")?
                .link
                .take_window_notices();
            assert_eq!(notices.is_empty(), near, "{preset:?}");
        }
    }
    Ok(())
}
