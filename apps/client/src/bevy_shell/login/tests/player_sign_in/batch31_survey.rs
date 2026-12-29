//! The optional survey: nothing is sent without the player's consent, and an approved answer is
//! sent once, on the next login. Off Windows the menu entry only says where the survey is offered,
//! so the answers are given to the same review that the Windows dialogs ask.
use super::*;
use crate::{
    bevy_shell::click_harness::options_page::named, native_entry::test_support::receipt_join,
};
use oteryn_protocol_oteryn::{
    self as wire,
    support_intake::{CAPABILITY_SUPPORT_INTAKE_V1, SURVEY},
};
use std::sync::{Arc, Mutex, PoisonError};

type Sent = Arc<Mutex<Vec<(u32, Vec<u8>)>>>;
type Peer = tokio_rustls::server::TlsStream<tokio::net::TcpStream>;

fn with_configuration(test: fn(&Path) -> TestResult) -> TestResult {
    with_player_system(
        |root, client| {
            client.env("XDG_CONFIG_HOME", root);
            Ok(())
        },
        test,
    )
}

/// Takes the survey as the game server does (`gameplay_transport/support_intake.rs`: Accepted with
/// one byte 1) and refuses every other command, until the client leaves.
async fn serve(
    stream: &mut Peer,
    first: &[u8],
    sent: &Sent,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    receipt_join(stream, 0, first, &[CAPABILITY_SUPPORT_INTAKE_V1], false, 1).await?;
    let mut sequence = 0;
    loop {
        let frame = oteryn_session::read_frame(stream).await?;
        let envelope = wire::decode_wire_envelope(&frame)?;
        if envelope.message_type() != wire::MessageType::ClientCommand {
            continue;
        }
        let command = envelope.client_command(1)?;
        sent.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((command.command_type, command.payload.to_vec()));
        let (status, reply): (_, &[u8]) = if command.command_type == SURVEY {
            (wire::CommandStatus::Accepted, &[1])
        } else {
            (wire::CommandStatus::Rejected, &[])
        };
        sequence += 1;
        let reply = wire::encode_command_result(1, sequence, command.command_id, status, reply)?;
        oteryn_session::write_frame(stream, &reply).await?;
    }
}

fn surveys(sent: &Sent) -> Vec<Vec<u8>> {
    let sent = sent.lock().unwrap_or_else(PoisonError::into_inner);
    sent.iter()
        .filter(|(kind, _)| *kind == SURVEY)
        .map(|(_, payload)| payload.clone())
        .collect()
}

/// Signs in with the mouse and the recorded browser until the character is in the game.
fn enter(client: &mut Client, root: &Path, stack: &Stack) -> TestResult {
    click_login(client)?;
    let page = sign_in_page(client, root)?;
    assert!((stack.config().open_browser)(&page));
    wait_playing(client)
}

#[test]
fn a_survey_is_sent_once_and_only_after_consent() -> TestResult {
    with_configuration(|root| {
        let sent = Sent::default();
        let record = Arc::clone(&sent);
        let stack = Stack::start_with_game_script(Box::new(move |mut stream, _, first| {
            let sent = Arc::clone(&record);
            Box::pin(async move {
                // The session ends with a read error when the client leaves.
                let _ = serve(&mut stream, &first, &sent).await;
            })
        }))?;
        let saved = LoginSettings {
            character_id: stack.config().character_id,
            ..settings(&stack, &stack)
        };
        let approved = root.join("Oteryn/approved-survey.txt");

        // The desktop host sets the language before the window. There are no saved options, so it
        // is Polish.
        crate::desktop_startup::prepare(Some(root.join("Oteryn/preferences.json")), true);

        // The menu entry alone approves nothing.
        let mut client = login_screen(root, &saved)?;
        client.click("the help button", |app| named(app, "login.toggle_top_bar"))?;
        // The help button opens the short help; its last button opens the account menu.
        for caption in ["O kliencie", "Pomoc techniczna i konto", "Ankieta"] {
            client.click(caption, |app| button_captioned(app, caption))?;
        }
        client.shown("the note about the survey", |app| {
            let world = app.world_mut();
            world
                .query_filtered::<(Entity, &Text), With<AlertText>>()
                .iter(world)
                .find_map(|(entity, text)| text.0.contains("survey").then_some(entity))
        })?;
        client.click("Zamknij", |app| {
            control(app, |control| matches!(control, LoginControl::DismissAlert))
        })?;
        assert!(!approved.exists());

        // The player answers, reads the preview and does not consent.
        let mut asked = 0;
        assert!(!crate::about::review_survey_at(&approved, |_| {
            asked += 1;
            asked < 3
        })?);
        assert_eq!(asked, 3);
        assert!(!approved.exists());
        enter(&mut client, root, &stack)?;
        client.app.world_mut().non_send_mut::<HostOwner>().close();
        drop(client);

        // The player consents to exactly the text of the last question.
        let mut client = login_screen(root, &saved)?;
        let mut last = String::new();
        assert!(crate::about::review_survey_at(&approved, |question| {
            last = question.to_owned();
            true
        })?);
        let text = std::fs::read_to_string(&approved)?;
        assert!(last.starts_with(&text), "{last}");
        // The answer is "Easy".
        assert!(text.contains("\nOdpowiedź : Łatwo\n"), "{text}");
        assert_eq!(surveys(&sent), Vec::<Vec<u8>>::new());
        enter(&mut client, root, &stack)?;
        client.wait("the delivery of the survey", |_| !approved.exists())?;
        let payload = [&[1][..], text.as_bytes()].concat();
        assert_eq!(surveys(&sent), std::slice::from_ref(&payload));
        client.app.world_mut().non_send_mut::<HostOwner>().close();
        drop(client);

        // The delivered answer does not come back with the next login.
        let mut client = login_screen(root, &saved)?;
        enter(&mut client, root, &stack)?;
        client.app.world_mut().non_send_mut::<HostOwner>().close();
        drop(client);
        assert_eq!(stack.admissions.load(Ordering::SeqCst), 3);
        stack.finish();
        assert_eq!(surveys(&sent), [payload]);
        Ok(())
    })
}
