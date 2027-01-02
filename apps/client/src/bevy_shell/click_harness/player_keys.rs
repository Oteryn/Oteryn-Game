//! The player's other inputs: the right button, a click on a world tile and the keyboard.
use super::{Client, TestResult};
use crate::bevy_shell::{
    game_ui::{modal::ModalGuard, parts::list::List, viewport::WorldViewport},
    input::{ChatComposer, belongs_to_window, route_other},
    owner::HostOwner,
    primary_button::TakesEnter,
};
use bevy::{
    ecs::system::RunSystemOnce,
    input::{
        ButtonState,
        keyboard::{Key, KeyboardInput},
    },
    input_focus::{FocusCause, InputFocus},
    prelude::*,
    text::EditableText,
    ui::InteractionDisabled,
    window::PrimaryWindow,
};
use oteryn_client_ui::chat::ComposerMode;
use oteryn_input_actions::{
    ButtonState as PhysicalState, KeyCode as PhysicalKey, Modifiers, NormalizedInputEvent,
};
use oteryn_session::{
    ActorPosition, EntityDetail, EntityKind, EntityRef, StepDirection, WorldSpatialEntity,
};

/// One key of the keyboard: Bevy's code, the USB code of the game's own input, the typed text.
#[derive(Clone, Copy)]
pub(in crate::bevy_shell) struct PlayerKey {
    code: KeyCode,
    physical: u16,
    text: Option<&'static str>,
}

impl PlayerKey {
    pub const ENTER: Self = Self::new(KeyCode::Enter, 40, None);
    pub const KEYPAD_ENTER: Self = Self::new(KeyCode::NumpadEnter, 88, None);
    pub const O: Self = Self::new(KeyCode::KeyO, 18, Some("o"));
    pub const W: Self = Self::new(KeyCode::KeyW, 26, Some("w"));
    pub const SPACE: Self = Self::new(KeyCode::Space, 44, None);
    pub const F2: Self = Self::new(KeyCode::F2, 59, None);
    pub const F5: Self = Self::new(KeyCode::F5, 62, None);
    pub const ESCAPE: Self = Self::new(KeyCode::Escape, 41, None);
    pub const UP: Self = Self::new(KeyCode::ArrowUp, 82, None);
    pub const DOWN: Self = Self::new(KeyCode::ArrowDown, 81, None);
    pub const RIGHT: Self = Self::new(KeyCode::ArrowRight, 79, None);

    fn logical(self) -> Key {
        match (self.code, self.text) {
            (_, Some(text)) => Key::Character(text.into()),
            (KeyCode::Space, None) => Key::Space,
            (KeyCode::F2, None) => Key::F2,
            (KeyCode::F5, None) => Key::F5,
            (KeyCode::Escape, None) => Key::Escape,
            (KeyCode::ArrowUp, None) => Key::ArrowUp,
            (KeyCode::ArrowDown, None) => Key::ArrowDown,
            (KeyCode::ArrowRight, None) => Key::ArrowRight,
            _ => Key::Enter,
        }
    }

    const fn new(code: KeyCode, physical: u16, text: Option<&'static str>) -> Self {
        Self {
            code,
            physical,
            text,
        }
    }
}

/// The visible button that carries the caption, as the player reads it.
pub(in crate::bevy_shell) fn button_captioned(app: &mut App, caption: &str) -> Option<Entity> {
    let world = app.world_mut();
    let texts: Vec<Entity> = world
        .query::<(Entity, &Text, &ComputedNode, &InheritedVisibility)>()
        .iter(world)
        .filter(|(_, text, node, visibility)| {
            text.0 == caption && visibility.get() && node.size().cmpgt(Vec2::ZERO).all()
        })
        .map(|(entity, ..)| entity)
        .collect();
    texts.into_iter().find_map(|text| {
        let mut current = Some(text);
        while let Some(entity) = current {
            if world.get::<bevy::ui_widgets::Button>(entity).is_some() {
                return Some(entity);
            }
            current = world.get::<ChildOf>(entity).map(ChildOf::parent);
        }
        None
    })
}

/// A creature the server shows on the tile.
pub(in crate::bevy_shell) fn creature(id: u8, x: i32, y: i32) -> WorldSpatialEntity {
    WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind: EntityKind::Creature,
        entity: EntityRef {
            identity: [id; 16],
            generation: 3,
        },
        position: ActorPosition { x, y, floor: 7 },
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
    }
}

/// Hands a key event to the same function as `input::route`; the window backend's own key event cannot be
/// built outside of it.
fn route_key(
    In(event): In<NormalizedInputEvent>,
    mut owner: NonSendMut<HostOwner>,
    focus: Res<InputFocus>,
    editors: Query<Option<&ChatComposer>, With<EditableText>>,
    takes_enter: Query<(), TakesEnter>,
    lists: Query<&List>,
    guard: ModalGuard,
) {
    let editor = focus
        .get()
        .and_then(|entity| editors.get(entity).ok())
        .map(|composer| composer.is_some());
    if belongs_to_window(&guard, &event, editor) {
        return;
    }
    let blocked = guard.locks_input();
    route_other(
        &mut owner,
        &focus,
        (&takes_enter, &lists),
        event,
        blocked,
        editor,
    );
}

impl Client {
    /// Presses the left and the right button over the control, `right_first` or left first, and
    /// releases the right one. The left button stays down.
    pub fn hold_left_past_right(
        &mut self,
        what: &str,
        find: impl Fn(&mut App) -> Option<Entity>,
        right_first: bool,
    ) -> TestResult {
        self.reach(what, find)?;
        if right_first {
            self.right_button(ButtonState::Pressed)?;
            self.button(ButtonState::Pressed)?;
        } else {
            self.button(ButtonState::Pressed)?;
            self.right_button(ButtonState::Pressed)?;
        }
        self.right_button(ButtonState::Released)
    }

    /// Releases the left button where the pointer is.
    pub fn release_left(&mut self) -> TestResult {
        self.button(ButtonState::Released)
    }

    fn chat_mode(&self) -> TestResult<ComposerMode> {
        Ok(self.link()?.chat_panel().console.mode)
    }

    /// With the chat off, presses Enter on the control that Tab gave the focus. The chat stays
    /// off; what the control does is for the caller to check.
    pub fn enter_on(
        &mut self,
        what: &str,
        find: impl Fn(&mut App) -> Option<Entity>,
    ) -> TestResult {
        self.link()?.chat_set_mode(ComposerMode::Off);
        self.wait(what, |app| {
            find(app).is_some_and(|entity| app.world().get::<InteractionDisabled>(entity).is_none())
        })?;
        assert_eq!(self.chat_mode()?, ComposerMode::Off, "{what}: before Enter");
        let control = find(&mut self.app).ok_or_else(|| format!("{what} vanished"))?;
        self.app
            .world_mut()
            .resource_mut::<InputFocus>()
            .set(control, FocusCause::Navigated);
        self.player_key(PlayerKey::ENTER)?;
        assert_eq!(
            self.chat_mode()?,
            ComposerMode::Off,
            "{what}: Enter opened the chat as well"
        );
        Ok(())
    }

    /// Enter without a focused control opens the switched-off chat.
    pub fn enter_opens_chat(&mut self) -> TestResult {
        self.app.world_mut().resource_mut::<InputFocus>().clear();
        self.player_key(PlayerKey::ENTER)?;
        assert_eq!(self.chat_mode()?, ComposerMode::On);
        Ok(())
    }

    /// Clicks the control with the right button.
    pub fn player_right_click(
        &mut self,
        what: &str,
        find: impl Fn(&mut App) -> Option<Entity>,
    ) -> TestResult {
        self.reach(what, find)?;
        self.right_button_click()
    }

    /// Clicks the control with the right button at three quarters of its height, for a list
    /// whose rows reach its middle.
    pub fn player_right_click_low(
        &mut self,
        what: &str,
        find: impl Fn(&mut App) -> Option<Entity>,
    ) -> TestResult {
        let (entity, place) = self.shown(what, find)?;
        let low = place.center() + Vec2::new(0., place.height() / 4.);
        self.move_to(low.round())?;
        self.on_top(what, entity)?;
        self.right_button_click()
    }

    /// Clicks a physical pixel of the window with the left button.
    pub fn player_click_at(&mut self, point: Vec2) -> TestResult {
        self.move_to(point.round())?;
        self.button(ButtonState::Pressed)?;
        self.button(ButtonState::Released)
    }

    /// Clicks a physical pixel of the window with the right button.
    pub fn player_right_click_at(&mut self, point: Vec2) -> TestResult {
        self.move_to(point.round())?;
        self.right_button_click()
    }

    /// Clicks the centre of a world tile with the left button.
    pub fn player_tile_click(&mut self, x: i32, y: i32) -> TestResult {
        let point = {
            let world = self.app.world();
            let viewport = *world.resource::<WorldViewport>();
            let owner = world.non_send::<HostOwner>();
            let play = &owner.play.as_ref().ok_or("the session ended")?.view;
            let scene = play.scene().view();
            let (width, height) = scene.viewport_px();
            let tile = oteryn_renderer::TileCoord::new(x, y);
            let local = Vec2::from_array(scene.tile_to_screen(tile))
                + Vec2::splat(scene.tile_px() as f32 / 2.);
            if play.click_tile(f64::from(local.x), f64::from(local.y)) != Some(tile) {
                return Err(format!("{local:?} is not on tile {x},{y}").into());
            }
            viewport.origin.as_vec2() + viewport.scene_offset(UVec2::new(width, height)) + local
        };
        self.player_click_at(point)
    }

    /// Presses and releases a key, for the focused editor and for the game.
    pub fn player_key(&mut self, key: PlayerKey) -> TestResult {
        for (state, physical_state) in [
            (ButtonState::Pressed, PhysicalState::Pressed),
            (ButtonState::Released, PhysicalState::Released),
        ] {
            let event = NormalizedInputEvent::Key {
                code: PhysicalKey::new(key.physical).map_err(|error| format!("{error:?}"))?,
                state: physical_state,
                modifiers: Modifiers::NONE,
                repeat: false,
            };
            let world = self.app.world_mut();
            let window = world
                .query_filtered::<Entity, With<PrimaryWindow>>()
                .single(world)?;
            world
                .run_system_once_with(route_key, event)
                .map_err(|error| format!("{error:?}"))?;
            world.write_message(KeyboardInput {
                key_code: key.code,
                logical_key: key.logical(),
                state,
                text: key
                    .text
                    .filter(|_| state == ButtonState::Pressed)
                    .map(Into::into),
                repeat: false,
                window,
            });
            self.app.update();
        }
        Ok(())
    }
}
