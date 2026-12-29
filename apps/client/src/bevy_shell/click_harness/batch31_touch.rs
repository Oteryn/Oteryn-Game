//! A finger on the screen and the pointer at rest over any pixel of the window.
use super::{Client, TestResult};
use bevy::{
    input::touch::{TouchInput, TouchPhase},
    prelude::*,
    window::{PrimaryWindow, WindowEvent},
    winit::RawWinitWindowEvent,
};

impl Client {
    /// Moves the mouse pointer to the physical pixel and leaves it there.
    pub fn point_at(&mut self, point: Vec2) -> TestResult {
        self.move_to(point.round())
    }

    /// One change of a finger as the window backend reports it, then one frame.
    pub fn finger(&mut self, id: u64, phase: TouchPhase, point: Vec2) -> TestResult {
        let world = self.app.world_mut();
        let (window, scale) = world
            .query_filtered::<(Entity, &Window), With<PrimaryWindow>>()
            .single(world)
            .map(|(entity, window)| (entity, window.scale_factor()))?;
        let touch = TouchInput {
            phase,
            position: point / scale,
            window,
            force: None,
            id,
        };
        world.write_message(WindowEvent::from(touch));
        world.write_message(touch);
        world.write_message(RawWinitWindowEvent {
            window_id: winit::window::WindowId::dummy(),
            event: winit::event::WindowEvent::Touch(winit::event::Touch {
                id,
                phase: match phase {
                    TouchPhase::Started => winit::event::TouchPhase::Started,
                    TouchPhase::Moved => winit::event::TouchPhase::Moved,
                    TouchPhase::Ended => winit::event::TouchPhase::Ended,
                    TouchPhase::Canceled => winit::event::TouchPhase::Cancelled,
                },
                device_id: winit::event::DeviceId::dummy(),
                location: winit::dpi::PhysicalPosition::new(f64::from(point.x), f64::from(point.y)),
                force: None,
            }),
        });
        self.app.update();
        Ok(())
    }

    /// Taps the physical pixel with a finger of its own.
    pub fn tap(&mut self, id: u64, point: Vec2) -> TestResult {
        self.finger(id, TouchPhase::Started, point.round())?;
        self.finger(id, TouchPhase::Ended, point.round())
    }
}
