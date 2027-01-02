//! Which windows are on the screen, so that a check can tell what a button opened or closed.
use crate::bevy_shell::{
    game_ui::{GameModal, hud_panes::WidgetFrame},
    ui::{
        toolbar::grid::{ControlButton, Extra},
        window_layout::WindowId,
    },
};
use bevy::{
    ecs::{entity::EntityHashSet, system::SystemParam},
    prelude::*,
};

/// Fewer added or removed interface nodes than this are ordinary changes of the open panels.
const WINDOW_NODES: usize = 8;
/// So much of the text of a window goes into the event log.
const READ: usize = 500;

type Drawn = (
    Entity,
    &'static InheritedVisibility,
    &'static ComputedNode,
    Option<&'static WindowId>,
    Has<GameModal>,
);

#[derive(SystemParam)]
pub(in crate::bevy_shell::automation) struct Screen<'w, 's> {
    nodes: Query<'w, 's, Drawn>,
    parents: Query<'w, 's, &'static ChildOf>,
    frames: Query<'w, 's, &'static WidgetFrame>,
    texts: Query<'w, 's, (Entity, &'static Text)>,
}

impl Screen<'_, '_> {
    pub(super) fn drawn(&self, entity: Entity) -> bool {
        self.nodes.get(entity).is_ok_and(|(_, shown, node, ..)| {
            shown.get() && node.size().x > 0. && node.size().y > 0.
        })
    }

    /// Battle list rows come and go with the actors around, so they do not count.
    pub(super) fn battle_row(&self, entity: Entity) -> bool {
        self.parents.iter_ancestors(entity).any(|parent| {
            self.frames
                .get(parent)
                .is_ok_and(|frame| frame.0.battle().is_some())
        })
    }

    /// What the texts on the screen say that were not there in `base`, up to `READ` characters.
    pub(super) fn read(&self, base: &Shown) -> String {
        let mut said = String::new();
        for (entity, text) in &self.texts {
            let line = text.trim();
            if line.is_empty()
                || base.texts.contains(&entity)
                || !self.drawn(entity)
                || self.battle_row(entity)
            {
                continue;
            }
            if !said.is_empty() {
                said.push('/');
            }
            said.push_str(line);
            if said.chars().count() >= READ {
                break;
            }
        }
        said.chars().take(READ).collect()
    }

    pub(super) fn shown(&self) -> Shown {
        let mut result = Shown::default();
        for (entity, .., window, modal) in &self.nodes {
            if !self.drawn(entity) {
                continue;
            }
            if let Some(window) = window {
                result.windows.push(window.0);
            } else if modal {
                result.dialogs += 1;
            }
            if !self.battle_row(entity) {
                result.nodes += 1;
            }
        }
        result.windows.sort_unstable();
        result.texts = self
            .texts
            .iter()
            .map(|(entity, _)| entity)
            .filter(|entity| self.drawn(*entity))
            .collect();
        result
    }
}

#[derive(Default)]
pub(super) struct Shown {
    pub(super) windows: Vec<&'static str>,
    pub(super) dialogs: usize,
    nodes: usize,
    texts: EntityHashSet,
}

impl Shown {
    /// The same windows and dialogs are open. Chat lines and other rows may have come since.
    pub(super) fn same_windows(&self, base: &Self) -> bool {
        self.windows == base.windows && self.dialogs == base.dialogs
    }

    /// What one press opened or closed after `base` and is still so now. `pressed` is the screen
    /// after that press. Windows that came or went for another reason do not count.
    pub(super) fn left(&self, base: &Self, pressed: &Self) -> Option<String> {
        let opened = (pressed.windows.iter())
            .filter(|name| !base.windows.contains(name) && self.windows.contains(name))
            .collect::<Vec<_>>();
        let closed = (base.windows.iter())
            .filter(|name| !pressed.windows.contains(name) && !self.windows.contains(name))
            .collect::<Vec<_>>();
        if !opened.is_empty() || !closed.is_empty() {
            return Some(format!("opened {opened:?}, closed {closed:?}"));
        }
        let (before, after) = (base.dialogs, pressed.dialogs);
        (after > before && self.dialogs > before || after < before && self.dialogs < before)
            .then(|| format!("dialogs {before} -> {}", self.dialogs))
    }

    /// This window is open and was not in `base`.
    pub(super) fn opened(&self, base: &Self, window: &str) -> bool {
        self.windows.contains(&window) && !base.windows.contains(&window)
    }

    /// As `left`, for a button that may show a tracker, which has no window id. Its nodes count
    /// when it changed nothing else.
    pub(super) fn stays(&self, base: &Self, pressed: &Self) -> Option<String> {
        if pressed.same_windows(base) && self.same_windows(base) {
            self.change(base)
        } else {
            self.left(base, pressed)
        }
    }

    /// What differs from `base`, or `None` when the same windows are open.
    pub(super) fn change(&self, base: &Self) -> Option<String> {
        let missing = |from: &Self, other: &Self| {
            let names = from.windows.iter().copied();
            names
                .filter(|name| !other.windows.contains(name))
                .collect::<Vec<_>>()
        };
        let (opened, closed) = (missing(self, base), missing(base, self));
        if !opened.is_empty() || !closed.is_empty() {
            return Some(format!("opened {opened:?}, closed {closed:?}"));
        }
        if self.dialogs != base.dialogs {
            return Some(format!("dialogs {} -> {}", base.dialogs, self.dialogs));
        }
        // Trackers and docks carry no window id.
        let nodes = self.nodes.abs_diff(base.nodes);
        (nodes >= WINDOW_NODES).then(|| format!("{nodes} nodes"))
    }
}

/// The toolbar id of a button that opens a window.
pub(super) fn id(button: ControlButton) -> Option<&'static str> {
    match button {
        // Only a conversation opens the shop; the deeds check it with a real NPC.
        ControlButton::Grid(control) if control.id() == "npc" => None,
        ControlButton::Grid(control) => Some(control.id()),
        // The lens mode changes the pointer and opens no window.
        ControlButton::Extra(Extra::LensHelp) => None,
        ControlButton::Extra(extra) => Some(extra.id()),
        ControlButton::Options => Some("shell.options"),
        ControlButton::Store => Some("store"),
        // `Manage` stands in for "tibia.manage_shortcuts" and is hidden while that one is shown.
        ControlButton::Manage | ControlButton::Logout => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bevy_shell::game_ui::hud_panes::Widget;

    fn shown(windows: &[&'static str], nodes: usize) -> Shown {
        Shown {
            windows: windows.to_vec(),
            dialogs: 0,
            nodes,
            texts: EntityHashSet::default(),
        }
    }

    #[test]
    fn a_window_counts_by_its_id_and_a_tracker_by_its_nodes() {
        let base = shown(&["chat"], 100);
        assert_eq!(shown(&["chat"], 107).change(&base), None);
        assert_eq!(
            shown(&["chat"], 108).change(&base).as_deref(),
            Some("8 nodes")
        );
        assert_eq!(
            shown(&["chat", "prey"], 100).change(&base).as_deref(),
            Some("opened [\"prey\"], closed []")
        );
        assert_eq!(
            shown(&[], 100).change(&base).as_deref(),
            Some("opened [], closed [\"chat\"]")
        );
    }

    #[test]
    fn a_second_press_answers_only_for_what_the_first_one_did() {
        let base = shown(&["chat", "module.skills"], 100);
        let pressed = shown(&["chat", "module.skills", "prey"], 200);
        // The login opened a bag and folded the skills meanwhile.
        let login = ["chat", "module.container.0"];
        assert_eq!(shown(&login, 300).stays(&base, &pressed), None);
        let stuck = shown(&["chat", "module.container.0", "prey"], 300);
        assert_eq!(
            stuck.stays(&base, &pressed).as_deref(),
            Some("opened [\"prey\"], closed []")
        );
        let folded = shown(&["chat"], 50);
        assert_eq!(
            folded.stays(&base, &folded).as_deref(),
            Some("opened [], closed [\"module.skills\"]")
        );
        assert_eq!(base.stays(&base, &folded), None);
    }

    #[test]
    fn a_tracker_and_a_dialog_that_stay_are_found() {
        let base = shown(&["chat"], 100);
        let tracker = shown(&["chat"], 120);
        assert_eq!(tracker.stays(&base, &tracker).as_deref(), Some("20 nodes"));
        assert_eq!(shown(&["chat"], 101).stays(&base, &tracker), None);
        let bag = shown(&["chat", "module.container.0"], 160);
        assert_eq!(bag.stays(&base, &tracker), None);
        let dialog = || Shown {
            dialogs: 1,
            ..shown(&["chat"], 130)
        };
        assert_eq!(
            dialog().stays(&base, &dialog()).as_deref(),
            Some("dialogs 0 -> 1")
        );
        assert_eq!(base.stays(&base, &dialog()), None);
    }

    #[test]
    fn rows_of_the_battle_list_and_hidden_windows_are_ignored() -> Result<(), String> {
        use bevy::ecs::system::RunSystemOnce;
        let mut world = World::new();
        let drawn = || {
            (
                Node::default(),
                ComputedNode {
                    size: Vec2::splat(10.),
                    ..default()
                },
                InheritedVisibility::VISIBLE,
            )
        };
        let battle = world.spawn((drawn(), WidgetFrame(Widget::BattleList))).id();
        for _ in 0..20 {
            world.spawn((drawn(), ChildOf(battle)));
        }
        world.spawn((drawn(), WindowId("prey")));
        world.spawn((Node::default(), WindowId("store")));
        world.spawn((drawn(), Text::new("Prey")));
        world.spawn((Node::default(), Text::new("hidden")));
        let said = world
            .run_system_once(|screen: Screen| screen.read(&Shown::default()))
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(said, "Prey");
        let shown = world
            .run_system_once(|screen: Screen| screen.shown())
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!((shown.windows, shown.nodes), (vec!["prey"], 3));
        Ok(())
    }
}
