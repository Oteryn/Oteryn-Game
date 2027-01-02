//! Ctrl+= and Ctrl+- (`bindKeys` in `gameinterface.lua` of OTClient) and Ctrl with the wheel over
//! the map zoom it. One step shows two rows of tiles less or more in the same place, as
//! `UIMap::zoomIn` and `zoomOut`.
use super::{GameRegions, modal::ModalGuard};
use crate::{
    bevy_shell::{input::hits::WorldPointerHits, owner::HostOwner},
    scene::{SCENE_TILE_PX, SceneSize},
};
use bevy::{
    input::{ButtonState, keyboard::KeyboardInput},
    picking::{events::PointerScroll, pointer::PointerId},
    prelude::*,
};

/// The bounds of `Game Map Zoom (%)`.
const PERCENT: (f32, f32) = (80., 180.);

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
    let Some(play) = &owner.play else {
        return;
    };
    let tile = play.view.scene().view().tile_px();
    let prefs = &owner.settings.preferences;
    let graphics = &prefs.graphics;
    let percent = f32::from(prefs.ui_scale);
    let next = if graphics.fit_viewport {
        // The map fills its place, so there are only more or fewer tiles to show.
        let next = stepped(percent.max(100.), closer);
        if SceneSize::at(next) == SceneSize::at(prefs.ui_scale) {
            return;
        }
        next
    } else if closer || SceneSize::at(prefs.ui_scale) != SceneSize::MAX {
        stepped(percent, closer)
    } else {
        // All the tiles are shown, and only the picture can become smaller still.
        let shown = if graphics.fullscreen {
            percent.min(100.)
        } else if graphics.integer_scaling || graphics.even_scaling {
            percent
        } else {
            // A map that already fills its place does not grow with the percentage.
            percent.min((tile * 100).div_ceil(SCENE_TILE_PX) as f32)
        };
        stepped(shown, closer)
    };
    if next == prefs.ui_scale {
        return;
    }
    let mut prefs = prefs.clone();
    prefs.ui_scale = next;
    owner.settings.apply(prefs);
}

/// The percentage with two rows less or more than at `percent`.
fn stepped(percent: f32, closer: bool) -> u16 {
    let whole = SceneSize::MAX.rows as f32 * 100.;
    let rows = if percent < 100. {
        whole / percent.max(1.)
    } else {
        SceneSize::at(percent as u16).rows as f32
    } + if closer { -2. } else { 2. };
    (whole / rows.max(1.)).round().clamp(PERCENT.0, PERCENT.1) as u16
}
