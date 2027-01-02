//! The picture and the music of the entry screen, up to the admission and after the game.
use super::*;
use crate::bevy_shell::{audio::Playback, click_harness::options_page::named};

fn music(app: &App) -> bool {
    app.world().non_send::<Playback>().title_music()
}

fn picture(app: &mut App) -> bool {
    named(app, "login.frame").is_some_and(|frame| {
        let world = app.world();
        world
            .get::<InheritedVisibility>(frame)
            .is_some_and(|visibility| visibility.get())
            && world
                .get::<ComputedNode>(frame)
                .is_some_and(|node| node.size().cmpgt(Vec2::ZERO).all())
    })
}

/// `client_background/background.lua` hides the background at the start of the game and shows it
/// again at the end; the music of the entry screen goes with it.
#[test]
fn the_entry_picture_and_music_end_when_the_player_enters_the_world() -> TestResult {
    with_recorded_browser(|root| {
        let stack = Stack::start_training()?;
        let saved = settings(&stack, &stack);
        let mut client = login_screen(root, &saved)?;
        client.wait("the picture and the music", |app| {
            picture(app) && music(app)
        })?;

        click_login(&mut client)?;
        let page = sign_in_page(&mut client, root)?;
        assert!((stack.config().open_browser)(&page));
        wait_playing(&mut client)?;
        client.wait("the world without the picture and the music", |app| {
            !picture(app) && !music(app)
        })?;

        show_login(&mut client, root, &saved)?;
        client.wait("the picture and the music after the game", |app| {
            picture(app) && music(app)
        })?;
        client.app.world_mut().non_send_mut::<HostOwner>().close();
        stack.finish();
        Ok(())
    })
}
