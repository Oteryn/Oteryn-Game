use super::*;
use bevy::ui::Pressed;

fn panel(app: &App) -> std::result::Result<PartyPanel, &'static str> {
    let play = app.world().non_send::<HostOwner>().play.as_ref();
    Ok(play.ok_or("play")?.link.party_panel())
}
/// An open party window whose periodic roster query is in flight; the clock is then stopped.
fn polling() -> std::result::Result<
    (
        App,
        tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
        crate::play::Outbox,
    ),
    Box<dyn std::error::Error>,
> {
    let (mut app, mut commands, outbox) = app()?;
    app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
        std::time::Duration::from_secs(1),
    ));
    app.world_mut()
        .resource_mut::<Time<Virtual>>()
        .set_max_delta(std::time::Duration::from_secs(2));
    app.update();
    app.update();
    assert_eq!(
        command(&outbox, &mut commands)?.kind,
        party::COMMAND_TYPE_PARTY_QUERY
    );
    app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
        std::time::Duration::ZERO,
    ));
    Ok((app, commands, outbox))
}
fn refuse(outbox: &crate::play::Outbox) -> Result {
    let disposition = party::PartyDisposition::Unavailable;
    publish(
        outbox,
        &party::PartyResult::refused(disposition),
        disposition,
    )
}

#[test]
fn a_periodic_refresh_the_party_refuses_is_reported() -> Result {
    let (mut app, _commands, outbox) = polling()?;
    let before = panel(&app)?.feedback;
    refuse(&outbox)?;
    app.update();
    assert!(panel(&app)?.refresh_feedback.is_some());
    assert_eq!(panel(&app)?.feedback, before);
    Ok(())
}

#[test]
fn refresh_pressed_during_a_periodic_query_shows_its_failure() -> Result {
    let (mut app, mut commands, outbox) = polling()?;
    let before = panel(&app)?.feedback;
    click(&mut app, |kind| matches!(kind, Kind::Refresh))?;
    assert!(
        commands.try_recv().is_err(),
        "the query in flight answers it"
    );
    refuse(&outbox)?;
    app.update();
    assert_ne!(panel(&app)?.feedback, before);
    Ok(())
}

/// The link refreshes the roster by itself too; the window waits a second from the last roster.
#[test]
fn a_roster_that_just_arrived_is_not_asked_for_again() -> Result {
    let (mut app, mut commands, outbox) = polling()?;
    app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
        std::time::Duration::from_millis(600),
    ));
    app.update();
    publish(&outbox, &state(), party::PartyDisposition::Ok)?;
    app.update();
    assert!(commands.try_recv().is_err());
    app.update();
    assert_eq!(
        command(&outbox, &mut commands)?.kind,
        party::COMMAND_TYPE_PARTY_QUERY
    );
    Ok(())
}

#[test]
fn a_reused_button_that_is_disabled_is_not_left_pressed() -> Result {
    let (mut app, mut commands, outbox) = app()?;
    let leave = control_entity(&mut app, |kind| matches!(kind, Kind::Leave))?;
    app.world_mut().entity_mut(leave).insert(Pressed);
    click(&mut app, |kind| matches!(kind, Kind::Leave))?;
    command(&outbox, &mut commands)?;
    app.update();
    assert!(app.world().get::<InteractionDisabled>(leave).is_some());
    assert!(app.world().get::<Pressed>(leave).is_none());
    Ok(())
}

#[test]
fn the_players_filter_hides_members_without_combat_rows() -> Result {
    let (mut app, _commands, _outbox) = app()?;
    control_entity(&mut app, |kind| matches!(kind, Kind::Member(2)))?;
    click(&mut app, |kind| matches!(kind, Kind::Filter(0)))?;
    app.update();
    app.update();
    assert!(control_entity(&mut app, |kind| matches!(kind, Kind::Member(2))).is_err());
    Ok(())
}

#[test]
fn an_action_of_the_player_does_not_resize_the_party_window() -> Result {
    let (mut app, mut commands, outbox) = app()?;
    let labels = |app: &mut App| {
        let world = app.world_mut();
        world.query::<&Text>().iter(world).count()
    };
    let before = labels(&mut app);
    click(&mut app, |kind| matches!(kind, Kind::Leave))?;
    app.update();
    assert!(panel(&app)?.busy());
    assert_eq!(labels(&mut app), before - 1, "only the old answer goes");
    let world = app.world_mut();
    let row = world
        .query_filtered::<&Node, With<crate::bevy_shell::game_ui::party::Answer>>()
        .single(world)?;
    assert_eq!(row.min_height, px(14.), "its row stays");
    let leave = control_entity(&mut app, |kind| matches!(kind, Kind::Leave))?;
    assert!(app.world().get::<InteractionDisabled>(leave).is_some());
    command(&outbox, &mut commands)?;
    Ok(())
}
