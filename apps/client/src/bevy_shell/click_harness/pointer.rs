//! Raw pointer input, sent in every form the window backend reports it.
use super::{Client, TestResult};
use bevy::{
    input::{ButtonState, mouse::MouseButtonInput},
    prelude::*,
    window::{CursorMoved, PrimaryWindow, WindowEvent},
    winit::RawWinitWindowEvent,
};

impl Client {
    fn window(&mut self) -> TestResult<Entity> {
        let world = self.app.world_mut();
        Ok(world
            .query_filtered::<Entity, With<PrimaryWindow>>()
            .single(world)?)
    }

    /// One pointer move as the window backend reports it, then one frame.
    pub(super) fn move_to(&mut self, point: Vec2) -> TestResult {
        let window = self.window()?;
        let world = self.app.world_mut();
        let scale = {
            let mut window = world.get_mut::<Window>(window).ok_or("window")?;
            window.set_physical_cursor_position(Some(point.as_dvec2()));
            window.scale_factor()
        };
        let moved = CursorMoved {
            window,
            position: point / scale,
            delta: Some((point - self.cursor) / scale),
        };
        world.write_message(WindowEvent::from(moved.clone()));
        world.write_message(moved);
        world.write_message(RawWinitWindowEvent {
            window_id: winit::window::WindowId::dummy(),
            event: winit::event::WindowEvent::CursorMoved {
                device_id: winit::event::DeviceId::dummy(),
                position: winit::dpi::PhysicalPosition::new(f64::from(point.x), f64::from(point.y)),
            },
        });
        self.cursor = point;
        self.app.update();
        Ok(())
    }

    /// One left button change as the window backend reports it, then one frame.
    pub(super) fn button(&mut self, state: ButtonState) -> TestResult {
        let window = self.window()?;
        let input = MouseButtonInput {
            button: MouseButton::Left,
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
                button: winit::event::MouseButton::Left,
            },
        });
        self.app.update();
        Ok(())
    }
}
