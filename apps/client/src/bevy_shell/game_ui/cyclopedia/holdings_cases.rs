#[test]
fn cyclopedia_profile_shows_confirmed_identity_equipment_and_badges_together() -> TestResult {
    use oteryn_client_runtime::cyclopedia_character::{Badge, EquippedItem, profile};
    let (mut app, mut commands, outbox) = fixture()?;
    command(&outbox, &mut commands)?;
    response(&outbox, vec![]);
    app.update();
    click(
        &mut app,
        Kind::Tab(Tab::Character(CharacterTab::Inspection)),
    )?;
    assert_eq!(
        command(&outbox, &mut commands)?.payload,
        profile::request(None)
    );
    response(
        &outbox,
        profile::Profile {
            character: [7; 16],
            name: "Explorer".into(),
            badges: vec![Badge::FledgelingHero],
            equipment: vec![EquippedItem {
                slot: 1,
                definition: "oteryn:item/sword".into(),
                quantity: 1,
            }],
        }
        .encode()
        .map_err(|_| "profile encode")?,
    );
    app.update();
    let rows = texts(&mut app);
    assert!(rows.iter().any(|row| row == "You are inspecting: Explorer"));
    assert!(!rows.iter().any(|row| row.contains("oteryn:item/sword")));
    assert!(
        app.world_mut()
            .query::<&super::parts::HoverText>()
            .iter(app.world())
            .any(|hover| hover.0 == "sword")
    );
    assert!(
        rows.iter()
            .any(|row| row == &format!("Earned badge: {}", Badge::FledgelingHero.name()))
    );
    Ok(())
}

#[test]
fn cyclopedia_badges_tab_queries_visibility_and_toggles_an_earned_badge() -> TestResult {
    use oteryn_client_runtime::cyclopedia_character::{Badge, badge_visibility};
    let (mut app, mut commands, outbox) = fixture()?;
    command(&outbox, &mut commands)?;
    response(&outbox, vec![]);
    app.update();
    click(&mut app, Kind::Tab(Tab::Badges))?;
    let query = command(&outbox, &mut commands)?;
    assert_eq!(query.kind, 387);
    assert_eq!(
        query.payload,
        badge_visibility::Request::Query(None).encode()
    );
    let reply = |hidden: Vec<Badge>| {
        badge_visibility::Reply {
            earned: vec![Badge::FledgelingHero],
            hidden,
        }
        .encode()
        .map_err(|_| "badge reply encode")
    };
    response(&outbox, reply(vec![])?);
    app.update();
    let name = Badge::FledgelingHero.name();
    let rows = texts(&mut app);
    assert!(
        rows.iter()
            .any(|row| row == &format!("{name} — Earned; public")),
        "{rows:?}"
    );
    assert!(
        rows.iter()
            .any(|row| row == &format!("Hide {name} publicly"))
    );
    click(&mut app, Kind::BadgeVisibility(Badge::FledgelingHero.id()))?;
    let toggle = command(&outbox, &mut commands)?;
    assert_eq!(toggle.kind, 387);
    assert_eq!(
        toggle.payload,
        badge_visibility::Request::Set {
            badge: Badge::FledgelingHero,
            public: false,
        }
        .encode()
    );
    assert!(commands.try_recv().is_err());
    response(&outbox, reply(vec![Badge::FledgelingHero])?);
    app.update();
    let rows = texts(&mut app);
    assert!(
        rows.iter()
            .any(|row| row == &format!("{name} — Earned; hidden publicly")),
        "{rows:?}"
    );
    assert!(
        rows.iter()
            .any(|row| row == &format!("Show {name} publicly"))
    );
    Ok(())
}

#[test]
fn cyclopedia_profile_refusal_removes_previously_confirmed_details() -> TestResult {
    use oteryn_client_runtime::cyclopedia_character::{Badge, profile};
    let (mut app, mut commands, outbox) = fixture()?;
    command(&outbox, &mut commands)?;
    response(&outbox, vec![]);
    app.update();
    click(
        &mut app,
        Kind::Tab(Tab::Character(CharacterTab::Inspection)),
    )?;
    command(&outbox, &mut commands)?;
    response(
        &outbox,
        profile::Profile {
            character: [7; 16],
            name: "Explorer".into(),
            badges: vec![Badge::FledgelingHero],
            equipment: vec![],
        }
        .encode()
        .map_err(|_| "profile encode")?,
    );
    app.update();
    assert!(texts(&mut app).iter().any(|row| row.contains("Explorer")));
    click(&mut app, Kind::Refresh)?;
    command(&outbox, &mut commands)?;
    outbox.bevy_cyclopedia_result(&GatedCommandResult {
        command_id: 1,
        server_sequence: 2,
        status: CommandStatus::Rejected,
        payload: vec![],
    });
    app.update();
    let rows = texts(&mut app);
    assert!(
        !rows
            .iter()
            .any(|row| row.contains("Explorer") || row.contains(Badge::FledgelingHero.name()))
    );
    assert!(
        rows.iter()
            .any(|row| row.contains("refused the profile query"))
    );
    Ok(())
}

#[test]
fn cyclopedia_familiars_browse_shared_pages_and_keep_server_look_ids() -> TestResult {
    use oteryn_client_runtime::cyclopedia_character::gallery;
    let (mut app, mut commands, outbox) = fixture()?;
    command(&outbox, &mut commands)?;
    response(&outbox, vec![]);
    app.update();
    click(&mut app, Kind::Tab(Tab::Familiars))?;
    assert_eq!(
        command(&outbox, &mut commands)?.payload,
        gallery::request(0)
    );
    response(
        &outbox,
        gallery::Page {
            offset: 0,
            total: 25,
            entries: (0..24)
                .map(|index| gallery::Entry {
                    kind: gallery::Kind::Outfit,
                    key: format!("outfit/{index}"),
                    look_type: index + 1,
                })
                .collect(),
        }
        .encode()
        .map_err(|_| "first gallery page")?,
    );
    app.update();
    // The list starts with the outfits; the window turns to the familiars by itself.
    assert!(
        !texts(&mut app)
            .iter()
            .any(|row| row.contains("No familiars here"))
    );
    assert_eq!(
        command(&outbox, &mut commands)?.payload,
        gallery::request(24)
    );
    response(
        &outbox,
        gallery::Page {
            offset: 24,
            total: 25,
            entries: vec![gallery::Entry {
                kind: gallery::Kind::Familiar,
                key: "oteryn:familiar/sorcerer".into(),
                look_type: 13,
            }],
        }
        .encode()
        .map_err(|_| "last gallery page")?,
    );
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&super::cyclopedia::artwork::Portrait>()
            .iter(app.world())
            .map(|portrait| portrait.look)
            .collect::<Vec<_>>(),
        [13]
    );
    let next_disabled = app
        .world_mut()
        .query::<(&Control, Option<&bevy::ui::InteractionDisabled>)>()
        .iter(app.world())
        .any(|(control, disabled)| control.kind == Kind::Next && disabled.is_some());
    assert!(next_disabled);
    click(&mut app, Kind::Previous)?;
    assert_eq!(
        command(&outbox, &mut commands)?.payload,
        gallery::request(0)
    );
    Ok(())
}

#[test]
fn srvcat_holdings_search_location_and_pages_use_named_server_results() -> TestResult {
    use oteryn_client_runtime::cyclopedia_character::items::{self, Location, Page, Row, filtered};
    let (mut app, mut commands, outbox) = fixture()?;
    command(&outbox, &mut commands)?;
    response(&outbox, Vec::new());
    outbox.bevy_holdings_initialize();
    app.update();
    click(&mut app, Kind::Tab(Tab::Items))?;
    assert_eq!(
        filtered::Query::decode(&command(&outbox, &mut commands)?.payload)
            .map_err(|e| format!("{e:?}"))?
            .offset,
        0
    );
    let rows = (0..items::PAGE_SIZE)
        .map(|i| Row {
            definition: format!("oteryn:item.a{i:02}"),
            quantities: [1, 0, 2, 0],
        })
        .collect();
    response(
        &outbox,
        filtered::Page {
            holdings: Page {
                offset: 0,
                total: 25,
                rows,
            },
            names: (0..24).map(|i| format!("Item {i}")).collect(),
        }
        .encode()
        .map_err(|e| format!("{e:?}"))?,
    );
    app.update();
    click(&mut app, Kind::Next)?;
    let next = filtered::Query::decode(&command(&outbox, &mut commands)?.payload)
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(next.offset, 24);
    let row = Row {
        definition: "oteryn:item.tibia.i3031".into(),
        quantities: [7, 0, 5, 0],
    };
    response(
        &outbox,
        filtered::Page {
            holdings: Page {
                offset: 24,
                total: 25,
                rows: vec![row.clone()],
            },
            names: vec!["gold coin".into()],
        }
        .encode()
        .map_err(|e| format!("{e:?}"))?,
    );
    app.update();
    assert!(texts(&mut app).iter().any(|text| text == "gold coin: 7"));
    type_holdings_search(&mut app, "GoLd")?;
    let query = filtered::Query::decode(&command(&outbox, &mut commands)?.payload)
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        (query.offset, query.search.as_str(), query.location),
        (0, "GoLd", Some(Location::Inventory))
    );
    let found = filtered::Page {
        holdings: Page {
            offset: 0,
            total: 1,
            rows: vec![row],
        },
        names: vec!["gold coin".into()],
    }
    .encode()
    .map_err(|e| format!("{e:?}"))?;
    response(&outbox, found.clone());
    app.update();
    // Two places are asked for together and added up here.
    click(&mut app, Kind::HoldingsLocation(Location::Stash))?;
    let query = filtered::Query::decode(&command(&outbox, &mut commands)?.payload)
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!((query.search.as_str(), query.location), ("GoLd", None));
    response(&outbox, found);
    app.update();
    assert!(texts(&mut app).iter().any(|text| text == "gold coin: 12"));
    click(&mut app, Kind::HoldingsLocation(Location::Inventory))?;
    let query = filtered::Query::decode(&command(&outbox, &mut commands)?.payload)
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        (query.offset, query.search.as_str(), query.location),
        (0, "GoLd", Some(Location::Stash))
    );
    Ok(())
}

#[test]
fn refused_holdings_query_preserves_draft_and_confirmed_page_and_location() -> TestResult {
    run_holdings_scenario(false)
}

#[test]
fn edited_back_holdings_draft_survives_the_submitted_search_reply() -> TestResult {
    run_holdings_scenario(true)
}

fn run_holdings_scenario(edit_back: bool) -> TestResult {
    use std::time::Duration;

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())?;
            runtime.block_on(async {
                tokio::time::timeout(Duration::from_secs(10), holdings_scenario(edit_back))
                    .await
                    .map_err(|error| error.to_string())?
                    .map_err(|error| error.to_string())
            })
        })?
        .join()
        .map_err(|_| "holdings scenario panicked")??;
    Ok(())
}

async fn holdings_scenario(edit_back: bool) -> TestResult {
    use oteryn_client_runtime::cyclopedia_character::items::{
        Location, PAGE_SIZE, Page, Row, filtered,
    };
    use oteryn_session::{Admission, Session, read_frame, test_support::wire, write_frame};
    use std::time::Duration;

    let (mut app, commands, outbox) = fixture()?;
    let (transport, mut peer) = tokio::io::duplex(64 * 1024);
    let caps = &[199, filtered::CAPABILITY];
    let id = |marker| [marker, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 0];
    let admit = Session::admit(
        transport,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: wire::CharacterId::decode(&id(4))?,
            admission_material: b"holdings-refusal-test",
            client_build_id: "holdings-refusal-test",
            supported_capabilities: caps,
            deadline: Duration::from_secs(5),
        },
    );
    let join = async {
        read_frame(&mut peer).await?;
        let accepted = wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(1))?,
            world_id: wire::WorldId::decode(&id(2))?,
            channel_id: wire::ChannelId::decode(&id(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: caps,
        })?;
        write_frame(&mut peer, &accepted).await?;
        let spatial = wire::world_spatial::encode_world_spatial(
            &wire::world_spatial::WorldSpatialObservation {
                content_generation: [17; 32],
                actor_position: wire::world_spatial::ActorPosition {
                    x: 100,
                    y: 100,
                    floor: 7,
                },
            },
        );
        let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
            .map_err(|error| format!("{error:?}"))?;
        let domains = [
            wire::DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: 1,
                payload: &spatial,
            },
            wire::DomainSnapshot {
                domain_id: 2,
                revision: 1,
                snapshot_type: 1,
                payload: &overlay,
            },
        ];
        for frame in wire::encode_single_chunk_snapshot(1, 1, 0, &domains)? {
            write_frame(&mut peer, &frame).await?;
        }
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    let (session, joined) = tokio::join!(admit, join);
    joined?;
    let task = tokio::spawn(crate::play::run_session(session?, commands, outbox));
    holdings_exchange(
        &mut app,
        &mut peer,
        &[1, 0, 0, 20],
        CommandStatus::Rejected,
        &[],
    )
    .await?;
    let page_size = PAGE_SIZE as u16;
    let total = 2 * page_size + 1;
    let page = |offset| {
        filtered::Page {
            holdings: Page {
                offset,
                total,
                rows: (offset..total)
                    .take(PAGE_SIZE)
                    .map(|index| Row {
                        definition: format!("oteryn:item.test-coin-{index:02}"),
                        quantities: [0, 0, 1, 0],
                    })
                    .collect(),
            },
            names: (offset..total)
                .take(PAGE_SIZE)
                .map(|index| format!("Gold coin {index}"))
                .collect(),
        }
        .encode()
        .map_err(|error| format!("{error:?}"))
    };
    let query = |offset, search: &str, location| {
        filtered::Query {
            offset,
            search: search.into(),
            location,
        }
        .encode()
        .map_err(|error| format!("{error:?}"))
    };
    let inventory = Some(Location::Inventory);
    if edit_back {
        click(&mut app, Kind::Tab(Tab::Items))?;
        holdings_exchange(
            &mut app,
            &mut peer,
            &query(0, "", inventory)?,
            CommandStatus::Accepted,
            &page(0)?,
        )
        .await?;
        type_holdings_search(&mut app, "shield")?;
        holdings_exchange(
            &mut app,
            &mut peer,
            &query(0, "shield", inventory)?,
            CommandStatus::Accepted,
            &page(0)?,
        )
        .await?;

        type_holdings_search(&mut app, "sword")?;
        // An edit before the session takes the request would replace it.
        let asked = |app: &App| {
            app.world()
                .non_send::<HostOwner>()
                .play
                .as_ref()
                .is_some_and(|play| {
                    let items = play.link.cyclopedia_character_panel().items;
                    items.pending_offset.is_some()
                })
        };
        while !asked(&app) {
            tokio::task::yield_now().await;
        }
        set_holdings_search(&mut app, "shield")?;
        app.update();
        holdings_exchange(
            &mut app,
            &mut peer,
            &query(0, "sword", inventory)?,
            CommandStatus::Accepted,
            &page(0)?,
        )
        .await?;
        let field = app
            .world_mut()
            .query_filtered::<&bevy::text::EditableText, With<cyclopedia::HoldingsSearch>>()
            .single(app.world())?;
        assert_eq!(
            field.value().to_string(),
            "shield",
            "the reply must preserve the edit made after submission"
        );
        // The newer text followed by itself after the reply.
        holdings_exchange(
            &mut app,
            &mut peer,
            &query(0, "shield", inventory)?,
            CommandStatus::Accepted,
            &page(0)?,
        )
        .await?;
        drop(app);
        task.await?;
        return Ok(());
    }
    let stash = Some(Location::Stash);
    for (action, offset, search, location) in [
        (Kind::Tab(Tab::Items), 0, "", inventory),
        (Kind::HoldingsLocation(Location::Stash), 0, "gold", None),
        (
            Kind::HoldingsLocation(Location::Inventory),
            0,
            "gold",
            stash,
        ),
        (Kind::Next, page_size, "gold", stash),
    ] {
        if matches!(action, Kind::HoldingsLocation(_)) {
            set_holdings_search(&mut app, search)?;
        }
        click(&mut app, action)?;
        holdings_exchange(
            &mut app,
            &mut peer,
            &query(offset, search, location)?,
            CommandStatus::Accepted,
            &page(offset)?,
        )
        .await?;
    }

    for (place, search, location) in [
        (None, "silver", stash),
        (Some(Location::Depot), "gold", None),
    ] {
        set_holdings_search(&mut app, search)?;
        match place {
            Some(place) => click(&mut app, Kind::HoldingsLocation(place))?,
            None => app.update(),
        }
        holdings_exchange(
            &mut app,
            &mut peer,
            &query(0, search, location)?,
            CommandStatus::Rejected,
            &[],
        )
        .await?;
        let field = app
            .world_mut()
            .query_filtered::<&bevy::text::EditableText, With<cyclopedia::HoldingsSearch>>()
            .single(app.world())?;
        assert_eq!(field.value().to_string(), search);
        let checked: Vec<_> = app
            .world_mut()
            .query_filtered::<&Control, With<bevy::ui::Checked>>()
            .iter(app.world())
            .filter_map(|control| match control.kind {
                Kind::HoldingsLocation(location) => Some(location),
                _ => None,
            })
            .collect();
        assert_eq!(checked, [Location::Stash]);
        let visible = texts(&mut app);
        assert!(visible.iter().any(|text| text == "Page 2 / 3"));
        assert!(
            visible
                .iter()
                .any(|text| *text == format!("Gold coin {page_size}: 1"))
        );
        assert!(visible.iter().any(|text| text.contains("server refused")));
    }
    click(&mut app, Kind::Next)?;
    let last_offset = 2 * page_size;
    holdings_exchange(
        &mut app,
        &mut peer,
        &query(last_offset, "gold", stash)?,
        CommandStatus::Accepted,
        &page(last_offset)?,
    )
    .await?;
    assert!(texts(&mut app).iter().any(|text| text == "Page 3 / 3"));
    drop(app);
    task.await?;
    Ok(())
}

/// Types a search; it is sent without a button.
fn type_holdings_search(app: &mut App, value: &str) -> TestResult {
    set_holdings_search(app, value)?;
    app.update();
    Ok(())
}

fn set_holdings_search(app: &mut App, value: &str) -> TestResult {
    let world = app.world_mut();
    world
        .query_filtered::<&mut bevy::text::EditableText, With<cyclopedia::HoldingsSearch>>()
        .single_mut(world)?
        .editor_mut()
        .set_text(value);
    Ok(())
}

async fn holdings_exchange(
    app: &mut App,
    peer: &mut tokio::io::DuplexStream,
    expected: &[u8],
    status: CommandStatus,
    payload: &[u8],
) -> TestResult {
    use oteryn_session::{read_frame, test_support::wire, write_frame};

    let frame = read_frame(peer).await?;
    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!((command.command_type, command.payload), (388, expected));
    let reply =
        wire::encode_command_result(1, command.command_id, command.command_id, status, payload)?;
    write_frame(peer, &reply).await?;
    let owner = app.world().non_send::<HostOwner>();
    let play = owner.play.as_ref().ok_or("lost play session")?;
    while play.link.cyclopedia_character_panel().pending {
        tokio::task::yield_now().await;
    }
    app.update();
    Ok(())
}

fn named_node(app: &mut App, name: &str) -> Result<(Entity, Node), Box<dyn std::error::Error>> {
    app.world_mut()
        .query::<(Entity, &Name, &Node)>()
        .iter(app.world())
        .find_map(|(entity, candidate, node)| {
            (candidate.as_str() == name).then(|| (entity, node.clone()))
        })
        .ok_or_else(|| format!("{name} absent").into())
}
#[test]
fn cyclopedia_window_uses_global_geometry_and_caption() -> TestResult {
    let (mut app, _, _) = fixture()?;
    let (_, window) = named_node(&mut app, "cyclopedia.window")?;
    assert_eq!((window.width, window.height), (px(700.), px(538.)));
    let (tabs, column) = named_node(&mut app, "cyclopedia.tabs")?;
    assert_eq!(column.width, px(164.));
    assert_eq!(column.flex_direction, FlexDirection::Column);
    let (_, page) = named_node(&mut app, "cyclopedia.page")?;
    assert_eq!(page.flex_grow, 1.);
    assert!(texts(&mut app).iter().any(|text| text == "Cyclopedia"));
    let active = app
        .world_mut()
        .query_filtered::<(Entity, &Control), With<bevy::ui::Checked>>()
        .iter(app.world())
        .find_map(|(entity, control)| (control.kind == Kind::Tab(Tab::General)).then_some(entity))
        .ok_or("active tab absent")?;
    let mut ancestors = std::iter::successors(Some(active), |entity| {
        app.world().get::<ChildOf>(*entity).map(ChildOf::parent)
    });
    assert!(ancestors.any(|entity| entity == tabs));
    Ok(())
}

#[test]
fn holdings_search_can_acquire_focus() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    command(&outbox, &mut commands)?;
    response(&outbox, Vec::new());
    outbox.bevy_holdings_initialize();
    app.update();
    click(&mut app, Kind::Tab(Tab::Items))?;
    let world = app.world_mut();
    let field = world
        .query_filtered::<Entity, With<cyclopedia::HoldingsSearch>>()
        .single(world)?;
    crate::bevy_shell::ui::assert_editor_acquires_focus(world, field);
    Ok(())
}

#[test]
fn cyclopedia_badge_filters_follow_confirmed_earned_and_visibility() -> TestResult {
    use oteryn_client_runtime::cyclopedia_character::{Badge, badge_visibility};
    let (mut app, mut commands, outbox) = fixture()?;
    command(&outbox, &mut commands)?;
    response(&outbox, vec![]);
    app.update();
    click(&mut app, Kind::Tab(Tab::Badges))?;
    command(&outbox, &mut commands)?;
    let [public, hidden, locked, ..] = Badge::ALL;
    response(
        &outbox,
        badge_visibility::Reply {
            earned: vec![public, hidden],
            hidden: vec![hidden],
        }
        .encode()
        .map_err(|_| "badge reply encode")?,
    );
    app.update();
    let rows = [
        format!("{} — Earned; public", public.name()),
        format!("{} — Earned; hidden publicly", hidden.name()),
        format!("{} — Locked", locked.name()),
    ];
    for (label, expected) in [
        ("Earned", [true, true, false]),
        ("Locked", [false, false, true]),
        ("Public", [true, false, false]),
        ("Hidden", [false, true, false]),
        ("All", [true, true, true]),
    ] {
        let button = app
            .world_mut()
            .query::<(&Text, &ChildOf)>()
            .iter(app.world())
            .find_map(|(text, parent)| (text.0 == label).then_some(parent.parent()))
            .ok_or_else(|| format!("missing {label} badge filter"))?;
        app.world_mut().trigger(Activate { entity: button });
        app.update();
        let displayed = texts(&mut app);
        assert_eq!(rows.each_ref().map(|row| displayed.contains(row)), expected);
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}

#[test]
fn queued_cyclopedia_history_next_captures_recent_deaths_and_offset() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    assert_eq!(command(&outbox, &mut commands)?.payload, [1, 0, 0, 20]);
    click(
        &mut app,
        Kind::Tab(Tab::Character(CharacterTab::RecentDeaths)),
    )?;
    response(&outbox, vec![]);
    assert_eq!(command(&outbox, &mut commands)?.payload, [2, 0, 0, 20]);
    let deaths = TabView::RecentDeaths(vec![(1234, "Rat".into()); 20])
        .encode_extended(&TabExtension {
            vocation_id: None,
            deaths: Some(vec![
                DeathDetails {
                    level: 80,
                    killer: "Rat".into(),
                    most_damage: "Rat".into(),
                    unjustified: false,
                };
                20
            ]),
        })
        .map_err(|error| format!("{error:?}"))?;
    response(&outbox, deaths.clone());
    app.update();

    click(&mut app, Kind::Refresh)?;
    let refresh = command(&outbox, &mut commands)?;
    assert_eq!(refresh.payload, [2, 0, 0, 20]);
    assert!(outbox.bevy_start_cyclopedia_exchange(&refresh));
    click(&mut app, Kind::Next)?;
    assert!(commands.try_recv().is_err());
    response(&outbox, deaths);
    assert_eq!(command(&outbox, &mut commands)?.payload, [2, 20, 0, 20]);
    Ok(())
}

#[test]
fn queued_cyclopedia_holdings_reply_preserves_new_editor_draft() -> TestResult {
    use oteryn_client_runtime::cyclopedia_character::items::{Page, filtered};

    let (mut app, mut commands, outbox) = fixture()?;
    outbox.bevy_holdings_initialize();
    command(&outbox, &mut commands)?;
    response(&outbox, vec![]);
    click(&mut app, Kind::Tab(Tab::Items))?;
    command(&outbox, &mut commands)?;
    let empty = filtered::Page {
        holdings: Page {
            offset: 0,
            total: 0,
            rows: vec![],
        },
        names: vec![],
    }
    .encode()
    .map_err(|_| "holdings page")?;
    response(&outbox, empty.clone());
    app.update();

    type_holdings_search(&mut app, "sword")?;
    let sent = filtered::Query::decode(&command(&outbox, &mut commands)?.payload)
        .map_err(|_| "sword query")?;
    assert_eq!(sent.search, "sword");
    app.update();
    set_holdings_search(&mut app, "shield")?;
    response(&outbox, empty);
    app.update();
    let field = app
        .world_mut()
        .query_filtered::<&bevy::text::EditableText, With<cyclopedia::HoldingsSearch>>()
        .single(app.world())?;
    assert_eq!(field.value().to_string(), "shield");

    let sent = filtered::Query::decode(&command(&outbox, &mut commands)?.payload)
        .map_err(|_| "shield query")?;
    assert_eq!(sent.search, "shield");
    Ok(())
}

#[test]
fn reply_bound_refused_search_keeps_submitted_draft_for_retry() -> TestResult {
    use oteryn_client_runtime::cyclopedia_character::items::{Page, filtered};

    let (mut app, mut commands, outbox) = fixture()?;
    outbox.bevy_holdings_initialize();
    command(&outbox, &mut commands)?;
    response(&outbox, vec![]);
    click(&mut app, Kind::Tab(Tab::Items))?;
    command(&outbox, &mut commands)?;
    let empty = filtered::Page {
        holdings: Page {
            offset: 0,
            total: 0,
            rows: vec![],
        },
        names: vec![],
    }
    .encode()
    .map_err(|_| "holdings page")?;
    response(&outbox, empty.clone());
    app.update();

    type_holdings_search(&mut app, "sword")?;
    let sent = filtered::Query::decode(&command(&outbox, &mut commands)?.payload)
        .map_err(|_| "sword query")?;
    assert_eq!(sent.search, "sword");
    response(&outbox, empty);
    app.update();
    type_holdings_search(&mut app, "shield")?;
    let sent = filtered::Query::decode(&command(&outbox, &mut commands)?.payload)
        .map_err(|_| "submitted shield query")?;
    assert_eq!(sent.search, "shield");
    outbox.bevy_cyclopedia_result(&GatedCommandResult {
        command_id: 2,
        server_sequence: 2,
        status: CommandStatus::Rejected,
        payload: vec![],
    });
    app.update();
    let field = app
        .world_mut()
        .query_filtered::<&bevy::text::EditableText, With<cyclopedia::HoldingsSearch>>()
        .single(app.world())?;
    assert_eq!(field.value().to_string(), "shield");

    // The text did not change, so Enter asks for it again.
    let world = app.world_mut();
    let field = world
        .query_filtered::<Entity, With<cyclopedia::HoldingsSearch>>()
        .single(world)?;
    world
        .resource_mut::<InputFocus>()
        .set(field, bevy::input_focus::FocusCause::Navigated);
    world.write_message(bevy::input::keyboard::KeyboardInput {
        key_code: KeyCode::Enter,
        logical_key: bevy::input::keyboard::Key::Enter,
        state: bevy::input::ButtonState::Pressed,
        text: None,
        repeat: false,
        window: Entity::PLACEHOLDER,
    });
    app.update();
    let sent = filtered::Query::decode(&command(&outbox, &mut commands)?.payload)
        .map_err(|_| "shield query")?;
    assert_eq!(sent.search, "shield");
    Ok(())
}
