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
    test_thread(move || {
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
        assert_eq!(
            stack.world_probes.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "a queued admission must not start a World probe",
        );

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
        assert_eq!(
            stack.world_probes.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "cancelling the queue must not start a World probe",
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
            confirm_fixture_topology(&mut owner);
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

pub(super) const EXPLICIT_CHARACTER: &str = "01890a5d-ac96-774b-bcce-b302099a8060";

#[test]
fn authorize_enters_with_the_typed_character_name() -> TestResult {
    test_thread(|| {
        let stack = Stack::start_training()?;
        let mut owner = sign_in_with_character(&stack, " bo ")?;
        assert_eq!(
            owner.scope.character,
            oteryn_platform_client::native_login::parse_uuid_v7(EXPLICIT_CHARACTER)
        );
        owner.finish_play(PlayEnd::LoggedOut);
        poll_authorize_until(&mut owner, |owner| owner.selection.pending().is_some())?;
        let picker = owner.selection.pending().ok_or("post-logout picker")?;
        assert_eq!(picker.preselect, "");
        owner.close();
        stack.finish();
        Ok(())
    })
}

#[test]
fn a_logout_opens_the_character_list_and_its_button_the_worlds() -> TestResult {
    use crate::character_selection::SelectionAction;

    test_thread(|| {
        let stack = Stack::start_training()?;
        let mut owner = sign_in_with_explicit_character(&stack)?;
        owner.finish_play(PlayEnd::LoggedOut);
        let wait = |owner: &mut HostOwner, world_page: bool| -> TestResult {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                owner.selection.poll();
                owner.poll([800, 600]);
                let worlds = owner.selection.topology_pending().is_some();
                let characters = owner.selection.pending().is_some();
                if worlds || characters {
                    assert_eq!((worlds, characters), (world_page, !world_page));
                    return Ok(());
                }
                if Instant::now() >= deadline {
                    return Err(format!("no page opened: {}", owner.status).into());
                }
                std::thread::yield_now();
            }
        };
        wait(&mut owner, false)?;
        assert!(
            owner.selection.chosen_directory,
            "the list opens on its characters"
        );
        let list = owner.selection.pending().ok_or("character list")?.id;
        assert!(owner.selection.respond(list, SelectionAction::Worlds));
        wait(&mut owner, true)?;
        owner.close();
        stack.finish();
        Ok(())
    })
}

/// The preselection belongs to the login: the list after a logout is for any character.
#[test]
fn authorize_post_logout_enters_with_a_different_character() -> TestResult {
    authorize_post_logout(false)
}

#[test]
fn authorize_post_logout_enters_when_the_login_character_is_gone() -> TestResult {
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
        assert_eq!(picker.preselect, "");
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

        assert_eq!(owner.phase, Phase::Playing, "{}", owner.status);
        assert_eq!(ticket_requests(&stack), 2);
        assert_eq!(
            owner.scope.character,
            oteryn_platform_client::native_login::parse_uuid_v7(ARI)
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
fn character_picker_offers_only_the_confirmed_channel() -> TestResult {
    use crate::character_selection::{SelectionAction, TrainingSelection};
    use crate::native_entry::test_support::channel_node::CHANNEL_B;

    test_thread(|| {
        let stack = Stack::start_two_channels()?;
        let mut config = stack.config();
        let confirmed = config.channel_ref.clone();
        config.character_id.clear();
        let mut owner = HostOwner::new(None)?;
        owner.request_login();
        let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        owner.start_saved_login(config, Some(assets.into_os_string()));
        poll_authorize_until(&mut owner, |owner| owner.selection.pending().is_some())?;
        let picker = owner.selection.pending().ok_or("character picker")?;
        let row = picker.rows.first().ok_or("character row")?;
        let offered: Vec<_> = row
            .channels
            .iter()
            .map(|channel| channel.id.as_str())
            .collect();
        assert_eq!(
            offered,
            [confirmed.as_str()],
            "picker offered an unconfirmed Channel"
        );
        let id = picker.id;
        let character_id = row.character.character_id.clone();
        for action in [
            SelectionAction::Play {
                character_id: character_id.clone(),
                channel_id: Some(CHANNEL_B.into()),
            },
            SelectionAction::Train {
                character_id: character_id.clone(),
                channel_id: Some(CHANNEL_B.into()),
            },
            SelectionAction::TrainMany {
                characters: vec![TrainingSelection {
                    character_id: character_id.clone(),
                    channel_id: Some(CHANNEL_B.into()),
                }],
            },
        ] {
            assert!(!owner.selection.respond(id, action));
        }
        assert_eq!(ticket_requests(&stack), 0);
        assert!(owner.selection.respond(
            id,
            SelectionAction::Play {
                character_id,
                channel_id: Some(confirmed.clone()),
            }
        ));
        poll_authorize_until(&mut owner, |owner| owner.phase != Phase::Entering)?;
        assert_eq!(owner.phase, Phase::Playing, "{}", owner.status);
        assert_eq!(
            *stack.node.login_channel.lock().map_err(|_| "channel")?,
            confirmed
        );
        owner.close();
        stack.finish();
        Ok(())
    })
}

#[test]
fn in_world_training_validates_batch_before_requesting_logout() -> TestResult {
    use crate::character_selection::{SelectionAction, TrainingSelection};
    use crate::native_entry::test_support::channel_node::CHANNEL_B;

    test_thread(|| {
        let stack = Stack::start_two_channels()?;
        let confirmed = stack.config().channel_ref;
        stack.set_training_roster(true);
        let mut owner = sign_in_with_explicit_character(&stack)?;
        let (rows, _) = owner.entry.as_ref().ok_or("entry")?.training_roster();
        let mut rows = rows.to_vec();
        let row = rows.first_mut().ok_or("training row")?;
        let character_id = row.character.character_id.clone();
        // Simulate a picker reply that still includes a different Channel.
        let mut stale = row.channels.first().ok_or("training Channel")?.clone();
        stale.id = CHANNEL_B.into();
        row.channels.push(stale);

        for channel in [CHANNEL_B, confirmed.as_str()] {
            owner.selection.open_training(&rows, &character_id);
            let id = owner.selection.pending().ok_or("training picker")?.id;
            let batch = vec![TrainingSelection {
                character_id: character_id.clone(),
                channel_id: Some(channel.into()),
            }];
            assert!(owner.selection.respond(
                id,
                SelectionAction::TrainMany {
                    characters: batch.clone()
                }
            ));
            let generation = |owner: &HostOwner| {
                let play = owner.play.as_ref().ok_or("active game session")?;
                Ok::<_, Box<dyn std::error::Error>>(play.link.logout_generation())
            };
            let before = generation(&owner)?;
            owner.poll([800, 600]);
            let asked = generation(&owner)? != before;
            let play = owner.play.as_ref().ok_or("active game session")?;
            let submitted = play.link.take_training_logout_batch();
            if channel == CHANNEL_B {
                assert!(
                    !asked && submitted.is_empty(),
                    "invalid batch requested a logout"
                );
                assert_eq!(owner.phase, Phase::Playing);
            } else {
                assert!(asked, "valid batch did not request a logout");
                // The scripted node knows no logout, so the session may have ended and dropped
                // the batch before this line.
                assert!(submitted.is_empty() || submitted == batch);
            }
        }
        owner.close();
        stack.finish();
        Ok(())
    })
}

#[test]
fn training_marked_in_the_character_picker_admits_the_confirmed_batch() -> TestResult {
    use crate::character_selection::{SelectionAction, TrainingSelection};

    test_thread(|| {
        let stack = Stack::start_two_channels()?;
        stack.set_training_roster(true);
        let mut config = stack.config();
        let confirmed = config.channel_ref.clone();
        let (mut picker, callback) = crate::bevy_shell::selection_bridge::SelectionBridge::new();
        config.select_character = callback;
        let queue = config.training_queue.clone();
        let mut entry = Reentry::new(ClientBootstrap::new()?.with_native_login(config));
        assert!(entry.request());
        let deadline = Instant::now() + Duration::from_secs(10);
        let request = loop {
            picker.poll();
            if let Some(request) = picker.pending() {
                break request;
            }
            assert!(
                Instant::now() < deadline,
                "character picker was not reached"
            );
            std::thread::yield_now();
        };
        let id = request.id;
        let characters = request
            .rows
            .iter()
            .take(2)
            .map(|row| TrainingSelection {
                character_id: row.character.character_id.clone(),
                channel_id: row.channels.last().map(|channel| channel.id.clone()),
            })
            .collect();
        assert!(picker.respond(id, SelectionAction::TrainMany { characters }));
        let result = loop {
            if let Some(result) = entry.poll_with_admission(|session| session.training_requested())
            {
                break result;
            }
            assert!(
                Instant::now() < deadline,
                "training admission did not finish"
            );
            std::thread::yield_now();
        };
        assert!(
            result.is_ok(),
            "marked training was refused: {:?}",
            result.as_ref().err()
        );
        let (_, _, training_requested) = result?;
        assert!(training_requested);
        assert_eq!(
            queue.remaining(),
            1,
            "the remaining marked character was discarded"
        );
        assert_eq!(
            *stack.node.login_channel.lock().map_err(|_| "channel")?,
            confirmed
        );
        entry.shutdown();
        stack.finish();
        Ok(())
    })
}

pub(super) fn sign_in_with_explicit_character(
    stack: &Stack,
) -> Result<HostOwner, Box<dyn std::error::Error>> {
    sign_in_with_character(stack, EXPLICIT_CHARACTER)
}

fn sign_in_with_character(
    stack: &Stack,
    character: &str,
) -> Result<HostOwner, Box<dyn std::error::Error>> {
    let mut config = stack.config();
    config.character_id = character.into();
    sign_in(stack, config)
}

pub(super) fn sign_in(
    stack: &Stack,
    config: crate::NativeLoginConfig,
) -> Result<HostOwner, Box<dyn std::error::Error>> {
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

pub(super) fn poll_authorize_until(
    owner: &mut HostOwner,
    done: impl Fn(&HostOwner) -> bool,
) -> TestResult {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done(owner) {
        owner.selection.poll();
        confirm_fixture_topology(owner);
        owner.poll([800, 600]);
        if Instant::now() >= deadline {
            return Err(format!("Bevy admission did not advance: {}", owner.status).into());
        }
        std::thread::yield_now();
    }
    Ok(())
}

fn confirm_fixture_topology(owner: &mut HostOwner) {
    if let Some(request) = owner.selection.topology_pending() {
        assert_eq!(request.worlds.len(), 1);
        let id = request.id;
        owner.selection.respond_topology(id, 0, 0);
    }
}

fn ticket_requests(stack: &Stack) -> usize {
    stack
        .requests()
        .iter()
        .filter(|request| request.starts_with("POST /api/v1/game-auth/tickets "))
        .count()
}

#[test]
fn rem01c_admitted_play_exit_makes_diagnostic_visible() -> TestResult {
    test_thread(|| {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        rt.block_on(async {
            let mut owner = HostOwner::new(None)?;
            let (link, mut peer, task) = crate::play::PlayLink::fixture_start_wire(&[6])
                .await
                .map_err(|error| error.to_string())?;
            let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
            view.set_preference_character([4; 16]);
            owner.finish_admission(Ok((view, link)), None);
            assert_eq!(owner.phase, Phase::Playing);
            assert!(!owner.login.visible);
            use oteryn_protocol_oteryn::{FoundationProtocolError, encode_protocol_error};
            oteryn_session::write_frame(
                &mut peer,
                &encode_protocol_error(FoundationProtocolError::MalformedFrame, 1)?,
            )
            .await?;
            task.await?;
            owner.poll([800, 600]);
            assert!(owner.login.visible);
            assert!(
                owner
                    .login
                    .form
                    .alert()
                    .is_some_and(|(_, text)| text.contains("Server error"))
            );
            Ok(())
        })
    })
}

#[test]
fn rem01c_switch_maintenance_keeps_carried_advice_through_countdown() -> TestResult {
    let mut owner = HostOwner::new(None)?;
    owner.arrival_advice = "Moved 1. 2 remaining.".into();
    let now = Instant::now();
    let retry_at = now + Duration::from_secs(120);
    owner.finish_admission(
        Err(crate::GameplayEntryError::Maintenance { retry_at }),
        None,
    );
    for instant in [now + Duration::from_secs(1), retry_at] {
        owner.login.form.refresh_gate_message(instant);
        assert!(owner.login.visible);
        let (_, text) = owner.login.form.alert().ok_or("login alert")?;
        assert!(text.contains("Moved 1. 2 remaining."), "{text}");
    }
    Ok(())
}

#[test]
fn a_confirmed_channel_switch_shows_the_wait_notice_until_it_has_entered() -> TestResult {
    use crate::native_entry::test_support::channel_node;
    fn poll_until(owner: &mut HostOwner, done: impl Fn(&HostOwner) -> bool) -> TestResult {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done(owner) {
            if Instant::now() >= deadline {
                return Err(format!("expected state not reached: {}", owner.status).into());
            }
            std::thread::yield_now();
            owner.poll([800, 600]);
        }
        Ok(())
    }
    fn shown(app: &mut App) -> bool {
        let world = app.world_mut();
        world
            .query::<&Text>()
            .iter(world)
            .any(|text| text.0 == "Changing Channel… Please wait")
    }
    test_thread(move || {
        let stack = Stack::start_two_channels()?;
        let channel = channel_node::uuid(channel_node::CHANNEL_B).ok_or("Channel B")?;
        let mut owner = HostOwner::new(None)?;
        let mut entry = crate::reentry::Reentry::new(
            crate::ClientBootstrap::new()?.with_native_login(stack.config()),
        );
        assert!(entry.request());
        owner.entry = Some(entry);
        poll_until(&mut owner, |owner| {
            owner.phase == Phase::Playing
                && owner
                    .play
                    .as_ref()
                    .is_some_and(|play| play.link.channel_switch_panel().selected)
        })?;
        owner
            .play
            .as_ref()
            .ok_or("playing")?
            .link
            .channel_switch_open();
        poll_until(&mut owner, |owner| {
            owner.play.as_ref().is_some_and(|play| {
                let panel = play.link.channel_switch_panel();
                !panel.pending && panel.status.is_some()
            })
        })?;
        let link = &owner.play.as_ref().ok_or("playing")?.link;
        link.channel_switch_select(channel);
        assert!(link.channel_switch_confirm());
        poll_until(&mut owner, |owner| owner.phase == Phase::Entering)?;

        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<Font>()
            .init_resource::<InputFocus>()
            .insert_non_send(owner)
            .add_systems(Startup, (ui::setup, login::setup).chain())
            .add_systems(Update, (login::project, ui::project).chain());
        modal::install(&mut app);
        app.update();
        assert!(shown(&mut app), "the notice is up at once");
        // Every frame of the fresh admission keeps it.
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            app.world_mut().non_send_mut::<HostOwner>().poll([800, 600]);
            app.update();
            match app.world().non_send::<HostOwner>().phase {
                Phase::Entering => assert!(shown(&mut app), "the notice stays"),
                Phase::Playing => break,
                _ => return Err("the switch did not enter the channel".into()),
            }
            if Instant::now() >= deadline {
                return Err("the channel entry did not complete".into());
            }
            std::thread::yield_now();
        }
        assert!(!shown(&mut app), "the notice ends with the entry");
        app.world_mut().non_send_mut::<HostOwner>().close();
        stack.finish();
        Ok(())
    })
}
