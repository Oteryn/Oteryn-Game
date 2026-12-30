//! The automatic screenshot of a new level, from the server's answer to the file.
use super::tests::{TestResult, app, frame, wait_for_writes};
use super::*;
use crate::{
    bevy_shell::{click_harness::scenario, game_ui::live_client_tests::Server},
    play::screenshot::TestDir,
};
use oteryn_session::skill_display::{
    CAPABILITY_SKILL_DISPLAY_V1, COMMAND_TYPE_SKILL_DISPLAY_QUERY, SkillDisplay,
};
use std::time::{Duration, Instant};

/// Runs frames until `done`; the client asks for the level every two seconds.
fn until(app: &mut App, what: &str, done: impl Fn(&App) -> bool) -> TestResult {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done(app) {
        if Instant::now() >= deadline {
            return Err(format!("{what} did not come").into());
        }
        app.update();
        std::thread::yield_now();
    }
    Ok(())
}

fn skills(app: &App) -> Option<oteryn_client_ui::skill_progress::SkillProgressPanel> {
    let owner = app.world().non_send::<HostOwner>();
    owner
        .play
        .as_ref()
        .map(|play| play.link.skill_progress_panel())
}

/// Answers the question number `id` of the client with this level.
fn answer(app: &mut App, server: &mut Server, id: u64, level: u32) -> TestResult {
    until(app, "the question for the level", |app| {
        skills(app).is_some_and(|panel| panel.pending)
    })?;
    server.command(id, COMMAND_TYPE_SKILL_DISPLAY_QUERY, &[])?;
    let display = SkillDisplay {
        level,
        // Tells this answer from the last one.
        experience: id,
        ..Default::default()
    };
    server.accept(id, &display.encode().ok_or("skills")?)?;
    until(app, "the answer", |app| {
        skills(app)
            .and_then(|panel| panel.complete)
            .is_some_and(|shown| (shown.level, shown.experience) == (level, id))
    })?;
    // The frame that sees the answer, and one more.
    app.update();
    app.update();
    Ok(())
}

fn readbacks(app: &mut App) -> Vec<Entity> {
    let world = app.world_mut();
    world
        .query_filtered::<Entity, With<Screenshot>>()
        .iter(world)
        .collect()
}

/// Goes from level 42 to 43 and then has the renderer deliver the picture, if one is asked for.
/// Returns the files.
fn files_after_a_new_level(on_level: bool) -> Result<Vec<Vec<u8>>, Box<dyn std::error::Error>> {
    let fixture = TestDir::new()?;
    let (play, mut server) = Server::admit(&[6, CAPABILITY_SKILL_DISPLAY_V1], &[])?;
    let mut app = app(fixture.path(), false)?;
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let options = &mut owner.settings.preferences.screenshots;
        options.on_level = on_level;
        // The option for the skills asks the server for the same answer.
        options.on_skill = true;
        owner.play = Some(play);
    }
    for id in [1, 2] {
        answer(&mut app, &mut server, id, 42)?;
        assert!(
            readbacks(&mut app).is_empty(),
            "a screenshot without a new level"
        );
    }
    answer(&mut app, &mut server, 3, 43)?;
    let asked = readbacks(&mut app);
    assert_eq!(asked.len(), usize::from(on_level));
    for entity in asked {
        app.world_mut().trigger(ScreenshotCaptured {
            entity,
            image: frame(),
        });
        app.world_mut().despawn(entity);
    }
    wait_for_writes(&mut app)?;
    let mut files = Vec::new();
    for entry in std::fs::read_dir(fixture.path())? {
        files.push(std::fs::read(entry?.path())?);
    }
    Ok(files)
}

#[test]
fn a_new_level_writes_one_screenshot_when_its_option_is_on() -> TestResult {
    scenario(|| {
        let files = files_after_a_new_level(true)?;
        let [file] = files.as_slice() else {
            return Err(format!("{} files", files.len()).into());
        };
        assert_eq!(file.get(..2), Some(&b"BM"[..]));
        // The size and the first pixel, in blue, green and red, of the rendered frame.
        assert_eq!(file.get(18..26), Some(&[4, 0, 0, 0, 3, 0, 0, 0][..]));
        assert_eq!(file.get(54..57), Some(&[60, 40, 20][..]));
        Ok(())
    })
}

#[test]
fn a_new_level_writes_nothing_when_its_option_is_off() -> TestResult {
    scenario(|| {
        assert!(files_after_a_new_level(false)?.is_empty());
        Ok(())
    })
}
