//! The sizes of Tibia's own quest log.
use super::batch17_quests::opened;
use crate::bevy_shell::{
    click_harness::{TestResult, scenario},
    game_ui::market::tests::window_sizes::{SCREENS, measures, place, texts_fit},
};

#[test]
fn the_quest_log_has_the_size_and_the_halves_of_the_original() -> TestResult {
    scenario(|| {
        for screen in SCREENS {
            let mut played = opened(screen)?;
            let app = &mut played.client.app;
            measures(app, "journal.window", [785., 637.])?;
            // Two equal halves with 10 between them, 550 high.
            for half in ["journal.lines", "journal.missions"] {
                measures(app, half, [371.5, 550.])?;
            }
            measures(app, "journal.footer", [753., 20.])?;
            let window = place(app, "journal.window")?;
            let left = place(app, "journal.lines")?;
            let right = place(app, "journal.missions")?;
            let footer = place(app, "journal.footer")?;
            for (what, found, wanted) in [
                ("the left edge", left.min.x - window.min.x, 16.),
                ("the top edge", left.min.y - window.min.y, 29.),
                ("the gap", right.min.x - left.max.x, 10.),
                ("the bottom edge", window.max.y - footer.max.y, 16.),
            ] {
                assert!((found - wanted).abs() <= 1., "{what}: {found}");
            }
            texts_fit(app, "journal.window")?;
        }
        Ok(())
    })
}
