use super::*;
type Result = std::result::Result<(), Box<dyn std::error::Error>>;
type Fixture = (
    App,
    crate::play::Outbox,
    tokio::sync::mpsc::UnboundedReceiver<crate::combat_input::PlayCommand>,
);
fn fixture() -> std::result::Result<Fixture, Box<dyn std::error::Error>> {
    death_fixture(None)
}

fn death_fixture(query: Option<bool>) -> std::result::Result<Fixture, Box<dyn std::error::Error>> {
    let (link, receiver, outbox) = crate::play::play_channel();
    let mut owner = HostOwner::new(None)?;
    owner.play = Some(crate::bevy_shell::owner::ActivePlay {
        view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 0, &[])?,
        link,
    });
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .init_resource::<InputFocus>()
        .init_resource::<super::super::guide::State>()
        .add_message::<bevy::input::keyboard::KeyboardInput>()
        .insert_non_send(owner)
        .add_systems(Startup, (crate::bevy_shell::ui::setup, setup).chain())
        .add_systems(Update, (keyboard, project).chain());
    super::super::super::modal::install(&mut app);
    install(&mut app);
    app.update();
    if let Some(report) = query {
        outbox.bevy_death_query_fixture(report);
    }
    for (sequence, health) in [(1, 0), (2, 100)] {
        let occurrence = (query.is_some() && health == 0).then(death_occurrence_id);
        publish_health(&mut app, &outbox, sequence, health, occurrence)?;
    }
    Ok((app, outbox, receiver))
}
fn publish_health(
    app: &mut App,
    outbox: &crate::play::Outbox,
    sequence: u64,
    health: u32,
    death_occurrence_id: Option<[u8; 16]>,
) -> Result {
    outbox.push(vec![oteryn_session::SessionEvent::ActorVitals(
        oteryn_session::AppliedDelta {
            server_sequence: sequence,
            base_revision: sequence - 1,
            new_revision: sequence,
            value: oteryn_session::ActorVitals {
                health,
                max_health: 100,
                death_occurrence_id,
                ..default()
            },
        },
    )]);
    tick(app)?;
    app.update();
    Ok(())
}
fn tick(app: &mut App) -> Result {
    let mut owner = app.world_mut().non_send_mut::<HostOwner>();
    let play = owner.play.as_mut().ok_or("play")?;
    play.view.tick(&play.link).map_err(|e| format!("{e:?}"))?;
    Ok(())
}
#[test]
fn death_continue_and_leave_are_mouse_accessible() -> Result {
    let (mut app, _, mut receiver) = fixture()?;
    let mut buttons = Vec::new();
    for caption in ["Continue", "Leave"] {
        let label = app
            .world_mut()
            .query::<(Entity, &Text)>()
            .iter(app.world())
            .find_map(|(e, t)| (t.0 == caption).then_some(e))
            .ok_or("death button missing")?;
        buttons.push(app.world().get::<ChildOf>(label).ok_or("parent")?.parent());
    }
    app.world_mut().trigger(Activate { entity: buttons[0] });
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .view
            .death_modal_notice()
            .is_none()
    );
    // Replaying the old Leave control after acknowledgement must do nothing.
    app.world_mut().trigger(Activate { entity: buttons[1] });
    tick(&mut app)?;
    assert!(receiver.try_recv().is_err());
    Ok(())
}

#[test]
fn death_leave_and_escape_use_safe_logout_and_keypad_enter_acknowledges() -> Result {
    for key in [None, Some(KeyCode::Escape), Some(KeyCode::NumpadEnter)] {
        let (mut app, _, mut receiver) = fixture()?;
        if let Some(key_code) = key {
            app.world_mut()
                .write_message(bevy::input::keyboard::KeyboardInput {
                    key_code,
                    logical_key: bevy::input::keyboard::Key::Unidentified(
                        bevy::input::keyboard::NativeKey::Unidentified,
                    ),
                    state: bevy::input::ButtonState::Pressed,
                    text: None,
                    repeat: false,
                    window: Entity::PLACEHOLDER,
                });
        } else {
            let label = app
                .world_mut()
                .query::<(Entity, &Text)>()
                .iter(app.world())
                .find_map(|(e, t)| (t.0 == "Leave").then_some(e))
                .ok_or("Leave")?;
            let entity = app.world().get::<ChildOf>(label).ok_or("button")?.parent();
            app.world_mut().trigger(Activate { entity });
        }
        app.update();
        tick(&mut app)?;
        if key == Some(KeyCode::NumpadEnter) {
            assert!(receiver.try_recv().is_err());
            assert!(
                app.world()
                    .non_send::<HostOwner>()
                    .play
                    .as_ref()
                    .ok_or("play")?
                    .view
                    .death_modal_notice()
                    .is_none()
            );
        } else {
            assert!(matches!(
                receiver.try_recv()?,
                crate::combat_input::PlayCommand::Logout
            ));
        }
    }
    Ok(())
}

#[test]
fn death_scroll_resets_when_the_next_report_opens() -> Result {
    let (mut app, outbox, _) = fixture()?;
    let text = app
        .world_mut()
        .query_filtered::<Entity, With<DeathText>>()
        .single(app.world())?;
    let scroll = app
        .world()
        .get::<ChildOf>(text)
        .ok_or("scroll parent")?
        .parent();
    app.world_mut()
        .entity_mut(scroll)
        .insert(ScrollPosition(Vec2::new(0., 180.)));
    app.update();
    assert_eq!(
        app.world()
            .get::<ScrollPosition>(scroll)
            .map(|offset| offset.y),
        Some(180.)
    );

    let label = app
        .world_mut()
        .query::<(Entity, &Text)>()
        .iter(app.world())
        .find_map(|(entity, text)| (text.0 == "Continue").then_some(entity))
        .ok_or("Continue")?;
    let button = app.world().get::<ChildOf>(label).ok_or("button")?.parent();
    app.world_mut().trigger(Activate { entity: button });
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .view
            .death_modal_notice()
            .is_none()
    );

    // The next report can arrive before projection observes a hidden modal.
    publish_health(&mut app, &outbox, 3, 0, None)?;
    assert_eq!(
        app.world()
            .get::<ScrollPosition>(scroll)
            .map(|offset| offset.y),
        Some(0.)
    );
    Ok(())
}

fn death_occurrence_id() -> [u8; 16] {
    let mut occurrence = [1; 16];
    occurrence[6] = 0x70;
    occurrence[8] = 0x80;
    occurrence
}

#[test]
fn empty_death_report_is_visible_in_native_modal() -> Result {
    use crate::combat_input::PlayCommand;
    use oteryn_session::death_protection::COMMAND_TYPE_DEATH_REPORT_QUERY;

    let (mut app, outbox, mut receiver) = death_fixture(Some(true))?;
    let PlayCommand::Feature(query) = outbox.bevy_next_death_query(&mut receiver)? else {
        return Err("expected death report query".into());
    };
    assert_eq!(query.kind, COMMAND_TYPE_DEATH_REPORT_QUERY);
    outbox.bevy_death_query_reply(&query, vec![0]);
    assert_death_modal_text(&mut app, "No death report is available.")
}

#[test]
fn empty_death_occurrence_is_visible_in_native_modal() -> Result {
    use crate::combat_input::PlayCommand;
    use oteryn_session::death_protection::{
        COMMAND_TYPE_DEATH_OCCURRENCE, COMMAND_TYPE_DEATH_PROTECTION_QUERY, DeathProtection,
        DeathProtectionReply,
    };

    let (mut app, outbox, mut receiver) = death_fixture(Some(false))?;
    let PlayCommand::Feature(query) = outbox.bevy_next_death_query(&mut receiver)? else {
        return Err("expected death protection query".into());
    };
    assert_eq!(query.kind, COMMAND_TYPE_DEATH_PROTECTION_QUERY);
    let protection = DeathProtectionReply(Some(DeathProtection {
        occurrence: death_occurrence_id(),
        consumed: vec![],
    }));
    outbox.bevy_death_query_reply(&query, protection.encode().ok_or("death protection reply")?);
    let PlayCommand::Feature(query) = outbox.bevy_next_death_query(&mut receiver)? else {
        return Err("expected death occurrence query".into());
    };
    assert_eq!(query.kind, COMMAND_TYPE_DEATH_OCCURRENCE);
    outbox.bevy_death_query_reply(&query, vec![0]);
    assert_death_modal_text(&mut app, "No death occurrence is available.")
}

fn assert_death_modal_text(app: &mut App, feedback: &str) -> Result {
    tick(app)?;
    app.update();
    let text = app
        .world_mut()
        .query_filtered::<&Text, With<DeathText>>()
        .single(app.world())?;
    assert!(text.0.contains(feedback), "{}", text.0);
    Ok(())
}

fn leave(app: &mut App, key: Option<KeyCode>) -> Result {
    if let Some(key_code) = key {
        app.world_mut()
            .write_message(bevy::input::keyboard::KeyboardInput {
                key_code,
                logical_key: bevy::input::keyboard::Key::Unidentified(
                    bevy::input::keyboard::NativeKey::Unidentified,
                ),
                state: bevy::input::ButtonState::Pressed,
                text: None,
                repeat: false,
                window: Entity::PLACEHOLDER,
            });
    } else {
        let label = app
            .world_mut()
            .query::<(Entity, &Text)>()
            .iter(app.world())
            .find_map(|(entity, text)| (text.0 == "Leave").then_some(entity))
            .ok_or("Leave")?;
        let entity = app.world().get::<ChildOf>(label).ok_or("button")?.parent();
        app.world_mut().trigger(Activate { entity });
    }
    app.update();
    Ok(())
}

fn death_display(app: &mut App) -> std::result::Result<Display, Box<dyn std::error::Error>> {
    Ok(app
        .world_mut()
        .query_filtered::<&Node, With<DeathOverlay>>()
        .single(app.world())?
        .display)
}

/// The dialog of a stalled logout offers the local disconnect, so it must lie on top.
#[test]
fn leaving_again_while_dead_offers_to_end_a_stalled_logout() -> Result {
    for key in [None, Some(KeyCode::Escape)] {
        let (mut app, _outbox, mut receiver) = fixture()?;
        app.world_mut().non_send_mut::<HostOwner>().phase =
            crate::bevy_shell::owner::Phase::Playing;
        leave(&mut app, key)?;
        tick(&mut app)?;
        assert!(matches!(
            receiver.try_recv()?,
            crate::combat_input::PlayCommand::Logout
        ));
        assert!(!app.world().non_send::<HostOwner>().dialogs.active());
        assert_eq!(death_display(&mut app)?, Display::Flex);

        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .age_logout(std::time::Duration::from_secs(6));
        leave(&mut app, key)?;
        assert!(app.world().non_send::<HostOwner>().dialogs.active());
        assert_eq!(death_display(&mut app)?, Display::None);

        app.world_mut().non_send_mut::<HostOwner>().dialogs.clear();
        app.update();
        assert_eq!(death_display(&mut app)?, Display::Flex);
    }
    Ok(())
}
