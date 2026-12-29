//! The mouse wheel over a scrolled list.
use super::{Client, TestResult};
use bevy::{
    input::{
        mouse::{MouseScrollUnit, MouseWheel},
        touch::TouchPhase,
    },
    prelude::*,
    ui_widgets::ScrollArea,
    window::{PrimaryWindow, WindowEvent},
    winit::RawWinitWindowEvent,
};

impl Client {
    /// One wheel notch over the middle of the node; a negative notch shows what is further down.
    pub fn wheel_over(
        &mut self,
        what: &str,
        find: impl Fn(&mut App) -> Option<Entity>,
        notch: f32,
    ) -> TestResult {
        let (_, place) = self.shown(what, find)?;
        self.move_to(place.center().round())?;
        let world = self.app.world_mut();
        let window = world
            .query_filtered::<Entity, With<PrimaryWindow>>()
            .single(world)?;
        let input = MouseWheel {
            unit: MouseScrollUnit::Line,
            x: 0.,
            y: notch,
            window,
            phase: TouchPhase::Moved,
        };
        world.write_message(WindowEvent::from(input));
        world.write_message(input);
        world.write_message(RawWinitWindowEvent {
            window_id: winit::window::WindowId::dummy(),
            event: winit::event::WindowEvent::MouseWheel {
                device_id: winit::event::DeviceId::dummy(),
                delta: winit::event::MouseScrollDelta::LineDelta(0., notch),
                phase: winit::event::TouchPhase::Moved,
            },
        });
        self.app.update();
        Ok(())
    }

    /// Clicks the control after the wheel over its scrolled page has brought it into view.
    pub fn click_scrolled(
        &mut self,
        what: &str,
        find: impl Fn(&mut App) -> Option<Entity>,
    ) -> TestResult {
        self.wait(what, |app| find(app).is_some())?;
        for _ in 0..40 {
            for _ in 0..3 {
                self.app.update();
            }
            if find(&mut self.app).is_some_and(|entity| self.place(entity).is_ok()) {
                break;
            }
            self.wheel_over(
                "the scrolled page",
                |app| {
                    let mut current = find(app)?;
                    let world = app.world();
                    while world.get::<ScrollArea>(current).is_none() {
                        current = world.get::<ChildOf>(current)?.parent();
                    }
                    Some(current)
                },
                -1.,
            )?;
        }
        self.click(what, find)
    }

    /// Clicks the named control of the options window.
    pub fn click_option(&mut self, name: &str) -> TestResult {
        self.click_scrolled(name, |app| {
            let world = app.world_mut();
            world
                .query::<(Entity, &Name)>()
                .iter(world)
                .find_map(|(entity, found)| (found.as_str() == name).then_some(entity))
        })
    }
}
