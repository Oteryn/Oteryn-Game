//! Typed keys, menu choices, clicks on world tiles and window resizes, on top of the pointer.
use super::{Client, DEADLINE, TestResult};
use crate::bevy_shell::{
    game_ui::{GameRegions, viewport::WorldViewport},
    gameplay_dialogs::popup::PopupEntry,
    local_art::skin::Dress,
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

    /// The rows of the open popup menu in order: "-" for a separator, a checked entry with
    /// " [x]" and a disabled one with " (off)" after its caption.
    pub fn menu_rows(&mut self) -> Vec<String> {
        let world = self.app.world_mut();
        let Some(root) = world
            .query_filtered::<&ChildOf, With<PopupEntry>>()
            .iter(world)
            .next()
            .map(ChildOf::parent)
        else {
            return Vec::new();
        };
        let rows = world.get::<Children>(root);
        rows.into_iter()
            .flatten()
            // The pieces of the menu's own frame are children too, but no rows.
            .filter(|row| {
                world.get::<PopupEntry>(**row).is_some() || world.get::<Dress>(**row).is_some()
            })
            .map(|row| {
                if world.get::<PopupEntry>(*row).is_none() {
                    return "-".to_owned();
                }
                let caption = world
                    .get::<Children>(*row)
                    .into_iter()
                    .flatten()
                    .find_map(|child| world.get::<Text>(*child))
                    .map_or("", |text| text.0.as_str());
                let checked = world.get::<bevy::ui::Checked>(*row).is_some();
                let disabled = world.get::<bevy::ui::InteractionDisabled>(*row).is_some();
                format!(
                    "{caption}{}{}",
                    if checked { " [x]" } else { "" },
                    if disabled { " (off)" } else { "" }
                )
            })
            .collect()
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

    /// Drags the control and releases it over the tile, where nothing may cover the map.
    pub fn drag_to_tile(
        &mut self,
        (what, find): (&str, impl Fn(&mut App) -> Option<Entity>),
        tile: TileCoord,
    ) -> TestResult {
        let to = self.tile_pixel(tile)?;
        let from = self.reach(what, find)?;
        self.button(ButtonState::Pressed)?;
        for step in 1..=3_u8 {
            self.move_to(from.lerp(to, f32::from(step) / 4.).round())?;
        }
        self.reach_world(to)?;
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
