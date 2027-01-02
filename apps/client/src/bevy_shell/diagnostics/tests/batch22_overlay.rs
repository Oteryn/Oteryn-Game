//! The key of the statistics overlay on the whole client: shown, filled and hidden again.
use super::*;
use crate::bevy_shell::click_harness::{Client, SIZES, options_page::named, scenario};
use oteryn_client_ui::chat::ComposerMode;

fn hidden(app: &mut App) -> bool {
    named(app, "diagnostics.overlay_panel")
        .and_then(|overlay| app.world().get::<Node>(overlay))
        .is_some_and(|node| node.display == Display::None)
}

fn written(app: &mut App) -> Vec<String> {
    named(app, "diagnostics.text")
        .and_then(|text| app.world().get::<Text>(text))
        .map(|text| text.0.lines().map(str::to_owned).collect())
        .unwrap_or_default()
}

#[test]
fn the_overlay_key_shows_the_statistics_of_the_client_and_hides_them() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let [width, height] = size;
            let mut client = Client::new(size, |owner, _| bind_overlay_hotkey(owner))?;
            assert!(hidden(&mut client.app), "shown before the key");

            // The game starts with the chat on, and then the key belongs to the chat input.
            client.link()?.chat_set_mode(ComposerMode::Off);
            client.press_chord("CTRL+SHIFT+F9")?;
            client.shown("the statistics", |app| named(app, "diagnostics.text"))?;
            // The text is written again twice a second.
            for wanted in [
                "Entities ".to_owned(),
                "Connection connected ".to_owned(),
                "Position 100, 100, 7".to_owned(),
                format!("Window {width}x{height} "),
            ] {
                client.wait(&format!("the line {wanted:?}"), |app| {
                    written(app).iter().any(|line| line.starts_with(&wanted))
                })?;
            }

            client.press_chord("CTRL+SHIFT+F9")?;
            client.wait("the hidden statistics", hidden)?;
        }
        Ok(())
    })
}
