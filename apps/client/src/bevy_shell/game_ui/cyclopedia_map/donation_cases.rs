#[test]
fn cyclopedia_map_donate_waits_for_the_pending_paste_and_sends_the_pasted_gold()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::cyclopedia_map as map;
    use std::sync::{Arc, Mutex};
    let (mut app, mut rx, outbox) = ready()?;
    let field = app
        .world_mut()
        .query_filtered::<Entity, With<Donation>>()
        .single(app.world())?;
    {
        let mut text = app
            .world_mut()
            .get_mut::<EditableText>(field)
            .ok_or("gold")?;
        *text = EditableText::new("500");
        text.queue_edit(bevy::text::TextEdit::SelectAll);
        text.pending_paste = Some(bevy::clipboard::ClipboardRead::Pending(Arc::new(
            Mutex::new(None),
        )));
    }
    press(&mut app, Kind::Explore(Intent::Donate))?;
    assert!(rx.try_recv().is_err(), "Donate spent the unsettled amount");
    app.world_mut()
        .entity_mut(field)
        .insert(EditableText::new("50"));
    app.update();
    let donate = feature(&outbox, &mut rx)?;
    assert_eq!(
        (donate.kind, &donate.payload),
        (73, &map::request(4, 50).map_err(|e| format!("{e:?}"))?.1)
    );
    assert!(rx.try_recv().is_err());
    Ok(())
}

#[test]
fn cyclopedia_map_donate_pressed_before_a_map_update_is_sent_after_the_redraw()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::cyclopedia_map as map;
    let (mut app, mut rx, outbox) = ready()?;
    for mut text in app
        .world_mut()
        .query_filtered::<&mut EditableText, With<Donation>>()
        .iter_mut(app.world_mut())
    {
        *text = EditableText::new("500");
    }
    // Settle the constructor's queued cursor move before pressing Donate.
    app.update();
    let entity = app
        .world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .find_map(|(e, a)| (a.kind == Kind::Explore(Intent::Donate)).then_some(e))
        .ok_or("missing control")?;
    app.world_mut().trigger(Activate { entity });
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .cyclopedia_map_edit(0, "1".into());
    app.update();
    let donate = feature(&outbox, &mut rx)?;
    assert_eq!(
        (donate.kind, &donate.payload),
        (73, &map::request(4, 500).map_err(|e| format!("{e:?}"))?.1)
    );
    assert!(rx.try_recv().is_err());
    Ok(())
}

#[test]
fn cyclopedia_map_keeps_the_typed_donation_across_a_window_redraw()
-> Result<(), Box<dyn std::error::Error>> {
    let (mut app, mut rx, outbox) = ready()?;
    for mut text in app
        .world_mut()
        .query_filtered::<&mut EditableText, With<Donation>>()
        .iter_mut(app.world_mut())
    {
        *text = EditableText::new("750");
    }
    press(&mut app, Kind::Explore(Intent::Query))?;
    let query = feature(&outbox, &mut rx)?;
    let expected =
        oteryn_client_runtime::cyclopedia_map::request(0, 0).map_err(|e| format!("{e:?}"))?;
    assert_eq!((query.kind, query.payload), expected);
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .cyclopedia_map_panel()
            .pending,
        "the status request redraws the window"
    );
    assert_eq!(gold(&mut app)?, "750");
    Ok(())
}

#[test]
fn cyclopedia_map_floor_controls_reach_every_region_atlas_floor()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::cyclopedia_map::region_atlas;
    let (mut app, mut rx, outbox) = ready()?;
    press(&mut app, Kind::Explore(Intent::RegionAtlas))?;
    let atlas = feature(&outbox, &mut rx)?;
    let area = |id, parent, name: &str| region_atlas::Area {
        id,
        parent,
        name: name.into(),
    };
    let run = |area, floor| region_atlas::Run {
        area,
        x: 100,
        end: 103,
        y: 100,
        floor,
    };
    reply(
        &outbox,
        &atlas,
        region_atlas::encode(&region_atlas::Page {
            next: None,
            areas: vec![
                area(1, 0, "Harbour"),
                area(2, 1, "Quays"),
                area(3, 1, "Cellars"),
            ],
            runs: vec![run(2, 7), run(3, 6)],
        })
        .map_err(|e| format!("{e:?}"))?,
    );
    app.update();
    assert!(has_text(&mut app, "Harbour > Quays [#2]"));
    assert!(!has_text(&mut app, "Harbour > Cellars [#3]"));
    press(&mut app, Kind::Floor { previous: false })?;
    assert!(has_text(&mut app, "Harbour > Cellars [#3]"));
    assert!(!has_text(&mut app, "Harbour > Quays [#2]"));
    press(&mut app, Kind::Floor { previous: true })?;
    assert!(has_text(&mut app, "Harbour > Quays [#2]"));
    assert!(rx.try_recv().is_err(), "floor selection stays local");
    Ok(())
}

#[test]
fn cyclopedia_map_donate_preserves_pending_edits_when_the_snapshot_changes()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::cyclopedia_map as map;
    let (mut app, mut rx, outbox) = ready()?;
    let field = app
        .world_mut()
        .query_filtered::<Entity, With<Donation>>()
        .single(app.world())?;
    {
        let mut text = app
            .world_mut()
            .get_mut::<EditableText>(field)
            .ok_or("gold")?;
        *text = EditableText::new("75");
        text.queue_edit(bevy::text::TextEdit::Insert("0".into()));
    }
    let button = app
        .world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .find_map(|(e, a)| (a.kind == Kind::Explore(Intent::Donate)).then_some(e))
        .ok_or("Donate")?;
    app.world_mut().trigger(Activate { entity: button });
    let serial = app.world().resource::<State>().serial;
    let root = app.world().resource::<State>().root;
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .cyclopedia_map_edit(0, "1".into());
    app.update();
    assert_eq!(
        app.world().resource::<State>().serial,
        serial,
        "pending edits defer redraw"
    );
    assert_eq!(app.world().resource::<State>().root, root);
    assert_eq!(gold(&mut app)?, "750");
    assert!(rx.try_recv().is_err());
    app.update();
    assert_ne!(app.world().resource::<State>().serial, serial);
    let donate = feature(&outbox, &mut rx)?;
    assert_eq!(
        (donate.kind, &donate.payload),
        (73, &map::request(4, 750).map_err(|e| format!("{e:?}"))?.1)
    );
    assert!(rx.try_recv().is_err());
    Ok(())
}

#[test]
fn rejected_gold_draft_does_not_donate() -> Result<(), Box<dyn std::error::Error>> {
    let (mut app, mut rx, _) = ready()?;
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .cyclopedia_map_edit(0, "100".into());
    app.update();
    app.world_mut()
        .query_filtered::<&mut EditableText, With<Donation>>()
        .single_mut(app.world_mut())?
        .editor_mut()
        .set_text(&"é".repeat(33));
    press(&mut app, Kind::Explore(Intent::Donate))?;
    assert!(rx.try_recv().is_err());
    Ok(())
}

#[test]
fn next_floor_requests_selected_footprint() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::cyclopedia_map::geometry;
    let (mut app, mut rx, outbox) = ready()?;
    let entity = app
        .world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| (text.0 == "Next floor").then_some(parent.parent()))
        .ok_or("Next floor")?;
    app.world_mut().trigger(Activate { entity });
    app.update();
    let request =
        geometry::decode_request(&feature(&outbox, &mut rx)?.payload).map_err(|e| format!("{e:?}"))?;
    assert_eq!((request.area, request.floor), (1, 6));
    Ok(())
}

#[test]
fn map_donation_can_acquire_focus() -> Result<(), Box<dyn std::error::Error>> {
    let (mut app, _, _) = ready()?;
    let world = app.world_mut();
    let field = world.query_filtered::<Entity, With<Donation>>().single(world)?;
    crate::bevy_shell::ui::assert_editor_acquires_focus(world, field);
    Ok(())
}

#[test]
fn atlas_reconnect_partial_page_and_lost_donation_receipt_reconcile_once()
-> Result<(), Box<dyn std::error::Error>> {
    // audit row L12-224
    use oteryn_client_runtime::cyclopedia_map::{self as map, geometry as wire};
    let regions = |id, name: &str, next| {
        wire::encode_reply(&wire::Reply::Areas(wire::AreaPage {
            parent: 0,
            after: 0,
            next,
            areas: vec![wire::Area {
                id,
                parent: 0,
                name: name.into(),
            }],
        }))
        .map_err(|error| format!("{error:?}"))
    };
    let (mut app, mut rx, outbox) = ready()?;
    press(&mut app, Kind::Atlas(0))?;
    let atlas = feature(&outbox, &mut rx)?;
    let partial = regions(8, "Old geometry", Some(1))?;
    reply(&outbox, &atlas, partial.clone());
    app.update();
    assert_eq!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .cyclopedia_map_panel()
            .geometry
            .next_areas,
        Some(1)
    );
    for mut text in app
        .world_mut()
        .query_filtered::<&mut EditableText, With<Donation>>()
        .iter_mut(app.world_mut())
    {
        *text = EditableText::new("50");
    }
    press(&mut app, Kind::Explore(Intent::Donate))?;
    let donation = feature(&outbox, &mut rx)?;
    assert_eq!(
        (donation.kind, donation.payload),
        map::request(4, 50).map_err(|error| format!("{error:?}"))?
    );

    let (mut reconnected, mut reconnect_rx, reconnect_outbox) = ready()?;
    press(&mut reconnected, Kind::Atlas(0))?;
    let reconnect = feature(&reconnect_outbox, &mut reconnect_rx)?;
    assert_eq!(reconnect, atlas);
    reply(
        &reconnect_outbox,
        &reconnect,
        regions(9, "Reconnect geometry", None)?,
    );
    reply(&reconnect_outbox, &atlas, partial);
    reconnected.update();
    press(&mut reconnected, Kind::Explore(Intent::Query))?;
    let query = feature(&reconnect_outbox, &mut reconnect_rx)?;
    let (kind, payload) = map::request(0, 0).map_err(|error| format!("{error:?}"))?;
    assert_eq!((query.kind, &query.payload), (kind, &payload));
    let progress = map::MapResult {
        code: 0,
        revision: 2,
        discovered: false,
        found: 0,
        area_percent: 0,
        pool: 0,
        epoch: 1,
        improved: true,
        visible: vec![],
    };
    reply(
        &reconnect_outbox,
        &query,
        map::encode_wire_result(&progress).map_err(|error| format!("{error:?}"))?,
    );
    let speed = reconnect_outbox.fixture_next_feature().ok_or("speed continuation")?;
    assert_eq!(speed.kind, map::COMMAND_TYPE_CYCLOPEDIA_SPEED_QUERY);
    reply(&reconnect_outbox, &speed, 0u16.to_le_bytes().to_vec());
    reconnected.update();
    let panel = reconnected
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .cyclopedia_map_panel();
    assert_eq!(panel.geometry.next_areas, None);
    assert_eq!(panel.geometry.areas.len(), 1);
    assert_eq!(panel.geometry.areas[0].id, 9);
    assert_eq!(panel.map, Some(progress));
    assert!(!panel.pending && !panel.speed_pending);
    assert!(rx.try_recv().is_err());
    assert!(
        reconnect_rx.try_recv().is_err(),
        "donation must not be retried"
    );
    Ok(())
}
