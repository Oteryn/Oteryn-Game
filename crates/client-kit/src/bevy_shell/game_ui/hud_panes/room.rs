//! Room in a sidebar for a window that was just opened (`findContentPanelAvailable` and
//! `UIMiniWindowContainer:fitAll`): it goes to a column that can hold it; else it is made lower,
//! then the other windows from the bottom up, and those are minimised after that. Last, the
//! trackers that cannot be minimised are closed. A window that fits nowhere even then is not opened.
use super::*;
use bevy::{ecs::system::SystemParam, platform::collections::HashMap, ui_widgets::ScrollArea};

/// The close button of a sidebar window that has no [`WidgetFrame`].
#[derive(Component)]
pub struct DockClose;

/// The most height the rows of a docked window may take. The window stands inside this node and is
/// built again with every answer of the server, so the limit cannot stay on its own rows.
#[derive(Component)]
pub struct RowCap(pub f32);

/// The windows of a login come up one after another; they were not opened by the player.
pub const LOGIN_FRAMES: u8 = 10;
/// How long a new window is looked after: its content is laid out over the first frames.
const FRESH_FRAMES: u8 = 4;
/// How long the layout takes to follow a change: until then the heights are the old ones.
const SETTLE_FRAMES: u8 = 2;
/// The spell list keeps its frame of 3 px and its title bar.
const SPELLS_MINIMISED: f32 = 21.;

/// A window as it was on the last frame.
#[derive(Clone, Copy)]
pub struct Place {
    pub dock: Dock,
    pub minimised: bool,
    pub height: f32,
    /// A window with a [`WidgetFrame`]; the others are built again when their content changes.
    pub framed: bool,
}

/// The window that needs room.
#[derive(Clone, Copy)]
pub struct Fresh {
    pub entity: Entity,
    left: u8,
    /// The player opened it. Else its content only got longer.
    pub opened: bool,
}

#[derive(Default)]
pub struct Watch {
    pub generation: Option<u64>,
    pub login: u8,
    pub settle: u8,
    /// Frames in which a new tracker still stands for one that is gone.
    pub gone: u8,
    /// The windows on show.
    pub seen: HashMap<Entity, Place>,
    pub fresh: Option<Fresh>,
}

impl Watch {
    /// The window that was opened and the one that only got longer since the last frame.
    pub fn changed(&mut self, now: &HashMap<Entity, Place>) -> (Option<Entity>, Option<Entity>) {
        // A tracker that is built again is a new entity. It has its height in the frame in which
        // the old one is gone or in the next one.
        if self
            .seen
            .iter()
            .any(|(entity, place)| !place.framed && !now.contains_key(entity))
        {
            self.gone = 2;
        }
        let (mut opened, mut grown) = (None, None);
        for (entity, place) in now.iter().filter(|(_, place)| !place.minimised) {
            match self.seen.get(entity) {
                Some(before) if before.dock == place.dock && !before.minimised => {
                    if !place.framed && place.height > before.height + 1. {
                        grown = Some(*entity);
                    }
                }
                None if self.gone > 0 && !place.framed => grown = Some(*entity),
                _ => opened = Some(*entity),
            }
        }
        self.gone = self.gone.saturating_sub(1);
        (opened, grown)
    }
}

/// One window of a column.
pub struct Item {
    pub entity: Entity,
    pub widget: Option<Widget>,
    pub minimised: bool,
    pub height: f32,
    /// The rows that can be made lower: node, height now, least height.
    pub rows: Option<(Entity, f32, f32)>,
    /// The height when it is minimised, for a window that can be.
    pub folded: Option<f32>,
    /// The close button of a window that cannot be minimised.
    pub close: Option<Entity>,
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
    spell_lists: Query<'w, 's, (), With<super::super::spell_dock_state::Root>>,
    spells: Option<ResMut<'w, super::super::spell_dock_state::Dock>>,
    scrolled: Query<'w, 's, (&'static ComputedNode, &'static mut ScrollPosition), With<WidgetPane>>,
}

impl Columns<'_, '_> {
    pub fn height(&self, entity: Entity) -> f32 {
        self.computed
            .get(entity)
            .map_or(0., |node| node.size().y * node.inverse_scale_factor)
    }

    /// The height that the windows of a column share: its fill pane always keeps two border lines.
    fn room(&self, pane: Entity) -> f32 {
        self.height(pane) - 2.
    }

    pub fn close(&self, entity: Entity) -> Option<Entity> {
        self.children
            .iter_descendants(entity)
            .find(|part| self.closes.contains(*part))
    }

    /// A column that no longer overflows forgets how far it was scrolled. The layout only limits
    /// the stored value, so the top windows would be gone again with the next long window.
    fn rewind(&mut self, pane: Entity) {
        if let Ok((node, mut position)) = self.scrolled.get_mut(pane)
            && position.y > 0.
            // Rounded heights can add up to a little more than the column.
            && node.content_size().y <= node.size().y + 2.
        {
            position.y = 0.;
        }
    }

    /// The windows without a [`WidgetFrame`] of a hidden column go back to the right one, as
    /// `SidebarWidgets::set_sidebar` moves the framed windows.
    fn rescue(&self, commands: &mut Commands, state: &SidebarWidgets) {
        let Some(sidebar) = self.sidebar.as_deref() else {
            return;
        };
        for pane in [
            (!state.extra).then_some(sidebar.extra_widgets),
            (!state.left).then_some(sidebar.left_widgets),
            (!state.left_inner).then_some(sidebar.left_inner_widgets),
        ]
        .into_iter()
        .flatten()
        {
            for child in self.children.get(pane).into_iter().flatten().copied() {
                if !self.fills.contains(child) && !self.frames.contains(child) {
                    commands.entity(sidebar.right_widgets).add_child(child);
                }
            }
        }
    }

    /// Scrolls the column to a window that stays open without room for it.
    fn reveal(&mut self, pane: Entity, top: f32, height: f32) {
        if let Ok((node, mut position)) = self.scrolled.get_mut(pane) {
            let room = node.size().y * node.inverse_scale_factor;
            if top < position.y {
                position.y = top;
            } else if top + height > position.y + room {
                position.y = (top + height - room).min(top);
            }
        }
    }

    fn panes(&self, state: &SidebarWidgets) -> Vec<(Dock, Entity)> {
        let Some(sidebar) = self.sidebar.as_deref() else {
            return Vec::new();
        };
        [
            (Dock::Right, true, sidebar.right_widgets),
            (Dock::Extra, state.extra, sidebar.extra_widgets),
            (Dock::Left, state.left, sidebar.left_widgets),
            (
                Dock::LeftInner,
                state.left_inner,
                sidebar.left_inner_widgets,
            ),
        ]
        .into_iter()
        .filter(|(_, shown, _)| *shown)
        .map(|(dock, _, pane)| (dock, pane))
        .collect()
    }

    pub fn items(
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
                let spells = self.spell_lists.contains(entity);
                let rows = self
                    .children
                    .iter_descendants(entity)
                    // The spell list has a fixed height.
                    .filter(|_| !spells)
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
                        .is_some_and(|entry| entry.minimised)
                        || spells && self.spells.as_deref().is_some_and(|dock| dock.minimised),
                    // The window in the player's hand takes no room of the column.
                    height: if carried { 0. } else { height },
                    rows,
                    folded: if spells {
                        Some(SPELLS_MINIMISED)
                    } else {
                        widget.map(|_| MINIMISED)
                    },
                    close: if widget.is_none() && !spells {
                        self.close(entity)
                    } else {
                        None
                    },
                })
            })
            .collect()
    }
}

/// What makes room for the new window.
#[derive(Debug, PartialEq)]
pub enum Change {
    Rows(usize, f32),
    Minimise(usize),
    Close(usize),
}

/// The changes that make `fresh` fit into `room`, or nothing when it cannot.
pub fn plan(items: &[Item], fresh: usize, room: f32) -> Option<Vec<Change>> {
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
    // It is minimised or closed instead of made lower, so its rows keep their height for later.
    let replace = |changes: &mut Vec<Change>, index: usize, item: &Item| {
        let before = changes.len();
        changes.retain(|change| !matches!(change, Change::Rows(other, _) if *other == index));
        if before == changes.len() {
            item.height
        } else {
            item.height - item.spare()
        }
    };
    for index in others() {
        if over < 1. {
            return Some(changes);
        }
        let Some(item) = items.get(index).filter(|item| !item.minimised) else {
            continue;
        };
        if let Some(folded) = item.folded {
            over -= (replace(&mut changes, index, item) - folded).max(0.);
            changes.push(Change::Minimise(index));
        }
    }
    for index in others() {
        if over < 1. {
            return Some(changes);
        }
        if let Some(item) = items.get(index).filter(|item| item.close.is_some()) {
            over -= replace(&mut changes, index, item);
            changes.push(Change::Close(index));
        }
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
    mut columns: Columns,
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
    columns.rescue(&mut commands, &state);
    let docks = columns.panes(&state);
    let mut shown: Vec<_> = docks
        .into_iter()
        .map(|(dock, pane)| {
            let items = columns.items(&state, panes.as_deref(), pane);
            (dock, pane, items)
        })
        .collect();
    for (_, pane, _) in &shown {
        columns.rewind(*pane);
    }
    let now: HashMap<Entity, Place> = shown
        .iter()
        .flat_map(|(dock, _, items)| {
            items.iter().map(move |item| {
                (
                    item.entity,
                    Place {
                        dock: *dock,
                        minimised: item.minimised,
                        height: item.height,
                        framed: item.widget.is_some(),
                    },
                )
            })
        })
        .collect();
    if now.is_empty() {
        return;
    }
    let (opened, grown) = watch.changed(&now);
    watch.seen = now;
    if watch.login > 0 {
        watch.login -= 1;
        return;
    }
    if let Some(entity) = opened {
        watch.fresh = Some(Fresh {
            entity,
            left: FRESH_FRAMES,
            opened: true,
        });
    } else if let Some(entity) = grown {
        // The content of a window that was just opened belongs to its opening.
        let opened = watch.fresh.is_some_and(|fresh| {
            fresh.opened && (fresh.entity == entity || !watch.seen.contains_key(&fresh.entity))
        });
        if opened || watch.fresh.is_none_or(|fresh| !fresh.opened) {
            watch.fresh = Some(Fresh {
                entity,
                left: FRESH_FRAMES,
                opened,
            });
        }
    }
    if watch.settle > 0 {
        watch.settle -= 1;
        return;
    }
    let Some(Fresh {
        entity,
        left,
        opened,
    }) = watch.fresh
    else {
        return;
    };
    watch.fresh = (left > 1).then_some(Fresh {
        entity,
        left: left - 1,
        opened,
    });
    let Some(at) = shown
        .iter()
        .position(|(_, _, items)| items.iter().any(|item| item.entity == entity))
    else {
        return;
    };
    let free = |pane: Entity, items: &[Item]| {
        columns.room(pane) - items.iter().map(|item| item.height).sum::<f32>()
    };
    let (_, pane, items) = &shown[at];
    let room = columns.room(*pane);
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
        .filter(|_| opened)
        .find(|(index, (_, pane, items))| *index != at && free(*pane, items) >= height)
        .map(|(_, column)| column)
    {
        if let Some(widget) = widget {
            state.place(widget, *dock, None);
        } else {
            commands.entity(*pane).add_child(entity);
        }
        watch.seen.insert(
            entity,
            Place {
                dock: *dock,
                minimised: false,
                height,
                framed: widget.is_some(),
            },
        );
        watch.fresh = None;
        return;
    }
    let (dock, pane, mut items) = shown.swap_remove(at);
    if !opened {
        // Longer content is no reason to close what the player opened.
        for item in &mut items {
            item.close = None;
        }
    }
    let Some(changes) = plan(&items, fresh, room) else {
        if left > 1 || !opened {
            return;
        }
        match widget {
            // A container stays open: the server already shows it, and its column scrolls. So
            // does an added battle list, which would lose its settings.
            Some(Widget::Container(_) | Widget::BattleExtra(_)) => {}
            Some(widget) => return close(&mut owner, &mut state, widget),
            None => {
                if let Some(button) = columns.close(entity) {
                    commands.trigger(Activate { entity: button });
                    return;
                }
            }
        }
        let top: f32 = items[..fresh].iter().map(|item| item.height).sum();
        columns.reveal(pane, top, height);
        return;
    };
    if !changes.is_empty() {
        watch.settle = SETTLE_FRAMES;
    }
    for change in changes {
        match change {
            Change::Minimise(index) => {
                let item = &items[index];
                if let Some(widget) = item.widget {
                    if let Some(entry) = state.entry_mut(widget) {
                        entry.minimised = true;
                    }
                } else if let Some(spells) = columns.spells.as_deref_mut() {
                    spells.minimised = true;
                }
                watch.seen.insert(
                    item.entity,
                    Place {
                        dock,
                        minimised: true,
                        height: item.height,
                        framed: item.widget.is_some(),
                    },
                );
            }
            Change::Close(index) => {
                if let Some(button) = items[index].close {
                    commands.trigger(Activate { entity: button });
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
                    if !whole {
                        commands.entity(item.entity).try_insert(RowCap(height));
                    }
                    if let Ok(mut node) = nodes.get_mut(part) {
                        node.max_height = px(height);
                    }
                }
            }
        }
    }
}
