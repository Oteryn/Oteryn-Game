//! What a rebuild or a busy owner must not lose: the typed search, scroll and the first query.
use super::*;

type Fixture = (
    App,
    tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    crate::play::Outbox,
);

fn open(busy: bool) -> std::result::Result<Fixture, Box<dyn std::error::Error>> {
    let mut owner = HostOwner::new(None)?;
    let (link, receiver, outbox) = play_channel();
    link.use_shared_frontend();
    outbox.bevy_bestiary_initialize();
    tracker_snapshot::initialize_empty(&outbox)?;
    let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    link.charm_progression_open();
    if busy {
        link.bestiary_catalogue_request(0);
    }
    owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
    owner.phase = Phase::Playing;
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::asset::AssetPlugin::default(),
        oteryn_client_ui_bevy::GlobalUiPlugin,
    ))
    .init_asset::<Image>()
    .init_asset::<Font>()
    .init_resource::<bevy::input_focus::InputFocus>()
    .insert_non_send(owner)
    .add_systems(Startup, crate::bevy_shell::ui::setup);
    super::super::super::modal::install(&mut app);
    install(&mut app);
    app.update();
    Ok((app, receiver, outbox))
}

fn refuse(outbox: &crate::play::Outbox, command: &FeatureCommand) {
    outbox.bevy_bestiary_result(
        command,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: oteryn_session::CommandStatus::Rejected,
            payload: vec![],
        },
    );
}

#[test]
fn opening_while_a_request_is_pending_still_queries_progress() -> Result {
    let (mut app, mut receiver, outbox) = open(true)?;
    let mut queried = false;
    for _ in 0..6 {
        while let Ok(PlayCommand::Feature(sent)) = receiver.try_recv() {
            queried |= progression::decode_charm_progression_request(&sent.payload).is_ok();
            refuse(&outbox, &sent);
        }
        app.update();
    }
    assert!(queried, "the progress query was never sent");
    Ok(())
}

#[test]
fn typed_search_and_its_focus_survive_a_reply() -> Result {
    let (mut app, mut receiver, outbox) = open(false)?;
    let editor = app
        .world_mut()
        .query_filtered::<Entity, With<CreatureSearch>>()
        .single(app.world())?;
    app.world_mut()
        .get_mut::<bevy::text::EditableText>(editor)
        .ok_or("editor")?
        .editor_mut()
        .set_text("drag");
    app.world_mut()
        .resource_mut::<bevy::input_focus::InputFocus>()
        .set(editor, bevy::input_focus::FocusCause::Navigated);
    refuse(&outbox, &command(&mut receiver)?);
    app.update();
    let rebuilt = app
        .world_mut()
        .query_filtered::<Entity, With<CreatureSearch>>()
        .single(app.world())?;
    assert_ne!(rebuilt, editor, "the reply did not rebuild the window");
    assert_eq!(
        app.world()
            .get::<bevy::text::EditableText>(rebuilt)
            .ok_or("editor")?
            .value()
            .to_string(),
        "drag"
    );
    assert_eq!(
        app.world()
            .resource::<bevy::input_focus::InputFocus>()
            .get(),
        Some(rebuilt)
    );
    Ok(())
}

#[test]
fn window_body_keeps_its_scroll_position() -> Result {
    let (mut app, _receiver, _outbox) = open(false)?;
    let remembered = app
        .world_mut()
        .query::<&crate::bevy_shell::game_ui::install::RememberScroll>()
        .iter(app.world())
        .count();
    assert_eq!(remembered, 1);
    Ok(())
}

#[test]
fn another_catalogue_page_has_its_own_scroll_position() -> Result {
    use oteryn_client_runtime::charm_progression::catalogue as wire;
    let (mut app, mut receiver, outbox) = open(false)?;
    let reply = |app: &mut App, sent: &FeatureCommand, race: u16| -> Result {
        outbox.bevy_bestiary_result(
            sent,
            &GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: oteryn_session::CommandStatus::Accepted,
                payload: wire::encode_page(&wire::Page {
                    next: Some(race),
                    categories: vec!["Forest".into()],
                    cards: vec![wire::Card {
                        race,
                        name: "Creature".into(),
                        category: "Forest".into(),
                        ..Default::default()
                    }],
                })
                .map_err(|e| format!("{e:?}"))?,
            },
        );
        app.update();
        Ok(())
    };
    let key = |app: &mut App| {
        app.world_mut()
            .query::<&crate::bevy_shell::game_ui::install::RememberScroll>()
            .iter(app.world())
            .map(|scroll| scroll.1)
            .next()
            .ok_or("window")
    };
    let request = |app: &App, action: usize| -> Result {
        let owner = app.world().non_send::<HostOwner>();
        owner
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .bestiary_catalogue_request(action);
        Ok(())
    };
    for _ in 0..6 {
        while let Ok(PlayCommand::Feature(sent)) = receiver.try_recv() {
            refuse(&outbox, &sent);
        }
        app.update();
    }
    request(&app, 0)?;
    reply(&mut app, &command(&mut receiver)?, 7)?;
    let before = key(&mut app)?;
    request(&app, 1)?;
    reply(&mut app, &command(&mut receiver)?, 9)?;
    assert_ne!(key(&mut app)?, before);
    Ok(())
}

#[test]
fn a_submitted_search_is_not_kept_as_a_draft_when_it_ends() -> Result {
    use oteryn_client_runtime::charm_progression::catalogue as wire;
    let (mut app, mut receiver, outbox) = open(false)?;
    let page = wire::encode_page(&wire::Page {
        next: None,
        categories: vec!["Forest".into()],
        cards: vec![wire::Card {
            race: 7,
            name: "Dragon".into(),
            category: "Forest".into(),
            ..Default::default()
        }],
    })
    .map_err(|e| format!("{e:?}"))?;
    let reply = |app: &mut App, sent: &FeatureCommand| {
        outbox.bevy_bestiary_result(
            sent,
            &GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: oteryn_session::CommandStatus::Accepted,
                payload: page.clone(),
            },
        );
        app.update();
    };
    for _ in 0..6 {
        while let Ok(PlayCommand::Feature(sent)) = receiver.try_recv() {
            refuse(&outbox, &sent);
        }
        app.update();
    }
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .bestiary_catalogue_request(0);
    reply(&mut app, &command(&mut receiver)?);
    let mut editor = app
        .world_mut()
        .query_filtered::<&mut bevy::text::EditableText, With<CreatureSearch>>();
    *editor.single_mut(app.world_mut())? = bevy::text::EditableText::new("Dragon");
    click(&mut app, Kind::Search(false))?;
    reply(&mut app, &command(&mut receiver)?);
    click(&mut app, Kind::EndSearch)?;
    app.update();
    let value = app
        .world_mut()
        .query_filtered::<&bevy::text::EditableText, With<CreatureSearch>>()
        .single(app.world())?
        .value()
        .to_string();
    assert_eq!(value, "");
    Ok(())
}
