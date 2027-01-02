//! The mouse wheel over a scrolled list.
use super::{Client, TestResult};
use crate::bevy_shell::owner::HostOwner;
use bevy::{prelude::*, ui::UiGlobalTransform, ui_widgets::ScrollArea};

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

    /// The nearest scrolled page that holds the control.
    fn page_of(&self, control: Entity) -> Option<Entity> {
        let world = self.app.world();
        let mut current = control;
        while world.get::<ScrollArea>(current).is_none() {
            current = world.get::<ChildOf>(current)?.parent();
        }
        Some(current)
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
            let Some(control) = find(&mut self.app) else {
                continue;
            };
            if self.place(control).is_ok() {
                break;
            }
            let height = |entity| {
                let at = self.app.world().get::<UiGlobalTransform>(entity)?;
                Some(at.translation.y)
            };
            let page = self.page_of(control);
            let above = page.and_then(height) > height(control);
            self.wheel_over("the scrolled page", |_| page, if above { 1. } else { -1. })?;
        }
        self.click(what, find)
    }

    /// Brings the list of a docked widget into the column, then turns the wheel over that list
    /// until the control in it shows.
    pub fn reach_in_widget(
        &mut self,
        what: &str,
        find: impl Fn(&mut App) -> Option<Entity>,
    ) -> TestResult {
        let list = |app: &mut App| {
            let mut entity = find(app)?;
            loop {
                entity = app.world().get::<ChildOf>(entity)?.parent();
                if app.world().get::<ScrollArea>(entity).is_some() {
                    return Some(entity);
                }
            }
        };
        self.scroll_sidebar_to(&format!("the list of {what}"), list)?;
        for _ in 0..40 {
            for _ in 0..3 {
                self.app.update();
            }
            let control = find(&mut self.app).ok_or_else(|| format!("{what} vanished"))?;
            if self.place(control).is_ok() {
                return Ok(());
            }
            let page = list(&mut self.app);
            let height = |entity| {
                let at = self.app.world().get::<UiGlobalTransform>(entity)?;
                Some(at.translation.y)
            };
            let above = page.and_then(height) > height(control);
            self.wheel_over("the list", |_| page, if above { 1. } else { -1. })?;
        }
        Err(format!("the wheel does not reach {what} in its list").into())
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
    /// controls, closes it with OK and waits until the game has the input again.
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
        self.click_option("options.ok")?;
        self.wait("the Options window closed", |app| {
            !app.world().non_send::<HostOwner>().modal_active()
        })
        .map_err(|error| format!("{error}: {}", self.input_state()).into())
    }

    /// What decides whether the game takes input, for a failure message.
    pub fn input_state(&self) -> String {
        let owner = self.app.world().non_send::<HostOwner>();
        let play = owner.play.as_ref().map(|play| {
            let battle = play.link.battle_panel();
            let actors: Vec<_> = battle
                .visible_actors
                .iter()
                .map(|actor| (actor.kind, &actor.display_name))
                .collect();
            format!(
                "input blocked {}, battle ended {}, attack pending {}, combat state {}, actors {actors:?}",
                play.view.gameplay_input_blocked(&play.link),
                battle.shutdown,
                battle.pending,
                battle.combat.is_some(),
            )
        });
        format!(
            "{:?} {:?}, options open {}, a window over the game {}, session {play:?}",
            owner.phase,
            owner.status,
            owner.preferences_draft().is_some(),
            owner.modal_active(),
        )
    }
}
