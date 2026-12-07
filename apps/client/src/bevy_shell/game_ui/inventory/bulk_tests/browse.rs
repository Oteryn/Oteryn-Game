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
    assert!(has_text(&mut app, "Browse Field (30/61)"));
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
