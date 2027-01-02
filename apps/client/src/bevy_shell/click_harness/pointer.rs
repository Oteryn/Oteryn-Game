//! Raw pointer input, sent in every form the window backend reports it.
use super::{Client, TestResult};
use bevy::{
    input::{
        ButtonState,
        mouse::{MouseButtonInput, MouseScrollUnit, MouseWheel},
        touch::TouchPhase,
    },
    prelude::*,
    ui::UiGlobalTransform,
    ui_widgets::ScrollArea,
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
    pub(in crate::bevy_shell) fn move_to(&mut self, point: Vec2) -> TestResult {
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

    /// One wheel notch where the pointer is; a negative notch shows what is further down.
    pub(super) fn wheel(&mut self, notch: f32) -> TestResult {
        let input = MouseWheel {
            unit: MouseScrollUnit::Line,
            x: 0.,
            y: notch,
            window: self.window()?,
            phase: TouchPhase::Moved,
        };
        let world = self.app.world_mut();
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

    /// Turns the wheel over the sidebar column that holds the control until all of it shows.
    /// The pointer rests on the edge between two widgets: inside one, the wheel scrolls its rows.
    /// While a widget taller than the column hides every such edge, it rests on the frame at the
    /// widget's left side.
    pub fn scroll_sidebar_to(
        &mut self,
        what: &str,
        find: impl Fn(&mut App) -> Option<Entity>,
    ) -> TestResult {
        self.wait(what, |app| find(app).is_some())?;
        for _ in 0..20 {
            for _ in 0..3 {
                self.app.update();
            }
            let entity = find(&mut self.app).ok_or_else(|| format!("{what} vanished"))?;
            let world = self.app.world();
            let mut column = None;
            let mut current = entity;
            while let Some(parent) = world.get::<ChildOf>(current) {
                current = parent.parent();
                if world.get::<ScrollArea>(current).is_some() {
                    column = Some(current);
                }
            }
            let column = column.ok_or_else(|| format!("{what} is in no scrolled column"))?;
            let area = self.place(column)?;
            let shown =
                |place: Rect| place.min.y >= area.min.y - 0.5 && place.max.y <= area.max.y + 0.5;
            if self.place(entity).is_ok_and(shown) {
                return Ok(());
            }
            let below = world
                .get::<UiGlobalTransform>(entity)
                .is_some_and(|at| at.translation.y > area.center().y);
            let world = self.app.world_mut();
            let edges: Vec<Entity> = world
                .query::<(Entity, &Name)>()
                .iter(world)
                .filter(|(_, name)| name.as_str() == "Resize widget")
                .map(|(entity, _)| entity)
                .collect();
            let edge = edges
                .into_iter()
                .filter_map(|edge| Some((edge, self.place(edge).ok()?)))
                .find(|(_, place)| shown(*place) && area.contains(place.center()));
            if let Some((edge, place)) = edge {
                self.move_to(place.center().round())?;
                self.on_top("the widget edge", edge)?;
            } else {
                let mut free = false;
                for step in 1..40_u8 {
                    let y = area.min.y + area.height() * f32::from(step) / 40.;
                    self.move_to(Vec2::new(area.min.x + 1., y).round())?;
                    if self.wheel_target() == Some(column) {
                        free = true;
                        break;
                    }
                }
                if !free {
                    return Err(format!(
                        "{}: no place of the column {area:?} to turn the wheel on, {what}: {:?}",
                        self.size,
                        self.place(entity)
                    )
                    .into());
                }
            }
            self.wheel(if below { -1. } else { 1. })?;
        }
        let state = find(&mut self.app).map(|entity| self.place(entity));
        Err(format!("{}: the wheel does not reach {what}: {state:?}", self.size).into())
    }

    /// One left button change as the window backend reports it, then one frame.
    pub(in crate::bevy_shell) fn button(&mut self, state: ButtonState) -> TestResult {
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
