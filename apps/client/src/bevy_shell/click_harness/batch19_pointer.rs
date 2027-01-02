//! The pointer at rest on a tile of the map, and a key that the player holds down.
use super::{Client, TestResult};
use crate::{
    bevy_shell::{
        game_ui::modal::ModalGuard,
        input::{ChatComposer, belongs_to_window, route_keyboard},
        owner::HostOwner,
    },
    play::feature_local_reference_preferences::settings::parse_action_chord,
};
use bevy::{ecs::system::RunSystemOnce, input_focus::InputFocus, prelude::*, text::EditableText};
use oteryn_input_actions::{ButtonState as PhysicalState, NormalizedInputEvent};
use oteryn_renderer::TileCoord;

/// What `input::route` decides for a key event; the window backend's own key event cannot be
/// built outside of it.
fn route_held(
    In(event): In<NormalizedInputEvent>,
    mut owner: NonSendMut<HostOwner>,
    focus: Res<InputFocus>,
    editors: Query<Option<&ChatComposer>, With<EditableText>>,
    guard: ModalGuard,
) {
    let editor = focus
        .get()
        .and_then(|entity| editors.get(entity).ok())
        .map(|composer| composer.is_some());
    if belongs_to_window(&guard, &event, editor) {
        return;
    }
    route_keyboard(&mut owner, event, guard.locks_input(), editor);
}

impl Client {
    /// Moves the pointer to the middle of the tile and returns that window pixel.
    pub fn hover_tile(&mut self, tile: TileCoord) -> TestResult<Vec2> {
        let point = self.tile_pixel(tile)?;
        self.move_to(point)?;
        Ok(point)
    }

    /// One event of a held chord for the game and one frame: the press, a repeat that the system
    /// sends while the key is down, or the release.
    pub fn hold_chord(&mut self, chord: &str, state: PhysicalState, repeat: bool) -> TestResult {
        let (code, modifiers) =
            parse_action_chord(chord).ok_or_else(|| format!("{chord} is no chord"))?;
        let event = NormalizedInputEvent::Key {
            code,
            state,
            modifiers,
            repeat,
        };
        let world = self.app.world_mut();
        world
            .run_system_once_with(route_held, event)
            .map_err(|error| format!("{error:?}"))?;
        self.app.update();
        Ok(())
    }
}
