//! A timer tick updates the text in place and keeps the scroll position.
use super::*;

#[test]
fn new_timer_text_does_not_rebuild_the_tracker() -> TestResult {
    let mut owner = HostOwner::new(None)?;
    let (link, mut requests, outbox) = crate::play::play_channel();
    link.use_shared_frontend();
    link.bevy_item_details_selected(true);
    let mut view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    let item = ItemEntry {
        appearance_id: 0,
        handle: 7.try_into()?,
        item_definition_ref: 42.try_into()?,
        count: 1.try_into()?,
        sub_type: 0,
    };
    outbox.bevy_imbue_equipment(CharacterInventory {
        equipment: vec![EquippedItem {
            slot: EquipmentSlot::Head,
            item,
        }],
        ..Default::default()
    });
    link.open_imbue_tracker();
    requests.try_recv()?;
    let reply = |minutes: &str| -> Result<ServerMechanicResponse, Box<dyn std::error::Error>> {
        Ok(ServerMechanicResponse {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: encode_reply(&Reply {
                catalogue: None,
                status: 1,
                requests: vec![],
                items: vec![InspectedItem {
                    slot: 0,
                    definition_ref: 42,
                    count: 1,
                    tier: 0,
                    name: "Helmet".into(),
                    attributes: vec![(
                        "Imbuement Slot 1".into(),
                        format!("Basic Strike, lasts {minutes}h while fighting."),
                    )],
                }],
            })
            .map_err(|e| format!("{e:?}"))?,
        })
    };
    link.bevy_item_details_response(&reply("00:10")?);
    owner.phase = Phase::Playing;
    owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::asset::AssetPlugin::default(),
        oteryn_client_ui_bevy::GlobalUiPlugin,
    ))
    .init_asset::<Image>()
    .init_asset::<Font>()
    .add_systems(Startup, crate::bevy_shell::ui::setup)
    .insert_non_send(owner);
    install(&mut app);
    app.update();
    open_menu(&mut app)?;
    assert!(texts(app.world_mut()).contains("10 minutes"));
    // The scroll viewport that holds the timer text; the shell has scroll areas of its own.
    let mut body = app
        .world_mut()
        .query::<(Entity, &Text)>()
        .iter(app.world())
        .find_map(|(entity, text)| text.0.contains("10 minutes").then_some(entity))
        .ok_or("timer text")?;
    while app.world().get::<ScrollArea>(body).is_none() {
        body = app
            .world()
            .get::<ChildOf>(body)
            .ok_or("tracker body")?
            .parent();
    }
    app.world_mut()
        .get_mut::<ScrollPosition>(body)
        .ok_or("body position")?
        .y = 40.;
    trigger(&mut app, |kind| matches!(kind, Kind::Refresh))?;
    requests.try_recv()?;
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .bevy_item_details_response(&reply("00:09")?);
    app.update();
    assert!(texts(app.world_mut()).contains("9 minutes"));
    assert!(
        app.world().get_entity(body).is_ok(),
        "the window was rebuilt"
    );
    assert_eq!(
        app.world()
            .get::<ScrollPosition>(body)
            .ok_or("body position")?
            .y,
        40.
    );
    Ok(())
}
