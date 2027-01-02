//! The game server drops the player while he walks, and the client brings him back by itself.
use super::*;
use crate::native_entry::test_support::receipt_join;
use bevy::input_focus::InputFocus;
use oteryn_protocol_oteryn::{
    decode_wire_envelope,
    world_spatial::{COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, decode_step_intent},
};
use std::sync::{Arc, Mutex};
use tokio::sync::Notify;

/// The steps that reached the server: the connection and the direction.
type Steps = Arc<Mutex<Vec<(usize, StepDirection)>>>;

/// A game server that never answers a step and drops the first connection when told to, after a
/// refusal when there is one.
fn silent_server(steps: &Steps, cut: &Arc<Notify>, refusal: Option<Vec<u8>>) -> TestResult<Stack> {
    let (steps, cut) = (Arc::clone(steps), Arc::clone(cut));
    let stack = Stack::start_with_game_script(Box::new(move |mut stream, index, first| {
        let (steps, cut, refusal) = (Arc::clone(&steps), Arc::clone(&cut), refusal.clone());
        Box::pin(async move {
            // Each connection is a fresh admission: nothing of the lost session is resumed.
            if receipt_join(&mut stream, 0, &first, &[], false, 1)
                .await
                .is_err()
            {
                return;
            }
            let read = async {
                while let Ok(frame) = oteryn_session::read_frame(&mut stream).await {
                    let step = decode_wire_envelope(&frame).ok().and_then(|envelope| {
                        let command = envelope.client_command(1).ok()?;
                        (command.command_type == COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT)
                            .then(|| decode_step_intent(command.payload).ok())?
                    });
                    if let Some(step) = step
                        && let Ok(mut steps) = steps.lock()
                    {
                        steps.push((index, step));
                    }
                }
            };
            if index == 0 {
                tokio::select! {
                    () = cut.notified() => {
                        if let Some(refusal) = refusal {
                            let _ = oteryn_session::write_frame(&mut stream, &refusal).await;
                        }
                    }
                    () = read => {}
                }
            } else {
                read.await;
            }
        })
    }))?;
    stack.set_training_roster(true);
    Ok(stack)
}

/// Presses the arrow key while no field has the focus.
fn arrow(client: &mut Client, key: &str) -> TestResult {
    client.app.world_mut().resource_mut::<InputFocus>().clear();
    client.press_chord(key)?;
    client.app.update();
    Ok(())
}

/// Presses the arrow key until the server has this many steps, and returns them.
fn walk(
    client: &mut Client,
    key: &str,
    steps: &Steps,
    count: usize,
) -> TestResult<Vec<(usize, StepDirection)>> {
    let end = Instant::now() + DEADLINE;
    loop {
        arrow(client, key)?;
        let seen = steps.lock().map_err(|_| "steps")?.clone();
        if seen.len() >= count {
            return Ok(seen);
        }
        if Instant::now() >= end {
            let owner = client.app.world().non_send::<HostOwner>();
            return Err(format!("{key} sent no step: {seen:?}, {}", owner.status).into());
        }
        std::thread::yield_now();
    }
}

#[test]
fn a_dropped_player_returns_by_himself_and_no_old_step_is_sent_again() -> TestResult {
    with_player_system(with_key_ring, |root| {
        let steps = Steps::default();
        let cut = Arc::new(Notify::new());
        let stack = silent_server(&steps, &cut, None)?;
        let saved = https_settings(root, &stack)?;
        let mut client = start(root)?;
        remember_device(&mut client)?;
        show_login(&mut client, root, &saved)?;
        click_login(&mut client)?;
        let page = sign_in_page(&mut client, root)?;
        assert!((stack.config().open_browser)(&page));
        wait_playing(&mut client)?;

        // North is on its way without an answer and west still waits when the connection ends.
        let north = [(0, StepDirection::North)];
        assert_eq!(walk(&mut client, "ArrowUp", &steps, 1)?, north);
        arrow(&mut client, "ArrowLeft")?;
        assert_eq!(steps.lock().map_err(|_| "steps")?.as_slice(), north);
        cut.notify_one();
        client.wait("the wait before the reconnect", |app| {
            let owner = app.world().non_send::<HostOwner>();
            owner.phase == Phase::Entering
                && owner.login.form.message().starts_with("Connection lost.")
        })?;
        wait_playing(&mut client)?;
        assert_eq!(stack.admissions.load(Ordering::SeqCst), 2);
        assert!(!root.join("page").exists(), "the browser opened again");
        assert_eq!(count(&stack, "POST /oauth/token "), 1);

        assert_eq!(
            walk(&mut client, "ArrowDown", &steps, 2)?,
            [(0, StepDirection::North), (1, StepDirection::South)],
            "a step from before the loss was sent again"
        );
        client.app.world_mut().non_send_mut::<HostOwner>().close();
        stack.finish();
        Ok(())
    })
}

/// The server ends the session itself: the player comes back to his character list with the
/// sign-in that the client still holds, and neither the browser nor the game opens by itself.
#[test]
fn a_kicked_player_returns_to_the_character_list_without_a_new_sign_in() -> TestResult {
    use oteryn_protocol_oteryn::{FoundationProtocolError, encode_protocol_error};
    with_player_system(with_key_ring, |root| {
        let steps = Steps::default();
        let cut = Arc::new(Notify::new());
        let refusal = encode_protocol_error(FoundationProtocolError::MalformedFrame, 1)?;
        let stack = silent_server(&steps, &cut, Some(refusal))?;
        let saved = https_settings(root, &stack)?;
        let mut client = start(root)?;
        remember_device(&mut client)?;
        show_login(&mut client, root, &saved)?;
        click_login(&mut client)?;
        let page = sign_in_page(&mut client, root)?;
        assert!((stack.config().open_browser)(&page));
        wait_playing(&mut client)?;

        cut.notify_one();
        client.wait("the end of the session", |app| {
            app.world().non_send::<HostOwner>().play.is_none()
        })?;
        let end = Instant::now() + DEADLINE;
        while client
            .app
            .world()
            .non_send::<HostOwner>()
            .selection
            .pending()
            .is_none()
        {
            client.app.update();
            choose_topology(&mut client)?;
            if Instant::now() >= end {
                let owner = client.app.world().non_send::<HostOwner>();
                return Err(format!("no character list: {}", owner.status).into());
            }
            std::thread::yield_now();
        }
        assert!(!root.join("page").exists(), "the browser opened again");
        assert_eq!(count(&stack, "POST /oauth/token "), 1);
        assert_eq!(stack.admissions.load(Ordering::SeqCst), 1);
        client.app.world_mut().non_send_mut::<HostOwner>().close();
        stack.finish();
        Ok(())
    })
}
