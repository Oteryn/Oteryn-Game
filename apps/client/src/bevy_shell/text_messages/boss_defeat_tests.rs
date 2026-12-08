use super::*;
use crate::bevy_shell::owner::ActivePlay;

#[test]
fn boss_defeat_reaches_native_screen_and_server_log() -> TestResult {
    let (link, _, outbox) = play_channel();
    let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    let mut host = HostOwner::new(None)?;
    outbox.push(vec![SessionEvent::ServerMessage(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: ServerMessage::BossDefeated("oteryn:creature.ferumbras".into()),
    })]);
    view.tick(&link).map_err(|_| "tick")?;
    host.play = Some(ActivePlay { view, link });
    let (mut app, _) = screen_app();
    app.insert_non_send(host)
        .init_resource::<Time<Real>>()
        .init_resource::<ScreenMessages>()
        .add_systems(Startup, setup)
        .add_systems(Update, project);
    app.update();
    let expected = "You defeated Ferumbras.";
    let mut areas = app.world_mut().query::<(&ScreenArea, &Text)>();
    let (_, top) = areas
        .iter(app.world())
        .find(|(area, _)| area.0 == Area::Top)
        .ok_or("top screen area")?;
    assert_eq!(top.0, expected);
    let owner = app.world().non_send::<HostOwner>();
    let notices = owner
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .chat_panel()
        .console
        .notices
        .text(Default::default(), Default::default());
    assert_eq!(notices.matches(expected).count(), 1);
    Ok(())
}
