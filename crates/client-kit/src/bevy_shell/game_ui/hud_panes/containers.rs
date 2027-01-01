//! One dock pane per open container, as `ContainerWindow` in `containers.lua` of the reference
//! client. A pane belongs to a window number of the session, so what the player opens there next
//! keeps its place, height and minimised state, also after the next login.
use super::*;
use crate::bevy_shell::ui::sheet;
use std::collections::BTreeMap;

/// The window numbers of a session and, after them, the opened corpse.
pub const CORPSE: u8 = 16;
/// The window layer id of every pane; its zoom and floating place are kept there.
const IDS: [&str; 17] = [
    "module.container.0",
    "module.container.1",
    "module.container.2",
    "module.container.3",
    "module.container.4",
    "module.container.5",
    "module.container.6",
    "module.container.7",
    "module.container.8",
    "module.container.9",
    "module.container.10",
    "module.container.11",
    "module.container.12",
    "module.container.13",
    "module.container.14",
    "module.container.15",
    "module.container.corpse",
];
pub(super) fn window_id(view: u8) -> &'static str {
    IDS.get(usize::from(view))
        .copied()
        .unwrap_or("module.container")
}
pub fn index(id: &str) -> Option<u8> {
    IDS.iter()
        .position(|known| *known == id)
        .and_then(|index| u8::try_from(index).ok())
}

/// A slot and the space after it.
pub const ROW: f32 = 37.;
/// A container has at most 255 slots.
pub(super) const RANGE: (f32, f32) = (ROW, 64. * ROW);

/// The replaceable parts of a container pane; the inventory fills them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Icon,
    Title,
    /// Lock, menu and Up, left of the pane's own buttons.
    Tools,
    Close,
    Body,
    Content,
    Pages,
}
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub struct ContainerPart(pub u8, pub Part);

/// What a pane needs to know of the container it shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Shape {
    /// The rows that held an item when it was opened: the first height.
    pub filled: u8,
    pub rows: u8,
}
/// The open containers, as the inventory last drew them.
#[derive(Resource, Default, Clone, PartialEq, Eq, Debug)]
pub struct ContainerPanes {
    pub views: BTreeMap<u8, Shape>,
    /// Every carried container has its own pane, so the `Containers` widget has nothing to show.
    pub idle: bool,
}
impl ContainerPanes {
    /// The content height of a pane: the kept one, else the filled rows, and always between
    /// one and all rows.
    pub fn height(&self, view: u8, saved: Option<f32>) -> f32 {
        let (low, high) = self.range(view);
        let filled = self
            .views
            .get(&view)
            .map_or(1., |shape| f32::from(shape.filled));
        saved.unwrap_or(filled * ROW).clamp(low, high)
    }
    fn range(&self, view: u8) -> (f32, f32) {
        let rows = self
            .views
            .get(&view)
            .map_or(1., |shape| f32::from(shape.rows.max(1)));
        (ROW, rows * ROW)
    }
}
impl Widget {
    /// The bounds a content height is kept and dragged in.
    pub(super) fn range(self, panes: Option<&ContainerPanes>) -> (f32, f32) {
        match (self, panes) {
            (Self::Container(view), Some(panes)) => panes.range(view),
            (Self::Container(_), None) => RANGE,
            _ => (MIN_CONTENT, MAX_CONTENT),
        }
    }
}
/// The body height of a container pane, or nothing for another widget.
pub fn body(widget: Widget, saved: Option<f32>, panes: Option<&ContainerPanes>) -> Option<f32> {
    match (widget, panes) {
        (Widget::Container(view), Some(panes)) => Some(panes.height(view, saved)),
        (Widget::Container(_), None) => Some(ROW),
        _ => None,
    }
}

/// An empty place for one part of the pane.
pub(super) fn holder(commands: &mut Commands, parent: Entity, view: u8, part: Part) -> Entity {
    let node = commands
        .spawn((
            ContainerPart(view, part),
            sheet::styled(
                "containers.part",
                Node {
                    flex_shrink: 0.,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            Pickable::IGNORE,
        ))
        .id();
    commands.entity(parent).add_child(node);
    node
}

/// Gives a container or an added battle list its first place: the right sidebar while it has room, else the
/// first other shown sidebar with room (`findContentPanelAvailable`).
pub fn place(
    owner: NonSend<HostOwner>,
    panes: Res<ContainerPanes>,
    sidebar: Option<Res<super::super::Sidebar>>,
    nodes: Query<(&ComputedNode, &Children)>,
    fills: Query<(), With<FillPane>>,
    mut state: ResMut<SidebarWidgets>,
) {
    let Some(sidebar) = sidebar else { return };
    let lists = if owner.play.is_some() {
        owner.settings.preferences.battle_lists.len()
    } else {
        0
    };
    let fresh: Vec<Widget> = panes
        .views
        .keys()
        .map(|view| Widget::Container(*view))
        .chain((1..lists).filter_map(Widget::of_battle_list))
        .filter(|widget| state.entry(*widget).is_some_and(|entry| !entry.placed))
        .collect();
    let mut taken = [0.; 3];
    for widget in fresh {
        let wanted = match widget {
            Widget::Container(view) => panes.height(view, None) + HEADER + BORDER,
            _ => super::super::otui::BATTLE_H,
        };
        let room = |pane: Entity| {
            let Ok((node, children)) = nodes.get(pane) else {
                return 0.;
            };
            let used: f32 = children
                .iter()
                .filter(|child| !fills.contains(*child))
                .filter_map(|child| nodes.get(child).ok())
                .map(|(node, _)| node.size().y)
                .sum();
            (node.size().y - used) * node.inverse_scale_factor
        };
        let docks = [
            (Dock::Right, true, sidebar.right_widgets),
            (Dock::Extra, state.extra, sidebar.extra_widgets),
            (Dock::Left, state.left, sidebar.left_widgets),
        ];
        let index = docks
            .iter()
            .zip(taken)
            .position(|((_, shown, pane), taken)| *shown && room(*pane) - taken >= wanted)
            .unwrap_or(0);
        taken[index] += wanted;
        let dock = docks[index].0;
        state.place(widget, dock, None);
    }
}

/// Asks the server to close the container; its answer takes the pane away.
pub fn close(owner: &HostOwner, view: u8) {
    let Some(play) = &owner.play else { return };
    let panel = play.link.container_panel();
    if view == CORPSE {
        if let Some(handle) = panel.corpse().and_then(|corpse| corpse.container_handle) {
            play.link.corpse_dismiss(handle);
        }
    } else if let Some(open) = panel
        .views
        .as_ref()
        .and_then(|views| views.views.iter().find(|open| open.view_id == view))
    {
        play.link.container_close_bound(view, open.container_handle);
    }
}

/// `UIMiniWindow:onMouseRelease` of the title bar: a double click minimises or restores.
pub(super) fn title_click(
    event: On<bevy::picking::events::PointerClick>,
    bars: Query<&TitleBar>,
    guard: ModalGuard,
    mut state: ResMut<SidebarWidgets>,
) {
    if event.button == PointerButton::Primary
        && event.count == 2
        && event.entity == event.original_event_target()
        && guard.allows(event.entity)
        && let Ok(bar) = bars.get(event.entity)
        && let Some(entry) = state.entry_mut(bar.widget)
    {
        entry.minimised = !entry.minimised;
    }
}

/// `UIMiniWindow:lock` draws a red line round the window.
pub(super) fn locks(
    mut commands: Commands,
    state: Res<SidebarWidgets>,
    frames: Query<(Entity, &WidgetFrame, Has<Outline>)>,
) {
    for (entity, frame, drawn) in &frames {
        let locked = state.entry(frame.0).is_some_and(|entry| entry.locked);
        if locked && !drawn {
            commands.entity(entity).try_insert(Outline {
                width: px(1.),
                offset: px(-1.),
                color: Color::srgb_u8(211, 60, 60),
            });
        } else if drawn && !locked {
            commands.entity(entity).remove::<Outline>();
        }
    }
}

/// `UIMiniWindow:minimize` turns the button round: it restores a minimised window.
pub(super) fn minimise_icons(
    state: Res<SidebarWidgets>,
    mut buttons: Query<(&TitleButton, &mut art::ArtSlot)>,
) {
    for (button, mut slot) in &mut buttons {
        let TitleButton::Minimise(widget) = *button else {
            continue;
        };
        let key = if state.entry(widget).is_some_and(|entry| entry.minimised) {
            "widget-maximise"
        } else {
            "widget-minimise"
        };
        if slot.key != key {
            slot.show(key);
        }
    }
}
