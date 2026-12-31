#[test]
fn battle_health_uses_percentage_colours_and_classic_health_stays_red() -> TestResult {
    let (mut app, _commands, outbox) = app()?;
    for (percent, rgb) in [
        (100, [0, 188, 0]),
        (92, [80, 161, 80]),
        (60, [161, 161, 0]),
        (30, [191, 10, 10]),
        (8, [145, 15, 15]),
        (3, [133, 12, 12]),
    ] {
        let mut enemy = row(7);
        if let EntityDetail::Actor { health_percent, .. } = &mut enemy.detail {
            *health_percent = percent;
        }
        outbox.bevy_hud_fixture(
            &[enemy],
            Some(ActorVitals {
                health: u32::from(percent),
                max_health: 100,
                mana: 10,
                max_mana: 20,
                ..default()
            }),
        );
        app.update();
        let expected = Color::srgb_u8(rgb[0], rgb[1], rgb[2]);
        assert_eq!(
            app.world_mut()
                .query::<(&battle::HealthFill, &BackgroundColor)>()
                .iter(app.world())
                .map(|(_, color)| color.0)
                .collect::<Vec<_>>(),
            vec![expected]
        );
        assert_eq!(
            app.world_mut()
                .query::<(&VitalFill, &BackgroundGradient)>()
                .iter(app.world())
                .filter(|(fill, _)| !fill.0)
                .map(|(_, ramp)| ramp.clone())
                .collect::<Vec<_>>(),
            vec![BackgroundGradient::from(LinearGradient::to_bottom(vec![
                ColorStop::new(Color::srgb_u8(128, 49, 48), Val::Percent(0.)),
                ColorStop::new(Color::srgb_u8(206, 73, 71), Val::Percent(46.)),
                ColorStop::new(Color::srgb_u8(255, 122, 118), Val::Percent(82.)),
                ColorStop::new(Color::srgb_u8(204, 91, 88), Val::Percent(100.)),
            ]))]
        );
    }
    Ok(())
}

#[test]
fn compact_status_projects_the_settings_owner() -> TestResult {
    let (mut app, _, _) = app()?;
    for compact in [false, true] {
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .settings
            .preferences
            .compact_status = compact;
        app.update();
        let owner = app.world().non_send::<HostOwner>();
        let play = owner.play.as_ref().ok_or("play")?;
        let status = if compact {
            oteryn_client_ui::spell_action_bar::vitals_text(play.link.actor_vitals().as_ref())
        } else {
            let combined = status_line(play, None);
            for part in [
                play.view.hud_status(),
                play.link.item_movement_status().to_owned(),
                play.link.custom_hotkey_status(),
                format!(
                    "Audio {}% (ready)",
                    play.view.preferences().audio.master_volume
                ),
                "Ctrl+arrows: Turn; Ctrl+F: Follow; Esc: Stop".to_owned(),
            ] {
                assert!(
                    combined.contains(&part),
                    "combined status line misses {part}"
                );
            }
            combined
        };
        let expected = format!("{status}\n{}", play.view.combat_status());
        assert!(
            app.world_mut()
                .query::<(&InfoText, &Text)>()
                .iter(app.world())
                .any(|(_, text)| text.0 == expected)
        );
    }
    Ok(())
}

#[test]
fn compact_status_shows_server_spell_refusal() -> TestResult {
    use crate::combat_input::CombatReport;
    use oteryn_session::SpellCastDisposition;

    let (mut app, _, _) = app()?;
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        owner.settings.preferences.compact_status = true;
        owner
            .play
            .as_mut()
            .ok_or("play")?
            .view
            .apply_combat(CombatReport::Cast(SpellCastDisposition::NotEnoughMana));
    }
    app.update();
    let reason = oteryn_client_runtime::spell::feedback_text(SpellCastDisposition::NotEnoughMana);
    assert!(
        app.world_mut()
            .query::<(&InfoText, &Text)>()
            .iter(app.world())
            .any(|(kind, text)| matches!(kind, InfoText::Status) && text.0.contains(reason))
    );
    Ok(())
}

#[test]
fn parity_a_battle_chord_and_stacked_row_preserve_exact_target() -> TestResult {
    use bevy::picking::{
        backend::HitData,
        events::{Pointer, PointerPress},
        pointer::{Location, PointerButton, PointerId},
    };
    for gesture in 0..3 {
        let chord = gesture == 1;
        let (mut app, mut commands, outbox) = app()?;
        crate::play::PlayLink::bevy_items_fixture(&outbox, None, None, false, false);
        let target = row(7);
        let mut stacked = row(8);
        stacked.entity.identity = [3; 16];
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .play
            .as_mut()
            .ok_or("play")?
            .view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?
            .with_entities(vec![target, stacked])?;
        let entity = app
            .world_mut()
            .query::<(Entity, &HudAction)>()
            .iter(app.world())
            .find_map(|(entity, action)| {
                matches!(action.command, Command::Attack(id) if id == target.entity)
                    .then_some(entity)
            })
            .ok_or("row")?;
        let pointer = Pointer::new(
            PointerId::Mouse,
            Location {
                target: bevy::camera::NormalizedRenderTarget::None {
                    width: 100,
                    height: 100,
                },
                position: Vec2::ZERO,
            },
        );
        if chord {
            app.init_resource::<ButtonInput<MouseButton>>();
            // InputPlugin may publish both releases before picking dispatches these presses.
            for button in [MouseButton::Left, MouseButton::Right] {
                let mut mouse = app.world_mut().resource_mut::<ButtonInput<MouseButton>>();
                mouse.press(button);
                mouse.release(button);
            }
            for button in [PointerButton::Primary, PointerButton::Secondary] {
                app.world_mut().trigger(PointerPress {
                    entity,
                    pointer: pointer.clone(),
                    button,
                    hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
                    count: 1,
                });
            }
        } else if gesture == 0 {
            app.init_resource::<ButtonInput<KeyCode>>();
            app.world_mut()
                .resource_mut::<ButtonInput<KeyCode>>()
                .press(KeyCode::ShiftLeft);
        }
        for button in if chord {
            vec![PointerButton::Primary, PointerButton::Secondary]
        } else if gesture == 0 {
            vec![PointerButton::Primary]
        } else {
            vec![PointerButton::Secondary]
        } {
            app.world_mut().trigger(PointerClick {
                entity,
                pointer: pointer.clone(),
                button,
                hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
                duration: std::time::Duration::ZERO,
                count: 1,
            });
        }
        if gesture == 2 {
            assert!(app.world().non_send::<HostOwner>().dialogs.active());
        } else {
            assert!(
                matches!(commands.try_recv()?, PlayCommand::WorldContext(command) if command.target == oteryn_client_ui::world_interaction::menu::Target::Creature(target.entity) && command.action == oteryn_client_ui::world_interaction::menu::Action::Look)
            );
        }
        assert!(
            commands.try_recv().is_err(),
            "chord releases must not attack or open a second menu"
        );
    }
    Ok(())
}

#[test]
fn edit_lists_button_opens_the_battle_list_editor_form() -> TestResult {
    let (mut app, _, _) = app()?;
    let menu = app
        .world_mut()
        .query::<(Entity, &HudAction)>()
        .iter(app.world())
        .find_map(|(entity, action)| {
            matches!(action.command, Command::BattleMenu).then_some(entity)
        })
        .ok_or("battle list menu button")?;
    app.world_mut().trigger(Activate { entity: menu });
    app.update();
    let button = app
        .world_mut()
        .query::<(Entity, &HudAction)>()
        .iter(app.world())
        .find_map(|(entity, action)| {
            matches!(action.command, Command::BattleListEditor).then_some(entity)
        })
        .ok_or("edit lists button")?;
    app.world_mut().trigger(Activate { entity: button });
    let owner = app.world().non_send::<HostOwner>();
    let link = &owner.play.as_ref().ok_or("play")?.link;
    let form = crate::play::FeatureForm::all()
        .iter()
        .copied()
        .find(|form| form.title(link) == "Battle lists")
        .ok_or("battle list form")?;
    let view = link.feature_form_view(form);
    assert!(view.open);
    assert_eq!(view.fields.first().map(String::as_str), Some("Nearby"));
    Ok(())
}

#[test]
fn the_status_widget_is_a_sidebar_bar_pair_without_prose_or_ids() -> TestResult {
    let (mut app, _, _) = app_with(
        false,
        Some(ActorVitals {
            health: 150,
            max_health: 150,
            mana: 35,
            max_mana: 90,
            ..default()
        }),
    )?;
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .settings
        .preferences
        .classic_status_bars = true;
    app.update();
    let world = app.world_mut();
    let vitals = world
        .query_filtered::<Entity, With<layout::VitalsGrid>>()
        .single(world)?;
    let rows: Vec<Entity> = app
        .world()
        .get::<Children>(vitals)
        .ok_or("status rows")?
        .iter()
        .take(2)
        .collect();
    for (row, key) in rows.into_iter().zip(["status-health", "status-mana"]) {
        let parts: Vec<Entity> = app
            .world()
            .get::<Children>(row)
            .ok_or("status row parts")?
            .iter()
            .collect();
        let icon = app.world().get::<super::super::art::ArtSlot>(parts[0]);
        assert_eq!(icon.map(|slot| slot.key.as_str()), Some(key));
        let size = |entity: Entity| {
            app.world()
                .get::<Node>(entity)
                .map(|node| (node.width, node.height))
        };
        assert_eq!(size(parts[0]), Some((px(12.), px(11.))));
        // The classic sidebar uses an 11 px track, including its 1 px inset.
        assert_eq!(size(parts[1]), Some((px(90.), px(11.))));
        assert_eq!(
            app.world().get::<Node>(parts[1]).map(|node| node.border),
            Some(UiRect::all(px(1.)))
        );
        assert_eq!(
            app.world().get::<Node>(parts[2]).map(|node| node.width),
            Some(px(44.))
        );
    }
    assert_eq!(
        app.world_mut()
            .query::<&InfoText>()
            .iter(app.world())
            .filter(|kind| matches!(kind, InfoText::Status))
            .count(),
        0,
        "the status prose and world ids live only in the developer overlay"
    );
    let text = app
        .world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|value| value.0.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!text.contains("Ctrl+arrows"));
    // The sidebar widget shows the current value only; "cur/max" belongs to the status bar.
    let labels = texts_under(&app, vitals);
    assert!(labels.iter().any(|text| text == "150"));
    assert!(labels.iter().any(|text| text == "35"));
    assert!(!labels.iter().any(|text| text.contains("150/150")));
    Ok(())
}

fn named(app: &mut App, name: &str) -> Result<Entity, Box<dyn std::error::Error>> {
    app.world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find_map(|(entity, found)| (found.as_str() == name).then_some(entity))
        .ok_or_else(|| format!("{name} missing").into())
}
fn texts_under(app: &App, root: Entity) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(entity) = stack.pop() {
        if let Some(text) = app.world().get::<Text>(entity) {
            out.push(text.0.clone());
        }
        stack.extend(app.world().get::<Children>(entity).into_iter().flatten());
    }
    out
}
#[test]
fn top_status_bar_shows_vitals_level_xp_and_conditions_above_the_game_window() -> TestResult {
    let (mut app, mut commands, outbox) = app()?;
    outbox.bevy_hud_skills_fixture()?;
    app.update();
    app.update();
    let bar = app.world().resource::<super::super::StatusBar>().0;
    let top = named(&mut app, "Status bar")?;
    assert_eq!(
        app.world()
            .get::<ChildOf>(top)
            .ok_or("top parent")?
            .parent(),
        bar
    );
    // Line 1: health and mana side by side, each half the width, "cur/max" centred.
    let vitals = named(&mut app, "Status bar vitals")?;
    let halves: Vec<Val> = app
        .world()
        .get::<Children>(vitals)
        .ok_or("vital tracks")?
        .iter()
        .filter_map(|track| app.world().get::<Node>(track).map(|node| node.width))
        .collect();
    assert_eq!(halves, [percent(50.), percent(50.)]);
    let texts = texts_under(&app, vitals);
    assert!(texts.contains(&"42/100".to_owned()), "{texts:?}");
    assert!(texts.contains(&"10/20".to_owned()), "{texts:?}");
    // Line 2: the level, a red XP bar with ticks and the XP Boost button.
    let experience = named(&mut app, "Status bar experience")?;
    assert!(texts_under(&app, experience).contains(&"30".to_owned()));
    let fill = named(&mut app, "Status bar XP fill")?;
    assert_eq!(
        app.world().get::<Node>(fill).ok_or("xp fill")?.width,
        percent(23.45)
    );
    let ticks = app
        .world_mut()
        .query::<&Name>()
        .iter(app.world())
        .filter(|name| name.as_str() == "XP tick")
        .count();
    assert_eq!(ticks, 9);
    // Below: the centred condition row.
    let status = named(&mut app, "Status icons")?;
    let sunken = app
        .world()
        .get::<ChildOf>(status)
        .ok_or("status parent")?
        .parent();
    let centre = app
        .world()
        .get::<ChildOf>(sunken)
        .ok_or("states bar parent")?
        .parent();
    assert_eq!(
        app.world()
            .get::<ChildOf>(centre)
            .ok_or("centre parent")?
            .parent(),
        top
    );
    assert_eq!(
        app.world()
            .get::<Node>(centre)
            .ok_or("centre node")?
            .justify_content,
        JustifyContent::Center
    );
    // XP Boost opens the store.
    while commands.try_recv().is_ok() {}
    let boost = named(&mut app, "status-xp-boost")?;
    app.world_mut().trigger(Activate { entity: boost });
    app.update();
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .store_panel()
            .open
    );
    Ok(())
}

#[test]
fn harmony_stays_visible_when_serene_ends() -> TestResult {
    let (mut app, _, outbox) = app()?;
    for serene in [true, false] {
        outbox.bevy_hud_fixture(
            &[row(7)],
            Some(ActorVitals {
                harmony: 3,
                serene,
                ..default()
            }),
        );
        app.update();
        let world = app.world_mut();
        let node = world
            .query_filtered::<&Node, With<MonkRow>>()
            .single(world)?;
        assert_eq!(node.display, Display::Flex);
        let icon = world
            .query::<(&Name, Option<&Visibility>)>()
            .iter(world)
            .find(|(name, _)| name.as_str() == "status-serene")
            .ok_or("Serene indicator")?;
        assert_eq!(icon.1 == Some(&Visibility::Hidden), !serene);
    }
    Ok(())
}

#[test]
fn xp_boost_button_requests_matching_store_offers() -> TestResult {
    use oteryn_client_runtime::cui3::store::browse;
    let (mut app, mut commands, outbox) = app()?;
    outbox.bevy_store_initialize();
    app.update();
    while commands.try_recv().is_ok() {}
    let boost = named(&mut app, "status-xp-boost")?;
    app.world_mut().trigger(Activate { entity: boost });
    let crate::combat_input::PlayCommand::ServerMechanic(sent) = commands.try_recv()? else {
        return Err("store browse".into());
    };
    let query = browse::Query::decode(&sent.payload).map_err(|e| format!("{e:?}"))?;
    assert!(query.search.is_empty());
    Ok(())
}

#[test]
fn status_bar_visibility_hides_and_restores_top_bar() -> TestResult {
    let (mut app, _, _) = app()?;
    app.update();
    let bar = named(&mut app, "Status bar")?;
    for (enabled, display) in [(false, Display::None), (true, Display::Flex)] {
        let mut host = app.world_mut().non_send_mut::<HostOwner>();
        let mut saved = serde_json::to_value(&host.settings.preferences)?;
        saved["status_bar_visible"] = enabled.into();
        host.settings.preferences = serde_json::from_value(saved)?;
        app.update();
        assert_eq!(
            app.world().get::<Node>(bar).ok_or("status bar")?.display,
            display
        );
    }
    Ok(())
}

#[test]
fn status_bar_projects_selected_skills_and_visibility() -> TestResult {
    let (mut app, _, outbox) = app()?;
    outbox.bevy_hud_skills_fixture()?;
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .settings
        .preferences
        .status_bar_skills[3] = true;
    app.update();
    let top = named(&mut app, "Status bar")?;
    let shown = texts_under(&app, top);
    assert!(shown.contains(&"Sword 24".to_owned()));
    assert!(!shown.contains(&"Axe 24".to_owned()));
    // The bar beside the level has the progress to the next one.
    let fills: Vec<_> = app
        .world_mut()
        .query::<(&super::top_bar::SkillFill, &Node)>()
        .iter(app.world())
        .filter_map(|(skill, node)| (skill.0 == 3).then_some(node.width))
        .collect();
    assert_eq!(fills, [percent(45.)]);
    // Alone it has the whole row, with a second skill half of it.
    let widths = |app: &mut App| -> Vec<Val> {
        app.world_mut()
            .query::<(&super::top_bar::SkillCell, &Node)>()
            .iter(app.world())
            .filter(|(_, node)| node.display == Display::Flex)
            .map(|(_, node)| node.width)
            .collect()
    };
    assert_eq!(widths(&mut app), [percent(100.)]);
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .settings
        .preferences
        .status_bar_skills[4] = true;
    app.update();
    assert_eq!(widths(&mut app), [percent(50.); 2]);
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .settings
        .preferences
        .status_bar_visible = false;
    app.update();
    let bar = app.world().resource::<super::super::StatusBar>().0;
    assert_eq!(
        app.world().get::<Node>(bar).ok_or("status region")?.display,
        Display::None
    );
    Ok(())
}

#[test]
fn compact_bar_fits_vitals_and_experience_on_one_row() -> TestResult {
    let (mut app, _, _) = app()?;
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .settings
        .preferences
        .status_bar_style = 1;
    app.update();
    for name in ["Status bar vitals", "Status bar experience"] {
        let entity = named(&mut app, name)?;
        assert_eq!(
            app.world().get::<Node>(entity).ok_or("status line")?.width,
            percent(50.)
        );
    }
    Ok(())
}

#[test]
fn status_bar_placement_and_style_follow_saved_options() -> TestResult {
    let (mut app, _, _) = app()?;
    app.add_systems(Update, super::super::projection::project_regions);
    let bar = app.world().resource::<super::super::StatusBar>().0;
    let map = app.world().resource::<super::super::GameRegions>().world;
    let map_row = app.world_mut().spawn(Node::default()).add_child(map).id();
    let parent = app
        .world_mut()
        .spawn(Node::default())
        .add_children(&[bar, map_row])
        .id();
    {
        let mut host = app.world_mut().non_send_mut::<HostOwner>();
        let prefs = &mut host.settings.preferences;
        let mut value = serde_json::to_value(&*prefs)?;
        value["status_bar_bottom"] = true.into();
        value["status_bar_style"] = "Parallel".into();
        *prefs = serde_json::from_value(value)?;
    }
    app.update();
    assert_eq!(
        app.world()
            .get::<Children>(parent)
            .ok_or("parent")?
            .iter()
            .collect::<Vec<_>>(),
        [map_row, bar]
    );
    let vitals = named(&mut app, "Status bar vitals")?;
    assert_eq!(
        app.world()
            .get::<Node>(vitals)
            .ok_or("vitals")?
            .flex_direction,
        FlexDirection::Column
    );
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .settings
        .preferences
        .status_bar_visible = false;
    app.update();
    assert_eq!(
        app.world().get::<Node>(bar).ok_or("bar")?.display,
        Display::None
    );
    Ok(())
}

#[test]
fn hud_resource_and_monk_options_hide_their_widgets() -> TestResult {
    let (mut app, _, outbox) = app()?;
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let preferences = &mut owner.settings.preferences;
        preferences.resource_hud.values = false;
        preferences.show_harmony = false;
        preferences.show_serene = false;
    }
    outbox.bevy_hud_fixture(
        &[row(7)],
        Some(ActorVitals {
            health: 91,
            max_health: 100,
            mana: 47,
            max_mana: 50,
            harmony: 3,
            serene: true,
            ..default()
        }),
    );
    app.update();
    let world = app.world_mut();
    assert!(
        world
            .query_filtered::<&Text, Without<super::skills::ResourceValue>>()
            .iter(world)
            .all(|text| text.0 != "91" && text.0 != "47"),
        "hit point and mana values are hidden"
    );
    // The option is for the bars: the skills keep their rows, as in Tibia.
    let shown: Vec<_> = world
        .query::<(&super::skills::ResourceRow, &Node)>()
        .iter(world)
        .filter(|(row, node)| matches!(row.0, 2 | 3) && node.display == Display::Flex)
        .map(|(row, _)| row.0)
        .collect();
    assert_eq!(shown.len(), 2, "hit points and mana stay in Skills");
    let node = world
        .query_filtered::<&Node, With<MonkRow>>()
        .single(world)?;
    assert_eq!(node.display, Display::None);
    Ok(())
}

#[test]
fn normal_status_panel_projects_compact_layout_and_confirmed_resources() -> TestResult {
    let (mut app, _, _) = app_with(
        false,
        Some(ActorVitals {
            soul: 24,
            harmony: 3,
            ..default()
        }),
    )?;
    for enabled in [true, false] {
        {
            let mut host = app.world_mut().non_send_mut::<HostOwner>();
            let prefs = &mut host.settings.preferences;
            prefs.compact_status = enabled;
            prefs.resource_hud.combo = enabled;
            prefs.resource_hud.soul = enabled;
            prefs.resource_hud.stamina = false;
        }
        app.update();
        let world = app.world_mut();
        let grid = world
            .query_filtered::<&Node, With<layout::VitalsGrid>>()
            .single(world)?;
        assert_eq!(grid.grid_template_columns.len(), 1);
        let (node, text) = world
            .query_filtered::<(&Node, &Text), With<layout::ResourceLine>>()
            .single(world)?;
        assert_eq!(text.0, if enabled { "Soul 24   Combo 3/5" } else { "" });
        assert_eq!(
            node.display,
            if enabled {
                Display::Flex
            } else {
                Display::None
            }
        );
    }
    Ok(())
}

#[test]
fn unchanged_status_layout_keeps_change_ticks_until_style_changes() -> TestResult {
    let (mut app, _, _) = app()?;
    let vitals = named(&mut app, "Status bar vitals")?;
    let ticks = |app: &App| {
        app.world()
            .entity(vitals)
            .get_ref::<Node>()
            .map(|n| n.last_changed())
    };
    app.update();
    let before = ticks(&app).ok_or("vitals node")?;
    app.update();
    assert_eq!(ticks(&app), Some(before));
    let prefs = &mut app
        .world_mut()
        .non_send_mut::<HostOwner>()
        .settings
        .preferences;
    prefs.status_bar_style = if prefs.status_bar_style == 3 { 0 } else { 3 };
    app.update();
    let after = ticks(&app).ok_or("vitals node after style change")?;
    assert_ne!(before, after);
    app.update();
    assert_eq!(ticks(&app), Some(after));
    Ok(())
}

#[test]
fn classic_bars_and_customisable_bar_are_independent() -> TestResult {
    let (mut app, _, _outbox) = app()?;
    let top = named(&mut app, "Status bar")?;
    for (classic, custom) in [(true, true), (false, true), (true, false), (false, false)] {
        {
            let mut host = app.world_mut().non_send_mut::<HostOwner>();
            let prefs = &mut host.settings.preferences;
            prefs.compact_status = true;
            prefs.status_panel_visible = false;
            prefs.classic_status_bars = classic;
            prefs.status_bar_visible = custom;
        }
        app.update();
        let world = app.world_mut();
        let grid = world
            .query_filtered::<&Node, With<layout::VitalsGrid>>()
            .single(world)?;
        assert_eq!(grid.display == Display::Grid, classic);
        assert_eq!(
            world.get::<Node>(top).ok_or("top bar")?.display == Display::Flex,
            custom
        );
    }
    Ok(())
}
