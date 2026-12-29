//! Mouse on the world: walk, attack, push and greet, from the raw event to the command.
use super::{
    gestures::{actor, hold, place, position, press, release, scheme, sent, sent_at_once},
    *,
};
use crate::{combat_input::CombatCommand, play::MouseScheme};
use oteryn_session::{
    EntityKind, EntityRef, VisibleAppearance,
    actor_motion::ActorMotion,
    creature_push::{CreaturePushIntent, decode_creature_push_intent},
    npc_service::NpcTalkIntent,
};
use winit::keyboard::ModifiersState;

const TARGET: EntityRef = EntityRef {
    identity: [4; 16],
    generation: 8,
};
/// Where the fixture creature stands.
const MONSTER: (i32, i32) = (102, 100);

fn walking(
    outbox: &crate::play::Outbox,
    _: &crate::play::PlayLink,
    _: &mut PlayView,
) -> TestResult {
    outbox.bevy_target_walk_selected();
    Ok(())
}
fn monster(
    outbox: &crate::play::Outbox,
    _: &crate::play::PlayLink,
    view: &mut PlayView,
) -> TestResult {
    outbox.bevy_target_walk_selected();
    place(view, actor(EntityKind::Creature, MONSTER.0, MONSTER.1))
}
fn attack() -> Vec<PlayCommand> {
    vec![PlayCommand::Combat(CombatCommand::Attack(TARGET))]
}

#[test]
fn a_left_click_on_a_ground_tile_starts_the_walk_to_that_tile() -> TestResult {
    for tile in [(103, 98), (96, 103)] {
        let mut f = fixture_with(1., false, false, walking)?;
        press(&mut f, tile, MouseButton::Left)?;
        release(&mut f, tile, MouseButton::Left)?;
        assert_eq!(
            sent(&mut f)?,
            vec![PlayCommand::TargetWalk(position(tile.0, tile.1))]
        );
    }
    Ok(())
}

#[test]
fn a_plain_left_click_on_a_monster_walks_to_it_on_release() -> TestResult {
    let mut f = fixture_with(1., false, false, monster)?;
    press(&mut f, MONSTER, MouseButton::Left)?;
    let early = sent(&mut f)?;
    assert!(early.is_empty(), "the press can still push: {early:?}");
    release(&mut f, MONSTER, MouseButton::Left)?;
    assert_eq!(
        sent(&mut f)?,
        vec![PlayCommand::TargetWalk(position(MONSTER.0, MONSTER.1))]
    );
    Ok(())
}

#[test]
fn an_alt_left_click_on_a_monster_attacks_it() -> TestResult {
    let mut f = fixture_with(1., false, false, monster)?;
    hold(&mut f, ModifiersState::ALT);
    press(&mut f, MONSTER, MouseButton::Left)?;
    release(&mut f, MONSTER, MouseButton::Left)?;
    assert_eq!(sent(&mut f)?, attack());
    Ok(())
}

#[test]
fn a_classic_right_click_on_a_monster_attacks_it() -> TestResult {
    let mut f = fixture_with(1., false, false, monster)?;
    scheme(&mut f, MouseScheme::Classic);
    press(&mut f, MONSTER, MouseButton::Right)?;
    release(&mut f, MONSTER, MouseButton::Right)?;
    assert_eq!(sent(&mut f)?, attack());
    Ok(())
}

/// The creature steps from 102,100 to 103,100 and is still drawn near its old tile.
fn gliding(
    outbox: &crate::play::Outbox,
    _: &crate::play::PlayLink,
    view: &mut PlayView,
) -> TestResult {
    outbox.bevy_target_walk_selected();
    for (x, translation_revision) in [(MONSTER.0, 1), (MONSTER.0 + 1, 2)] {
        let mut entity = actor(EntityKind::Creature, x, MONSTER.1);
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
        return Err(format!("the creature is not at the start of its glide: {x}").into());
    }
    Ok(())
}

#[test]
fn a_gliding_creature_is_attacked_on_both_tiles_of_its_step() -> TestResult {
    let destination = (MONSTER.0 + 1, MONSTER.1);
    for tile in [destination, MONSTER] {
        let mut f = fixture_with(1., false, false, gliding)?;
        hold(&mut f, ModifiersState::ALT);
        press(&mut f, tile, MouseButton::Left)?;
        release(&mut f, tile, MouseButton::Left)?;
        assert_eq!(sent(&mut f)?, attack(), "{tile:?}");
    }

    let mut f = fixture_with(1., false, false, gliding)?;
    press(&mut f, MONSTER, MouseButton::Left)?;
    release(&mut f, MONSTER, MouseButton::Left)?;
    assert_eq!(
        sent(&mut f)?,
        vec![PlayCommand::TargetWalk(position(MONSTER.0, MONSTER.1))],
        "a plain click walks"
    );
    Ok(())
}

fn pushable(
    outbox: &crate::play::Outbox,
    _: &crate::play::PlayLink,
    view: &mut PlayView,
) -> TestResult {
    outbox.bevy_creature_push_selected();
    place(view, actor(EntityKind::Creature, MONSTER.0, MONSTER.1))
}

#[test]
fn dragging_a_creature_to_the_next_tile_pushes_it_there() -> TestResult {
    let mut f = fixture_with(1., false, false, pushable)?;
    let next = (MONSTER.0, MONSTER.1 + 1);
    press(&mut f, MONSTER, MouseButton::Left)?;
    let early = sent(&mut f)?;
    assert!(early.is_empty(), "the press alone acted: {early:?}");
    release(&mut f, next, MouseButton::Left)?;
    let commands = sent(&mut f)?;
    let [PlayCommand::ServerMechanic(command)] = commands.as_slice() else {
        return Err(format!("expected one push, got {commands:?}").into());
    };
    assert_eq!((command.capability, command.command_type), (82, 98));
    assert_eq!(
        decode_creature_push_intent(&command.payload),
        Ok(CreaturePushIntent {
            target: TARGET,
            destination: position(next.0, next.1),
        })
    );
    Ok(())
}

fn talkative(
    outbox: &crate::play::Outbox,
    _: &crate::play::PlayLink,
    view: &mut PlayView,
) -> TestResult {
    outbox.bevy_npc_dialogue_supported();
    place(view, actor(EntityKind::Npc, MONSTER.0, MONSTER.1))
}

#[test]
fn a_direct_click_on_an_npc_greets_it() -> TestResult {
    for (preset, which) in [
        (MouseScheme::Classic, MouseButton::Right),
        (MouseScheme::LeftSmart, MouseButton::Left),
    ] {
        let mut f = fixture_with(1., false, false, talkative)?;
        scheme(&mut f, preset);
        press(&mut f, MONSTER, which)?;
        let early = sent_at_once(&mut f);
        assert!(early.is_empty(), "the press alone acted: {early:?}");
        release(&mut f, MONSTER, which)?;
        assert_eq!(
            sent_at_once(&mut f),
            vec![PlayCommand::NpcTalk(NpcTalkIntent {
                npc_actor: TARGET,
                text: "hi".into(),
            })],
            "{preset:?}"
        );
        let owner = f.app.world().non_send::<HostOwner>();
        let panel = owner.play.as_ref().ok_or("play")?.link.npc_dialogue_panel();
        assert!(panel.open, "{preset:?}: the talk did not open");
        assert_eq!(panel.target, Some(TARGET), "{preset:?}");
    }
    Ok(())
}
