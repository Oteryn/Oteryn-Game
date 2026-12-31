use crate::play::{
    SettingsState,
    screenshot::{CaptureSource, Pixels},
};

struct Source(Vec<bool>);
impl CaptureSource for Source {
    fn capture(&mut self, game_only: bool) -> std::io::Result<Pixels> {
        self.0.push(game_only);
        Pixels::new(2, 1, vec![255, 0, 0, 255, 0, 255, 0, 255])
    }
}

/// `onScreenShot` of OTClient's `controllers/screenshot.lua`.
#[test]
fn a_picture_is_named_after_the_character_and_the_event() -> Result<(), Box<dyn std::error::Error>>
{
    use oteryn_client_runtime::skill_display::SkillDisplay;
    let fixture = crate::play::screenshot::TestDir::new()?;
    let mut state = SettingsState::new(Some(fixture.path().join("settings.json")));
    let mut preferences = state.preferences.clone();
    preferences.screenshots.folder = fixture.path().to_string_lossy().into_owned();
    preferences.screenshots.on_level = true;
    state.apply(preferences);
    let (link, _commands, outbox) = crate::play::play_channel();
    link.party_own_character("Ari / Bo");
    outbox.skill_display_initialize(true);
    let now = std::time::Instant::now();
    let mut names = Vec::new();
    for (index, level) in [(1, 7), (2, 8)] {
        let display = SkillDisplay {
            level,
            ..Default::default()
        };
        outbox.skill_progress_result(&oteryn_session::GatedCommandResult {
            command_id: index,
            server_sequence: index,
            status: oteryn_session::CommandStatus::Accepted,
            payload: display.encode().ok_or("skill display encoding")?,
        });
        let now = now + std::time::Duration::from_secs(index);
        for path in state.process_screenshots(now, Some(&link), &mut Source(Vec::new()))? {
            let name = path.file_name().ok_or("file name")?;
            names.push(name.to_string_lossy().into_owned());
        }
    }
    let [name] = names.as_slice() else {
        return Err(format!("one picture, not {names:?}").into());
    };
    assert!(name.starts_with("Ari  Bo8_LevelUp_20"), "{name}");
    Ok(())
}
