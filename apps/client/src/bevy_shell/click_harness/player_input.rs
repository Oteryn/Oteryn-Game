//! The player's other inputs: the right button, a click on a world tile and the keyboard.
use super::{Client, TestResult};
use crate::bevy_shell::{
    game_ui::{modal::ModalGuard, viewport::WorldViewport},
    input::{ChatComposer, route_keyboard},
    owner::HostOwner,
};
use bevy::{
    ecs::system::RunSystemOnce,
    input::{
        ButtonState,
        keyboard::{Key, KeyboardInput},
        mouse::MouseButtonInput,
    },
    input_focus::InputFocus,
    prelude::*,
    text::EditableText,
    window::{PrimaryWindow, WindowEvent},
    winit::RawWinitWindowEvent,
};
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
    pub const F5: Self = Self::new(KeyCode::F5, 62, None);

    fn logical(self) -> Key {
        match (self.code, self.text) {
            (_, Some(text)) => Key::Character(text.into()),
            (KeyCode::F5, None) => Key::F5,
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

/// What `input::route` decides for a key event; the window backend's own key event cannot be
/// built outside of it.
fn route_key(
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
    route_keyboard(&mut owner, event, !guard.allows_focus(None), editor);
}

impl Client {
    /// Clicks the control with the right button.
    pub fn player_right_click(
        &mut self,
        what: &str,
        find: impl Fn(&mut App) -> Option<Entity>,
    ) -> TestResult {
        self.reach(what, find)?;
        for state in [ButtonState::Pressed, ButtonState::Released] {
            let world = self.app.world_mut();
            let window = world
                .query_filtered::<Entity, With<PrimaryWindow>>()
                .single(world)?;
            let input = MouseButtonInput {
                button: MouseButton::Right,
                state,
                window,
            };
            world.write_message(WindowEvent::from(input));
            world.write_message(input);
            world.write_message(RawWinitWindowEvent {
                window_id: winit::window::WindowId::dummy(),
                event: winit::event::WindowEvent::MouseInput {
                    device_id: winit::event::DeviceId::dummy(),
                    state: if state == ButtonState::Pressed {
                        winit::event::ElementState::Pressed
                    } else {
                        winit::event::ElementState::Released
                    },
                    button: winit::event::MouseButton::Right,
                },
            });
            self.app.update();
        }
        Ok(())
    }

    /// Clicks a physical pixel of the window with the left button.
    pub fn player_click_at(&mut self, point: Vec2) -> TestResult {
        self.move_to(point.round())?;
        self.button(ButtonState::Pressed)?;
        self.button(ButtonState::Released)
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
//! Typed keys, menu choices, clicks on world tiles and window resizes, on top of the pointer.
use super::{Client, DEADLINE, TestResult};
use crate::bevy_shell::{
    game_ui::{GameRegions, viewport::WorldViewport},
    gameplay_dialogs::popup::PopupEntry,
    owner::HostOwner,
};
use crate::play::PlayView;
use bevy::{
    input::{
        ButtonState,
        keyboard::{Key, KeyboardInput},
        mouse::MouseButtonInput,
    },
    prelude::*,
    window::{PrimaryWindow, WindowEvent, WindowResized},
    winit::RawWinitWindowEvent,
};
use oteryn_renderer::TileCoord;
use oteryn_session::{
    ActorPosition, EntityDetail, EntityDisplayName, EntityKind, EntityRef, StepDirection,
    WorldSpatialEntity,
};
use std::time::Instant;

/// A creature, player or NPC in full health on the tile of the player's floor.
pub(in crate::bevy_shell) fn actor(
    kind: EntityKind,
    entity: EntityRef,
    name: &str,
    [x, y]: [i32; 2],
) -> WorldSpatialEntity {
    WorldSpatialEntity {
        motion: None,
        display_name: EntityDisplayName::new(name).ok(),
        entity,
        kind,
        position: ActorPosition { x, y, floor: 7 },
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
    }
}

/// The player stands at (100, 100) and sees the actors.
pub(in crate::bevy_shell) fn show_actors(
    owner: &mut HostOwner,
    actors: Vec<WorldSpatialEntity>,
) -> TestResult {
    let mut view = PlayView::new(TileCoord::new(100, 100), 7, &[])?.with_entities(actors)?;
    view.use_shared_frontend();
    owner.play.as_mut().ok_or("play")?.view = view;
    Ok(())
}

impl Client {
    fn primary_window(&mut self) -> TestResult<Entity> {
        let world = self.app.world_mut();
        Ok(world
            .query_filtered::<Entity, With<PrimaryWindow>>()
            .single(world)?)
    }

    /// One key change for the focused widget, then one frame.
    pub fn key(&mut self, key_code: KeyCode, logical_key: Key, state: ButtonState) -> TestResult {
        let text = match &logical_key {
            Key::Character(text) if state == ButtonState::Pressed => Some(text.clone()),
            _ => None,
        };
        let input = KeyboardInput {
            key_code,
            logical_key,
            state,
            text,
            repeat: false,
            window: self.primary_window()?,
        };
        let world = self.app.world_mut();
        world.write_message(WindowEvent::from(input.clone()));
        world.write_message(input);
        self.app.update();
        Ok(())
    }

    /// Presses and releases one character key per letter.
    pub fn type_text(&mut self, letters: &[(KeyCode, &str)]) -> TestResult {
        for (code, letter) in letters {
            for state in [ButtonState::Pressed, ButtonState::Released] {
                self.key(*code, Key::Character((*letter).into()), state)?;
            }
        }
        Ok(())
    }

    /// Presses or releases the left button where the pointer is.
    pub fn hold(&mut self, state: ButtonState) -> TestResult {
        self.button(state)
    }

    /// Clicks the entry of the open popup menu that carries the caption.
    pub fn choose(&mut self, caption: &str) -> TestResult {
        self.click(caption, |app| {
            let world = app.world_mut();
            world
                .query_filtered::<(Entity, &Children), With<PopupEntry>>()
                .iter(world)
                .find(|(_, children)| {
                    children.iter().any(|child| {
                        world
                            .get::<Text>(child)
                            .is_some_and(|text| text.0 == caption)
                    })
                })
                .map(|(entity, _)| entity)
        })
    }

    /// The window pixel at the middle of the tile, once the map stands still.
    pub fn tile_pixel(&mut self, tile: TileCoord) -> TestResult<Vec2> {
        let end = Instant::now() + DEADLINE;
        let mut previous = None;
        loop {
            self.app.update();
            if let Some(point) = self.tile_now(tile)?
                && previous.replace(point) == Some(point)
            {
                return Ok(point);
            }
            if Instant::now() >= end {
                return Err(format!("{}: {tile:?} is not on the map", self.size).into());
            }
            std::thread::yield_now();
        }
    }

    fn tile_now(&self, tile: TileCoord) -> TestResult<Option<Vec2>> {
        let world = self.app.world();
        let viewport = *world.resource::<WorldViewport>();
        let owner = world.non_send::<HostOwner>();
        let view = &owner.play.as_ref().ok_or("the session ended")?.view;
        let scene = view.scene().view();
        let (width, height) = scene.viewport_px();
        let size = UVec2::new(width, height);
        let local =
            Vec2::from_array(scene.tile_to_screen(tile)) + Vec2::splat(scene.tile_px() as f32 / 2.);
        let point = (viewport.origin.as_vec2() + viewport.scene_offset(size) + local).round();
        Ok(viewport
            .scene_point(point, size)
            .and_then(|local| view.click_tile(f64::from(local.x), f64::from(local.y)))
            .filter(|found| *found == tile)
            .map(|_| point))
    }

    /// Moves the pointer to the pixel, where nothing may cover the map.
    fn reach_world(&mut self, point: Vec2) -> TestResult {
        self.move_to(point)?;
        let region = self.app.world().resource::<GameRegions>().world;
        self.on_top("the map", region)
    }

    /// Left-clicks the pixel of the map.
    pub fn click_world(&mut self, point: Vec2) -> TestResult {
        self.reach_world(point)?;
        self.button(ButtonState::Pressed)?;
        self.button(ButtonState::Released)
    }

    /// Right-clicks the tile.
    pub fn right_click_tile(&mut self, tile: TileCoord) -> TestResult {
        let point = self.tile_pixel(tile)?;
        self.reach_world(point)?;
        let window = self.primary_window()?;
        for state in [ButtonState::Pressed, ButtonState::Released] {
            let input = MouseButtonInput {
                button: MouseButton::Right,
                state,
                window,
            };
            let world = self.app.world_mut();
            world.write_message(WindowEvent::from(input));
            world.write_message(input);
            world.write_message(RawWinitWindowEvent {
                window_id: winit::window::WindowId::dummy(),
                event: winit::event::WindowEvent::MouseInput {
                    device_id: winit::event::DeviceId::dummy(),
                    state: if state == ButtonState::Pressed {
                        winit::event::ElementState::Pressed
                    } else {
                        winit::event::ElementState::Released
                    },
                    button: winit::event::MouseButton::Right,
                },
            });
            self.app.update();
        }
        Ok(())
    }

    /// The player drags the window to another size; waits until the game is laid out in it.
    pub fn resize(&mut self, [width, height]: [u32; 2]) -> TestResult {
        let window = self.primary_window()?;
        let world = self.app.world_mut();
        let resized = {
            let mut node = world.get_mut::<Window>(window).ok_or("window")?;
            node.resolution.set_physical_resolution(width, height);
            WindowResized {
                window,
                width: node.width(),
                height: node.height(),
            }
        };
        world.write_message(WindowEvent::from(resized.clone()));
        world.write_message(resized);
        world.write_message(RawWinitWindowEvent {
            window_id: winit::window::WindowId::dummy(),
            event: winit::event::WindowEvent::Resized(winit::dpi::PhysicalSize::new(width, height)),
        });
        let size = UVec2::new(width, height);
        self.size = size;
        self.wait("the game laid out at the new size", |app| {
            let world = app.world_mut();
            world
                .query::<&Camera>()
                .iter(world)
                .any(|camera| camera.physical_target_size() == Some(size))
        })
    }
}
