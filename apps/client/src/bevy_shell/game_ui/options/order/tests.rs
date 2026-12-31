use super::*;
type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn skill_rows_move_apply_and_reach_the_skills_window_order() -> TestResult {
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("bevy-options-skill-order.json");
    let result = (|| -> TestResult {
        let mut app = super::super::tests::app(Page::Hud, Some(path.clone()))?;
        let button = app
            .world_mut()
            .spawn(Move {
                index: 0,
                down: true,
            })
            .observe(shift)
            .id();
        app.world_mut().trigger(Activate { entity: button });
        let owner = app.world().non_send::<HostOwner>();
        let draft = owner.preferences_draft().ok_or("draft")?;
        assert_eq!(families(draft)[..3], [1, 0, 2]);
        assert!(owner.settings.preferences.skill_order.is_empty());
        app.world_mut().non_send_mut::<HostOwner>().apply(true);
        let stored = crate::play::SettingsState::new(Some(path.clone()));
        assert_eq!(stored.preferences.skill_order[..3], [1, 0, 2]);
        // The Skills window widget lists its rows from this layout.
        assert_eq!(stored.preferences.skills_layout.order[..3], [1, 0, 2]);
        // The saved order reaches the panel the Skills window lists from.
        let (link, _commands, _outbox) = crate::play::play_channel();
        stored.sync_local_preferences(&link);
        assert_eq!(
            link.skill_progress_panel().ordered_families()[..3],
            [1, 0, 2]
        );
        Ok(())
    })();
    fixture.close()?;
    result
}

#[test]
fn reset_puts_the_rows_of_the_skills_window_back() -> TestResult {
    let mut app = super::super::tests::app(Page::Hud, None)?;
    let button = app
        .world_mut()
        .spawn(Move {
            index: 0,
            down: true,
        })
        .observe(shift)
        .id();
    app.world_mut().trigger(Activate { entity: button });
    let reset = app
        .world_mut()
        .spawn(super::super::Control::Reset)
        .observe(super::super::activate)
        .id();
    let rows = |app: &App| -> Result<Vec<_>, Box<dyn std::error::Error>> {
        let owner = app.world().non_send::<HostOwner>();
        let draft = owner.preferences_draft().ok_or("draft")?;
        Ok(draft.skills_layout.order[..3].to_vec())
    };
    assert_eq!(rows(&app)?, [1, 0, 2]);
    app.world_mut().trigger(Activate { entity: reset });
    assert_eq!(rows(&app)?, [0, 1, 2]);
    Ok(())
}
