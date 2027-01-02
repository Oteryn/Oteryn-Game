//! A free account chooses a Channel for Premium players: the login page says why the game server
//! refused it, and the next login shows the Worlds and Channels again.
use super::*;
use crate::{
    bevy_shell::click_harness::options_page::named, native_entry::test_support::receipt_join,
};
use oteryn_protocol_oteryn::premium_refusal::{PremiumTriggerKind, encode_premium_refusal};
use tokio::io::AsyncWriteExt as _;

const REASON: &str = "Premium is required to enter this channel.";

fn reason(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query_filtered::<(Entity, &Text), With<AlertText>>()
        .iter(world)
        .find_map(|(entity, text)| text.0.contains(REASON).then_some(entity))
}

/// The entry reads the assets, so the refusal may take longer than a click.
fn wait_reason(client: &mut Client) -> TestResult {
    let end = Instant::now() + DEADLINE;
    while reason(&mut client.app).is_none() {
        if Instant::now() >= end {
            let owner = client.app.world().non_send::<HostOwner>();
            let page = owner.login.form.message();
            return Err(format!("no reason: {page}, {}", owner.status).into());
        }
        client.app.update();
        std::thread::yield_now();
    }
    client.shown("the reason of the refusal", reason)?;
    Ok(())
}

#[test]
fn a_premium_channel_names_its_reason_and_the_next_login_shows_the_list() -> TestResult {
    with_recorded_browser(|root| {
        // The first admission is refused as the game server refuses a free account, before the
        // join; the second one, on a Channel for everyone, is admitted and held.
        let stack = Stack::start_with_game_script(Box::new(|mut stream, index, first| {
            Box::pin(async move {
                if index == 0 {
                    let refusal = encode_premium_refusal(PremiumTriggerKind::PremiumOnlyChannel);
                    let _ = oteryn_session::write_frame(&mut stream, &refusal).await;
                    let _ = stream.shutdown().await;
                    return;
                }
                if receipt_join(&mut stream, 0, &first, &[], false, 1)
                    .await
                    .is_ok()
                {
                    while oteryn_session::read_frame(&mut stream).await.is_ok() {}
                }
            })
        }))?;
        let saved = LoginSettings {
            character_id: stack.config().character_id,
            ..settings(&stack, &stack)
        };
        let mut client = login_screen(root, &saved)?;
        click_login(&mut client)?;
        let page = sign_in_page(&mut client, root)?;
        assert!((stack.config().open_browser)(&page));
        wait_reason(&mut client)?;
        // The client does not try again on its own.
        assert_eq!((count(&stack, TICKET), count(&stack, ADMISSION)), (1, 1));
        assert_eq!(stack.admissions.load(Ordering::SeqCst), 1);

        client.click("Zamknij", |app| {
            control(app, |control| matches!(control, LoginControl::DismissAlert))
        })?;
        click_login(&mut client)?;
        client.shown("the list of Worlds and Channels", |app| {
            named(app, "selection.topology")
        })?;
        let page = sign_in_page(&mut client, root)?;
        assert!((stack.config().open_browser)(&page));
        wait_playing(&mut client)?;
        assert_eq!(stack.admissions.load(Ordering::SeqCst), 2);
        client.app.world_mut().non_send_mut::<HostOwner>().close();
        stack.finish();
        Ok(())
    })
}
