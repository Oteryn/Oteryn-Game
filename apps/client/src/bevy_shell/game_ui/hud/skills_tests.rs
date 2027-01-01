use super::*;

#[path = "skills_tests/batch14_wire.rs"]
mod batch14_wire;
#[path = "skills_tests/batch33_menu.rs"]
mod batch33_menu;
#[path = "skills_tests/batch34_loyalty.rs"]
mod batch34_loyalty;

#[test]
fn source_skill_rows_project_actual_levels_progress_and_saved_number_mode()
-> Result<(), Box<dyn std::error::Error>> {
    let (mut app, _commands, outbox) = super::super::tests::app()?;
    outbox.bevy_hud_skills_fixture()?;
    app.update();
    let values = app
        .world_mut()
        .query::<&Text>()
        .iter(app.world())
        .filter(|text| text.0 == "20 / 23 / 24")
        .count();
    assert_eq!(values, 8);
    for (_, node) in app.world_mut().query::<(&Fill, &Node)>().iter(app.world()) {
        assert_eq!(node.width, percent(45.));
    }
    {
        let mut host = app.world_mut().non_send_mut::<HostOwner>();
        host.settings.preferences.skills_layout.numbers = SkillsNumbers::Current;
        let HostOwner { settings, play, .. } = &mut *host;
        let play = play.as_mut().ok_or("play")?;
        settings.restore(&mut play.view, [1024, 720])?;
        settings.sync_skills_layout(&play.link);
    }
    app.update();
    let values = app
        .world_mut()
        .query::<(&Value, &Text)>()
        .iter(app.world())
        .map(|(_, text)| text.0.clone())
        .collect::<Vec<_>>();
    assert_eq!(values, vec!["24"; 8]);
    Ok(())
}

#[test]
fn skills_widget_shows_label_value_rows_without_prose() -> Result<(), Box<dyn std::error::Error>> {
    let (mut app, _commands, outbox) = super::super::tests::app()?;
    outbox.bevy_hud_skills_fixture()?;
    app.update();
    // Only the skills widget's own texts.
    let region = app
        .world()
        .resource::<crate::bevy_shell::game_ui::GameRegions>()
        .skills;
    let mut texts = Vec::new();
    let mut stack = vec![region];
    while let Some(entity) = stack.pop() {
        if let Some(text) = app.world().get::<Text>(entity) {
            texts.push(text.0.clone());
        }
        stack.extend(app.world().get::<Children>(entity).into_iter().flatten());
    }
    assert!(texts.iter().any(|text| text == "Level"));
    assert!(texts.iter().any(|text| text == "Experience"));
    for prose in ["Trained skills", "Refresh", "Skills controls", "Updating…"] {
        assert!(!texts.iter().any(|text| text.contains(prose)), "{prose}");
    }
    assert!(
        !texts
            .iter()
            .any(|text| text.contains("Loyalty skill bonus"))
    );
    let heights: Vec<Val> = app
        .world_mut()
        .query::<(&Label, &ChildOf)>()
        .iter(app.world())
        .filter_map(|(_, parent)| app.world().get::<Node>(parent.parent()))
        .map(|node| node.height)
        .collect();
    assert_eq!(heights, vec![px(15.); 8]);
    assert_eq!(super::grouped(1_234_567), "1,234,567");
    assert_eq!(super::grouped(999), "999");
    Ok(())
}

#[test]
fn skills_hover_and_visibility_reset_controls_are_reachable()
-> Result<(), Box<dyn std::error::Error>> {
    let (mut app, _, outbox) = super::super::tests::app()?;
    outbox.bevy_hud_skills_fixture()?;
    app.update();
    let find = |app: &mut App, label: &str| -> Result<Entity, Box<dyn std::error::Error>> {
        app.world_mut()
            .query::<(Entity, &Name)>()
            .iter(app.world())
            .find_map(|(entity, name)| (name.as_str() == label).then_some(entity))
            .ok_or_else(|| format!("missing {label}").into())
    };
    // Tibia opens the skills settings from the widget's right-click menu.
    choose(&mut app, "Show row: Magic")?;
    let host = app.world().non_send::<HostOwner>();
    assert!(!host.settings.preferences.skills_layout.order.contains(&0));
    assert_eq!(
        host.play
            .as_ref()
            .map(|p| p.link.skills_widget().rows.len()),
        Some(7)
    );
    choose(&mut app, "Show row: Magic")?;
    let host = app.world().non_send::<HostOwner>();
    assert_eq!(
        host.play
            .as_ref()
            .map(|p| p.link.skills_widget().rows.len()),
        Some(8)
    );
    choose(&mut app, "Show all Skill Bars")?;
    assert!(
        app.world_mut()
            .query::<(&Track, &Node)>()
            .iter(app.world())
            .all(|(_, node)| node.display == Display::None)
    );
    choose(&mut app, "Reset Experience Counter")?;
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .settings
        .preferences
        .tooltip_delay_ms = 0;
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .settings
        .preferences
        .tooltips_enabled = true;
    let mut window = Window::default();
    window.set_cursor_position(Some(Vec2::new(200., 100.)));
    app.world_mut().spawn((window, bevy::window::PrimaryWindow));
    let row = app
        .world_mut()
        .query::<(Entity, &Slot)>()
        .iter(app.world())
        .find_map(|(entity, slot)| (slot.0 == 0).then_some(entity))
        .ok_or("row")?;
    app.world_mut()
        .entity_mut(row)
        .insert(bevy::picking::hover::Hovered(true));
    app.update();
    let tooltip = find(&mut app, "Skills tooltip")?;
    assert_eq!(
        app.world()
            .get::<Node>(tooltip)
            .ok_or("tooltip node")?
            .display,
        Display::Flex
    );
    assert!(
        app.world()
            .get::<Text>(tooltip)
            .ok_or("tooltip text")?
            .0
            .contains("550 training points to next level")
    );
    let hint = &app.world().get::<Text>(tooltip).ok_or("tooltip")?.0;
    assert!(hint.contains("Magic 20 +4"), "{hint}");
    assert!(hint.contains("You have 55 percent to go"), "{hint}");
    app.world_mut().entity_mut(row).insert(Hovered(false));
    let header = app
        .world_mut()
        .query_filtered::<Entity, With<Header>>()
        .single(app.world())?;
    outbox.push(vec![oteryn_session::SessionEvent::InventoryCapacity(
        oteryn_session::AppliedDelta {
            server_sequence: 2,
            base_revision: 1,
            new_revision: 2,
            value: oteryn_session::inventory_capacity::InventoryCapacity {
                capacity: 60000,
                free: 31000,
            },
        },
    )]);
    app.world_mut().entity_mut(header).insert(Hovered(true));
    app.update();
    assert!(
        app.world()
            .get::<Text>(tooltip)
            .ok_or("XP tooltip")?
            .0
            .contains("XP/hour: 0")
    );
    let hover_row = |app: &mut App, row: Entity| {
        app.world_mut().entity_mut(row).insert(Hovered(true));
        app.update();
        app.update();
        let text = app.world().get::<Text>(tooltip).map(|text| text.0.clone());
        app.world_mut().entity_mut(row).insert(Hovered(false));
        app.update();
        text.unwrap_or_default()
    };
    let capacity = app
        .world_mut()
        .query::<(Entity, &ResourceRow)>()
        .iter(app.world())
        .find_map(|(entity, row)| (row.0 == 5).then_some(entity))
        .ok_or("capacity row")?;
    assert_eq!(
        hover_row(&mut app, capacity),
        "You have 310 of 600 capacity left"
    );
    app.update();
    let details = &app.world().get::<Text>(tooltip).ok_or("tooltip")?.0;
    assert!(details.contains("Base XP rate: 100%"));
    assert!(details.contains("Low-level bonus: 41.67%"));
    assert!(details.contains("Capacity: 310.00 / 600.00 oz"));
    Ok(())
}

#[test]
fn skills_toggle_one_bar_keeps_skill_and_other_bars_visible()
-> Result<(), Box<dyn std::error::Error>> {
    let (mut app, _, outbox) = super::super::tests::app()?;
    outbox.bevy_hud_skills_fixture()?;
    app.update();
    choose(&mut app, "Magic")?;
    for (track, node) in app.world_mut().query::<(&Track, &Node)>().iter(app.world()) {
        assert_eq!(
            node.display,
            if track.0 == 0 {
                Display::None
            } else {
                Display::Flex
            }
        );
    }
    assert_eq!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .skills_widget()
            .rows
            .len(),
        8
    );
    Ok(())
}

/// Opens the menu, chooses the entry and checks that the menu closes.
fn choose(app: &mut App, caption: &str) -> Result<(), Box<dyn std::error::Error>> {
    open_skills_menu(app)?;
    let entry = menu_entry(app, caption).ok_or_else(|| format!("missing {caption}"))?;
    app.world_mut().trigger(Activate { entity: entry });
    app.update();
    assert!(
        menu_entry(app, caption).is_none(),
        "the menu closes after {caption}"
    );
    Ok(())
}

fn menu_entry(app: &mut App, caption: &str) -> Option<Entity> {
    use crate::bevy_shell::gameplay_dialogs::popup::PopupEntry;
    let world = app.world_mut();
    world
        .query_filtered::<(Entity, &Children), With<PopupEntry>>()
        .iter(world)
        .find(|(_, children)| {
            children.iter().any(|child| {
                world
                    .get::<Text>(child)
                    .is_some_and(|text| text.0 == caption)
            })
        })
        .map(|(entry, _)| entry)
}

fn open_skills_menu(app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
    let menu = app
        .world_mut()
        .query_filtered::<Entity, With<Header>>()
        .single(app.world())?;
    app.world_mut()
        .trigger(bevy::picking::events::PointerClick {
            entity: menu,
            pointer: bevy::picking::events::Pointer::new(
                bevy::picking::pointer::PointerId::Mouse,
                bevy::picking::pointer::Location {
                    target: bevy::camera::NormalizedRenderTarget::None {
                        width: 100,
                        height: 100,
                    },
                    position: Vec2::ZERO,
                },
            ),
            button: bevy::picking::pointer::PointerButton::Secondary,
            hit: bevy::picking::backend::HitData::new(Entity::PLACEHOLDER, 0., None, None),
            duration: std::time::Duration::ZERO,
            count: 1,
        });
    app.update();
    Ok(())
}

#[test]
fn skills_combat_group_toggle_shows_confirmed_offence() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::cyclopedia_character::{
        CharacterTab, TabView,
        combat::{CombatStat, CombatStats},
    };
    let (mut app, _commands, outbox) = super::super::tests::app()?;
    outbox.bevy_cyclopedia_initialize(true, false, false);
    app.update();
    let header = app
        .world_mut()
        .query_filtered::<Entity, With<Header>>()
        .single(app.world())?;
    app.world_mut()
        .entity_mut(header)
        .insert(InheritedVisibility::VISIBLE);
    app.update();
    // The group is on from the start.
    let mut stats = CombatStats::new(CharacterTab::Offence, 1, 1, 1).map_err(|_| "stats")?;
    stats
        .set(CombatStat::AttackTotal, 35)
        .map_err(|_| "attack")?;
    stats
        .set(CombatStat::LifeLeech, 114_000)
        .map_err(|_| "life leech")?;
    stats
        .set(CombatStat::ManaLeech, 0)
        .map_err(|_| "mana leech")?;
    outbox.skills_combat_result(
        CharacterTab::Offence,
        &oteryn_client_runtime::raw_feature::GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: oteryn_client_runtime::CommandStatus::Accepted,
            payload: TabView::Combat(stats).encode().map_err(|_| "encode")?,
        },
    );
    app.update();
    let rows = |app: &mut App| {
        let world = app.world_mut();
        world
            .query::<&Text>()
            .iter(world)
            .map(|text| text.0.clone())
            .filter(|text| {
                ["Attack Value", "35", "Life Leech", "+ 11.4%", "Mana Leech"]
                    .contains(&text.as_str())
            })
            .collect::<std::collections::BTreeSet<_>>()
    };
    // One row per value; a zero has none.
    assert_eq!(
        rows(&mut app),
        ["Attack Value", "35", "Life Leech", "+ 11.4%"]
            .map(str::to_owned)
            .into()
    );
    choose(&mut app, "Offence Stats")?;
    app.update();
    assert!(rows(&mut app).is_empty());
    Ok(())
}

#[test]
fn top_bar_shows_unavailable_when_current_levels_absent() -> Result<(), Box<dyn std::error::Error>>
{
    use oteryn_session::skill_display::{
        CAPABILITY_SKILL_DISPLAY_V1, COMMAND_TYPE_SKILL_DISPLAY_QUERY, SkillDisplay,
    };
    use oteryn_session::skill_progress::{SkillProgress, SkillProgressSnapshot};

    let reply = SkillDisplay {
        trained: SkillProgressSnapshot {
            skills: [SkillProgress {
                level: 20,
                progress: 450,
                required: 1000,
                percent: 4500,
            }; 8],
        },
        level: 30,
        loyalty_levels: [23; 8],
        current_levels: None,
        ..default()
    };
    crate::bevy_shell::hints::with_hud_reply(
        CAPABILITY_SKILL_DISPLAY_V1,
        COMMAND_TYPE_SKILL_DISPLAY_QUERY,
        reply.encode().ok_or("skill display reply")?,
        move |session| async move {
            let (mut app, commands, outbox) = super::super::tests::app()?;
            let task = tokio::spawn(crate::play::run_session(session, commands, outbox));
            app.world_mut()
                .non_send_mut::<HostOwner>()
                .settings
                .preferences
                .status_bar_skills[3] = true;
            loop {
                app.update();
                let host = app.world().non_send::<HostOwner>();
                if host
                    .play
                    .as_ref()
                    .ok_or("play")?
                    .link
                    .skill_progress_panel()
                    .complete
                    == Some(reply)
                {
                    break;
                }
                tokio::task::yield_now().await;
            }
            app.update();
            let widget = app
                .world_mut()
                .query::<(&Value, &Text)>()
                .iter(app.world())
                .find_map(|(value, text)| (value.0 == 3).then_some(text.0.as_str()))
                .ok_or("Sword skill")?;
            assert_eq!(widget, "20 / 23 / —");
            let node = app
                .world_mut()
                .query_filtered::<&Node, With<super::super::top_bar::SelectedSkills>>()
                .single(app.world())?;
            assert_eq!(node.display, Display::Flex);
            let text = app
                .world_mut()
                .query::<(&super::super::top_bar::SkillText, &Text)>()
                .iter(app.world())
                .find_map(|(skill, text)| (skill.0 == 3).then_some(text.0.as_str()))
                .ok_or("Sword on the status bar")?;
            assert_eq!(text, "Sword —");
            task.abort();
            Ok(())
        },
    )
}

#[test]
fn skills_menu_follows_swapped_mouse_buttons() -> Result<(), Box<dyn std::error::Error>> {
    use bevy::picking::{
        backend::HitData,
        events::{Pointer, PointerClick},
        pointer::{Location, PointerButton, PointerId},
    };
    let (mut app, _, outbox) = super::super::tests::app()?;
    outbox.bevy_hud_skills_fixture()?;
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .settings
        .preferences
        .swap_mouse_buttons = true;
    app.update();
    let header = app
        .world_mut()
        .query_filtered::<Entity, With<Header>>()
        .single(app.world())?;
    app.world_mut().trigger(PointerClick {
        entity: header,
        pointer: Pointer::new(
            PointerId::Mouse,
            Location {
                target: bevy::camera::NormalizedRenderTarget::None {
                    width: 100,
                    height: 100,
                },
                position: Vec2::ZERO,
            },
        ),
        button: PointerButton::Primary,
        hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
        duration: std::time::Duration::ZERO,
        count: 1,
    });
    app.update();
    assert!(
        menu_entry(&mut app, "Magic").is_some(),
        "the swapped click opens the menu"
    );
    Ok(())
}

#[test]
fn skills_resources_use_authoritative_units() {
    assert_eq!(resource_text(0, 19792), "197.92%");
    assert_eq!(resource_text(1, 50), "50%");
    assert_eq!(resource_text(7, -1), "Unlimited");
    assert_eq!(resource_text(7, 60001), "1:01");
    assert_eq!(resource_text(7, 3_599_000), "59:59");
    assert_eq!(resource_text(7, 3_725_000), "1:02:05");
    assert_eq!(resource_text(8, 2510), "41:50");
    assert_eq!(resource_text(3, 10_000), "10,000");
    assert_eq!(resource_text(3, 999), "999");
}

#[cfg(feature = "live-ui")]
#[test]
fn offline_skills_use_the_regular_projection_and_resource_units() {
    use crate::play::feature_0274_loyalty_skills::view::SkillsLayout;
    let panel = preview_panel();
    let widget = SkillsLayout::default().project(&panel, &default());
    assert_eq!(widget.rows.len(), 8);
    assert_eq!(widget.level_progress, Some(0));
    for row in &widget.rows {
        let i = usize::from(row.family);
        assert_eq!(
            row.progress,
            Some([2500, 7500, 3300, 9000, 1000, 6000, 4500, 8000][i])
        );
        assert_eq!(
            skill_color(row.family),
            if i == 0 {
                Color::srgb_u8(255, 0, 0)
            } else {
                Color::srgb_u8(0, 255, 0)
            }
        );
    }
    assert_eq!(panel.complete.map(|complete| complete.level), Some(1));
    let values = preview_resources();
    for (index, caption) in [
        (0, "200.00%"),
        (1, "0%"),
        (2, "155"),
        (3, "60"),
        (8, "42:00"),
    ] {
        assert_eq!(
            values[index]
                .map(|value| resource_text(index, value))
                .as_deref(),
            Some(caption)
        );
    }
}

#[test]
fn narrow_skill_columns_fit_without_growing_or_losing_their_left_edge() {
    for zoom in [1., 1.22, 1.5, 2.] {
        let fit = super::fit_width(80. * zoom, 100. * zoom);
        assert!((fit.scale.x - 0.8).abs() < 0.0001);
        assert_eq!(fit.scale.y, 1.);
        assert!(matches!(fit.translation.x, Val::Percent(offset) if (offset + 10.).abs() < 0.001));
        assert_eq!(
            super::fit_width(100. * zoom, 80. * zoom),
            UiTransform::IDENTITY
        );
    }
    assert_eq!(super::fit_width(0., 100.), UiTransform::IDENTITY);
    assert_eq!(super::fit_width(60., f32::NAN), UiTransform::IDENTITY);
}
