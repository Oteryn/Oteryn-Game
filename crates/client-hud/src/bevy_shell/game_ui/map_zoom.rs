//! Ctrl+= and Ctrl+- (`bindKeys` in `gameinterface.lua` of OTClient) and Ctrl with the wheel over
//! the map zoom it. One step shows two rows of tiles less or more in the same place, as
//! `UIMap::zoomIn` and `zoomOut`. Beyond the tiles that the server keeps current there is fog.
use super::{GameRegions, modal::ModalGuard};
use crate::{
    bevy_shell::{input::hits::WorldPointerHits, owner::HostOwner},
    scene::SceneSize,
};
use bevy::{
    input::{ButtonState, keyboard::KeyboardInput},
    picking::{events::PointerScroll, pointer::PointerId},
    prelude::*,
};

/// The bounds of `Game Map Zoom (%)`.
const PERCENT: (f32, f32) = (40., 180.);

pub fn install(app: &mut App) {
    app.add_message::<KeyboardInput>()
        .add_systems(Startup, listen.after(super::setup))
        .add_systems(Update, keys);
}

fn listen(mut commands: Commands, regions: Option<Res<GameRegions>>) {
    if let Some(regions) = regions {
        commands.entity(regions.world).observe(wheel);
    }
}

/// Ctrl and neither Alt nor Shift.
fn control(held: Option<&ButtonInput<KeyCode>>) -> bool {
    held.is_some_and(|keys| {
        keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight])
            && !keys.any_pressed([
                KeyCode::AltLeft,
                KeyCode::AltRight,
                KeyCode::ShiftLeft,
                KeyCode::ShiftRight,
            ])
    })
}

fn wheel(
    mut event: On<PointerScroll>,
    held: Option<Res<ButtonInput<KeyCode>>>,
    guard: ModalGuard,
    hits: WorldPointerHits,
    mut owner: NonSendMut<HostOwner>,
) {
    if event.y == 0.
        || !control(held.as_deref())
        || owner.modal_active()
        || !guard.allows(event.entity)
        || !hits.over_world(PointerId::Mouse, event.entity)
    {
        return;
    }
    event.propagate(false);
    step(&mut owner, event.y > 0.);
}

fn keys(
    mut events: MessageReader<KeyboardInput>,
    held: Option<Res<ButtonInput<KeyCode>>>,
    guard: ModalGuard,
    mut owner: NonSendMut<HostOwner>,
) {
    let control = control(held.as_deref());
    for event in events.read() {
        let closer = match event.key_code {
            KeyCode::Equal => true,
            KeyCode::Minus => false,
            _ => continue,
        };
        if event.state == ButtonState::Pressed
            && control
            && !owner.modal_active()
            && guard.allows_focus(None)
        {
            step(&mut owner, closer);
        }
    }
}

/// One step of the zoom, saved as the value of the options.
fn step(owner: &mut HostOwner, closer: bool) {
    if owner.play.is_none() {
        return;
    }
    let prefs = &owner.settings.preferences;
    let next = stepped(prefs.ui_scale, closer);
    // A map that fills its place only shows more or fewer tiles, and there are no more than the
    // most. Another one still has larger tiles.
    let bounded = !closer || prefs.graphics.fit_viewport;
    if next == prefs.ui_scale || bounded && SceneSize::at(next) == SceneSize::at(prefs.ui_scale) {
        return;
    }
    let mut prefs = prefs.clone();
    prefs.ui_scale = next;
    owner.settings.apply(prefs);
}

/// The percentage with two rows less or more than at `percent`.
fn stepped(percent: u16, closer: bool) -> u16 {
    let rows = SceneSize::at(percent).rows as f32 + if closer { -2. } else { 2. };
    (SceneSize::LIVE.rows as f32 * 100. / rows.max(1.))
        .round()
        .clamp(PERCENT.0, PERCENT.1) as u16
}
