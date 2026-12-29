//! Play in the launcher starts the client with `--start-login`. The first sign-in fails and the
//! player tries again from the same small window.
use super::*;
use crate::bevy_shell::{
    LauncherLogin,
    login::{LoginDialog, setup},
    start_launcher_login,
};
use bevy::ecs::system::RunSystemOnce as _;

const RETRY: &str = "Ponów logowanie";
const REASON: &str = "Browser sign-in failed or expired.";

/// Gives the window the content that it has after `--start-login`, and starts the sign-in.
fn start_from_the_launcher(client: &mut Client) -> TestResult {
    let world = client.app.world_mut();
    let dialog = world
        .query_filtered::<Entity, With<LoginDialog>>()
        .single(world)?;
    world.entity_mut(dialog).despawn();
    world.insert_resource(LauncherLogin);
    world
        .run_system_once(setup)
        .map_err(|error| format!("{error:?}"))?
        .map_err(|error| format!("{error:?}"))?;
    // The new fields take the saved settings.
    world.non_send_mut::<HostOwner>().request_login();
    world
        .run_system_once(start_launcher_login)
        .map_err(|error| format!("{error:?}"))?;
    client.app.update();
    Ok(())
}

#[test]
fn a_failed_start_from_the_launcher_shows_the_reason_and_signs_in_again() -> TestResult {
    with_player_system(
        |root, client| {
            client.env("XDG_CONFIG_HOME", root);
            Ok(())
        },
        |root| {
            let stack = Stack::start_training()?;
            let mut client = login_screen(root, &settings(&stack, &stack))?;
            start_from_the_launcher(&mut client)?;
            let refused = sign_in_page(&mut client, root)?;
            assert!(
                button_captioned(&mut client.app, RETRY).is_none(),
                "a second sign-in was offered while the first one ran"
            );
            refuse_sign_in(&refused)?;
            client.wait("the reason of the failure", |app| {
                let world = app.world_mut();
                world
                    .query::<(&Text, &InheritedVisibility, &ComputedNode)>()
                    .iter(world)
                    .any(|(text, visible, node)| {
                        text.0.contains(REASON) && visible.get() && node.size().y > 0.
                    })
            })?;

            client.click(RETRY, |app| button_captioned(app, RETRY))?;
            let page = sign_in_page(&mut client, root)?;
            assert_ne!(page, refused);
            assert!((stack.config().open_browser)(&page));
            wait_playing(&mut client)?;
            assert_eq!(count(&stack, "POST /oauth/token "), 1);
            assert_eq!((count(&stack, TICKET), count(&stack, ADMISSION)), (1, 1));
            assert_eq!(stack.admissions.load(Ordering::SeqCst), 1);
            client.app.world_mut().non_send_mut::<HostOwner>().close();
            stack.finish();
            Ok(())
        },
    )
}
