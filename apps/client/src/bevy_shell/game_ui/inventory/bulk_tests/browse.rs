use super::*;

#[test]
fn browse_pagination_uses_server_indexes_and_rejects_stale_page_buttons() -> Result {
    use oteryn_session::browse_field::{
        BrowseFieldIntent, BrowseFieldPage, decode_browse_field_intent,
    };
    let (mut app, mut commands, outbox) = app()?;
    let mut page_views = views()?;
    page_views.views.truncate(1);
    let view = &mut page_views.views[0];
    view.capacity = 30;
    view.entries = (0..30)
        .map(|id| tests::entry(100 + id, 1))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    view.browse = Some(BrowseFieldPage {
        position: oteryn_session::item_view::WorldTilePosition {
            x: 100,
            y: 100,
            floor: -7,
        },
        index: 30,
        total: 61,
    });
    replace_views(&outbox, page_views.clone());
    app.update();
    assert!(has_text(&mut app, "Browse Field"));
    assert!(has_text(&mut app, "Page 2 of 3"));
    // Change the authoritative page while its old Previous control still exists.
    page_views.views[0].browse.as_mut().ok_or("browse")?.index = 0;
    replace_views(&outbox, page_views.clone());
    click(&mut app, "inventory.container.0.previous")?;
    assert!(commands.try_recv().is_err(), "stale page seek");
    app.update();
    assert!(click(&mut app, "inventory.container.0.previous").is_err());
    page_views.views[0].browse.as_mut().ok_or("browse")?.index = 30;
    replace_views(&outbox, page_views.clone());
    app.update();
    click(&mut app, "inventory.container.0.next")?;
    let PlayCommand::ServerMechanic(command) = commands.try_recv()? else {
        return Err("page command".into());
    };
    assert_eq!((command.capability, command.command_type), (230, 440));
    assert_eq!(
        decode_browse_field_intent(&command.payload).map_err(|e| format!("{e:?}"))?,
        BrowseFieldIntent::Seek {
            view_id: 0,
            index: 60
        }
    );
    click(&mut app, "inventory.container.0.next")?;
    assert!(commands.try_recv().is_err(), "duplicate pending seek");
    use oteryn_session::{
        CommandStatus, GatedCommandResult,
        container_tree::{ContainerViewOutcome, encode_container_view_result},
    };
    for (index, (status, payload, message)) in [
        (
            CommandStatus::Rejected,
            Vec::new(),
            "The server refused the field action.",
        ),
        (
            CommandStatus::DuplicateOutcomeExpired,
            Vec::new(),
            "The field action result expired. Reopen the field.",
        ),
        (
            CommandStatus::Accepted,
            encode_container_view_result(ContainerViewOutcome::Stale),
            "Container is no longer visible",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let command_id = index as u64 + 1;
        outbox.bevy_browse_field_result(&GatedCommandResult {
            command_id,
            server_sequence: command_id,
            status,
            payload,
        });
        app.update();
        assert!(has_text(&mut app, message), "{status:?}: {message}");
        click(&mut app, "inventory.container.0.next")?;
        assert!(matches!(
            commands.try_recv()?,
            PlayCommand::ServerMechanic(command) if command.command_type == 440
        ));
    }
    // The server returns the final partial page; navigation reflects that page only.
    page_views.views[0].browse.as_mut().ok_or("browse")?.index = 60;
    page_views.views[0].entries.truncate(1);
    replace_views(&outbox, page_views);
    app.update();
    assert!(
        click(&mut app, "inventory.container.0.next").is_err(),
        "last page has no next control"
    );
    Ok(())
}

#[test]
fn a_page_row_speaks_the_language_and_shows_only_the_arrows_that_lead_somewhere() -> Result {
    use oteryn_client_ui::localization::{Language, with_language};
    with_language(Language::Pl, || {
        let (mut app, _commands, outbox) = app()?;
        let mut page_views = views()?;
        page_views.views.truncate(1);
        let view = &mut page_views.views[0];
        view.capacity = 30;
        view.browse = Some(oteryn_session::browse_field::BrowseFieldPage {
            position: oteryn_session::item_view::WorldTilePosition {
                x: 100,
                y: 100,
                floor: 7,
            },
            index: 0,
            total: 61,
        });
        replace_views(&outbox, page_views);
        app.update();
        assert!(has_text(&mut app, "Przeglądaj pole"));
        assert!(has_text(&mut app, "Strona 1 z 3"));
        assert!(has_text(&mut app, ">"));
        assert!(
            !has_text(&mut app, "<"),
            "the first page has nothing before"
        );
        Ok(())
    })
}

#[test]
fn browse_field_close_removes_window_and_previous_status() -> Result {
    use oteryn_session::{
        AppliedDelta, CommandStatus, GatedCommandResult, SessionEvent,
        browse_field::BrowseFieldPage,
        container_tree::{ContainerViewIntent, ContainerViewOutcome, encode_container_view_result},
    };

    for message in [
        "Opened",
        "The server refused the field action.",
        "Item moved",
    ] {
        let (mut app, mut commands, outbox) = app()?;
        outbox.bevy_browse_field_supported();
        app.update();
        let up = ground_up(&mut app, 0).ok_or("ground Up")?;
        app.world_mut().trigger(Activate { entity: up });
        assert!(
            matches!(commands.try_recv()?, PlayCommand::ServerMechanic(command) if command.command_type == 21)
        );
        outbox.bevy_browse_field_result(&GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: encode_container_view_result(ContainerViewOutcome::Opened),
        });
        let mut field = views()?;
        let handle = field.views[0].container_handle;
        field.views[0].capacity = 30;
        field.views[0].browse = Some(BrowseFieldPage {
            position: oteryn_session::item_view::WorldTilePosition {
                x: 100,
                y: 100,
                floor: 7,
            },
            index: 0,
            total: 31,
        });
        let push = |sequence, value| {
            outbox.push(vec![SessionEvent::ContainerViews(AppliedDelta {
                server_sequence: sequence,
                base_revision: sequence - 1,
                new_revision: sequence,
                value,
            })])
        };
        push(2, field.clone());
        app.update();
        assert!(has_text(&mut app, "Browse Field"));
        assert!(has_text(&mut app, "Opened"));
        if message == "The server refused the field action." {
            click(&mut app, "inventory.container.0.next")?;
            assert!(
                matches!(commands.try_recv()?, PlayCommand::ServerMechanic(command) if command.command_type == 440)
            );
            outbox.bevy_browse_field_result(&GatedCommandResult {
                command_id: 2,
                server_sequence: 3,
                status: CommandStatus::Rejected,
                payload: Vec::new(),
            });
        } else if message == "Item moved" {
            let owner = app.world().non_send::<HostOwner>();
            owner.play.as_ref().ok_or("play")?.link.browse_field_move(
                field.views[0].entries[0].handle,
                oteryn_session::ItemMoveDestination::MainBackpack,
            );
            assert!(outbox.fixture_item_move(&commands.try_recv()?).is_some());
            outbox.bevy_browse_field_moved();
        }
        app.update();
        assert!(has_text(&mut app, message), "{message}");
        let close = app
            .world_mut()
            .query::<(Entity, &Control)>()
            .iter(app.world())
            .find_map(|(entity, control)| {
                matches!(control, Control::Close { view: 0, handle: bound, .. } if *bound == handle)
                    .then_some(entity)
            })
            .ok_or("field Close")?;
        app.world_mut().trigger(Activate { entity: close });
        assert!(matches!(
            commands.try_recv()?,
            PlayCommand::ContainerView(ContainerViewIntent::Close { view_id: 0 })
        ));
        outbox.bevy_container_closed(0);
        field.views.remove(0);
        push(4, field);
        app.update();
        assert!(click(&mut app, "inventory.container.0.close").is_err());
        assert!(has_text(&mut app, "Closed"));
        assert!(!has_text(&mut app, message), "{message} survived close");
    }
    Ok(())
}

#[test]
fn browse_field_close_preserves_other_fields_stale_result() -> Result {
    use oteryn_session::{
        AppliedDelta, CommandStatus, GatedCommandResult, SessionEvent,
        browse_field::{BrowseFieldIntent, BrowseFieldPage, decode_browse_field_intent},
        container_tree::{ContainerViewIntent, ContainerViewOutcome, encode_container_view_result},
        item_view::WorldTilePosition,
    };
    let (mut app, mut commands, outbox) = app()?;
    let mut fields = views()?;
    for view in &mut fields.views {
        view.capacity = 30;
        view.browse = Some(BrowseFieldPage {
            position: WorldTilePosition {
                x: 100 + i32::from(view.view_id),
                y: 100,
                floor: 7,
            },
            index: 30,
            total: 61,
        });
    }
    replace_views(&outbox, fields.clone());
    outbox.push(vec![SessionEvent::ContainerViews(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: fields.clone(),
    })]);
    app.update();

    click(&mut app, "inventory.container.1.next")?;
    let PlayCommand::ServerMechanic(seek) = commands.try_recv()? else {
        return Err("page command".into());
    };
    assert_eq!(
        decode_browse_field_intent(&seek.payload).map_err(|err| format!("{err:?}"))?,
        BrowseFieldIntent::Seek {
            view_id: 1,
            index: 60
        }
    );
    let close = app
        .world_mut()
        .query::<(Entity, &Control)>()
        .iter(app.world())
        .find_map(|(entity, control)| {
            matches!(control, Control::Close { view: 0, .. }).then_some(entity)
        })
        .ok_or("other field Close")?;
    app.world_mut().trigger(Activate { entity: close });
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::ContainerView(ContainerViewIntent::Close { view_id: 0 })
    ));

    outbox.bevy_browse_field_result(&GatedCommandResult {
        command_id: 1,
        server_sequence: 2,
        status: CommandStatus::Accepted,
        payload: encode_container_view_result(ContainerViewOutcome::Stale),
    });
    outbox.bevy_container_closed(0);
    fields.views.remove(0);
    outbox.push(vec![SessionEvent::ContainerViews(AppliedDelta {
        server_sequence: 3,
        base_revision: 1,
        new_revision: 2,
        value: fields,
    })]);
    app.update();

    assert!(has_text(&mut app, "Browse Field"));
    assert!(has_text(&mut app, "Container is no longer visible"));
    Ok(())
}
