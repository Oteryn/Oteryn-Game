use super::*;
use crate::{
    account_services::test_server::{TestResult, test_thread},
    bevy_shell::{game_ui::modal, login, ui},
    native_entry::test_support::Stack,
};
use bevy::{input_focus::InputFocus, prelude::*, ui_widgets::Activate};
use oteryn_session::admission_queue::{AdmissionQueue, encode_queue_refusal};
use std::time::{Duration, Instant};

#[test]
fn login_form_shows_server_queue_position_and_cancel_stops_admission() -> TestResult {
    test_thread(|| {
        let refusal = encode_queue_refusal(AdmissionQueue {
            position: 3,
            retry_after_ms: 20_000,
        })?;
        let stack = Stack::start_with_frames(vec![], vec![refusal])?;
        let config = stack.config();
        let mut owner = HostOwner::new(None)?;
        owner.request_login();
        owner.login.form.settings = crate::native_login::LoginSettings {
            platform_url: config.platform_url.clone(),
            gateway_url: config.gateway_url.clone(),
            oauth_client_id: config.oauth_client_id.clone(),
            dev_root: config.dev_root.to_string_lossy().into_owned(),
            ..Default::default()
        };
        owner.login.form.submit()?;
        let entry = owner.entry.as_mut().ok_or("entry")?;
        assert!(entry.configure(config));
        assert!(entry.request());

        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<Font>()
            .init_resource::<InputFocus>()
            .insert_non_send(owner)
            .add_systems(Startup, (ui::setup, login::setup).chain())
            .add_systems(PreUpdate, |mut owner: NonSendMut<HostOwner>| {
                owner.poll([800, 600]);
            })
            .add_systems(Update, (login::project, ui::project).chain());
        modal::install(&mut app);

        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            app.update();
            let owner = app.world().non_send::<HostOwner>();
            if owner.login.form.message().starts_with("Queue position 3.") {
                break;
            }
            if Instant::now() >= deadline {
                return Err("server queue never reached the login form".into());
            }
            std::thread::yield_now();
        }
        let assert_queue_text = |app: &mut App| {
            let world = app.world_mut();
            assert!(
                world.query::<&Text>().iter(world).any(|text| {
                    text.0.starts_with("Queue position 3.") && text.0.contains("Retrying in ")
                }),
                "queue countdown must be rendered"
            );
        };
        assert_queue_text(&mut app);

        // Reentry after a Channel switch uses the shell while the login window is hidden.
        app.world_mut().non_send_mut::<HostOwner>().login.visible = false;
        app.update();
        assert_queue_text(&mut app);
        app.world_mut().non_send_mut::<HostOwner>().login.visible = true;
        app.update();

        let world = app.world_mut();
        let cancel = world
            .query::<(Entity, &login::LoginControl)>()
            .iter(world)
            .find_map(|(entity, control)| {
                matches!(control, login::LoginControl::Cancel).then_some(entity)
            })
            .ok_or("cancel button")?;
        world.trigger(Activate { entity: cancel });
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            app.update();
            if app.world().non_send::<HostOwner>().phase == Phase::Offline {
                break;
            }
            if Instant::now() >= deadline {
                return Err("cancel did not end queued admission".into());
            }
            std::thread::yield_now();
        }
        assert_eq!(
            stack.admissions.load(std::sync::atomic::Ordering::SeqCst),
            1
        );
        assert!(app.world().non_send::<HostOwner>().play.is_none());
        stack.finish();
        Ok(())
    })
}

#[test]
fn bevy_selection_enters_explicit_character_without_confirmation() -> TestResult {
    bevy_explicit_selection(false)
}

#[test]
fn bevy_selection_refuses_unknown_explicit_character_before_ticket() -> TestResult {
    bevy_explicit_selection(true)
}

fn bevy_explicit_selection(unknown: bool) -> TestResult {
    test_thread(move || {
        let stack = Stack::start_training()?;
        let mut config = stack.config();
        // The training fixture offers Ari and Bo in that order.
        let second = "01890a5d-ac96-774b-bcce-b302099a8060";
        let character = if unknown {
            "01890a5d-ac96-774b-bcce-b302099a8000"
        } else {
            second
        };
        config.character_id = character.into();

        let mut owner = HostOwner::new(None)?;
        owner.request_login();
        let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        owner.start_saved_login(config, Some(assets.into_os_string()));
        assert_eq!(owner.phase, Phase::Entering, "{}", owner.status);
        let deadline = Instant::now() + Duration::from_secs(10);
        while owner.phase == Phase::Entering {
            owner.selection.poll();
            assert!(
                owner.selection.pending().is_none(),
                "explicit character unexpectedly opened the picker"
            );
            owner.poll([800, 600]);
            if Instant::now() >= deadline {
                return Err("explicit character entry did not complete".into());
            }
            std::thread::yield_now();
        }
        let requests = stack.requests();
        let tickets = requests
            .iter()
            .filter(|request| request.starts_with("POST /api/v1/game-auth/tickets "))
            .count();
        if unknown {
            assert_eq!(owner.phase, Phase::Offline);
            assert_eq!(tickets, 0);
            assert!(
                owner.status.ends_with(
                    "Set OTERYN_CHARACTER_ID to an available character on this account."
                )
            );
            assert!(owner.play.is_none());
            assert_eq!(
                stack.admissions.load(std::sync::atomic::Ordering::SeqCst),
                0
            );
        } else {
            assert_eq!(owner.phase, Phase::Playing, "{}", owner.status);
            let play = owner.play.as_ref().ok_or("missing admitted character")?;
            assert_eq!(play.link.party_panel().own_character_name, "Bo");
            assert_eq!(
                owner.scope.character,
                oteryn_platform_client::native_login::parse_uuid_v7(second)
            );
            assert_eq!(tickets, 1);
            assert_eq!(
                stack.admissions.load(std::sync::atomic::Ordering::SeqCst),
                1
            );
        }
        owner.close();
        stack.finish();
        Ok(())
    })
}

const EXPLICIT_CHARACTER: &str = "01890a5d-ac96-774b-bcce-b302099a8060";

#[test]
fn authorize_post_logout_rejects_different_pick_before_ticket() -> TestResult {
    authorize_post_logout(false)
}

#[test]
fn authorize_refreshed_roster_refuses_missing_explicit_id_before_ticket() -> TestResult {
    authorize_post_logout(true)
}

fn authorize_post_logout(remove_explicit: bool) -> TestResult {
    use crate::character_selection::SelectionAction;

    const ARI: &str = "01890a5d-ac96-774b-bcce-b302099a8058";
    const CY: &str = "01890a5d-ac96-774b-bcce-b302099a8062";

    test_thread(move || {
        let stack = Stack::start_training()?;
        let mut owner = sign_in_with_explicit_character(&stack)?;
        owner.finish_play(PlayEnd::LoggedOut);
        poll_authorize_until(&mut owner, |owner| owner.selection.pending().is_some())?;
        let picker = owner.selection.pending().ok_or("post-logout picker")?;
        assert_eq!(picker.preselect, EXPLICIT_CHARACTER);
        let characters: Vec<_> = picker
            .rows
            .iter()
            .map(|row| {
                (
                    row.character.character_id.as_str(),
                    row.character.name.as_str(),
                )
            })
            .collect();
        assert_eq!(
            characters,
            [(ARI, "Ari"), (EXPLICIT_CHARACTER, "Bo"), (CY, "Cy")]
        );
        if remove_explicit {
            let request = picker.id;
            stack.set_training_roster(false);
            assert!(owner.selection.respond(request, SelectionAction::Refresh));
            poll_authorize_until(&mut owner, |owner| owner.selection.pending().is_some())?;
        }
        let picker = owner.selection.pending().ok_or("character picker")?;
        if remove_explicit {
            assert_eq!(picker.rows.len(), 1);
        }
        let ari = picker.rows.first().ok_or("Ari is missing")?;
        assert_eq!(ari.character.character_id, ARI);
        assert_eq!(ari.character.name, "Ari");
        let different = SelectionAction::Play {
            character_id: ari.character.character_id.clone(),
            channel_id: None,
        };
        assert!(owner.selection.respond(picker.id, different));
        poll_authorize_until(&mut owner, |owner| owner.phase != Phase::Entering)?;

        assert_eq!(ticket_requests(&stack), 1, "ticket issued after logout");
        assert_eq!(owner.phase, Phase::Offline);
        let error = if remove_explicit {
            crate::GameplayEntryError::PreselectedCharacterUnavailable
        } else {
            crate::GameplayEntryError::Rejected(
                oteryn_platform_client::native_login::PublicClass::RetryLogin,
            )
        };
        assert!(
            owner.status.ends_with(&error_text(error)),
            "{}",
            owner.status
        );
        owner.close();
        stack.finish();
        Ok(())
    })
}

#[test]
fn authorize_channel_switch_keeps_explicit_id_and_refuses_different_character() -> TestResult {
    use crate::native_entry::test_support::channel_node::CHANNEL_B;

    test_thread(|| {
        let stack = Stack::start_two_channels()?;
        let ari = stack.config().character_id;
        stack.set_training_roster(true);
        let mut owner = sign_in_with_explicit_character(&stack)?;
        owner.leave("Switching channel");
        let entry = owner.entry.as_mut().ok_or("entry")?;
        assert!(entry.request_switch(EXPLICIT_CHARACTER.into(), CHANNEL_B.into()));
        owner.phase = Phase::Entering;
        poll_authorize_until(&mut owner, |owner| owner.phase != Phase::Entering)?;
        assert_eq!(owner.phase, Phase::Playing, "{}", owner.status);
        assert_eq!(
            owner.scope.character,
            oteryn_platform_client::native_login::parse_uuid_v7(EXPLICIT_CHARACTER)
        );
        assert_eq!(
            *stack.node.login_channel.lock().map_err(|_| "channel")?,
            CHANNEL_B
        );
        assert_eq!(ticket_requests(&stack), 2);

        owner.leave("Switching channel");
        let entry = owner.entry.as_mut().ok_or("entry")?;
        assert!(entry.request_switch(ari, CHANNEL_B.into()));
        owner.phase = Phase::Entering;
        poll_authorize_until(&mut owner, |owner| owner.phase != Phase::Entering)?;
        assert_eq!(
            ticket_requests(&stack),
            2,
            "ticket issued for a different character"
        );
        assert_eq!(owner.phase, Phase::Offline);
        owner.close();
        stack.finish();
        Ok(())
    })
}

#[test]
fn channel_switch_reconnect_selects_committed_destination_and_leaves_changing() -> TestResult {
    // audit row L04-009
    use crate::native_entry::test_support::channel_node::CHANNEL_B;

    test_thread(|| {
        let stack = Stack::start_two_channels()?;
        let ari = stack.config().character_id;
        stack.set_training_roster(true);
        let mut owner = sign_in_with_explicit_character(&stack)?;
        owner.leave("Switching channel");
        let entry = owner.entry.as_mut().ok_or("entry")?;
        assert!(entry.request_switch(EXPLICIT_CHARACTER.into(), CHANNEL_B.into()));
        owner.phase = Phase::Entering;
        poll_authorize_until(&mut owner, |owner| owner.phase != Phase::Entering)?;
        assert_eq!(owner.phase, Phase::Playing, "{}", owner.status);
        assert_eq!(
            owner.scope.character,
            oteryn_platform_client::native_login::parse_uuid_v7(EXPLICIT_CHARACTER)
        );
        assert_eq!(
            *stack.node.login_channel.lock().map_err(|_| "channel")?,
            CHANNEL_B
        );
        assert_eq!(ticket_requests(&stack), 2);

        owner.leave("Switching channel");
        let entry = owner.entry.as_mut().ok_or("entry")?;
        assert!(entry.request_switch(ari, CHANNEL_B.into()));
        owner.phase = Phase::Entering;
        poll_authorize_until(&mut owner, |owner| owner.phase != Phase::Entering)?;
        assert_eq!(
            ticket_requests(&stack),
            2,
            "ticket issued for a different character"
        );
        assert_eq!(owner.phase, Phase::Offline);
        owner.close();
        stack.finish();
        Ok(())
    })
}

fn sign_in_with_explicit_character(stack: &Stack) -> Result<HostOwner, Box<dyn std::error::Error>> {
    let mut config = stack.config();
    config.character_id = EXPLICIT_CHARACTER.into();
    let mut owner = HostOwner::new(None)?;
    owner.request_login();
    let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    owner.start_saved_login(config, Some(assets.into_os_string()));
    assert_eq!(owner.phase, Phase::Entering, "{}", owner.status);
    poll_authorize_until(&mut owner, |owner| owner.phase != Phase::Entering)?;
    assert_eq!(owner.phase, Phase::Playing, "{}", owner.status);
    assert_eq!(ticket_requests(stack), 1);
    Ok(owner)
}

fn poll_authorize_until(owner: &mut HostOwner, done: impl Fn(&HostOwner) -> bool) -> TestResult {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done(owner) {
        owner.selection.poll();
        owner.poll([800, 600]);
        if Instant::now() >= deadline {
            return Err(format!("Bevy admission did not advance: {}", owner.status).into());
        }
        std::thread::yield_now();
    }
    Ok(())
}

fn ticket_requests(stack: &Stack) -> usize {
    stack
        .requests()
        .iter()
        .filter(|request| request.starts_with("POST /api/v1/game-auth/tickets "))
        .count()
}
