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
                places: 1,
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

/// `createConditionRow` of OTClient's `statusiconbar.lua`: a picture and what the condition does.
#[test]
fn a_condition_row_has_its_picture_and_says_what_it_does() -> TestResult {
    let mut app = super::super::navigation_tests::options_page(Page::Hud)?;
    app.world_mut().resource_mut::<OptionsState>().advanced = true;
    app.update();
    for (key, picture, sentence) in [
        ("Poison", "player-state-flags-0", "You are poisoned"),
        (
            "In Fight",
            "player-state-flags-7",
            "You may not logout during a fight",
        ),
        ("Hungry", "player-state-flags-31", "You are hungry"),
        (
            "Skill bonus",
            "player-state-flags-12",
            "You are strengthened",
        ),
        (
            "Resting Area",
            "condition-resting-area",
            "You are within a resting area",
        ),
    ] {
        let world = app.world_mut();
        let name = format!("hud.conditions.name.{key}");
        let (hint, children) = world
            .query::<(&Name, &crate::bevy_shell::hints::Hint, &Children)>()
            .iter(world)
            .find_map(|(found, hint, children)| {
                (found.as_str() == name).then(|| (hint.0.clone(), children.to_vec()))
            })
            .ok_or(name)?;
        assert_eq!(hint, sentence);
        let first = children.first().copied().ok_or("picture")?;
        assert_eq!(
            world.get::<Name>(first).map(Name::as_str),
            Some(picture),
            "{key}"
        );
    }
    Ok(())
}

/// A state that Tibia has no picture of has no row, and "Down" goes past its hidden place.
#[test]
fn a_condition_row_moves_past_the_states_without_a_row() -> TestResult {
    let mut app = super::super::navigation_tests::options_page(Page::Hud)?;
    app.world_mut().resource_mut::<OptionsState>().advanced = true;
    app.update();
    let world = app.world_mut();
    let rows: Vec<String> = world
        .query::<&Name>()
        .iter(world)
        .filter_map(|name| name.as_str().strip_prefix("hud.conditions.name."))
        .map(str::to_owned)
        .collect();
    for key in ["Invisible", "Food", "Light", "Outfit", "Muted", "Pacified"] {
        assert!(!rows.iter().any(|row| row == key), "{key}");
    }
    // Cursed is the eighth, Invisible the hidden ninth, Drunk the tenth.
    let button = world
        .query::<(Entity, &Shift)>()
        .iter(world)
        .find_map(|(entity, shift)| (shift.index == 7 && shift.down).then_some(entity))
        .ok_or("the down button of Cursed")?;
    world.trigger(Activate { entity: button });
    let owner = app.world().non_send::<HostOwner>();
    let order = owner
        .preferences_draft()
        .ok_or("draft")?
        .ordered_condition_keys();
    assert_eq!(order[7..10], ["Invisible", "Drunk", "Cursed"]);
    Ok(())
}
