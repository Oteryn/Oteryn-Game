//! The mouse wheel over a scrolled list.
use super::{Client, TestResult};
use crate::bevy_shell::owner::HostOwner;
use bevy::{prelude::*, ui_widgets::ScrollArea};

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
        self.wheel(notch)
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

    /// Opens the options window on this page of the Interface category, clicks the named
    /// controls and closes it with OK.
    pub fn change_options(&mut self, page: &str, names: &[&str]) -> TestResult {
        self.app
            .world_mut()
            .non_send_mut::<HostOwner>()
            .open_graphics();
        self.click_option("options.advanced")?;
        self.click_option("options.page.Interface")?;
        self.click_option(&format!("options.page.{page}"))?;
        for name in names {
            self.click_option(name)?;
        }
        self.click_option("options.ok")
    }
}
