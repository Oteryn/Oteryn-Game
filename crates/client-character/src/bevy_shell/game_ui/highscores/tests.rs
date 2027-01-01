use super::*;
use oteryn_client_runtime::highscores::wire;
type TestResult = Result<(), Box<dyn std::error::Error>>;
fn panel() -> HighscoresPanel {
    let own = wire::HighscoreRow {
        rank: 51,
        name: "Own Hero".into(),
        vocation: "knight".into(),
        level: 100,
        value: 1_234_900,
    };
    let mut panel = HighscoresPanel::default();
    panel.selected = true;
    panel.reply = Some(wire::HighscoresResult {
        world: None,
        total_pages: None,
        own_page: Some(2),
        category: 1,
        snapshot_id: 7,
        computed_at: 60000,
        page: 2,
        has_more: true,
        rows: vec![
            own.clone(),
            wire::HighscoreRow {
                rank: 52,
                name: "Other Hero".into(),
                ..own.clone()
            },
        ],
        own_row: Some(own),
    });
    panel
}
fn query(
    panel: &mut HighscoresPanel,
    kind: Kind,
) -> Result<wire::HighscoresQuery, Box<dyn std::error::Error>> {
    // A filter is picked first and asked for by Submit.
    let (shown, kind) = match kind {
        Kind::PickCategory(_) | Kind::PickVocation(_) | Kind::World(_) | Kind::WorldType(_) => (
            Draft::shown(Some(pick(panel, kind).ok_or("pick")?), panel),
            Kind::Submit,
        ),
        _ => (panel.clone(), kind),
    };
    let action = request_action(&shown, kind).ok_or("action")?;
    let command = oteryn_client_ui::highscores::request(panel, action).ok_or("command")?;
    wire::decode_highscores_query(&command.payload).map_err(|e| format!("{e:?}").into())
}
#[test]
fn highscores_filter_change_requests_page() -> TestResult {
    for kind in [
        Kind::PickCategory(2),
        Kind::PickVocation(1),
        Kind::World(Some(
            wire::WorldId::decode(&[1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 1])
                .map_err(|e| format!("{e:?}"))?,
        )),
    ] {
        let mut p = panel();
        let q = query(&mut p, kind)?;
        assert_eq!(q.page, 1);
        assert_eq!(q.snapshot_id, 0);
        match kind {
            Kind::PickCategory(_) => assert_eq!(q.category, 2),
            Kind::PickVocation(_) => assert_eq!(q.vocation, 1),
            Kind::World(world) => assert_eq!(q.world, world),
            _ => return Err("filter".into()),
        }
    }
    Ok(())
}
#[test]
fn highscores_rows_and_own_row_highlight() -> TestResult {
    let p = panel();
    let rows: Vec<_> = table_rows(&p, &[]).collect();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows[0].cells,
        [
            "51.",
            "Own Hero",
            "Knight",
            "Current world",
            "100",
            "1,234,900"
        ]
    );
    assert_eq!(rows[0].color, Color::srgb_u8(0x60, 0xf8, 0x60));
    assert_ne!(rows[0].background, rows[1].background);
    assert_ne!(rows[0].color, rows[1].color);
    assert_eq!(updated_text(&p, 240000), "Last updated 3 minutes ago");
    // 185 minutes after the list was made.
    assert_eq!(updated_text(&p, 11_160_000), "Last updated 3 h ago");
    Ok(())
}
#[test]
fn highscores_own_rank_labels_the_returned_category() -> TestResult {
    use bevy::ecs::system::RunSystemOnce;

    for (category, label) in [(1, "Experience"), (5, "Sword"), (10, "Achievement points")] {
        let mut world = World::new();
        let frame = world.spawn(Node::default()).id();
        let mut panel = panel();
        panel.category = category;
        panel.reply.as_mut().ok_or("highscores reply")?.category = category;
        world
            .run_system_once(move |mut commands: Commands| {
                let skin = Skins {
                    buttons: source::ButtonImages {
                        up: Handle::default(),
                        down: Handle::default(),
                    },
                    checked: Handle::default(),
                    unchecked: Handle::default(),
                    frame: Handle::default(),
                    inset: Handle::default(),
                    font: Handle::default(),
                };
                widgets::body(
                    &mut commands,
                    &skin,
                    frame,
                    Action {
                        generation: 1,
                        revision: 1,
                        kind: Kind::Submit,
                    },
                    &panel,
                    &panel,
                    &[],
                    None,
                    60000,
                    0.,
                );
            })
            .map_err(|error| format!("{error:?}"))?;
        let wanted = format!("Your rank: 51 — Own Hero | Knight | level 100 | {label}: 1,234,900");
        assert!(
            world
                .query::<&Text>()
                .iter(&world)
                .any(|text| text.0 == wanted)
        );
    }
    Ok(())
}

#[test]
fn highscores_paging_bounds() -> TestResult {
    for (kind, page) in [
        (Kind::First, 1),
        (Kind::Previous, 1),
        (Kind::Next, 3),
        (Kind::Last, 3),
        (Kind::Own, 2),
    ] {
        let q = query(&mut panel(), kind)?;
        assert_eq!(q.page, page);
        assert_eq!(q.snapshot_id, 7);
    }
    let mut p = panel();
    let reply = p.reply.as_mut().ok_or("reply")?;
    reply.page = 1;
    reply.has_more = false;
    reply.own_page = None;
    for kind in [
        Kind::First,
        Kind::Previous,
        Kind::Next,
        Kind::Last,
        Kind::Own,
    ] {
        assert!(request_action(&p, kind).is_none());
    }
    p.pending = true;
    assert!(request_action(&p, Kind::Submit).is_none());
    Ok(())
}
#[test]
fn highscores_table_projects_bevy_cells() -> TestResult {
    use bevy::ecs::system::RunSystemOnce;
    let mut world = World::new();
    let parent = world.spawn(Node::default()).id();
    let p = panel();
    world
        .run_system_once(move |mut commands: Commands| {
            widgets::table(&mut commands, Handle::default(), parent, &p, &[]);
        })
        .map_err(|e| format!("{e:?}"))?;
    let cells: Vec<_> = world.query::<(&Text, &TextColor)>().iter(&world).collect();
    assert!(
        cells.iter().any(
            |(text, color)| text.0 == "Own Hero" && color.0 == Color::srgb_u8(0x60, 0xf8, 0x60)
        )
    );
    for heading in [
        "Rank",
        "Character",
        "Vocation",
        "Game World",
        "Level",
        "Points",
    ] {
        assert!(cells.iter().any(|(text, _)| text.0 == heading));
    }
    let stripes: Vec<_> = world
        .query::<(&Children, &BackgroundColor)>()
        .iter(&world)
        .filter(|(children, _)| children.len() == 6)
        .map(|(_, color)| color.0)
        .collect();
    assert_eq!(stripes.len(), 3);
    assert_ne!(stripes[1], stripes[2]);
    Ok(())
}
#[test]
fn highscores_routed_shortcut_is_ctrl_h_without_repeat() -> TestResult {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    let event = NormalizedInputEvent::Key {
        code: KeyCode::new(11)?,
        state: ButtonState::Pressed,
        modifiers: Modifiers::one(Modifier::Control),
        repeat: false,
    };
    assert!(oteryn_client_ui::highscores::open_key(&[event]));
    assert!(!oteryn_client_ui::highscores::open_key(&[
        NormalizedInputEvent::DeviceLost
    ]));
    assert!(!oteryn_client_ui::highscores::open_key(&[
        NormalizedInputEvent::Key {
            code: KeyCode::new(11)?,
            state: ButtonState::Pressed,
            modifiers: Modifiers::one(Modifier::Control),
            repeat: true
        }
    ]));
    Ok(())
}
/// The arrow to the first page asks for it at once instead of for every page on the way.
#[test]
fn highscores_first_page_is_one_request() -> TestResult {
    let mut p = panel();
    p.reply.as_mut().ok_or("reply")?.page = 4;
    let q = query(&mut p, Kind::First)?;
    assert_eq!((q.page, q.snapshot_id), (1, 7));
    Ok(())
}
#[test]
fn highscores_first_and_last_follow_snapshot_until_boundary() -> TestResult {
    for (kind, start, end) in [(Kind::First, 4, 1), (Kind::Last, 2, 5)] {
        let mut p = panel();
        p.reply.as_mut().ok_or("reply")?.page = start;
        while let Some(action) = request_action(&p, kind) {
            let command = oteryn_client_ui::highscores::request(&mut p, action).ok_or("command")?;
            let q =
                wire::decode_highscores_query(&command.payload).map_err(|e| format!("{e:?}"))?;
            assert!((1..=5).contains(&q.page));
            assert_eq!(q.snapshot_id, 7);
            assert!(request_action(&p, kind).is_none());
            p.pending = false;
            let reply = p.reply.as_mut().ok_or("reply")?;
            reply.page = q.page;
            reply.has_more = q.page < 5;
        }
        assert_eq!(p.reply.as_ref().ok_or("reply")?.page, end);
    }
    Ok(())
}
#[test]
fn highscores_categories_respect_loyalty_capability() -> TestResult {
    let mut p = panel();
    assert!(pick(&p, Kind::PickCategory(13)).is_none());
    assert_eq!(query(&mut p, Kind::PickCategory(14))?.category, 14);
    let mut p = panel();
    p.loyalty_selected = true;
    assert_eq!(query(&mut p, Kind::PickCategory(13))?.category, 13);
    Ok(())
}
#[test]
fn highscores_saved_f9_shortcut_dispatch_respects_blocked_input() -> TestResult {
    shortcut_dispatch(false)
}
#[test]
fn highscores_rebound_shortcut_dispatch_respects_blocked_input() -> TestResult {
    shortcut_dispatch(true)
}
fn shortcut_dispatch(rebound: bool) -> TestResult {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    let mut owner = HostOwner::new(None)?;
    let (link, _commands, _outbox) = crate::play::play_channel();
    owner.play = Some(crate::bevy_shell::owner::ActivePlay {
        view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    owner.settings.preferences.rebind(
        "0009-highscores-open",
        if rebound { "ALT+H" } else { "CTRL+SHIFT+F9" },
    )?;
    let event = NormalizedInputEvent::Key {
        code: KeyCode::new(if rebound { 11 } else { 66 })?,
        state: ButtonState::Pressed,
        modifiers: if rebound {
            Modifiers::one(Modifier::Alt)
        } else {
            Modifiers::one(Modifier::Control).with(Modifier::Shift)
        },
        repeat: false,
    };
    owner.route_input(std::slice::from_ref(&event), true);
    assert_eq!(owner.controls.highscores_generation, None);
    owner.route_input(&[event], false);
    assert_eq!(
        owner.controls.highscores_generation,
        Some(owner.generation())
    );
    Ok(())
}

#[test]
fn highscores_unknown_world_shows_words_and_not_its_id() -> TestResult {
    let world =
        wire::WorldId::decode(&[1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 2])
            .map_err(|e| format!("{e:?}"))?;
    let mut p = panel();
    p.reply.as_mut().ok_or("reply")?.world = Some(world);
    assert!(table_rows(&p, &[]).all(|row| row.cells[3] == "Unknown world"));
    let worlds = [(world, "Named World".into())];
    assert!(table_rows(&p, &worlds).all(|row| row.cells[3] == "Named World"));
    Ok(())
}

#[test]
fn srvcat_highscores_world_type_control_emits_the_server_predicate() -> TestResult {
    use oteryn_client_runtime::highscores::catalogue::{self, Entry, WorldType};
    let world =
        wire::WorldId::decode(&[1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 1])
            .map_err(|e| format!("{e:?}"))?;
    let mut p = panel();
    p.catalogue_selected = true;
    p.catalogue_loaded = true;
    p.catalogue = vec![Entry {
        world,
        world_type: WorldType::Optional,
    }];
    let draft = pick(&p, Kind::WorldType(Some(WorldType::Optional))).ok_or("type selector")?;
    let action = request_action(&Draft::shown(Some(draft), &p), Kind::Submit).ok_or("submit")?;
    let command = oteryn_client_ui::highscores::request(&mut p, action).ok_or("type query")?;
    assert_eq!((command.capability, command.command_type), (507, 6245));
    let (query, kind) = catalogue::decode_query(&command.payload).map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        (query.world, kind),
        (Some(world), Some(WorldType::Optional))
    );
    assert_eq!(
        (
            query.category,
            query.vocation,
            query.page,
            query.snapshot_id
        ),
        (1, 0, 1, 0)
    );
    Ok(())
}

#[test]
fn picked_filters_reset_paging_and_preserve_the_other_filter() -> TestResult {
    let mut p = panel();
    p.category = 2;
    p.vocation = 0;
    let q = query(&mut p, Kind::PickVocation(5))?;
    assert_eq!((q.category, q.vocation, q.page), (2, 5, 1));
    let mut p = panel();
    p.category = 2;
    p.vocation = 3;
    let q = query(&mut p, Kind::PickCategory(1))?;
    assert_eq!((q.category, q.vocation, q.page), (1, 3, 1));
    Ok(())
}

#[test]
fn ranking_localizes_wire_professions_and_age() {
    use oteryn_client_ui::localization::{Language, with_language};
    with_language(Language::Pl, || {
        let p = panel();
        let rows: Vec<_> = table_rows(&p, &[]).collect();
        assert_eq!(rows[0].cells[2], "Rycerz");
        assert_eq!(
            updated_text(&p, 240000),
            "Ostatnia aktualizacja: 3 min temu"
        );
        assert_eq!(widgets::term("Magic level"), "Poziom magii");
        assert_eq!(widgets::term("unknown"), "unknown");
    });
}

#[test]
fn ranking_dropdown_respects_capabilities_and_pending_queries() -> TestResult {
    let mut p = panel();
    assert!(pick(&p, Kind::PickCategory(13)).is_none());
    assert!(pick(&p, Kind::PickCategory(15)).is_none());
    assert!(pick(&p, Kind::PickVocation(6)).is_none());
    p.loyalty_selected = true;
    p.vocation = 4;
    let q = query(&mut p, Kind::PickCategory(13))?;
    assert_eq!((q.category, q.vocation, q.page), (13, 4, 1));
    assert!(request_action(&p, Kind::Submit).is_none());
    Ok(())
}

#[test]
fn ranking_scrolls_to_real_own_row_only_on_request() -> TestResult {
    let mut p = panel();
    let reply = p.reply.as_mut().ok_or("reply")?;
    let own = reply.own_row.clone().ok_or("own row")?;
    let mut other = own.clone();
    other.name = "Tied Hero".into();
    reply.rows = vec![other; 30];
    assert_eq!(widgets::result_offset(&p, true), 0.);
    p.reply.as_mut().ok_or("reply")?.rows.push(own);
    assert_eq!(widgets::result_offset(&p, true), 28. * 16.);
    assert_eq!(widgets::result_offset(&p, false), 0.);
    Ok(())
}

#[test]
fn ranking_localizes_filters_and_preserves_wire_names() {
    use oteryn_client_ui::localization::{Language, with_language};
    with_language(Language::De, || {
        assert_eq!(widgets::local("Own rank", "Moja pozycja"), "Mein Rang");
        assert_eq!(model::world_label(None, &[]), "Aktuelle Welt");
        assert_eq!(updated_text(&panel(), 240000), "Vor 3 Minuten aktualisiert");
        assert_eq!(widgets::term("Unlisted Vocation"), "Unlisted Vocation");
        assert_eq!(
            table_rows(&panel(), &[])
                .next()
                .map(|row| row.cells[1].clone()),
            Some("Own Hero".to_owned())
        );
    });
}

#[test]
fn ranking_otui_columns_fit_frame_and_localize() -> TestResult {
    use bevy::ecs::system::RunSystemOnce;
    use oteryn_client_ui::localization::{Language, with_language};
    assert_eq!(widgets::COLUMNS.iter().sum::<f32>(), 666.);
    for (language, headings) in [
        (
            Language::En,
            [
                "Rank",
                "Character",
                "Vocation",
                "Game World",
                "Level",
                "Points",
            ],
        ),
        (
            Language::Pl,
            ["Poz.", "Postać", "Profesja", "Świat", "Poziom", "Punkty"],
        ),
    ] {
        let mut world = World::new();
        let parent = world.spawn(Node::default()).id();
        world
            .run_system_once(move |mut commands: Commands| {
                with_language(language, || {
                    widgets::table(&mut commands, Handle::default(), parent, &panel(), &[])
                });
            })
            .map_err(|error| format!("{error:?}"))?;
        for (caption, width) in headings.into_iter().zip(widgets::COLUMNS) {
            assert!(
                world
                    .query::<(&Text, &Node)>()
                    .iter(&world)
                    .any(|(text, node)| text.0 == caption
                        && node.width == percent(width * 100. / 666.)),
                "{caption}"
            );
        }
    }
    Ok(())
}

/// Submit reads a World list that never arrived first, and keeps the picked filters for the query
/// that follows it.
#[test]
fn highscores_submit_before_the_world_list_keeps_the_picks() -> TestResult {
    use oteryn_client_runtime::highscores::catalogue::COMMAND_CATALOGUE;
    let mut p = panel();
    p.catalogue_selected = true;
    let draft = pick(&p, Kind::PickCategory(5)).ok_or("pick")?;
    let action = request_action(&Draft::shown(Some(draft), &p), Kind::Submit).ok_or("submit")?;
    let command = oteryn_client_ui::highscores::request(&mut p, action).ok_or("command")?;
    assert_eq!(command.command_type, COMMAND_CATALOGUE);
    assert_eq!((p.category, p.vocation, p.pending), (5, 0, true));
    assert_eq!(Draft::of(&p), draft);
    Ok(())
}

#[test]
fn a_page_on_its_way_does_not_shorten_the_highscores_table() -> TestResult {
    use bevy::ecs::system::RunSystemOnce;
    let texts = |pending| -> Result<Vec<String>, Box<dyn std::error::Error>> {
        let mut world = World::new();
        let frame = world.spawn(Node::default()).id();
        let mut shown = panel();
        shown.pending = pending;
        let skins = Skins {
            buttons: source::ButtonImages {
                up: Handle::default(),
                down: Handle::default(),
            },
            checked: Handle::default(),
            unchecked: Handle::default(),
            frame: Handle::default(),
            inset: Handle::default(),
            font: Handle::default(),
        };
        let action = Action {
            generation: 1,
            revision: 1,
            kind: Kind::Close,
        };
        world
            .run_system_once(move |mut commands: Commands| {
                widgets::body(
                    &mut commands,
                    &skins,
                    frame,
                    action,
                    &shown,
                    &shown,
                    &[],
                    None,
                    60_000,
                    0.,
                );
            })
            .map_err(|error| format!("{error:?}"))?;
        let mut texts: Vec<_> = (world.query::<&Text>().iter(&world))
            .map(|text| text.0.clone())
            .collect();
        texts.sort();
        Ok(texts)
    };
    assert_eq!(texts(true)?, texts(false)?);
    Ok(())
}
