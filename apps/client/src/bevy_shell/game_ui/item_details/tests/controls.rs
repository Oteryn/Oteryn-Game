//! The buttons of the window: with Options open, from the keypad, and what they act on.
use super::*;
use crate::bevy_shell::click_harness::show_actors;

fn press(app: &mut App, key_code: KeyCode, logical_key: LogicalKey) {
    app.world_mut().write_message(KeyboardInput {
        key_code,
        logical_key,
        state: bevy::input::ButtonState::Pressed,
        text: None,
        repeat: false,
        window: Entity::PLACEHOLDER,
    });
    app.update();
}

/// A window that stands above open Options closes with its button and with Escape.
#[test]
fn an_inspection_opened_over_the_options_can_be_closed() -> TestResult {
    for by_key in [false, true] {
        let (mut app, link, mut commands, _outbox) = app(true)?;
        inspect(&link, &mut commands, Request::Item(7.try_into()?))?;
        response(&link, &reply("Server sword"))?;
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        owner.open_graphics();
        assert!(owner.modal_active() && !owner.input_locked());
        app.update();
        if by_key {
            press(&mut app, KeyCode::Escape, LogicalKey::Escape);
        } else {
            let close = action(&mut app, Kind::Close)?;
            app.world_mut().trigger(Activate { entity: close });
            app.update();
        }
        assert!(!link.inspection_panel().open, "by key: {by_key}");
    }
    Ok(())
}

#[test]
fn keypad_enter_revokes_the_access_of_the_focused_row() -> TestResult {
    let (mut app, link, mut commands, _outbox) = app(true)?;
    let requester = consent_peer::player(1, "Ari", 100)?;
    let target = requester.entity;
    let ask = Request::Permission {
        action: 6,
        target: None,
    };
    inspect(&link, &mut commands, ask)?;
    let mut pending = Reply::refused(8);
    pending.requests.push(target);
    response(&link, &pending)?;
    app.update();
    assert!(!visible(&mut app).contains("Ari"));
    // The player comes into view: the row that is already open gets the name.
    let mut owner = app.world_mut().non_send_mut::<HostOwner>();
    show_actors(&mut owner, vec![requester])?;
    app.update();
    assert!(visible(&mut app).contains("Inspection request from Ari"));
    // Out of view the name stays.
    let mut owner = app.world_mut().non_send_mut::<HostOwner>();
    show_actors(&mut owner, vec![])?;
    click_caption(&mut app, "Grant")?;
    commands.try_recv()?;
    response(&link, &Reply::refused(8))?;
    app.update();
    assert!(visible(&mut app).contains("Inspection access for Ari"));

    let revoke = action(&mut app, Kind::Revoke(target))?;
    app.world_mut()
        .resource_mut::<InputFocus>()
        .set(revoke, bevy::input_focus::FocusCause::Navigated);
    press(&mut app, KeyCode::NumpadEnter, LogicalKey::Enter);
    let PlayCommand::ServerMechanic(command) = commands.try_recv()? else {
        return Err("expected inspection revoke command".into());
    };
    let revoked = Request::Permission {
        action: 3,
        target: Some(target),
    };
    assert_eq!(
        command.payload,
        encode_request(revoked).map_err(|error| format!("{error:?}"))?
    );
    assert!(commands.try_recv().is_err());
    assert!(link.inspection_panel().open);
    Ok(())
}

#[test]
fn copy_takes_the_item_that_the_window_shows() -> TestResult {
    let mut inspected = reply("Server sword");
    inspected.items.push(reply("Server shield").items.remove(0));
    let panel = Panel {
        reply: Some(inspected),
        ..default()
    };
    let text = copy_text(&panel, 1).ok_or("copy text")?;
    assert!(text.contains("Server shield") && !text.contains("Server sword"));
    assert!(copy_text(&panel, 2).is_none());
    Ok(())
}
