//! The right mouse button over the game world, aimed at a map tile.
use super::{Client, HostOwner, TestResult};
use crate::bevy_shell::game_ui::viewport::WorldViewport;
use bevy::{
    input::{ButtonState, mouse::MouseButtonInput},
    prelude::*,
    window::{PrimaryWindow, WindowEvent},
    winit::RawWinitWindowEvent,
};
use oteryn_renderer::TileCoord;
use winit::keyboard::ModifiersState;

impl Client {
    /// Right clicks the centre of a tile in view while the modifiers are held.
    pub fn right_click_tile_held(&mut self, tile: TileCoord, held: ModifiersState) -> TestResult {
        let point = self.tile_centre(tile)?;
        self.hold_modifiers(held);
        self.move_to(point)?;
        self.right_button_click()?;
        self.hold_modifiers(ModifiersState::empty());
        self.app.update();
        Ok(())
    }

    /// The physical pixel in the middle of the tile; an error when the client does not map it back.
    fn tile_centre(&self, tile: TileCoord) -> TestResult<Vec2> {
        let world = self.app.world();
        let viewport = *world.resource::<WorldViewport>();
        let owner = world.non_send::<HostOwner>();
        let play = &owner.play.as_ref().ok_or("the session ended")?.view;
        let scene = play.scene().view();
        let (width, height) = scene.viewport_px();
        let local =
            Vec2::from_array(scene.tile_to_screen(tile)) + Vec2::splat(scene.tile_px() as f32 / 2.);
        if play.click_tile(f64::from(local.x), f64::from(local.y)) != Some(tile) {
            return Err(format!("{}: {local} is not on {tile:?}", self.size).into());
        }
        let offset = viewport.scene_offset(UVec2::new(width, height));
        Ok((viewport.origin.as_vec2() + offset + local).round())
    }

    /// The operating system reports held modifiers on their own, before the click.
    fn hold_modifiers(&mut self, held: ModifiersState) {
        self.app.world_mut().write_message(RawWinitWindowEvent {
            window_id: winit::window::WindowId::dummy(),
            event: winit::event::WindowEvent::ModifiersChanged(held.into()),
        });
    }

    /// Presses and releases the right button where the pointer is.
    pub(super) fn right_button_click(&mut self) -> TestResult {
        self.right_button(ButtonState::Pressed)?;
        self.right_button(ButtonState::Released)
    }

    /// One right button change as the window backend reports it, then one frame.
    pub(super) fn right_button(&mut self, state: ButtonState) -> TestResult {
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
        Ok(())
    }
}
