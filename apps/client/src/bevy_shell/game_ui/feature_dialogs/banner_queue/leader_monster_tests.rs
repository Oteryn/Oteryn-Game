use super::*;

#[test]
fn leader_monster_killed_reaches_banner_fifo_and_capture_once() -> tests::Result {
    use oteryn_session::{AppliedDelta, SessionEvent};
    use tests::{SHOWN, advance, app, send, text};

    let (mut app, outbox) = app()?;
    let wire = b"\x3a\x17\x0a\x13oteryn:creature.rat\x10\x02";
    let value = oteryn_protocol_oteryn::zones_nologout::decode_server_message(wire)
        .map_err(|error| format!("{error:?}"))?;
    let deliver = |app: &mut App, sequence| -> tests::Result {
        outbox.push(vec![SessionEvent::ServerMessage(AppliedDelta {
            server_sequence: sequence,
            base_revision: sequence - 1,
            new_revision: sequence,
            value: value.clone(),
        })]);
        {
            let mut owner = app.world_mut().non_send_mut::<HostOwner>();
            let play = owner.play.as_mut().ok_or("play")?;
            play.view.tick(&play.link).map_err(|_| "tick")?;
        }
        app.update();
        Ok(())
    };
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .settings
        .preferences
        .screenshots
        .on_achievement = true;
    send(&outbox, 1);
    deliver(&mut app, 2)?;
    assert!(text(&mut app).contains("Earned 1"));
    advance(&mut app, SHOWN);
    assert_eq!(
        text(&mut app),
        "Echo Warden Killed: rat. You received 2 Charm Points."
    );
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        assert!(owner.settings.manual_capture_requested());
        owner.settings.cancel_screenshot();
    }
    deliver(&mut app, 2)?;
    assert!(
        !app.world()
            .non_send::<HostOwner>()
            .settings
            .manual_capture_requested()
    );
    advance(&mut app, SHOWN);
    assert!(text(&mut app).is_empty());

    for (sequence, on_achievement, automatic_disabled, show_banner) in [
        (3, false, false, true),
        (4, true, true, true),
        (5, true, false, false),
    ] {
        {
            let mut owner = app.world_mut().non_send_mut::<HostOwner>();
            let preferences = &mut owner.settings.preferences;
            preferences.screenshots.on_achievement = on_achievement;
            preferences.screenshots.automatic_disabled = automatic_disabled;
            preferences.game_window.banner = show_banner;
        }
        deliver(&mut app, sequence)?;
        assert_eq!(!text(&mut app).is_empty(), show_banner);
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        assert_eq!(
            owner.settings.manual_capture_requested(),
            on_achievement && !automatic_disabled
        );
        owner.settings.cancel_screenshot();
        advance(&mut app, SHOWN);
    }
    Ok(())
}
