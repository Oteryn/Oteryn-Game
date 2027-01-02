//! What a player sees on the screen around one action, and the watch over what no action may
//! break. Everything here only reads.
use super::screen::{Screen, Shown};
use crate::{
    automation::{
        probe::{Opens, Sight, raw_text},
        survey::{Finding, Verdict},
    },
    bevy_shell::{
        game_ui::{
            actions::ActionControl,
            chat, hud,
            hud_panes::{Widget, scroll::Step},
            inventory,
        },
        gameplay_dialogs::popup::PopupEntry,
        hints::Hint,
        owner::ActivePlay,
        text_messages::ScreenArea,
        ui::window_layout::WindowId,
    },
};
use bevy::{
    ecs::{entity::EntityHashSet, system::SystemParam},
    prelude::*,
    ui::{Checked, InteractionDisabled, UiGlobalTransform},
    window::PrimaryWindow,
};
use std::{
    collections::BTreeSet,
    time::{Duration, Instant},
};

/// How often the whole screen is read for faults.
const LOOK: Duration = Duration::from_millis(500);
/// So many different faults go into the event log.
const FAULTS: usize = 30;
/// So much of a wrong text is reported.
const QUOTE: usize = 80;

type Placed = (
    Entity,
    &'static WindowId,
    &'static ComputedNode,
    &'static UiGlobalTransform,
);
type Face = (
    Entity,
    Option<&'static Hint>,
    Option<&'static ImageNode>,
    Option<&'static BackgroundColor>,
    Has<InteractionDisabled>,
    Has<Checked>,
);
type Pressable = With<bevy::ui_widgets::Button>;

#[derive(SystemParam)]
pub(in crate::bevy_shell::automation) struct Sights<'w, 's> {
    areas: Query<'w, 's, (Entity, &'static Text), With<ScreenArea>>,
    texts: Query<'w, 's, (Entity, &'static Text)>,
    names: Query<'w, 's, (Entity, &'static Name)>,
    // Docked panels may be scrolled out of sight.
    placed: Query<'w, 's, Placed, Without<Widget>>,
    frame: Query<'w, 's, &'static Window, With<PrimaryWindow>>,
    places: Query<'w, 's, &'static UiGlobalTransform>,
    children: Query<'w, 's, &'static Children>,
    buttons: Query<'w, 's, Face, Pressable>,
    /// An arrow does nothing at the end of its list, so it is no button to judge.
    arrows: Query<'w, 's, (), With<Step>>,
    entries: Query<'w, 's, Entity, With<PopupEntry>>,
    /// An action button is no Bevy button; the flag says that it is disabled.
    pub(super) slots: Query<'w, 's, (Entity, &'static ActionControl, Has<InteractionDisabled>)>,
    pub(super) items: Query<'w, 's, (Entity, &'static inventory::Slot)>,
    pub(super) tabs: Query<'w, 's, (Entity, &'static chat::Control)>,
    pub(super) rows: Query<'w, 's, (Entity, &'static hud::HudAction)>,
}

/// A button that the player can press now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Shape {
    pub(super) entity: Entity,
    /// Its caption, or its tooltip when it has only a picture.
    pub(super) label: String,
}

impl Sights<'_, '_> {
    /// The messages over the map.
    pub(super) fn said(&self, screen: &Screen<'_, '_>) -> Vec<String> {
        self.areas
            .iter()
            .filter(|(entity, text)| !text.trim().is_empty() && screen.drawn(*entity))
            .map(|(_, text)| text.trim().to_owned())
            .collect()
    }

    /// How many entries of a popup menu are drawn.
    pub(super) fn menu_entries(&self, screen: &Screen<'_, '_>) -> usize {
        self.entries
            .iter()
            .filter(|entity| screen.drawn(*entity))
            .count()
    }

    /// The middle of a control in the pixels of the pointer.
    pub(super) fn middle(&self, entity: Entity) -> Vec2 {
        let place = self.places.get(entity).ok().map(|place| place.translation);
        let scale = self.frame.single().map_or(1., Window::scale_factor);
        place.unwrap_or_default() / scale
    }

    fn outside(&self, screen: &Screen<'_, '_>) -> Vec<String> {
        let Ok(window) = self.frame.single() else {
            return Vec::new();
        };
        let size = window.physical_size().as_vec2();
        self.placed
            .iter()
            .filter(|(entity, ..)| screen.drawn(*entity))
            .filter(|(_, _, node, transform)| {
                let place = Rect::from_center_size(transform.translation, node.size());
                // The layout rounds to whole pixels.
                !(place.min.cmpge(Vec2::splat(-1.)).all() && place.max.cmple(size + 1.).all())
            })
            .map(|(_, id, ..)| id.0.to_owned())
            .collect()
    }

    pub(super) fn sight(&self, play: &ActivePlay, screen: &Screen<'_, '_>, shown: &Shown) -> Sight {
        Sight {
            windows: shown.windows.iter().map(|id| (*id).to_owned()).collect(),
            dialogs: shown.dialogs,
            tutorial: self
                .names
                .iter()
                .any(|(entity, name)| name.as_str() == "tutorial.window" && screen.drawn(entity)),
            hints: play.link.notices_panel().tutorial.into_iter().collect(),
            raw: self
                .texts
                .iter()
                .filter(|(entity, text)| raw_text(text) && screen.drawn(*entity))
                .map(|(_, text)| text.chars().take(QUOTE).collect())
                .collect(),
            outside: self.outside(screen),
        }
    }

    /// The drawn texts that were not there in `base`, without the rows of the battle list.
    pub(super) fn texts(&self, screen: &Screen<'_, '_>, base: &EntityHashSet) -> Vec<String> {
        let mut texts = self
            .texts
            .iter()
            .filter(|(entity, text)| {
                !base.contains(entity)
                    && !text.trim().is_empty()
                    && screen.drawn(*entity)
                    && !screen.battle_row(*entity)
            })
            .map(|(_, text)| text.trim().to_owned())
            .collect::<Vec<_>>();
        texts.sort_unstable();
        texts
    }

    pub(super) fn drawn_texts(&self, screen: &Screen<'_, '_>) -> EntityHashSet {
        self.texts
            .iter()
            .map(|(entity, _)| entity)
            .filter(|entity| screen.drawn(*entity))
            .collect()
    }

    pub(super) fn drawn_buttons(&self, screen: &Screen<'_, '_>) -> EntityHashSet {
        self.buttons
            .iter()
            .map(|(entity, ..)| entity)
            .filter(|entity| screen.drawn(*entity))
            .collect()
    }

    /// The enabled buttons that were not there in `base`, in the order of their labels.
    pub(super) fn buttons(&self, screen: &Screen<'_, '_>, base: &EntityHashSet) -> Vec<Shape> {
        let mut buttons = self
            .buttons
            .iter()
            .filter(|(entity, .., disabled, _)| {
                !disabled
                    && !self.arrows.contains(*entity)
                    && !base.contains(entity)
                    && screen.drawn(*entity)
                    && !screen.battle_row(*entity)
            })
            .map(|(entity, hint, ..)| Shape {
                entity,
                label: self.label(entity, hint),
            })
            .collect::<Vec<_>>();
        buttons.sort_by(|one, other| one.label.cmp(&other.label));
        buttons
    }

    fn label(&self, button: Entity, hint: Option<&Hint>) -> String {
        let words = std::iter::once(button)
            .chain(self.children.iter_descendants(button))
            .filter_map(|part| self.texts.get(part).ok())
            .map(|(_, text)| text.trim())
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>();
        if words.is_empty() {
            hint.map(|hint| hint.0.trim().to_owned())
                .unwrap_or_default()
        } else {
            words.join(" ")
        }
    }

    /// How the buttons that were not there in `base` look: a chosen tab has another picture.
    pub(super) fn faces(&self, screen: &Screen<'_, '_>, base: &EntityHashSet) -> Vec<String> {
        let mut faces = self
            .buttons
            .iter()
            .filter(|(entity, ..)| !base.contains(entity) && screen.drawn(*entity))
            .map(|(entity, hint, image, colour, disabled, checked)| {
                let image = image.map(|image| (image.image.id(), image.rect));
                let colour = colour.map(|colour| colour.0);
                format!(
                    "{} {image:?} {colour:?} {disabled} {checked}",
                    self.label(entity, hint)
                )
            })
            .collect::<Vec<_>>();
        faces.sort_unstable();
        faces
    }
}

/// Reads the screen during the whole survey for what must never be there.
#[derive(Default)]
pub(super) struct Watch {
    last: Option<Sight>,
    at: Option<Instant>,
    looks: usize,
    /// A window counts as outside when it was there at the look before, too: a new one gets its
    /// place one frame late.
    outside: Vec<String>,
    seen: BTreeSet<String>,
    faults: Vec<String>,
}

impl Watch {
    pub(super) fn look(
        &mut self,
        now: Instant,
        during: &str,
        play: &ActivePlay,
        screen: &Screen<'_, '_>,
        sights: &Sights<'_, '_>,
    ) {
        if self.at.is_some_and(|at| now.duration_since(at) < LOOK) {
            return;
        }
        self.at = Some(now);
        self.looks += 1;
        let mut sight = sights.sight(play, screen, &screen.shown());
        let outside = std::mem::replace(&mut self.outside, sight.outside.clone());
        sight.outside.retain(|window| outside.contains(window));
        // A tutorial from before the survey is no fault, a raw text is one from the start.
        let last = self.last.take().unwrap_or_else(|| Sight {
            tutorial: sight.tutorial,
            hints: sight.hints.clone(),
            ..Sight::default()
        });
        for fault in last.faults(&sight, Opens::Windows) {
            self.fault(during, fault);
        }
        self.last = Some(sight);
    }

    /// Reports each fault once, with what the survey did when it came.
    pub(super) fn fault(&mut self, during: &str, fault: String) {
        if self.faults.len() < FAULTS && !self.seen.contains(&fault) {
            self.faults.push(format!("{fault}, during {during}"));
            self.seen.insert(fault);
        }
    }

    pub(super) fn finish(self) -> Vec<Finding> {
        const CHECK: &str = "screen_stays_clean";
        if self.faults.is_empty() {
            let (result, detail) = if self.looks == 0 {
                (Verdict::NotTested, "the survey did not start".into())
            } else {
                (Verdict::Works, format!("{} looks", self.looks))
            };
            return vec![Finding::new(CHECK, result, detail)];
        }
        self.faults
            .into_iter()
            .map(|fault| Finding::new(CHECK, Verdict::Broken, fault))
            .collect()
    }
}
