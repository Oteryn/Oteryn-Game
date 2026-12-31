//! The step a direction key asks for: what holds it, what stops it and what goes past it.
use super::{
    floor_change::{ME, OLD, actor, at, pushed},
    *,
};

use std::time::Instant;

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// The player at (100, 200) on floor 7 with a forecast of `ms` for each of the eight directions.
fn standing(
    ms: [u32; 8],
    others: &[oteryn_session::VisibleAppearance],
) -> Result<PlayView, Box<dyn std::error::Error>> {
    let mut view = PlayView::new(TileCoord::new(100, 200), 7, &[])?;
    let mut push = pushed(at(100, 200, 7), 0, others);
    if let Some(own) = push
        .appearances
        .as_mut()
        .and_then(|entries| entries.first_mut())
        && let Some(motion) = own.entity.motion.as_mut()
    {
        motion.prewalk_ms = ms;
    }
    view.apply_pushed(&push)?;
    view.steps.unlock();
    Ok(view)
}

fn refused() -> StepOutcome {
    let mut refused = moved_to(100, 200, 7);
    refused.disposition = StepDisposition::Blocked;
    refused.world_spatial_delta = None;
    refused
}

#[test]
fn a_spell_goes_out_while_a_step_waits_for_its_answer() -> TestResult {
    let (link, mut commands, _) = crate::play::play_channel();
    let mut view = view()?;
    view.arrow(StepDir::North);
    view.tick(&link).map_err(|_| "tick")?;
    assert_eq!(
        link.fixture_step_command(commands.try_recv()?),
        Some(StepDir::North)
    );
    view.arrow(StepDir::East);
    view.cast(NonZeroU32::MIN);
    view.tick(&link).map_err(|_| "tick")?;
    assert!(view.inputs.is_empty(), "the spell waited behind the step");
    assert_eq!(view.steps.wanted, Some(StepDir::East));
    Ok(())
}

#[test]
fn a_creature_in_the_way_takes_the_key_without_a_step_or_a_turn() -> TestResult {
    let beside = [actor(OLD, at(101, 200, 7), 0)];
    // The server forecasts every way but the one the creature closes, or the creature came
    // after the forecast. In its order: north, east, south, west, then the diagonals.
    for east in [0, 300] {
        let ms = [300, east, 300, 300, 300, 300, 300, 300];
        let mut view = standing(ms, &beside)?;
        let facing = view.facing();
        view.arrow(StepDir::East);
        assert_eq!(view.send_step()?, None, "forecast {east}");
        assert_eq!((view.facing(), view.steps.wanted), (facing, None));
        assert_eq!(view.own(), TileCoord::new(100, 200));
        view.arrow(StepDir::West);
        assert_eq!(view.send_step()?, Some(StepDir::West));
    }
    Ok(())
}

#[test]
fn a_refused_step_turns_the_player_back_and_holds_it_for_a_moment() -> TestResult {
    let mut view = standing([300; 8], &[])?;
    view.arrow(StepDir::East);
    assert_eq!(view.send_step()?, Some(StepDir::East));
    assert_eq!(view.scene().facing(), StepDir::East);
    view.arrow(StepDir::East);
    view.apply(&refused())?;
    assert_eq!(view.own(), TileCoord::new(100, 200));
    assert_eq!(view.scene().facing(), StepDir::South);
    assert_eq!(view.steps.wanted, None);
    view.arrow(StepDir::West);
    assert_eq!(view.send_step()?, None, "a step right after the refusal");
    std::thread::sleep(std::time::Duration::from_millis(260));
    view.arrow(StepDir::West);
    assert_eq!(view.send_step()?, Some(StepDir::West));
    Ok(())
}

#[test]
fn stairs_hold_the_next_step_for_a_moment() -> TestResult {
    let mut view = standing([300; 8], &[])?;
    view.apply(&moved_to(100, 201, 8))?;
    view.arrow(StepDir::West);
    assert_eq!(view.next_step(), None);
    std::thread::sleep(std::time::Duration::from_millis(60));
    view.arrow(StepDir::West);
    assert_eq!(view.next_step(), Some(StepDir::West));
    Ok(())
}

#[test]
fn a_creature_that_takes_the_predicted_tile_ends_the_predicted_step() -> TestResult {
    let mut view = standing([300; 8], &[])?;
    view.arrow(StepDir::East);
    assert_eq!(view.send_step()?, Some(StepDir::East));
    assert_eq!(
        view.own(),
        TileCoord::new(101, 200),
        "the step is predicted"
    );
    let blocker = actor(OLD, at(101, 200, 7), 0);
    assert_ne!(blocker.entity.entity.identity, [ME; 16]);
    view.apply_pushed(&Pushed {
        entities: Some(vec![blocker.entity]),
        ..Default::default()
    })?;
    assert_eq!(view.own(), TileCoord::new(100, 200));
    assert!(view.walk_started().is_none());
    Ok(())
}

/// The session sends one command at a time: a read nobody waits for goes only in the gap
/// between a step's answer and the next step, never ahead of a step.
#[test]
fn a_background_read_never_goes_ahead_of_a_step() -> TestResult {
    let (link, _commands, _) = crate::play::play_channel();
    let mut view = standing([900; 8], &[])?;
    view.hold_quiet_reads(&link, Instant::now());
    assert!(link.quiet_read(), "a standing player holds a read back");
    view.arrow(StepDir::East);
    view.hold_quiet_reads(&link, Instant::now());
    assert!(!link.quiet_read(), "ahead of the step the player asks for");
    assert_eq!(view.send_step()?, Some(StepDir::East));
    view.hold_quiet_reads(&link, Instant::now());
    assert!(!link.quiet_read(), "while the step waits for its answer");
    let mut moved = moved_to(101, 200, 7);
    moved.step_wait_ms = 900;
    view.apply(&moved)?;
    let answered = Instant::now();
    view.hold_quiet_reads(&link, answered);
    assert!(link.quiet_read(), "right after the answer");
    view.hold_quiet_reads(&link, answered + std::time::Duration::from_millis(700));
    assert!(!link.quiet_read(), "just before the next step");
    Ok(())
}
