//! Room in a sidebar for a window that was just opened (`findContentPanelAvailable` and
//! `UIMiniWindowContainer:fitAll`): it goes to a column that can hold it; else it is made lower,
//! then the other windows from the bottom up, and those are minimised after that. A window that
//! fits nowhere even then is not opened.
use super::*;
use bevy::{ecs::system::SystemParam, platform::collections::HashMap, ui_widgets::ScrollArea};

/// The close button of a sidebar window that has no [`WidgetFrame`].
#[derive(Component)]
pub(in crate::bevy_shell::game_ui) struct DockClose;

/// The windows of a login come up one after another; they were not opened by the player.
const LOGIN_FRAMES: u8 = 10;
/// How long a new window is looked after: its content is laid out over the first frames.
const FRESH_FRAMES: u8 = 4;

#[derive(Default)]
pub(super) struct Watch {
    generation: Option<u64>,
    login: u8,
    /// The windows on show, their column and whether they are minimised.
    seen: HashMap<Entity, (Dock, bool)>,
    fresh: Option<(Entity, u8)>,
}

/// One window of a column.
struct Item {
    entity: Entity,
    widget: Option<Widget>,
    minimised: bool,
    height: f32,
    /// The rows that can be made lower: node, height now, least height.
    rows: Option<(Entity, f32, f32)>,
}

impl Item {
    fn spare(&self) -> f32 {
        self.rows
            .filter(|_| !self.minimised)
            .map_or(0., |(_, height, low)| (height - low).max(0.))
    }
}

#[derive(SystemParam)]
pub(super) struct Columns<'w, 's> {
    regions: Option<Res<'w, super::super::GameRegions>>,
    sidebar: Option<Res<'w, super::super::Sidebar>>,
    computed: Query<'w, 's, &'static ComputedNode>,
    children: Query<'w, 's, &'static Children>,
    fills: Query<'w, 's, (), With<FillPane>>,
    frames: Query<'w, 's, (&'static WidgetFrame, Has<carry::Carried>)>,
    bodies: Query<'w, 's, (), With<Body>>,
    scrolls: Query<'w, 's, (), With<ScrollArea>>,
    closes: Query<'w, 's, (), With<DockClose>>,
}

impl Columns<'_, '_> {
    fn height(&self, entity: Entity) -> f32 {
        self.computed
            .get(entity)
            .map_or(0., |node| node.size().y * node.inverse_scale_factor)
    }

    fn panes(&self, state: &SidebarWidgets) -> Vec<(Dock, Entity)> {
        let Some(sidebar) = self.sidebar.as_deref() else {
            return Vec::new();
        };
        [
            (Dock::Right, true, sidebar.right_widgets),
            (Dock::Extra, state.extra, sidebar.extra_widgets),
            (Dock::Left, state.left, sidebar.left_widgets),
        ]
        .into_iter()
        .filter(|(_, shown, _)| *shown)
        .map(|(dock, _, pane)| (dock, pane))
        .collect()
    }

    fn items(
        &self,
        state: &SidebarWidgets,
        panes: Option<&ContainerPanes>,
        pane: Entity,
    ) -> Vec<Item> {
        let analysers = self.regions.as_deref().map(|regions| regions.analyzers);
        let mut windows = Vec::new();
        for child in self.children.get(pane).into_iter().flatten().copied() {
            // The analysers and the creature trackers share one holder.
            if Some(child) == analysers {
                windows.extend(self.children.get(child).into_iter().flatten().copied());
            } else if !self.fills.contains(child) {
                windows.push(child);
            }
        }
        windows
            .into_iter()
            .filter_map(|entity| {
                let height = self.height(entity);
                let frame = self.frames.get(entity).ok();
                let widget = frame.map(|(frame, _)| frame.0);
                let carried = frame.is_some_and(|(_, carried)| carried);
                let rows = self
                    .children
                    .iter_descendants(entity)
                    .find(|part| match widget {
                        Some(_) => self.bodies.contains(*part),
                        None => self.scrolls.contains(*part),
                    })
                    .map(|part| {
                        let low = match widget {
                            Some(widget @ Widget::Container(_)) => widget.range(panes).0,
                            Some(widget) => widget.limits(None).0,
                            None => MIN_CONTENT,
                        };
                        (part, self.height(part), low)
                    });
                (height > 0.).then_some(Item {
                    entity,
                    widget,
                    minimised: widget
                        .and_then(|widget| state.entry(widget))
                        .is_some_and(|entry| entry.minimised),
                    // The window in the player's hand takes no room of the column.
                    height: if carried { 0. } else { height },
                    rows,
                })
            })
            .collect()
    }
}

/// What makes room for the new window.
#[derive(Debug, PartialEq)]
enum Change {
    Rows(usize, f32),
    Minimise(usize),
}

/// The changes that make `fresh` fit into `room`, or nothing when it cannot.
fn plan(items: &[Item], fresh: usize, room: f32) -> Option<Vec<Change>> {
    let used: f32 = items.iter().map(|item| item.height).sum();
    let mut over = used - room;
    let mut changes = Vec::new();
    let others = || (0..items.len()).rev().filter(move |index| *index != fresh);
    for index in std::iter::once(fresh).chain(others()) {
        if over < 1. {
            return Some(changes);
        }
        let Some(item) = items.get(index) else {
            continue;
        };
        let cut = item.spare().min(over);
        if cut >= 1.
            && let Some((_, height, _)) = item.rows
        {
            changes.push(Change::Rows(index, height - cut));
            over -= cut;
        }
    }
    for index in others() {
        if over < 1. {
            return Some(changes);
        }
        let Some(item) = items.get(index) else {
            continue;
        };
        if item.widget.is_none() || item.minimised {
            continue;
        }
        // It is minimised instead of made lower, so its rows keep their height for later.
        let before = changes.len();
        changes.retain(|change| !matches!(change, Change::Rows(other, _) if *other == index));
        let low = if before == changes.len() {
            item.height
        } else {
            item.height - item.spare()
        };
        over -= (low - MINIMISED).max(0.);
        changes.push(Change::Minimise(index));
    }
    (over < 1.).then_some(changes)
}

// The state of the windows, their nodes and the way to close them are independent.
#[allow(clippy::too_many_arguments)]
pub(super) fn fit(
    mut commands: Commands,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<SidebarWidgets>,
    layouts: Option<Res<WindowLayouts>>,
    panes: Option<Res<ContainerPanes>>,
    columns: Columns,
    mut nodes: Query<&mut Node>,
    mut watch: Local<Watch>,
) {
    let generation = owner.play.is_some().then(|| owner.generation());
    if watch.generation != generation {
        *watch = Watch {
            generation,
            login: LOGIN_FRAMES,
            ..default()
        };
    }
    if generation.is_none() {
        return;
    }
    let docks = columns.panes(&state);
    let mut shown: Vec<_> = docks
        .into_iter()
        .map(|(dock, pane)| {
            let items = columns.items(&state, panes.as_deref(), pane);
            (dock, pane, items)
        })
        .collect();
    let now: HashMap<Entity, (Dock, bool)> = shown
        .iter()
        .flat_map(|(dock, _, items)| {
            items
                .iter()
                .map(move |item| (item.entity, (*dock, item.minimised)))
        })
        .collect();
    let opened = now
        .iter()
        .find(|(entity, (dock, minimised))| {
            !minimised
                && watch
                    .seen
                    .get(*entity)
                    .is_none_or(|(before, folded)| before != dock || *folded)
        })
        .map(|(entity, _)| *entity);
    if now.is_empty() {
        return;
    }
    watch.seen = now;
    if watch.login > 0 {
        watch.login -= 1;
        return;
    }
    if let Some(entity) = opened {
        watch.fresh = Some((entity, FRESH_FRAMES));
    }
    let Some((entity, left)) = watch.fresh else {
        return;
    };
    watch.fresh = (left > 1).then_some((entity, left - 1));
    let Some(at) = shown
        .iter()
        .position(|(_, _, items)| items.iter().any(|item| item.entity == entity))
    else {
        return;
    };
    let free = |pane: Entity, items: &[Item]| {
        columns.height(pane) - items.iter().map(|item| item.height).sum::<f32>()
    };
    let (_, pane, items) = &shown[at];
    let room = columns.height(*pane);
    let Some(fresh) = items.iter().position(|item| item.entity == entity) else {
        return;
    };
    if room <= 0. || free(*pane, items) > -1. {
        return;
    }
    let (height, widget) = (items[fresh].height, items[fresh].widget);
    if let Some((dock, pane, _)) = shown
        .iter()
        .enumerate()
        .find(|(index, (_, pane, items))| *index != at && free(*pane, items) >= height)
        .map(|(_, column)| column)
    {
        if let Some(widget) = widget {
            state.place(widget, *dock, None);
        } else {
            commands.entity(*pane).add_child(entity);
        }
        watch.seen.insert(entity, (*dock, false));
        watch.fresh = None;
        return;
    }
    let (_, _, items) = shown.swap_remove(at);
    let Some(changes) = plan(&items, fresh, room) else {
        if left > 1 {
            return;
        }
        // A container stays open: the server already shows it, and its column scrolls.
        match widget {
            Some(Widget::Container(_)) => {}
            Some(widget) => close(&mut owner, &mut state, widget),
            None => {
                if let Some(button) = columns
                    .children
                    .iter_descendants(entity)
                    .find(|part| columns.closes.contains(*part))
                {
                    commands.trigger(Activate { entity: button });
                }
            }
        }
        return;
    };
    for change in changes {
        match change {
            Change::Minimise(index) => {
                if let Some(widget) = items[index].widget
                    && let Some(entry) = state.entry_mut(widget)
                {
                    entry.minimised = true;
                    watch.seen.insert(items[index].entity, (entry.dock, true));
                }
            }
            Change::Rows(index, height) => {
                let item = &items[index];
                if let Some(widget) = item.widget {
                    let zoom = dock::zoom(layouts.as_deref(), widget);
                    if let Some(entry) = state.entry_mut(widget) {
                        entry.height = Some(height / zoom);
                    }
                } else if let Some((rows, before, _)) = item.rows {
                    // A tracker of a fixed height gets lower as a whole, its rows follow. The
                    // height itself stays: the header button of a report compares it.
                    let whole = nodes
                        .get(item.entity)
                        .is_ok_and(|node| matches!(node.height, Val::Px(_)));
                    let (part, height) = if whole {
                        (item.entity, item.height - before + height)
                    } else {
                        (rows, height)
                    };
                    if let Ok(mut node) = nodes.get_mut(part) {
                        node.max_height = px(height);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
