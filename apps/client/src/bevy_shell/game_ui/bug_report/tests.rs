use super::*;
use crate::{
    combat_input::PlayCommand,
    play::{PlayView, play_channel},
};
use oteryn_client_runtime::{
    player_report as wire,
    raw_feature::{CommandStatus, GatedCommandResult},
};
use oteryn_renderer::TileCoord;

mod batch20_typed_report;

type Result = std::result::Result<(), Box<dyn std::error::Error>>;

fn fixture() -> std::result::Result<
    (
        App,
        tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
        crate::play::Outbox,
    ),
    Box<dyn std::error::Error>,
> {
    let mut owner = HostOwner::new(None)?;
    let (link, commands, outbox) = play_channel();
    link.use_shared_frontend();
    outbox.bevy_bug_report_selected();
    link.bug_report_open();
    owner.play = Some(crate::bevy_shell::owner::ActivePlay {
        view: PlayView::new(TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    owner.phase = crate::bevy_shell::owner::Phase::Playing;
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::asset::AssetPlugin::default(),
        source::GlobalUiPlugin,
    ))
    .init_asset::<Image>()
    .init_asset::<Font>()
    .init_resource::<bevy::input_focus::InputFocus>()
    .insert_non_send(owner)
    .add_systems(Startup, crate::bevy_shell::ui::setup);
    super::super::modal::install(&mut app);
    crate::bevy_shell::pending_text::install(&mut app);
    install(&mut app);
    app.update();
    Ok((app, commands, outbox))
}
fn action(app: &mut App, kind: Kind) -> std::result::Result<Entity, Box<dyn std::error::Error>> {
    app.world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .find_map(|(e, a)| (a.kind == kind).then_some(e))
        .ok_or_else(|| "missing action".into())
}
/// The category, the position and the review sit behind Details; a hidden button takes no click.
fn show_details(app: &mut App) -> Result {
    let details = action(app, Kind::Details)?;
    app.world_mut().trigger(Activate { entity: details });
    app.update();
    Ok(())
}
fn edit(app: &mut App, field: usize, value: &str) -> Result {
    let entity = app
        .world_mut()
        .query::<(Entity, &Field)>()
        .iter(app.world())
        .find_map(|(e, f)| (f.0 == field).then_some(e))
        .ok_or("missing field")?;
    let mut editor = app
        .world_mut()
        .get_mut::<EditableText>(entity)
        .ok_or("editor")?;
    *editor = EditableText::new(value);
    app.update();
    Ok(())
}
#[test]
fn bug_report_send_calls_flow() -> Result {
    let (mut app, mut commands, outbox) = fixture()?;
    let reserved = (app.world_mut().query::<(&Text, &Node)>())
        .iter(app.world())
        .filter(|(text, node)| text.0.is_empty() && node.min_height == px(14.))
        .count();
    assert_eq!(reserved, 1, "the answer has its row before it comes");
    show_details(&mut app)?;
    let category = action(&mut app, Kind::Category(2))?;
    app.world_mut().trigger(Activate { entity: category });
    app.update();
    edit(&mut app, 1, "Opening the map closes the client")?;
    let send = action(&mut app, Kind::Send)?;
    assert!(
        app.world()
            .get::<bevy::ui::InteractionDisabled>(send)
            .is_none(),
        "{:?}",
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .player_report_panel()
    );
    app.world_mut().trigger(Activate { entity: send });
    app.update();
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("missing report".into());
    };
    let request =
        wire::decode_player_report_request(&command.payload).map_err(|e| format!("{e:?}"))?;
    assert_eq!(request.category, 2);
    assert_eq!(request.comment, "Opening the map closes the client");
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .all(|t| t.0 != "Bug report sent.")
    );
    app.world_mut().trigger(Activate { entity: send });
    app.update();
    assert!(commands.try_recv().is_err());
    outbox.bevy_bug_report_result(
        &command,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: wire::encode_player_report_reply(&wire::PlayerReportReply {
                code: wire::PlayerReportCode::Accepted,
                report: 42,
                wait_seconds: 0,
            })
            .map_err(|e| format!("{e:?}"))?,
        },
    );
    app.update();
    app.update();
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    assert!(!link.player_report_panel().bug.open);
    let notices = link.take_window_notices();
    assert!(notices.iter().any(|n| n.text == "Bug report sent."));
    // The next report starts empty, as `show` of game_bugreport does.
    link.bug_report_open();
    assert_eq!(link.player_report_panel().bug.fields[1], "");
    Ok(())
}
#[test]
fn bug_report_empty_text_disabled() -> Result {
    let (mut app, mut commands, _) = fixture()?;
    for text in ["", " \n "] {
        edit(&mut app, 1, text)?;
        let send = action(&mut app, Kind::Send)?;
        assert!(
            app.world()
                .get::<bevy::ui::InteractionDisabled>(send)
                .is_some()
        );
        app.world_mut().trigger(Activate { entity: send });
        app.update();
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}
#[test]
fn bug_report_sends_the_edited_text_and_close_clears_focus() -> Result {
    let (mut app, mut commands, _) = fixture()?;
    show_details(&mut app)?;
    let category = action(&mut app, Kind::Category(3))?;
    app.world_mut().trigger(Activate { entity: category });
    app.update();
    edit(&mut app, 1, "The depot window closes")?;
    let review = action(&mut app, Kind::Review)?;
    app.world_mut().trigger(Activate { entity: review });
    app.update();
    edit(&mut app, 1, "The depot window closes after walking")?;
    let send = action(&mut app, Kind::Send)?;
    app.world_mut().trigger(Activate { entity: send });
    app.update();
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("missing report".into());
    };
    let request =
        wire::decode_player_report_request(&command.payload).map_err(|e| format!("{e:?}"))?;
    assert_eq!(request.comment, "The depot window closes after walking");
    let field = app
        .world_mut()
        .query_filtered::<Entity, With<Field>>()
        .iter(app.world())
        .next()
        .ok_or("field")?;
    app.world_mut()
        .resource_mut::<bevy::input_focus::InputFocus>()
        .set(field, bevy::input_focus::FocusCause::Navigated);
    let close = action(&mut app, Kind::Close)?;
    app.world_mut().trigger(Activate { entity: close });
    app.update();
    assert!(
        app.world()
            .resource::<bevy::input_focus::InputFocus>()
            .get()
            .is_none()
    );
    assert!(
        !app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .player_report_panel()
            .bug
            .open
    );
    Ok(())
}
#[test]
fn bug_report_map_coordinates_and_refusal_reach_window() -> Result {
    let (mut app, mut commands, outbox) = fixture()?;
    show_details(&mut app)?;
    let category = action(&mut app, Kind::Category(0))?;
    app.world_mut().trigger(Activate { entity: category });
    app.update();
    edit(&mut app, 0, "100,200,7")?;
    edit(&mut app, 1, "This tile cannot be reached")?;
    let review = action(&mut app, Kind::Review)?;
    app.world_mut().trigger(Activate { entity: review });
    app.update();
    let send = action(&mut app, Kind::Send)?;
    app.world_mut().trigger(Activate { entity: send });
    app.update();
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("missing map report".into());
    };
    let request =
        wire::decode_player_report_request(&command.payload).map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        (
            request.category,
            request.map_x,
            request.map_y,
            request.map_floor
        ),
        (0, 100, 200, 7)
    );
    outbox.bevy_bug_report_result(
        &command,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: wire::encode_player_report_reply(&wire::PlayerReportReply {
                code: wire::PlayerReportCode::RateLimited,
                report: 0,
                wait_seconds: 30,
            })
            .map_err(|e| format!("{e:?}"))?,
        },
    );
    app.update();
    let mut texts = app.world_mut().query::<&Text>();
    assert!(
        texts
            .iter(app.world())
            .any(|t| t.0.contains("Wait 30 seconds"))
    );
    assert!(texts.iter(app.world()).all(|t| t.0 != "Bug report sent."));
    Ok(())
}
#[test]
fn bug_report_deferred_edits_cannot_send_reviewed_old_text() -> Result {
    let (mut app, mut commands, _) = fixture()?;
    show_details(&mut app)?;
    let category = action(&mut app, Kind::Category(3))?;
    app.world_mut().trigger(Activate { entity: category });
    app.update();
    edit(&mut app, 1, "The map closes")?;
    let review = action(&mut app, Kind::Review)?;
    app.world_mut().trigger(Activate { entity: review });
    app.update();
    let field = app
        .world_mut()
        .query::<(Entity, &Field)>()
        .iter(app.world())
        .find_map(|(e, f)| (f.0 == 1).then_some(e))
        .ok_or("field")?;
    app.world_mut()
        .get_mut::<EditableText>(field)
        .ok_or("editor")?
        .pending_edits
        .push(bevy::text::TextEdit::Insert(" unexpectedly".into()));
    let send = action(&mut app, Kind::Send)?;
    app.world_mut().trigger(Activate { entity: send });
    app.update();
    // Send waits for the queued letters and then carries the whole text.
    let mut sent = commands.try_recv().ok();
    if sent.is_none() {
        edit(&mut app, 1, "The map closes unexpectedly")?;
        sent = commands.try_recv().ok();
    }
    let Some(PlayCommand::Feature(command)) = sent else {
        return Err("missing report".into());
    };
    let request =
        wire::decode_player_report_request(&command.payload).map_err(|e| format!("{e:?}"))?;
    assert_eq!(request.comment, "The map closes unexpectedly");
    Ok(())
}
#[test]
fn bug_report_ctrl_z_respects_input_fences() -> Result {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    let (mut app, _, _) = fixture()?;
    let mut owner = app.world_mut().non_send_mut::<HostOwner>();
    owner.play.as_ref().ok_or("play")?.link.bug_report_close();
    let key = NormalizedInputEvent::Key {
        code: KeyCode::new(29)?,
        state: ButtonState::Pressed,
        modifiers: Modifiers::one(Modifier::Control),
        repeat: false,
    };
    owner.route_input(std::slice::from_ref(&key), true);
    assert!(
        !owner
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .player_report_panel()
            .bug
            .open
    );
    let dialog = {
        let play = owner.play.as_ref().ok_or("play")?;
        play.link.bevy_server_modal_fixture()
    };
    owner.route_input(std::slice::from_ref(&key), false);
    assert!(
        !owner
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .player_report_panel()
            .bug
            .open
    );
    drop(dialog);
    // The options are an ordinary window: the shortcut works beside them.
    owner.open_graphics();
    owner.route_input(&[key], false);
    assert!(
        owner
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .player_report_panel()
            .bug
            .open
    );
    Ok(())
}
#[test]
fn a_field_that_lost_the_focus_leaves_review_usable() -> Result {
    use bevy::text::TextEdit;
    let (mut app, _commands, _outbox) = fixture()?;
    edit(&mut app, 1, "Opening the map closes the client")?;
    let review = action(&mut app, Kind::Review)?;
    // The press on the button queues the IME clear; a typed letter still holds the button.
    for (queued, held) in [
        (TextEdit::Insert("a".into()), true),
        (TextEdit::clear_ime_compose(), false),
    ] {
        for mut text in app
            .world_mut()
            .query_filtered::<&mut EditableText, With<Field>>()
            .iter_mut(app.world_mut())
        {
            text.pending_edits.clear();
            text.queue_edit(queued.clone());
        }
        app.update();
        assert_eq!(
            app.world()
                .get::<bevy::ui::InteractionDisabled>(review)
                .is_some(),
            held,
            "{queued:?}"
        );
    }
    Ok(())
}
/// The window closes while the report is on its way and the server refuses it.
#[test]
fn a_report_refused_after_its_window_closed_is_told_and_keeps_its_text() -> Result {
    let (mut app, mut commands, outbox) = fixture()?;
    edit(&mut app, 1, "The depot window closes")?;
    let send = action(&mut app, Kind::Send)?;
    app.world_mut().trigger(Activate { entity: send });
    app.update();
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("missing report".into());
    };
    let close = action(&mut app, Kind::Close)?;
    app.world_mut().trigger(Activate { entity: close });
    app.update();
    outbox.bevy_bug_report_result(
        &command,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: wire::encode_player_report_reply(&wire::PlayerReportReply {
                code: wire::PlayerReportCode::RateLimited,
                report: 0,
                wait_seconds: 30,
            })
            .map_err(|e| format!("{e:?}"))?,
        },
    );
    app.update();
    app.update();
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    let notices = link.take_window_notices();
    let told = notices.iter().filter(|n| n.text.contains("30 seconds"));
    assert_eq!(told.count(), 1);
    link.bug_report_open();
    let bug = link.player_report_panel().bug;
    assert_eq!(bug.fields[1], "The depot window closes");
    // The one after it starts empty again.
    link.bug_report_close();
    link.bug_report_open();
    assert_eq!(link.player_report_panel().bug.fields[1], "");
    Ok(())
}
#[test]
fn a_failed_paste_sends_no_report() -> Result {
    let (mut app, mut commands, _) = fixture()?;
    edit(&mut app, 1, "An older text")?;
    let field = app
        .world_mut()
        .query::<(Entity, &Field)>()
        .iter(app.world())
        .find_map(|(e, f)| (f.0 == 1).then_some(e))
        .ok_or("field")?;
    let send = action(&mut app, Kind::Send)?;
    app.world_mut().trigger(Activate { entity: send });
    app.world_mut()
        .get_mut::<EditableText>(field)
        .ok_or("editor")?
        .pending_paste = Some(bevy::clipboard::ClipboardRead::Ready(Err(
        bevy::clipboard::ClipboardError::ContentNotAvailable,
    )));
    app.update();
    app.world_mut()
        .get_mut::<EditableText>(field)
        .ok_or("editor")?
        .pending_paste = None;
    for _ in 0..3 {
        app.update();
    }
    assert!(commands.try_recv().is_err(), "the older text was sent");
    Ok(())
}
