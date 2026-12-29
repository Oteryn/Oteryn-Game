//! Using a door or a quest chest: the click names the topmost map object of the tile.
use super::{
    gestures::{hold, position, press, release, scheme, sent},
    *,
};
use crate::play::MouseScheme;
use oteryn_client_runtime::world_interaction::{Action, Command, Selection, Target};
use oteryn_session::world_map::{
    MapDefinition, MapItem, MapOrigin, MapTile, MapViewHeader, WorldMapViewSnapshot,
};
use std::num::NonZeroU32;
use winit::keyboard::ModifiersState;

/// The tile with ground, a rug and the door or chest on top.
const OBJECT: (i32, i32) = (101, 99);
const CONTENT: [u8; 32] = [1; 32];
const BUNDLE: [u8; 32] = [2; 32];
const TOP_ORDINAL: u8 = 2;
const TOP_REVISION: u64 = 9;

fn furnished(
    outbox: &crate::play::Outbox,
    _: &crate::play::PlayLink,
    view: &mut PlayView,
) -> TestResult {
    outbox.bevy_target_walk_selected();
    outbox.bevy_world_look_selected();
    view.set_live_map(&furnished_map()?)?;
    Ok(())
}
fn furnished_map() -> Result<WorldMapViewSnapshot, Box<dyn std::error::Error>> {
    let item = |definition, ordinal, object_revision| MapItem {
        definition,
        count: 1,
        sub_type: 0,
        origin: MapOrigin::BaseOrdinal {
            ordinal,
            object_revision,
        },
        appearance_id: 0,
    };
    let rug = NonZeroU32::new(41).ok_or("rug")?;
    let top = NonZeroU32::new(42).ok_or("top")?;
    Ok(WorldMapViewSnapshot {
        header: MapViewHeader {
            content_generation: CONTENT,
            bundle_digest: BUNDLE,
            reset_epoch: 5,
            origin: position(100, 100),
            first_visible_floor: gestures::FLOOR,
        },
        tiles: vec![MapTile {
            position: position(OBJECT.0, OBJECT.1),
            items: vec![
                item(MapDefinition::Terrain(NonZeroU32::MIN), 0, 0),
                item(MapDefinition::Item(rug), 1, 3),
                item(MapDefinition::Item(top), TOP_ORDINAL, TOP_REVISION),
            ],
            more: false,
            ground_speed: 150,
        }],
    })
}

/// The placement key: the bundle, then x, y, floor and ordinal, big-endian.
fn use_topmost() -> Result<Vec<PlayCommand>, Box<dyn std::error::Error>> {
    on_topmost(Action::Use)
}

fn on_topmost(action: Action) -> Result<Vec<PlayCommand>, Box<dyn std::error::Error>> {
    let mut placement = BUNDLE.to_vec();
    placement.extend_from_slice(&u32::try_from(OBJECT.0)?.to_be_bytes());
    placement.extend_from_slice(&u16::try_from(OBJECT.1)?.to_be_bytes());
    placement.push(u8::try_from(gestures::FLOOR)?);
    placement.push(TOP_ORDINAL);
    Ok(vec![PlayCommand::WorldContext(Command {
        target: Target::Object(
            oteryn_client_runtime::world_interaction::world_object::WorldObjectTarget {
                placement,
                expected_revision: TOP_REVISION,
            },
        ),
        action,
        selection: Some(Selection {
            position: position(OBJECT.0, OBJECT.1),
            binding: Some((CONTENT, BUNDLE, 5)),
        }),
    })])
}

#[test]
fn a_control_left_click_uses_the_topmost_object_of_the_tile() -> TestResult {
    let mut f = fixture_with(1., false, false, furnished)?;
    hold(&mut f, ModifiersState::CONTROL);
    press(&mut f, OBJECT, MouseButton::Left)?;
    release(&mut f, OBJECT, MouseButton::Left)?;
    assert_eq!(sent(&mut f)?, use_topmost()?);
    Ok(())
}

#[test]
fn a_classic_right_click_uses_the_topmost_object_of_the_tile() -> TestResult {
    let mut f = fixture_with(1., false, false, furnished)?;
    scheme(&mut f, MouseScheme::Classic);
    press(&mut f, OBJECT, MouseButton::Right)?;
    release(&mut f, OBJECT, MouseButton::Right)?;
    assert_eq!(sent(&mut f)?, use_topmost()?);
    Ok(())
}

/// Both buttons down on one tile, then up in either order. The reference looks once and drops the
/// click of the button that is still down (`gameinterface.lua:1507`).
fn both_buttons(last_up: MouseButton) -> Result<Vec<PlayCommand>, Box<dyn std::error::Error>> {
    let first_up = if last_up == MouseButton::Left {
        MouseButton::Right
    } else {
        MouseButton::Left
    };
    let mut f = fixture_with(1., false, false, furnished)?;
    scheme(&mut f, MouseScheme::Classic);
    press(&mut f, OBJECT, MouseButton::Left)?;
    press(&mut f, OBJECT, MouseButton::Right)?;
    release(&mut f, OBJECT, first_up)?;
    release(&mut f, OBJECT, last_up)?;
    sent(&mut f)
}

#[test]
fn classic_left_and_right_together_look_once_when_left_goes_up_first() -> TestResult {
    assert_eq!(both_buttons(MouseButton::Right)?, on_topmost(Action::Look)?);
    Ok(())
}

#[test]
fn classic_left_and_right_together_look_once_when_right_goes_up_first() -> TestResult {
    assert_eq!(both_buttons(MouseButton::Left)?, on_topmost(Action::Look)?);
    Ok(())
}

#[test]
fn a_plain_left_click_on_a_furnished_tile_walks_there() -> TestResult {
    for preset in [MouseScheme::Regular, MouseScheme::Classic] {
        let mut f = fixture_with(1., false, false, furnished)?;
        scheme(&mut f, preset);
        press(&mut f, OBJECT, MouseButton::Left)?;
        release(&mut f, OBJECT, MouseButton::Left)?;
        assert_eq!(
            sent(&mut f)?,
            vec![PlayCommand::TargetWalk(position(OBJECT.0, OBJECT.1))],
            "{preset:?}"
        );
    }
    Ok(())
}

fn world_commands(f: &mut Fixture) -> Result<Vec<PlayCommand>, Box<dyn std::error::Error>> {
    let mut commands = sent(f)?;
    commands.retain(|command| matches!(command, PlayCommand::WorldContext(_)));
    Ok(commands)
}

#[test]
fn plain_clicks_do_not_change_what_a_control_click_uses() -> TestResult {
    let mut f = fixture_with(1., false, false, furnished)?;
    for _ in 0..2 {
        press(&mut f, OBJECT, MouseButton::Left)?;
        release(&mut f, OBJECT, MouseButton::Left)?;
    }
    hold(&mut f, ModifiersState::CONTROL);
    press(&mut f, OBJECT, MouseButton::Left)?;
    release(&mut f, OBJECT, MouseButton::Left)?;
    assert_eq!(world_commands(&mut f)?, use_topmost()?);
    Ok(())
}

#[test]
fn a_second_use_goes_out_before_the_answer_to_the_first() -> TestResult {
    let mut f = fixture_with(1., false, false, furnished)?;
    hold(&mut f, ModifiersState::CONTROL);
    for _ in 0..2 {
        press(&mut f, OBJECT, MouseButton::Left)?;
        release(&mut f, OBJECT, MouseButton::Left)?;
        assert_eq!(world_commands(&mut f)?, use_topmost()?);
    }
    Ok(())
}

/// A roof one floor up is drawn over the furnished tile.
fn roofed(
    outbox: &crate::play::Outbox,
    _: &crate::play::PlayLink,
    view: &mut PlayView,
) -> TestResult {
    outbox.bevy_world_look_selected();
    let roof = NonZeroU32::new(43).ok_or("roof")?;
    let mut map = furnished_map()?;
    map.header.first_visible_floor = gestures::FLOOR - 1;
    let mut tile = map.tiles[0].clone();
    // A floor up lies one tile further to the south-east on the screen.
    tile.position = oteryn_session::ActorPosition {
        x: OBJECT.0 + 1,
        y: OBJECT.1 + 1,
        floor: gestures::FLOOR - 1,
    };
    tile.items = vec![MapItem {
        definition: MapDefinition::Item(roof),
        count: 1,
        sub_type: 0,
        origin: MapOrigin::Handle(77.try_into()?),
        appearance_id: 0,
    }];
    map.tiles.push(tile);
    view.set_live_map(&map)?;
    Ok(())
}

#[test]
fn a_look_names_the_thing_seen_on_another_floor() -> TestResult {
    let mut f = fixture_with(1., false, false, roofed)?;
    hold(&mut f, ModifiersState::SHIFT);
    press(&mut f, OBJECT, MouseButton::Left)?;
    release(&mut f, OBJECT, MouseButton::Left)?;
    let commands = sent(&mut f)?;
    let [PlayCommand::WorldContext(command)] = commands.as_slice() else {
        return Err(format!("expected one look, got {commands:?}").into());
    };
    assert_eq!(command.action, Action::Look);
    assert_eq!(command.target, Target::Item(77.try_into()?));
    assert_eq!(
        command
            .selection
            .as_ref()
            .map(|selection| selection.position),
        Some(oteryn_session::ActorPosition {
            x: OBJECT.0 + 1,
            y: OBJECT.1 + 1,
            floor: gestures::FLOOR - 1,
        })
    );
    Ok(())
}
