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
