//! Playback consumes the retained presentation queues and accepted settings.
pub mod driver;
mod title;
pub mod worker;

use super::owner::HostOwner;
use crate::play::{AudioOutput, AudioSettings, SoundCue, UiSound};
use bevy::{prelude::*, window::PrimaryWindow};
use driver::{Output, Player};

impl Output for AudioOutput {
    fn update(&mut self, settings: AudioSettings, cues: Vec<SoundCue>, ui: Vec<UiSound>) {
        AudioOutput::update(self, settings, cues);
        self.play_ui(settings, ui);
    }
    fn stop(&mut self) {
        AudioOutput::stop(self);
    }
    fn status(&self) -> Option<&str> {
        AudioOutput::status(self)
    }
}

/// Frame-side playback controls.
#[derive(Default)]
pub struct Playback {
    pub player: Player<worker::WorkerOutput>,
    title: title::Title,
}
impl Playback {
    pub fn status(&self) -> Option<&str> {
        self.player.status().or_else(|| self.title.status())
    }
    /// Whether the music of the entry screen has its worker.
    #[cfg(all(any(test, feature = "test-support"), target_os = "linux"))]
    pub fn title_music(&self) -> bool {
        self.title.working()
    }
}
pub fn install(app: &mut App) {
    app.insert_non_send(Playback::default())
        .add_systems(Update, poll)
        .add_observer(click);
}
type Clicked = (
    Has<super::game_ui::hud_panes::TitleButton>,
    Has<super::primary_button::AnyMouseButton>,
);
/// The click of a pressed button; an item slot and an action button have sounds of their own.
pub fn click(
    event: On<bevy::ui_widgets::Activate>,
    buttons: Query<Clicked, With<bevy::ui_widgets::Button>>,
    mut owner: NonSendMut<HostOwner>,
) {
    if let Ok((title_bar, slot)) = buttons.get(event.entity)
        && !slot
        && let Some(play) = &mut owner.play
    {
        play.view.hear_click(title_bar);
    }
}
fn poll(
    mut owner: NonSendMut<HostOwner>,
    mut audio: NonSendMut<Playback>,
    windows: Query<&Window, With<PrimaryWindow>>,
) {
    let generation = owner.generation();
    let focused = windows.single().is_ok_and(|window| window.focused);
    let prefs = &owner.settings.preferences;
    audio.title.poll(owner.phase, focused, prefs);
    audio.player.poll(
        owner.play.as_mut().map(|play| (generation, &mut play.view)),
        focused,
        worker::WorkerOutput::open,
    );
}
