//! A pressed button clicks, as in the original client; an item slot does not.
use super::*;
use crate::bevy_shell::{
    game_ui::hud_panes::{TitleButton, Widget},
    owner::{ActivePlay, HostOwner},
    primary_button::AnyMouseButton,
};
use bevy::{
    prelude::*,
    ui_widgets::{Activate, Button},
};

#[test]
fn a_pressed_button_clicks_and_an_item_slot_stays_silent() -> TestResult {
    let (link, _commands, _outbox) = play_channel();
    let mut owner = HostOwner::new(None)?;
    owner.play = Some(ActivePlay {
        view: PlayView::new(oteryn_renderer::TileCoord::new(0, 0), 0, &[])?,
        link,
    });
    let mut app = App::new();
    app.insert_non_send(owner)
        .add_observer(crate::bevy_shell::audio::click);
    let world = app.world_mut();
    let plain = world.spawn(Button).id();
    let title = world
        .spawn((Button, TitleButton::Close(Widget::Skills)))
        .id();
    let slot = world.spawn((Button, AnyMouseButton)).id();
    for entity in [plain, title, slot] {
        world.trigger(Activate { entity });
    }
    let mut owner = world.non_send_mut::<HostOwner>();
    let heard = owner.play.as_mut().ok_or("play")?.view.take_ui_sounds();
    assert_eq!(heard, [UiSound::Interaction, UiSound::Window]);
    assert_eq!(heard[1].recording(), 2785);
    Ok(())
}
