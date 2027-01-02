//! Aimed spells, runes and tools: the next world click sends the use on that tile.
use super::{
    gestures::{position, press, release, sent, sent_at_once},
    *,
};
use crate::combat_input::CombatCommand;
use oteryn_client_runtime::world_interaction::{Action, Command, Selection, Target};

const TILE: (i32, i32) = (102, 99);

fn is_armed(f: &Fixture) -> Result<bool, Box<dyn std::error::Error>> {
    armed(f.app.world().non_send::<HostOwner>())
}
fn walk_to_tile() -> Vec<PlayCommand> {
    vec![PlayCommand::TargetWalk(position(TILE.0, TILE.1))]
}

fn aim_spell(
    outbox: &crate::play::Outbox,
    link: &crate::play::PlayLink,
    view: &mut PlayView,
) -> TestResult {
    outbox.bevy_target_walk_selected();
    arm_cursor_spell(outbox, link, view)
}
fn aim_use_with(
    outbox: &crate::play::Outbox,
    link: &crate::play::PlayLink,
    view: &mut PlayView,
) -> TestResult {
    outbox.bevy_target_walk_selected();
    arm_use_with(outbox, link, view)
}
/// The same carried item, aimed as a rune.
fn aim_rune(
    outbox: &crate::play::Outbox,
    link: &crate::play::PlayLink,
    view: &mut PlayView,
) -> TestResult {
    aim_use_with(outbox, link, view)?;
    if !link.use_with_cancel_input(&[key(
        oteryn_input_actions::KeyCode::ESCAPE.get(),
        true,
        false,
    )?]) || link.use_with_armed()
    {
        return Err("the tool is still aimed".into());
    }
    if !link.inventory_use_rune() {
        return Err("the rune did not arm".into());
    }
    Ok(())
}

#[test]
fn a_click_casts_the_aimed_spell_on_that_tile_and_does_not_walk() -> TestResult {
    let mut f = fixture_with(1., false, false, aim_spell)?;
    assert!(is_armed(&f)?);
    press(&mut f, TILE, MouseButton::Left)?;
    release(&mut f, TILE, MouseButton::Left)?;
    assert_eq!(
        sent(&mut f)?,
        vec![PlayCommand::Combat(CombatCommand::CastAt {
            spell: std::num::NonZeroU32::MIN,
            position: oteryn_session::SpellTargetPosition {
                x: TILE.0,
                y: TILE.1,
                floor: gestures::FLOOR,
            },
        })]
    );
    assert!(!is_armed(&f)?);
    Ok(())
}

#[test]
fn a_click_uses_the_aimed_tool_or_rune_on_that_tile_and_does_not_walk() -> TestResult {
    for prepare in [aim_use_with as Prepare, aim_rune] {
        let mut f = fixture_with(1., false, false, prepare)?;
        assert!(is_armed(&f)?);
        press(&mut f, TILE, MouseButton::Left)?;
        release(&mut f, TILE, MouseButton::Left)?;
        assert_eq!(
            sent(&mut f)?,
            vec![PlayCommand::WorldContext(Command {
                target: Target::Position(position(TILE.0, TILE.1)),
                action: Action::UseOn(8.try_into()?),
                selection: Some(Selection {
                    position: position(TILE.0, TILE.1),
                    binding: None,
                }),
            })]
        );
        assert!(!is_armed(&f)?);
    }
    Ok(())
}

/// Escape pressed and released, then a click: the click is an ordinary walk again.
fn escape_cancels(prepare: Prepare) -> TestResult {
    let mut f = fixture_with(1., false, false, prepare)?;
    assert!(is_armed(&f)?);
    let escape = oteryn_input_actions::KeyCode::ESCAPE.get();
    press_key(&mut f, key(escape, true, false))?;
    press_key(&mut f, key(escape, false, false))?;
    assert!(!is_armed(&f)?, "Escape left the crosshair armed");
    // Escape also stops walking; only the click is under test here.
    let _ = sent_at_once(&mut f);
    press(&mut f, TILE, MouseButton::Left)?;
    release(&mut f, TILE, MouseButton::Left)?;
    assert_eq!(sent(&mut f)?, walk_to_tile());
    Ok(())
}

#[test]
fn escape_cancels_an_aimed_tool() -> TestResult {
    escape_cancels(aim_use_with)
}

#[test]
fn escape_cancels_an_aimed_spell() -> TestResult {
    escape_cancels(aim_spell)
}

#[test]
fn escape_puts_an_aimed_spell_down_with_the_press() -> TestResult {
    let mut f = fixture_with(1., false, false, aim_spell)?;
    let escape = oteryn_input_actions::KeyCode::ESCAPE.get();
    press_key(&mut f, key(escape, true, false))?;
    assert!(!is_armed(&f)?, "the spell waits for the release");
    assert!(sent_at_once(&mut f).is_empty(), "it stopped something else");
    Ok(())
}

/// Clicks the tile twice and tells whether the first and the second click cast a spell.
fn casts(f: &mut Fixture) -> Result<[bool; 2], Box<dyn std::error::Error>> {
    let mut casts = [false; 2];
    for cast in &mut casts {
        press(f, TILE, MouseButton::Left)?;
        release(f, TILE, MouseButton::Left)?;
        *cast = sent(f)?
            .iter()
            .any(|command| matches!(command, PlayCommand::Combat(CombatCommand::CastAt { .. })));
    }
    Ok(casts)
}

#[test]
fn the_crosshair_armed_last_replaces_the_other_one() -> TestResult {
    use oteryn_input_actions::{Modifier, Modifiers};
    let mut f = fixture_with(1., false, false, aim_use_with)?;
    press_key(
        &mut f,
        chord(30, Modifiers::one(Modifier::Shift), true, false),
    )?;
    let owner = f.app.world().non_send::<HostOwner>();
    assert!(!owner.play.as_ref().ok_or("play")?.link.use_with_armed());
    assert_eq!(casts(&mut f)?, [true, false]);
    // The tool after the spell.
    let mut f = fixture_with(1., false, false, |outbox, link, view| {
        aim_spell(outbox, link, view)?;
        arm_use_with(outbox, link, view)
    })?;
    assert_eq!(casts(&mut f)?, [false, false]);
    Ok(())
}
