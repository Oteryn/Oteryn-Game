//! Server-owned skill counters and progress bars, including magic level.
pub use oteryn_client_runtime::skill_progress::*;
mod input;
mod protocol;
mod state;
mod view;
pub use input::open_key;
pub use protocol::request;
pub use state::{SKILL_LABELS, SkillProgressPanel};
pub use view::panel_text;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refused_skill_display_hides_trained_rows_and_clears_level_and_experience()
    -> Result<(), &'static str> {
        let mut panel = SkillProgressPanel {
            selected: true,
            complete_selected: true,
            ..Default::default()
        };
        let display = oteryn_client_runtime::skill_display::SkillDisplay {
            trained: SkillProgressSnapshot {
                skills: [SkillProgress {
                    level: 20,
                    progress: 1,
                    required: 2,
                    percent: 5000,
                }; 8],
            },
            level: 30,
            experience: 100_000,
            level_percent: 2500,
            loyalty_bonus_percent: 0,
            loyalty_levels: [20; 8],
            current_levels: Some([20; 8]),
        };
        let payload = display.encode().ok_or("encode skill display")?;
        for (accepted, invalid_payload) in [(false, &[][..]), (true, &[0][..])] {
            assert!(request(&mut panel).is_some());
            assert!(panel.finish(true, &payload));
            assert_eq!(panel.complete, Some(display));
            assert_eq!(panel.gauges().len(), 8);

            assert!(request(&mut panel).is_some());
            assert!(!panel.finish(accepted, invalid_payload));
            assert_eq!(
                panel_text(&panel),
                "Skill display could not be refreshed. Try Refresh."
            );
            assert!(panel.gauges().is_empty());
            assert_eq!(panel.complete, None);
        }
        Ok(())
    }

    #[test]
    fn skill_progress_panel_waits_for_server_then_displays_all_bars() -> Result<(), &'static str> {
        let mut panel = SkillProgressPanel::default();
        assert!(request(&mut panel).is_none());
        panel.selected = true;
        assert!(request(&mut panel).is_some());
        assert!(request(&mut panel).is_none());
        let snapshot = SkillProgressSnapshot {
            skills: std::array::from_fn(|family| SkillProgress {
                level: 10,
                progress: family as u64 * 10,
                required: 100,
                percent: family as u16 * 1_000,
            }),
        };
        assert!(panel.finish(true, &snapshot.encode().ok_or("encode")?));
        let text = panel_text(&panel);
        assert!(text.contains("Magic: 10 [----------] 0.00% (0/100)"));
        assert!(text.contains("Sword: 10 [###-------] 30.00% (30/100)"));
        assert!(text.contains("Fishing: 10 [#######---] 70.00% (70/100)"));
        assert!(request(&mut panel).is_some());
        assert!(!panel.finish(false, &[]));
        assert_eq!(panel.snapshot, None);
        assert!(panel.gauges().is_empty());
        assert!(request(&mut panel).is_some());
        assert!(panel.finish(true, &snapshot.encode().ok_or("encode")?));
        assert!(request(&mut panel).is_some());
        assert!(!panel.finish(true, &[0]));
        assert_eq!(panel.snapshot, None);
        assert!(panel.gauges().is_empty());
        assert!(!panel.pending);
        Ok(())
    }
}
