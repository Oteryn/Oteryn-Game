//! One dock window per battle list, as `createWindowForInstance` of game_battle/battle.lua. The
//! first list keeps the `BattleList` widget; the lists that the player adds have a window each.
//! A list and its window share one number, and a closed list takes its window along.
use super::*;
use oteryn_client_ui::localization::tr;

/// The most lists that the player can add to the first one.
pub const EXTRA: usize = 3;
/// The window layer ids of the added lists; their zoom and floating place are kept there.
const IDS: [&str; EXTRA] = [
    "module.battle_list.1",
    "module.battle_list.2",
    "module.battle_list.3",
];
/// `battle.lua` cuts a longer name in the title bar.
const TITLE_CHARS: usize = 11;
const CUT_CHARS: usize = 8;

/// The place of the filter buttons of this list.
#[derive(Component)]
pub struct BattleFilterHost(pub usize);
/// A control that belongs to this list.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub struct OfList(pub usize);
/// The scrolled page of one list and the node that holds its rows.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub struct BattlePage {
    pub list: usize,
    pub rows: Entity,
}
#[derive(Component)]
pub struct BattleTitle(pub usize);

pub(super) fn window_id(list: u8) -> &'static str {
    usize::from(list)
        .checked_sub(1)
        .and_then(|index| IDS.get(index))
        .copied()
        .unwrap_or("module.battle_list")
}
/// The number of an added list from the id of its window.
pub(super) fn index(id: &str) -> Option<u8> {
    let index = IDS.iter().position(|known| *known == id)?;
    u8::try_from(index + 1).ok()
}

impl Widget {
    /// The number of the battle list that this window shows.
    pub fn battle(self) -> Option<usize> {
        match self {
            Self::BattleList => Some(0),
            Self::BattleExtra(list) => Some(usize::from(list)),
            _ => None,
        }
    }
    /// The window of this battle list.
    pub fn of_battle_list(list: usize) -> Option<Self> {
        match list {
            0 => Some(Self::BattleList),
            1..=EXTRA => u8::try_from(list).ok().map(Self::BattleExtra),
            _ => None,
        }
    }
    /// A window that comes and goes with what it shows and gets its first place then.
    pub(in crate::bevy_shell::game_ui) fn comes_and_goes(self) -> bool {
        matches!(self, Self::Container(_) | Self::BattleExtra(_))
    }
}

/// Fills the body of a battle list; returns the page that scrolls. The filter panel and the
/// creature viewport are siblings in battle.otui.
pub(super) fn body(commands: &mut Commands, body: Entity, list: usize, content: Entity) -> Entity {
    // The resize handle stays on the whole body, including the pinned filters.
    commands
        .entity(body)
        .remove::<bevy::ui_widgets::ScrollArea>()
        .entry::<Node>()
        .and_modify(|mut node| {
            node.padding = UiRect::default();
            node.overflow = Overflow::clip();
        });
    let filters = commands
        .spawn((
            BattleFilterHost(list),
            sheet::styled(
                "battle.filters.host",
                Node {
                    width: percent(100.),
                    flex_direction: FlexDirection::Column,
                    flex_shrink: 1.,
                    ..default()
                },
            ),
        ))
        .id();
    let page = commands
        .spawn((
            BattlePage {
                list,
                rows: content,
            },
            // `battle::menu` opens here instead of the window menu.
            crate::bevy_shell::ui::window_layout::ContentMenu,
            bevy::ui_widgets::ScrollArea,
            sheet::styled(
                "battle.list",
                Node {
                    width: percent(100.),
                    flex_basis: px(22.),
                    flex_grow: 1.,
                    flex_shrink: 0.,
                    padding: UiRect {
                        top: px(super::super::otui::BATTLE_FIRST + super::super::otui::BATTLE_TOP),
                        right: px(super::super::otui::SCROLL_W),
                        ..default()
                    },
                    flex_direction: FlexDirection::Column,
                    overflow: Overflow::scroll_y(),
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(body).add_children(&[filters, page]);
    commands.entity(page).add_child(content);
    page
}

/// Whether this window is a battle list whose filters are folded away.
pub(super) fn folded(owner: &HostOwner, widget: Widget) -> bool {
    owner.play.is_some()
        && widget
            .battle()
            .and_then(|list| owner.settings.preferences.battle_lists.get(list))
            .is_some_and(|list| list.filters_collapsed)
}

/// The saved name keeps the language, and the translation, of the day the list was made.
fn is_default_name(name: &str) -> bool {
    use oteryn_client_ui::localization::{Language, translate};
    name == "blisko"
        || Language::ALL
            .into_iter()
            .any(|language| name == translate(language, "Nearby"))
}

/// The title of a list window. The first one is the plain battle list until the player names it.
fn caption(list: usize, name: &str) -> String {
    let name = name.trim();
    if list == 0 && is_default_name(name) {
        tr("Battle List").to_owned()
    } else if name.chars().count() > TITLE_CHARS {
        let start: String = name.chars().take(CUT_CHARS).collect();
        format!("{start}...")
    } else {
        name.to_owned()
    }
}

pub(super) fn titles(owner: NonSend<HostOwner>, mut titles: Query<(&BattleTitle, &mut Text)>) {
    for (title, mut text) in &mut titles {
        let Some(list) = owner.settings.preferences.battle_lists.get(title.0) else {
            continue;
        };
        let next = caption(title.0, &list.name);
        if text.0 != next {
            text.0 = next;
        }
    }
}

impl SidebarWidgets {
    /// The window of a closed list goes. The windows of the lists after it stay where they are
    /// and take the numbers that these lists have now.
    pub fn close_battle_list(&mut self, list: usize) {
        let closed = list.max(1);
        let Some(at) = self
            .entries
            .iter()
            .position(|entry| entry.widget.battle() == Some(closed))
        else {
            return;
        };
        self.entries.remove(at);
        for later in closed + 1..=EXTRA {
            let Some(widget) = Widget::of_battle_list(later - 1) else {
                continue;
            };
            let Some(at) = self
                .entries
                .iter()
                .position(|entry| entry.widget.battle() == Some(later))
            else {
                continue;
            };
            self.entries[at].widget = widget;
            if self.entries[at].placed {
                let before = self.entries.get(at + 1).map(|entry| entry.widget);
                self.placements
                    .push((widget, self.entries[at].dock, before));
            }
        }
        let fresh = Self::default();
        self.entries.extend(
            fresh
                .entries
                .iter()
                .filter(|entry| entry.widget.battle() == Some(EXTRA)),
        );
    }
}

/// The same for the floating places, sizes and zooms on the window layer.
fn close_layout(layouts: &mut WindowLayouts, list: usize) {
    for later in list.max(1) + 1..=EXTRA {
        let (Some(from), Some(to)) = (
            Widget::of_battle_list(later),
            Widget::of_battle_list(later - 1),
        ) else {
            continue;
        };
        let (from, to) = (from.window_id(), to.window_id());
        if let Some(mut layout) = layouts.0.get(from).copied() {
            layout.offset += float::default_origin(from) - float::default_origin(to);
            layouts.0.insert(to, layout);
        }
    }
    let last = window_id(EXTRA as u8);
    if let Some(layout) = WindowLayouts::default().0.get(last) {
        layouts.0.insert(last, *layout);
    }
}

/// Follows the lists that the player closed since the last frame.
pub(super) fn closed(
    owner: NonSend<HostOwner>,
    mut state: ResMut<SidebarWidgets>,
    mut layouts: Option<ResMut<WindowLayouts>>,
) {
    let Some(play) = &owner.play else { return };
    for list in play.link.take_closed_battle_lists() {
        state.close_battle_list(list);
        if let Some(layouts) = layouts.as_deref_mut() {
            close_layout(layouts, list);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_is_the_name_of_the_list_cut_as_in_the_reference_client() {
        assert_eq!(caption(0, tr("Nearby")), tr("Battle List"));
        assert_eq!(caption(1, tr("Nearby")), tr("Nearby"));
        for saved in ["Nearby", "W pobliżu", "nahe", "blisko"] {
            assert_eq!(caption(0, saved), tr("Battle List"));
        }
        assert_eq!(caption(0, "Hunt"), "Hunt");
        assert_eq!(caption(1, "Elevenchars"), "Elevenchars");
        assert_eq!(caption(1, "Żółte smoki i węże"), "Żółte sm...");
    }

    #[test]
    fn a_later_list_keeps_its_place_when_the_list_before_it_closes() {
        let mut state = SidebarWidgets::default();
        state.set_sidebar(Side::Left, true);
        state.place(Widget::BattleExtra(1), Dock::Right, None);
        state.place(Widget::BattleExtra(2), Dock::Left, None);
        if let Some(entry) = state.entry_mut(Widget::BattleExtra(2)) {
            entry.height = Some(120.);
            entry.minimised = true;
        }
        let second = state.entry(Widget::BattleExtra(2)).copied();
        let first = state.entry(Widget::BattleList).copied();
        state.close_battle_list(1);
        assert_eq!(
            state.entry(Widget::BattleExtra(1)).copied(),
            second.map(|entry| Entry {
                widget: Widget::BattleExtra(1),
                ..entry
            })
        );
        assert_eq!(state.entry(Widget::BattleList).copied(), first);
        for freed in [Widget::BattleExtra(2), Widget::BattleExtra(3)] {
            assert!(state.entry(freed).is_some_and(|entry| !entry.placed));
        }
        assert_eq!(state.entries.len(), Widget::ALL.len());
    }

    #[test]
    fn a_floating_list_stays_where_it_is_when_the_list_before_it_closes() {
        let mut layouts = WindowLayouts::default();
        let (one, two) = (window_id(1), window_id(2));
        if let Some(layout) = layouts.0.get_mut(two) {
            layout.offset = Vec2::new(-300., 40.);
            layout.zoom = 1.5;
        }
        let place = |layouts: &WindowLayouts, id: &'static str| {
            layouts
                .0
                .get(id)
                .map(|layout| (float::default_origin(id) + layout.offset, layout.zoom))
        };
        let before = place(&layouts, two);
        assert!(before.is_some());
        close_layout(&mut layouts, 1);
        assert_eq!(place(&layouts, one), before);
        let last = window_id(EXTRA as u8);
        assert_eq!(
            layouts.0.get(last),
            WindowLayouts::default().0.get(last),
            "the freed window starts anew"
        );
    }
}
