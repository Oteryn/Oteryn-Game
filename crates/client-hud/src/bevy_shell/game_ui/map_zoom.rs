//! Ctrl+= and Ctrl+- change the size of the game map (`bindKeys` in `gameinterface.lua` of
//! OTClient). One press shows two rows of tiles less or more, as `UIMap::zoomIn` and `zoomOut`.
use super::modal::ModalGuard;
use crate::{
    bevy_shell::owner::HostOwner,
    scene::{SCENE_ROWS, SCENE_TILE_PX},
};
use bevy::{
    input::{ButtonState, keyboard::KeyboardInput},
    prelude::*,
};

/// The bounds of `Game Window Scale (%)`.
const PERCENT: (f32, f32) = (80., 180.);

pub fn install(app: &mut App) {
    app.add_message::<KeyboardInput>().add_systems(Update, keys);
}

fn keys(
    mut events: MessageReader<KeyboardInput>,
    held: Option<Res<ButtonInput<KeyCode>>>,
    guard: ModalGuard,
    mut owner: NonSendMut<HostOwner>,
) {
    let ctrl = held.is_some_and(|keys| {
        keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight])
            && !keys.any_pressed([
                KeyCode::AltLeft,
                KeyCode::AltRight,
                KeyCode::ShiftLeft,
                KeyCode::ShiftRight,
            ])
    });
    for event in events.read() {
        let closer = match event.key_code {
            KeyCode::Equal => true,
            KeyCode::Minus => false,
            _ => continue,
        };
        if event.state != ButtonState::Pressed
            || !ctrl
            || owner.modal_active()
            || !guard.allows_focus(None)
        {
            continue;
        }
        let Some(play) = &owner.play else {
            continue;
        };
        let tile = play.view.scene().view().tile_px();
        let mut prefs = owner.settings.preferences.clone();
        let graphics = &mut prefs.graphics;
        let shown = f32::from(prefs.ui_scale);
        let shown = if graphics.fullscreen {
            shown.min(100.)
        } else if graphics.integer_scaling || graphics.even_scaling {
            shown
        } else {
            // A map that already fills its place does not grow with the percentage.
            shown.min((tile * 100).div_ceil(SCENE_TILE_PX) as f32)
        };
        if graphics.fit_viewport {
            if closer {
                continue;
            }
            graphics.fit_viewport = false;
        }
        prefs.ui_scale = stepped(shown, closer);
        owner.settings.apply(prefs);
    }
}

fn stepped(percent: f32, closer: bool) -> u16 {
    let whole = SCENE_ROWS as f32 * 100.;
    let rows = whole / percent.max(1.) + if closer { -2. } else { 2. };
    (whole / rows.max(1.)).round().clamp(PERCENT.0, PERCENT.1) as u16
}
