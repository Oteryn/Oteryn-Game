//! What the player does last wins: an attack or a use ends the walks clicked before it, and a
//! click is about the creature that it went down on.
use super::{
    gestures::{Checked, actor, hold, place, position, press, release, scheme, sent},
    *,
};
use crate::{combat_input::CombatCommand, play::MouseScheme};
use oteryn_session::{
    EntityDetail, EntityKind, EntityRef, VisibleAppearance, WorldSpatialEntity,
    actor_motion::ActorMotion,
    world_map::{MapDefinition, MapItem, MapOrigin, MapTile, MapViewHeader, WorldMapViewSnapshot},
};
use std::num::NonZeroU32;
use winit::keyboard::ModifiersState;

const TARGET: EntityRef = EntityRef {
    identity: [4; 16],
    generation: 8,
};
const OTHER: EntityRef = EntityRef {
    identity: [5; 16],
    generation: 1,
};
/// Where the creature or the corpse is.
const THING: (i32, i32) = (102, 100);
const FIRST: (i32, i32) = (103, 98);
const SECOND: (i32, i32) = (96, 103);

fn monster(
    outbox: &crate::play::Outbox,
    _: &crate::play::PlayLink,
    view: &mut PlayView,
) -> TestResult {
    outbox.bevy_target_walk_selected();
    place(view, actor(EntityKind::Creature, THING.0, THING.1))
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
                identity: [1, 144, 0, 0, 0, 0, 112, 0, 128, 0, 0, 0, 0, 0, 0, 1],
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

fn click(f: &mut Fixture, tile: (i32, i32), held: ModifiersState) -> Checked<Vec<PlayCommand>> {
    hold(f, held);
    press(f, tile, MouseButton::Left)?;
    release(f, tile, MouseButton::Left)?;
    sent(f)
}

fn walk(tile: (i32, i32)) -> Vec<PlayCommand> {
    vec![PlayCommand::TargetWalk(position(tile.0, tile.1))]
}

#[test]
fn a_walk_that_still_waits_does_not_follow_a_newer_attack_or_use() -> TestResult {
    for (prepare, held) in [
        (monster as Prepare, ModifiersState::ALT),
        (
            corpse as Prepare,
            ModifiersState::CONTROL | ModifiersState::SHIFT,
        ),
    ] {
        let mut f = fixture_with(1., false, false, prepare)?;
        let plain = ModifiersState::empty();
        assert_eq!(click(&mut f, FIRST, plain)?, walk(FIRST));
        // The server has not answered the first walk, so the second one waits.
        assert_eq!(click(&mut f, SECOND, plain)?, vec![]);
        let action = click(&mut f, THING, held)?;
        assert!(
            matches!(
                action.as_slice(),
                [PlayCommand::WorldContext(_)]
                    | [PlayCommand::Combat(CombatCommand::Attack(TARGET))]
            ),
            "{action:?}"
        );
        f.outbox.bevy_target_walk_accepted();
        assert_eq!(sent(&mut f)?, vec![], "after {action:?}");
        // A click after the action walks.
        assert_eq!(click(&mut f, SECOND, plain)?, walk(SECOND));
    }
    Ok(())
}

/// Puts these creatures into the player's view.
fn stand(f: &mut Fixture, creatures: Vec<WorldSpatialEntity>) -> TestResult {
    let mut owner = f.app.world_mut().non_send_mut::<HostOwner>();
    let view = &mut owner.play.as_mut().ok_or("play")?.view;
    *view = view.clone().with_entities(creatures)?;
    Ok(())
}

#[test]
fn a_direct_click_never_attacks_the_creature_that_came_after_the_press() -> TestResult {
    let other = |x| WorldSpatialEntity {
        entity: OTHER,
        ..actor(EntityKind::Creature, x, THING.1)
    };
    for (preset, which) in [
        (MouseScheme::Classic, MouseButton::Right),
        (MouseScheme::LeftSmart, MouseButton::Left),
    ] {
        // The pressed creature goes away and another one takes its tile.
        let mut f = fixture_with(1., false, false, monster)?;
        scheme(&mut f, preset);
        press(&mut f, THING, which)?;
        stand(&mut f, vec![other(THING.0)])?;
        release(&mut f, THING, which)?;
        assert_eq!(sent(&mut f)?, vec![], "{preset:?}: the creature is gone");

        // It steps onto a tile where another one stands, whichever is drawn on top.
        let next = THING.0 + 1;
        let stepped = actor(EntityKind::Creature, next, THING.1);
        for creatures in [vec![stepped, other(next)], vec![other(next), stepped]] {
            let mut f = fixture_with(1., false, false, monster)?;
            scheme(&mut f, preset);
            press(&mut f, THING, which)?;
            stand(&mut f, creatures)?;
            release(&mut f, THING, which)?;
            assert_eq!(
                sent(&mut f)?,
                vec![PlayCommand::Combat(CombatCommand::Attack(TARGET))],
                "{preset:?}: a shared tile"
            );
        }
    }
    Ok(())
}

/// A creature on the floor above steps from `THING` to the east; the player's own floor is
/// empty there.
fn above(
    outbox: &crate::play::Outbox,
    _: &crate::play::PlayLink,
    view: &mut PlayView,
) -> TestResult {
    outbox.bevy_target_walk_selected();
    let origin = position(100, 100);
    view.set_live_map(&WorldMapViewSnapshot {
        header: MapViewHeader {
            content_generation: [0; 32],
            bundle_digest: [0; 32],
            reset_epoch: 1,
            origin,
            first_visible_floor: origin.floor - 1,
        },
        tiles: [origin.floor, origin.floor - 1]
            .into_iter()
            .map(|floor| MapTile {
                position: oteryn_session::ActorPosition { floor, ..origin },
                items: vec![MapItem {
                    definition: MapDefinition::Item(NonZeroU32::MIN),
                    count: 1,
                    sub_type: 0,
                    origin: MapOrigin::DisplayOnly,
                    appearance_id: 0,
                }],
                more: false,
                ground_speed: 0,
            })
            .collect(),
    })?;
    for (x, translation_revision) in [(THING.0, 1), (THING.0 + 1, 2)] {
        let mut entity = actor(EntityKind::Creature, x, THING.1);
        entity.position.floor -= 1;
        entity.motion = Some(ActorMotion {
            translation_revision,
            step_duration_ms: 60_000,
            ..Default::default()
        });
        place(view, entity)?;
        view.set_presentations(vec![VisibleAppearance {
            entity,
            look: None,
            light: None,
            forge_stacks: None,
        }])?;
    }
    let [x, _] = view.scene().actor_offset(TARGET);
    if x > -40. {
        return Err(format!("the creature above is not drawn on its way: {x}").into());
    }
    Ok(())
}

#[test]
fn a_click_on_an_empty_tile_does_not_reach_a_creature_on_another_floor() -> TestResult {
    let mut f = fixture_with(1., false, false, above)?;
    let commands = click(&mut f, THING, ModifiersState::ALT)?;
    assert!(
        !commands
            .iter()
            .any(|command| matches!(command, PlayCommand::Combat(_))),
        "{commands:?}"
    );
    Ok(())
}
