use super::*;
use oteryn_client_runtime::player_report as wire;
use oteryn_renderer::TileCoord;

mod batch20_from_chat;
mod batch27_utilities;

#[test]
fn rule_violation_reasons_from_protocol() {
    let named = reasons(true);
    assert_eq!(named.len(), usize::from(wire::MAX_NAMED_REPORT_REASON) + 1);
    assert!(
        named
            .last()
            .is_some_and(|(_, text)| text.contains("Sanction evasion"))
    );
    assert_eq!(
        suggestions().map(|(choice, _)| choice as u8),
        [0, 1, 2, 3, 4, 5]
    );
    let reasons = reasons(false);
    assert_eq!(reasons.len(), usize::from(wire::MAX_REPORT_REASON) + 1);
    for (id, text) in reasons {
        assert!(text.contains(&format!("Reason {id}:")));
        assert!(text.contains("Evidence:"));
        assert!(!text.contains("Choose a report reason"));
    }
    assert_eq!(actions().len(), usize::from(wire::MAX_REPORT_ACTION) + 1);
}
#[test]
fn rule_violation_window_widgets_send_existing_intent() -> Result<(), Box<dyn std::error::Error>> {
    use crate::{combat_input::PlayCommand, play::play_channel};
    let (link, mut receiver, outbox) = play_channel();
    link.use_shared_frontend();
    outbox.bevy_report_selected(true);
    link.rule_violation_open("Other Player");
    let mut app = report_app(link)?;
    app.update();
    let control = |app: &mut App, predicate: fn(Kind) -> bool| {
        app.world_mut()
            .query::<(Entity, &Control)>()
            .iter(app.world())
            .find(|(_, control)| predicate(control.kind))
            .map(|(entity, _)| entity)
    };
    let send = control(&mut app, |kind| matches!(kind, Kind::Send)).ok_or("send")?;
    assert!(app.world().get::<InteractionDisabled>(send).is_some());
    for predicate in [
        (|kind| matches!(kind, Kind::Reason(6))) as fn(Kind) -> bool,
        |kind| matches!(kind, Kind::Action(1)),
    ] {
        let entity = control(&mut app, predicate).ok_or("choice")?;
        app.world_mut().trigger(Activate { entity });
    }
    for (field, mut text) in app
        .world_mut()
        .query::<(&Field, &mut EditableText)>()
        .iter_mut(app.world_mut())
    {
        if field.0 == 4 {
            *text = EditableText::new("Observed repeated messages");
        }
    }
    app.update();
    assert!(app.world().get::<InteractionDisabled>(send).is_none());
    app.world_mut().trigger(Activate { entity: send });
    app.update();
    let PlayCommand::Feature(command) = receiver.try_recv()? else {
        return Err("report".into());
    };
    let report =
        wire::decode_player_report_request(&command.payload).map_err(|e| format!("{e:?}"))?;
    assert_eq!((report.reason, report.action), (6, 1));
    assert_eq!(report.target, "Other Player");
    assert_eq!(report.comment, "Observed repeated messages");
    assert!(app.world().get::<InteractionDisabled>(send).is_some());
    Ok(())
}
#[test]
fn deferred_report_revalidates_foreground_modal_and_original_fields()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::{PlayView, play_channel};
    let (link, mut receiver, outbox) = play_channel();
    link.use_shared_frontend();
    outbox.bevy_report_selected(true);
    link.rule_violation_open("Other Player");
    let mut owner = HostOwner::new(None)?;
    owner.phase = Phase::Playing;
    owner.play = Some(crate::bevy_shell::owner::ActivePlay {
        link,
        view: PlayView::new(TileCoord::new(100, 100), 7, &[])?,
    });
    let mut app = App::new();
    app.insert_non_send(owner)
        .init_resource::<InputFocus>()
        .insert_resource(Skins {
            buttons: source::ButtonImages {
                up: Handle::default(),
                down: Handle::default(),
            },
            checked: Handle::default(),
            unchecked: Handle::default(),
            frame: Handle::default(),
            inset: Handle::default(),
            font: Handle::default(),
        });
    install(&mut app);
    app.update();
    let control = |app: &mut App, predicate: fn(Kind) -> bool| {
        app.world_mut()
            .query::<(Entity, &Control)>()
            .iter(app.world())
            .find(|(_, control)| predicate(control.kind))
            .map(|(entity, _)| entity)
    };
    let send = control(&mut app, |kind| matches!(kind, Kind::Send)).ok_or("send")?;
    assert!(app.world().get::<InteractionDisabled>(send).is_some());
    for predicate in [
        (|kind| matches!(kind, Kind::Reason(6))) as fn(Kind) -> bool,
        |kind| matches!(kind, Kind::Action(1)),
    ] {
        let entity = control(&mut app, predicate).ok_or("choice")?;
        app.world_mut().trigger(Activate { entity });
    }
    for (field, mut text) in app
        .world_mut()
        .query::<(&Field, &mut EditableText)>()
        .iter_mut(app.world_mut())
    {
        if field.0 == 4 {
            *text = EditableText::new("Observed repeated messages");
        }
    }
    app.update();
    assert!(app.world().get::<InteractionDisabled>(send).is_none());

    let comment = app
        .world_mut()
        .query::<(Entity, &Field)>()
        .iter(app.world())
        .find_map(|(entity, field)| (field.0 == 4).then_some(entity))
        .ok_or("comment")?;
    app.world_mut()
        .get_mut::<EditableText>(comment)
        .ok_or("comment editor")?
        .pending_paste = Some(bevy::clipboard::ClipboardRead::Pending(
        std::sync::Arc::new(std::sync::Mutex::new(None)),
    ));
    app.world_mut().trigger(Activate { entity: send });
    app.update();
    assert!(receiver.try_recv().is_err(), "paste is still pending");
    app.world_mut()
        .spawn((GameModal, GlobalZIndex(300), Node::default()));
    {
        let mut editor = app
            .world_mut()
            .get_mut::<EditableText>(comment)
            .ok_or("comment editor")?;
        editor.pending_paste = None;
        editor.editor_mut().set_text("Pasted evidence");
    }
    app.update();
    assert!(
        receiver.try_recv().is_err(),
        "deferred report must be cancelled behind the foreground modal"
    );
    Ok(())
}
#[test]
fn report_blocking_dialog_escape_respects_top_modal() -> Result<(), Box<dyn std::error::Error>> {
    let (link, _commands, outbox) = crate::play::play_channel();
    outbox.bevy_report_selected(true);
    link.rule_violation_open("Other Player");
    let mut owner = HostOwner::new(None)?;
    owner.phase = Phase::Playing;
    owner.play = Some(crate::bevy_shell::owner::ActivePlay {
        link,
        view: crate::play::PlayView::new(TileCoord::new(100, 100), 7, &[])?,
    });
    let mut app = App::new();
    app.insert_non_send(owner)
        .init_resource::<InputFocus>()
        .init_resource::<ButtonInput<KeyCode>>()
        .insert_resource(Skins {
            buttons: source::ButtonImages {
                up: Handle::default(),
                down: Handle::default(),
            },
            checked: Handle::default(),
            unchecked: Handle::default(),
            frame: Handle::default(),
            inset: Handle::default(),
            font: Handle::default(),
        });
    install(&mut app);
    app.update();
    let higher = app
        .world_mut()
        .spawn((GameModal, GlobalZIndex(300), Node::default()))
        .id();
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::Escape);
    app.update();
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .player_report_panel()
            .open
    );
    app.world_mut().despawn(higher);
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .reset_all();
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::Escape);
    app.update();
    assert!(
        !app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .player_report_panel()
            .open
    );
    Ok(())
}
#[test]
fn cancellation_escape_only_closes_foreground_windows() -> Result<(), Box<dyn std::error::Error>> {
    for kind in 0..3 {
        let (link, _, outbox) = crate::play::play_channel();
        link.use_shared_frontend();
        outbox.bevy_report_selected(true);
        outbox.bevy_prey_initialize(true);
        outbox.bevy_imbue_initialize();
        match kind {
            0 => link.prey_set_open(true),
            1 => link.open_imbue(),
            _ => link.rule_violation_open("Other Player"),
        }
        let mut owner = HostOwner::new(None)?;
        owner.phase = Phase::Playing;
        owner.play = Some(crate::bevy_shell::owner::ActivePlay {
            link,
            view: crate::play::PlayView::new(TileCoord::new(100, 100), 7, &[])?,
        });
        let mut app = App::new();
        app.insert_non_send(owner)
            .init_resource::<InputFocus>()
            .init_resource::<ButtonInput<KeyCode>>()
            .insert_resource(Skins {
                buttons: source::ButtonImages {
                    up: default(),
                    down: default(),
                },
                checked: default(),
                unchecked: default(),
                frame: default(),
                inset: default(),
                font: default(),
            });
        match kind {
            0 => super::super::prey::install(&mut app),
            1 => super::super::imbuing::install(&mut app),
            _ => install(&mut app),
        }
        app.update();
        let is_open = |app: &App| -> Result<bool, Box<dyn std::error::Error>> {
            let play = app.world().non_send::<HostOwner>();
            let link = &play.play.as_ref().ok_or("play")?.link;
            Ok(match kind {
                0 => link.prey_panel().open,
                1 => link.imbue_panel().open,
                _ => link.player_report_panel().open,
            })
        };
        assert!(is_open(&app)?);
        let front = app
            .world_mut()
            .spawn((GameModal, Node::default(), GlobalZIndex(999)))
            .id();
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::Escape);
        app.update();
        assert!(is_open(&app)?, "background cancellation: {kind}");
        app.world_mut().entity_mut(front).despawn();
        app.update();
        assert!(!is_open(&app)?, "foreground Escape did not cancel: {kind}");
    }
    Ok(())
}

type ReportError = Box<dyn std::error::Error + Send + Sync>;

fn report_app(link: crate::play::PlayLink) -> Result<App, Box<dyn std::error::Error>> {
    let mut owner = HostOwner::new(None)?;
    owner.phase = Phase::Playing;
    owner.play = Some(crate::bevy_shell::owner::ActivePlay {
        link,
        view: crate::play::PlayView::new(TileCoord::new(100, 100), 7, &[])?,
    });
    let mut app = App::new();
    app.insert_non_send(owner)
        .init_resource::<InputFocus>()
        .insert_resource(Skins {
            buttons: source::ButtonImages {
                up: Handle::default(),
                down: Handle::default(),
            },
            checked: Handle::default(),
            unchecked: Handle::default(),
            frame: Handle::default(),
            inset: Handle::default(),
            font: Handle::default(),
        });
    install(&mut app);
    Ok(app)
}

#[test]
fn gap_0585_named_rule_violations() -> Result<(), ReportError> {
    report_round_trip(true)
}

#[test]
fn gap_0585_legacy_rule_violation_bytes() -> Result<(), ReportError> {
    report_round_trip(false)
}

fn report_round_trip(named: bool) -> Result<(), ReportError> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(report_round_trip_async(named))?
        })?
        .join()
        .map_err(|_| "rule violation test thread panicked")?
}

async fn report_round_trip_async(named: bool) -> Result<(), ReportError> {
    use crate::play::{play_channel, run_session};
    use oteryn_session::{Admission, CLIENT_SUPPORTED_CAPABILITIES, CharacterId, Session};
    use std::time::Duration;

    let (client, server) = tokio::io::duplex(64 * 1024);
    let (finished, keep_open) = tokio::sync::oneshot::channel();
    let peer = tokio::spawn(report_peer(server, named, keep_open));
    let session = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: CharacterId::decode(&report_id(4))?,
            admission_material: b"rule-violation",
            client_build_id: "rule-violation-test",
            supported_capabilities: &[76, 585],
            deadline: Duration::from_secs(3),
        },
    )
    .await?;
    let (link, commands, outbox) = play_channel();
    link.use_shared_frontend();
    let task = tokio::spawn(run_session(session, commands, outbox));
    let mut app = report_app(link).map_err(|error| error.to_string())?;
    tokio::time::timeout(Duration::from_secs(3), async {
        while !report_link(&app).is_some_and(|link| link.player_report_panel().selected) {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    report_link(&app)
        .ok_or("play link")?
        .rule_violation_open("Other Player");
    app.update();
    for choice in ["Reason 6: Spam", "Statement"] {
        click_report_control(&mut app, choice)?;
    }
    if named {
        click_report_control(&mut app, "Suggest account ban")?;
    }
    for (field, mut text) in app
        .world_mut()
        .query::<(&Field, &mut EditableText)>()
        .iter_mut(app.world_mut())
    {
        if field.0 == 4 {
            *text = EditableText::new("Observed repeated messages");
        }
    }
    app.update();
    click_report_control(&mut app, "Send")?;
    wait_for_status(&mut app, "Report #42 queued").await?;
    if named {
        for (caption, refusal) in [
            ("Reply", wire::CONVERSATION_UNAVAILABLE),
            ("End chat", wire::CONVERSATION_UNAVAILABLE),
        ] {
            for (field, mut text) in app
                .world_mut()
                .query::<(&Field, &mut EditableText)>()
                .iter_mut(app.world_mut())
            {
                if field.0 == 5 {
                    *text = EditableText::new("Follow-up");
                }
            }
            app.update();
            click_report_control(&mut app, caption)?;
            wait_for_status(&mut app, refusal).await?;
        }
        assert!(CLIENT_SUPPORTED_CAPABILITIES.contains(&wire::CAPABILITY_RULE_VIOLATION_V1));
    } else {
        assert!(report_control(&mut app, "Suggest account ban").is_none());
        assert!(report_control(&mut app, "End chat").is_none());
    }
    finished.send(()).map_err(|_| "report peer closed early")?;
    tokio::time::timeout(Duration::from_secs(3), peer).await???;
    drop(app);
    tokio::time::timeout(Duration::from_secs(3), task).await??;
    Ok(())
}

fn report_link(app: &App) -> Option<&crate::play::PlayLink> {
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .map(|play| &play.link)
}

fn report_control(app: &mut App, caption: &str) -> Option<Entity> {
    app.world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| {
            (text.0 == caption && app.world().get::<Control>(parent.parent()).is_some())
                .then_some(parent.parent())
        })
}

fn click_report_control(app: &mut App, caption: &str) -> Result<(), ReportError> {
    let entity =
        report_control(app, caption).ok_or_else(|| format!("Missing {caption} control"))?;
    assert!(
        app.world().get::<InteractionDisabled>(entity).is_none(),
        "{caption}"
    );
    app.world_mut().trigger(Activate { entity });
    app.update();
    Ok(())
}

async fn wait_for_status(app: &mut App, expected: &str) -> Result<(), ReportError> {
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        loop {
            app.update();
            if app
                .world_mut()
                .query_filtered::<&Text, With<Status>>()
                .iter(app.world())
                .any(|text| text.0.contains(expected))
            {
                return;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .map_err(|_| format!("Report status did not show {expected:?}"))?;
    Ok(())
}

fn report_id(marker: u8) -> [u8; 16] {
    [
        1, 0x93, 0x4f, 0x10, 0x7c, 0, 0x70, marker, 0x80, 0x5b, 0x3b, 0x11, 0x22, 0x33, 0x44,
        marker,
    ]
}

async fn report_peer(
    mut server: tokio::io::DuplexStream,
    named: bool,
    keep_open: tokio::sync::oneshot::Receiver<()>,
) -> Result<(), ReportError> {
    use oteryn_protocol_oteryn::{
        ChannelId, CommandStatus, DomainSnapshot, GameSessionId, ServerAcceptedValue, WorldId,
        decode_wire_envelope, encode_command_result, encode_server_accepted,
        encode_single_chunk_snapshot, world_object, world_spatial,
    };
    use oteryn_session::{read_frame, write_frame};

    read_frame(&mut server).await?;
    write_frame(
        &mut server,
        &encode_server_accepted(&ServerAcceptedValue {
            game_session_id: GameSessionId::decode(&report_id(1))?,
            world_id: WorldId::decode(&report_id(2))?,
            channel_id: ChannelId::decode(&report_id(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: if named { &[76, 585] } else { &[76] },
        })?,
    )
    .await?;
    let spatial = world_spatial::encode_world_spatial(&world_spatial::WorldSpatialObservation {
        content_generation: [1; 32],
        actor_position: world_spatial::ActorPosition {
            x: 100,
            y: 100,
            floor: 7,
        },
    });
    let overlay = world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("World overlay codec: {error:?}"))?;
    for frame in encode_single_chunk_snapshot(
        1,
        1,
        1,
        &[
            DomainSnapshot {
                domain_id: world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                revision: 1,
                snapshot_type: world_spatial::SNAPSHOT_TYPE_WORLD_SPATIAL_V1,
                payload: &spatial,
            },
            DomainSnapshot {
                domain_id: world_object::STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
                revision: 1,
                snapshot_type: world_object::SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
                payload: &overlay,
            },
        ],
    )? {
        write_frame(&mut server, &frame).await?;
    }
    let bytes = read_frame(&mut server).await?;
    let command = decode_wire_envelope(&bytes)?.client_command(1)?;
    if named {
        assert_eq!(
            command.command_type,
            wire::COMMAND_TYPE_NAMED_RULE_VIOLATION
        );
        let (report, suggestion) = wire::decode_named_rule_violation(command.payload)
            .map_err(|error| format!("Named report codec: {error:?}"))?;
        assert_eq!(suggestion, wire::SanctionSuggestion::AccountBan);
        assert_eq!((report.reason, report.action), (6, 1));
        assert_eq!(report.target, "Other Player");
        assert_eq!(report.comment, "Observed repeated messages");
    } else {
        assert_eq!(command.command_type, wire::COMMAND_TYPE_PLAYER_REPORT);
        assert_eq!(
            command.payload,
            b"\x08\x02\x10\x00\x18\x06\x20\x01\x2a\x0cOther Player\x32\x1aObserved repeated messages\x38\x00\x40\x00\x48\x00"
        );
    }
    let reply = wire::encode_player_report_reply(&wire::PlayerReportReply {
        code: wire::PlayerReportCode::Accepted,
        report: 42,
        wait_seconds: 0,
    })
    .map_err(|error| format!("Report reply codec: {error:?}"))?;
    write_frame(
        &mut server,
        &encode_command_result(1, 2, command.command_id, CommandStatus::Accepted, &reply)?,
    )
    .await?;
    if named {
        for (sequence, expected) in [(3, &b"\x01Follow-up"[..]), (4, &b"\x02"[..])] {
            let bytes = read_frame(&mut server).await?;
            let command = decode_wire_envelope(&bytes)?.client_command(1)?;
            assert_eq!(
                command.command_type,
                wire::COMMAND_TYPE_RULE_VIOLATION_CONVERSATION
            );
            assert_eq!(command.payload, expected);
            write_frame(
                &mut server,
                &encode_command_result(
                    1,
                    sequence,
                    command.command_id,
                    CommandStatus::Rejected,
                    wire::CONVERSATION_UNAVAILABLE.as_bytes(),
                )?,
            )
            .await?;
        }
    }
    keep_open.await?;
    Ok(())
}

#[test]
fn report_uses_otui_metrics_and_distinct_choice_lists() -> Result<(), Box<dyn std::error::Error>> {
    let (link, _receiver, outbox) = crate::play::play_channel();
    link.use_shared_frontend();
    outbox.bevy_report_selected(true);
    link.rule_violation_open("Other Player");
    let mut app = report_app(link)?;
    app.update();
    let world = app.world_mut();
    for (id, h) in [
        ("reasonList", 100.),
        ("actionList", 60.),
        ("ruleViolationWindow", 445.),
    ] {
        let (_, node) = world
            .query::<(&Name, &Node)>()
            .iter(world)
            .find(|(name, _)| name.as_str() == id)
            .ok_or("missing report node")?;
        assert_eq!(node.height, px(h));
    }
    assert_eq!(input_node().height, px(16.));
    let choice = world
        .query::<(Entity, &Control)>()
        .iter(world)
        .find(|(_, c)| matches!(c.kind, Kind::Reason(6)))
        .ok_or("spam choice")?
        .0;
    world.trigger(Activate { entity: choice });
    app.update();
    assert_eq!(
        app.world()
            .get::<BackgroundColor>(choice)
            .ok_or("choice fill")?
            .0,
        Color::srgba_u8(255, 255, 255, 34)
    );
    Ok(())
}
