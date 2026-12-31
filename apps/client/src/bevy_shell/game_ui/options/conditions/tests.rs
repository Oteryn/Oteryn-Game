
use super::*;
use oteryn_client_ui::condition_status::icon_key;
type TestResult = Result<(), Box<dyn std::error::Error>>;

fn set_visible(app: &mut App, key: &str, hud: bool, value: bool) {
    let button = app
        .world_mut()
        .spawn(Toggle {
            key: key.to_owned(),
            hud,
        })
        .observe(toggle)
        .id();
    app.world_mut().trigger(bevy::ui_widgets::ValueChange {
        source: button,
        value,
        is_final: true,
    });
}

#[test]
fn condition_matrix_hides_each_column_applies_and_reaches_the_status_row() -> TestResult {
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("bevy-options-conditions.json");
    let result = (|| -> TestResult {
        let mut app = super::super::tests::app(Page::Hud, Some(path.clone()))?;
        let poison = icon_key(1);
        set_visible(&mut app, poison, false, false);
        set_visible(&mut app, "Soul War", true, false);
        set_visible(&mut app, "Soul War", true, true);
        set_visible(&mut app, "Rotten Blood", true, false);
        let owner = app.world().non_send::<HostOwner>();
        let draft = owner.preferences_draft().ok_or("draft")?;
        assert!(!visible(draft, poison, false));
        assert!(visible(draft, poison, true));
        assert!(visible(draft, "Soul War", true));
        assert!(!visible(draft, "Rotten Blood", true));
        assert!(
            owner
                .settings
                .preferences
                .condition_status_hidden
                .is_empty()
        );
        app.world_mut().non_send_mut::<HostOwner>().apply(true);
        let stored = crate::play::SettingsState::new(Some(path.clone()));
        assert_eq!(stored.preferences.condition_status_hidden, [poison]);
        assert_eq!(stored.preferences.condition_hud_hidden, ["Rotten Blood"]);
        // The status-bar column reaches the panel the Bevy status row filters by.
        let (link, _commands, _outbox) = crate::play::play_channel();
        stored.sync_local_preferences(&link);
        assert_eq!(link.condition_status_panel().hidden, [1]);
        Ok(())
    })();
    fixture.close()?;
    result
}

#[test]
fn condition_rows_move_apply_and_reach_the_status_order() -> TestResult {
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("bevy-options-condition-order.json");
    let result = (|| -> TestResult {
        let mut app = super::super::tests::app(Page::Hud, Some(path.clone()))?;
        let button = app
            .world_mut()
            .spawn(Shift {
                index: 0,
                down: true,
            })
            .observe(shift)
            .id();
        app.world_mut().trigger(Activate { entity: button });
        let owner = app.world().non_send::<HostOwner>();
        let draft = owner.preferences_draft().ok_or("draft")?;
        assert_eq!(
            draft.ordered_condition_keys()[..2],
            [icon_key(2), icon_key(1)]
        );
        app.world_mut().non_send_mut::<HostOwner>().apply(true);
        let stored = crate::play::SettingsState::new(Some(path.clone()));
        let (link, _commands, _outbox) = crate::play::play_channel();
        stored.sync_local_preferences(&link);
        assert_eq!(link.condition_status_panel().order[..2], [2, 1]);
        Ok(())
    })();
    fixture.close()?;
    result
}
