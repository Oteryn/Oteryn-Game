use super::*;

#[test]
fn global_inspection_access_explains_revocation_and_requires_an_outbound_grant() -> TestResult {
    let (mut app, link, mut commands, _) = app(true)?;
    let mut settings = crate::play::SettingsState::new(None);
    settings.preferences.gameplay.allow_inspection = true;
    settings.sync_local_preferences(&link);
    assert_eq!(
        commands.try_recv()?,
        PlayCommand::ServerMechanic(ServerMechanicCommand {
            capability: 132,
            command_type: 153,
            payload: encode_request(Request::Permission {
                action: 4,
                target: None
            })
            .map_err(|error| format!("global access: {error:?}"))?,
        }),
    );
    response(&link, &Reply::refused(8))?;
    let peer = consent_peer::player(1, "Ari", 100)?.entity;
    inspect(&link, &mut commands, Request::Player(peer))?;
    response(&link, &reply("Ari's equipment"))?;
    app.update();

    let text = visible(&mut app);
    assert!(text.contains("Ari's equipment"));
    assert!(!text.contains("Revoke access"));
    assert!(text.contains("Disable Allow Everyone to Inspect My Character"));

    inspect(
        &link,
        &mut commands,
        Request::Permission {
            action: 6,
            target: None,
        },
    )?;
    let mut pending = Reply::refused(8);
    pending.requests.push(peer);
    response(&link, &pending)?;
    app.update();
    click_caption(&mut app, "Grant")?;
    let _ = commands.try_recv()?;
    response(&link, &Reply::refused(8))?;
    app.update();
    let text = visible(&mut app);
    assert!(text.contains("Revoke access"));
    assert!(text.contains("Disable Allow Everyone to Inspect My Character"));
    Ok(())
}

#[test]
fn refused_inspection_revocation_can_be_retried_until_acknowledged() -> TestResult {
    let (mut app, link, mut commands, _outbox) = app(true)?;
    let requester = consent_peer::player(1, "Ari", 100)?.entity;
    inspect(
        &link,
        &mut commands,
        Request::Permission {
            action: 6,
            target: None,
        },
    )?;
    let mut pending = Reply::refused(8);
    pending.requests.push(requester);
    response(&link, &pending)?;
    app.update();
    click_caption(&mut app, "Grant")?;
    assert_eq!(
        commands.try_recv()?,
        PlayCommand::ServerMechanic(ServerMechanicCommand {
            capability: 132,
            command_type: 153,
            payload: encode_request(Request::Permission {
                action: 2,
                target: Some(requester)
            })
            .map_err(|error| format!("grant: {error:?}"))?,
        }),
    );
    response(&link, &Reply::refused(8))?;
    app.update();

    for status in [2, 8] {
        let button = app
            .world_mut()
            .query::<(&Text, &ChildOf)>()
            .iter(app.world())
            .find_map(|(text, parent)| (text.0 == "Revoke access").then_some(parent.parent()))
            .ok_or("missing inspection revoke control")?;
        app.world_mut().trigger(Activate { entity: button });
        assert_eq!(
            commands.try_recv()?,
            PlayCommand::ServerMechanic(ServerMechanicCommand {
                capability: 132,
                command_type: 153,
                payload: encode_request(Request::Permission {
                    action: 3,
                    target: Some(requester)
                })
                .map_err(|error| format!("revoke: {error:?}"))?,
            }),
        );
        response(&link, &Reply::refused(status))?;
        app.update();
        if status == 2 {
            assert!(visible(&mut app).contains("Unavailable"));
        }
    }
    assert!(!visible(&mut app).contains("Revoke access"));
    Ok(())
}

#[test]
fn granted_inspection_permission_can_be_revoked_after_pending_request_disappears() -> TestResult {
    for revisit in [false, true] {
        let (mut app, link, mut commands, _outbox) = app(true)?;
        inspect(
            &link,
            &mut commands,
            Request::Permission {
                action: 6,
                target: None,
            },
        )?;
        let requester = consent_peer::player(1, "Ari", 100)?.entity;
        let mut pending = Reply::refused(8);
        pending.requests.push(requester);
        response(&link, &pending)?;
        app.update();

        click_caption(&mut app, "Grant")?;
        let PlayCommand::ServerMechanic(grant) = commands.try_recv()? else {
            return Err("expected inspection grant".into());
        };
        assert_eq!(
            grant.payload,
            encode_request(Request::Permission {
                action: 2,
                target: Some(requester),
            })
            .map_err(|err| format!("{err:?}"))?,
        );
        response(&link, &Reply::refused(8))?;
        app.update();
        assert!(visible(&mut app).contains("No pending inspection requests"));

        if revisit {
            inspect(&link, &mut commands, Request::Player(requester))?;
            response(&link, &Reply::refused(6))?;
            app.update();
        }
        let revoke = app
            .world_mut()
            .query::<(&Text, &ChildOf)>()
            .iter(app.world())
            .find_map(|(text, parent)| (text.0 == "Revoke access").then_some(parent.parent()))
            .ok_or("missing inspection revoke control")?;
        app.world_mut().trigger(Activate { entity: revoke });
        let PlayCommand::ServerMechanic(command) = commands.try_recv()? else {
            return Err("expected inspection revoke command".into());
        };
        assert_eq!(
            command.payload,
            encode_request(Request::Permission {
                action: 3,
                target: Some(requester),
            })
            .map_err(|err| format!("{err:?}"))?,
        );
        response(&link, &Reply::refused(8))?;
        app.update();
        assert!(!visible(&mut app).contains("Revoke access"));
    }
    Ok(())
}

#[test]
fn a_granted_player_gets_to_see_the_wheel_and_loses_it_again() -> TestResult {
    let (mut app, link, mut commands, _outbox) = app(true)?;
    let requester = consent_peer::player(1, "Ari", 100)?.entity;
    let ask = Request::Permission {
        action: 6,
        target: None,
    };
    inspect(&link, &mut commands, ask)?;
    let mut pending = Reply::refused(8);
    pending.requests.push(requester);
    response(&link, &pending)?;
    app.update();
    click_caption(&mut app, "Grant")?;
    let _ = commands.try_recv()?;
    response(&link, &Reply::refused(8))?;
    app.update();
    for (button, action) in [("Share wheel", 7), ("Hide wheel", 8)] {
        click_caption(&mut app, button)?;
        assert_eq!(
            commands.try_recv()?,
            PlayCommand::ServerMechanic(ServerMechanicCommand {
                capability: 132,
                command_type: 153,
                payload: encode_request(Request::Permission {
                    action,
                    target: Some(requester)
                })
                .map_err(|error| format!("{button}: {error:?}"))?,
            }),
        );
        response(&link, &Reply::refused(8))?;
        app.update();
    }
    assert!(visible(&mut app).contains("Share wheel"));
    Ok(())
}
