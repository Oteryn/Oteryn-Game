use super::*;

#[test]
fn boundary_arrows_jump_directly_to_first_and_last_visible_slots() -> TestResult {
    let (mut app, _) = fixture()?;
    let capacity = app.world().resource::<BarCapacities>().0[0];
    for (label, expected) in [
        ("Last action button", ROW_SLOTS - capacity),
        ("First action button", 0),
    ] {
        let entity = app
            .world_mut()
            .query::<(Entity, &Name)>()
            .iter(app.world())
            .find_map(|(e, name)| (name.as_str() == format!("{label} 1")).then_some(e))
            .ok_or("action bar boundary arrow")?;
        app.world_mut().trigger(Activate { entity });
        assert_eq!(
            usize::from(
                app.world()
                    .non_send::<HostOwner>()
                    .play
                    .as_ref()
                    .ok_or("play")?
                    .link
                    .bar_layout()
                    .rows[0]
                    .offset
            ),
            expected
        );
    }
    Ok(())
}

#[test]
fn hiding_assigned_hotkeys_removes_live_slot_corner_text() -> TestResult {
    let (mut app, _) = fixture()?;
    let mut owner = app.world_mut().non_send_mut::<HostOwner>();
    owner.settings.preferences.action_bar.show_hotkey = false;
    app.update();
    assert!(
        app.world_mut()
            .query::<(&SlotHotkey, &Text)>()
            .iter(app.world())
            .all(|(_, text)| text.0.is_empty())
    );
    Ok(())
}

#[test]
fn action_bar_hide_in_three_rows_updates_the_hud_and_survives_reload() -> TestResult {
    let fixture_dir = tempfile::tempdir()?;
    let path = fixture_dir.path().join("settings.json");
    let (mut app, _) = fixture()?;
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let owner = &mut *owner;
        owner.settings = crate::play::SettingsState::new(Some(path.clone()));
        let mut preferences = owner.settings.preferences.clone();
        preferences.action_bar.three_rows = true;
        owner.settings.apply(preferences);
        let link = &owner.play.as_ref().ok_or("play")?.link;
        owner.settings.sync_bar_actions(link);
        owner.settings.sync_local_preferences(link);
    }
    let display = |app: &mut App| {
        app.world_mut()
            .query::<(&BarRow, &Node)>()
            .iter(app.world())
            .find_map(|(row, node)| (row.0 == 0).then_some(node.display))
            .ok_or("bottom action bar")
    };
    app.update();
    assert_eq!(display(&mut app)?, Display::Flex);
    let target = slot(&mut app, 0)?;
    app.world_mut().trigger(secondary_click(target));
    app.update();
    let entity = app
        .world_mut()
        .query::<(Entity, &MenuEntry)>()
        .iter(app.world())
        .find_map(|(entity, entry)| (entry.choice == MenuChoice::Hide).then_some(entity))
        .ok_or("Hide Action Bar menu entry")?;
    app.world_mut().trigger(Activate { entity });
    app.update();
    assert_eq!(
        display(&mut app)?,
        Display::None,
        "Hide must update the HUD"
    );
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let owner = &mut *owner;
        owner
            .settings
            .sync_bar_actions(&owner.play.as_ref().ok_or("play")?.link);
    }
    for enabled in [false, true] {
        {
            let mut owner = app.world_mut().non_send_mut::<HostOwner>();
            let owner = &mut *owner;
            crate::window_tests::ThreeRowsFixture::apply_three_rows_checkbox_for_test(
                &mut owner.settings,
                enabled,
            )?;
            assert_eq!(owner.settings.preferences.action_bar.three_rows, enabled);
            let link = &owner.play.as_ref().ok_or("play")?.link;
            owner.settings.sync_bar_actions(link);
            owner.settings.sync_local_preferences(link);
        }
        app.update();
        assert_eq!(
            display(&mut app)?,
            Display::None,
            "Hide must survive toggling"
        );
    }
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let owner = &mut *owner;
        let (link, _, _) = play_channel();
        let mut reloaded = crate::play::SettingsState::new(Some(path));
        assert!(reloaded.preferences.action_bar.three_rows);
        reloaded.sync_bar_actions(&link);
        reloaded.sync_local_preferences(&link);
        owner.play.as_mut().ok_or("play")?.link = link;
        owner.settings = reloaded;
    }
    app.update();
    assert_eq!(
        display(&mut app)?,
        Display::None,
        "Hide must survive reload"
    );
    Ok(())
}

#[test]
fn each_side_shows_an_enabled_bar_on_its_own_dock() -> TestResult {
    for (bar, dock) in [
        (3, crate::play::BarDock::Bottom),
        (5, crate::play::BarDock::Left),
        (7, crate::play::BarDock::Right),
    ] {
        let (mut app, _) = fixture()?;
        {
            let mut owner = app.world_mut().non_send_mut::<HostOwner>();
            let mut preferences = owner.settings.preferences.clone();
            preferences.bar_layout.rows[bar].enabled = true;
            owner.settings.apply(preferences);
            let owner = &mut *owner;
            let link = &owner.play.as_ref().ok_or("play")?.link;
            owner.settings.sync_bar_actions(link);
        }
        app.update();
        app.update();
        let anchor = app
            .world_mut()
            .query::<(Entity, &DockAnchor)>()
            .iter(app.world())
            .find_map(|(entity, anchor)| (anchor.0 == dock).then_some(entity))
            .ok_or("anchor")?;
        let mut shown = Vec::new();
        for (row, node, parent) in app
            .world_mut()
            .query::<(&BarRow, &Node, &ChildOf)>()
            .iter(app.world())
        {
            if node.display != Display::None {
                shown.push(row.0);
            }
            if row.0 == bar {
                assert_eq!(parent.parent(), anchor, "bar {bar} sits on its dock");
                let vertical = dock != crate::play::BarDock::Bottom;
                assert_eq!(
                    node.flex_direction,
                    if vertical {
                        FlexDirection::Column
                    } else {
                        FlexDirection::Row
                    }
                );
            }
        }
        shown.sort_unstable();
        assert_eq!(
            shown,
            vec![0, bar],
            "only the default and the enabled bar show"
        );
    }
    Ok(())
}

#[test]
fn docked_arrow_glyphs_turn_and_navigation_disables_at_the_visible_limits() -> TestResult {
    let (mut app, _) = fixture()?;
    let query = |app: &mut App, control: ActionControl| {
        app.world_mut()
            .query::<(Entity, &ActionControl)>()
            .iter(app.world())
            .find_map(|(entity, current)| (*current == control).then_some(entity))
            .ok_or("missing arrow")
    };
    let first = query(&mut app, ActionControl::Jump(0, -1))?;
    let prev = query(&mut app, ActionControl::Scroll(0, -1))?;
    let next = query(&mut app, ActionControl::Scroll(0, 1))?;
    let last = query(&mut app, ActionControl::Jump(0, 1))?;
    let disabled = |app: &App, arrow| app.world().get::<InteractionDisabled>(arrow).is_some();
    for arrow in [first, prev] {
        assert!(disabled(&app, arrow));
    }
    for arrow in [last, next] {
        assert!(!disabled(&app, arrow));
    }
    let glyph = app
        .world_mut()
        .query_filtered::<(Entity, &ChildOf), With<arrows::Glyph>>()
        .iter(app.world())
        .find_map(|(entity, parent)| (parent.parent() == next).then_some(entity))
        .ok_or("arrow glyph")?;
    let rotation = |app: &App| app.world().get::<UiTransform>(glyph).map(|t| t.rotation);
    assert_eq!(rotation(&app), Some(Rot2::IDENTITY));
    app.world_mut().trigger(Activate { entity: last });
    app.update();
    for arrow in [first, prev] {
        assert!(!disabled(&app, arrow));
    }
    for arrow in [last, next] {
        assert!(disabled(&app, arrow));
    }
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    assert!(link.bar_gesture(BarGesture::Configure {
        bar: 0,
        dock: crate::play::BarDock::Right,
        enabled: true,
        locked: true,
    }));
    app.update();
    assert_eq!(rotation(&app), Some(Rot2::degrees(90.)));
    Ok(())
}
