//! Tibia Global sidebar widget chrome (SidebarWidget.qml): a 15 px title bar with the title, a
//! 12x12 minimise and close button and drag-to-move, a 4 px border, a 19 px minimised height
//! and a bottom edge that resizes the content. Widgets live in the widget pane of a sidebar
//! column; the 9x27 arrows beside the game window add and remove the optional sidebars.
use super::{
    super::{
        owner::HostOwner,
        ui::{
            Skins,
            window_layout::{Scaled, WindowId, WindowLayouts},
        },
    },
    art,
    modal::ModalGuard,
};
use bevy::{
    picking::{
        events::{PointerCancel, PointerDrag, PointerDragEnd, PointerDragStart},
        pointer::{PointerButton, PointerId},
    },
    prelude::*,
    ui_widgets::{Activate, Button},
};
use containers::{ContainerPanes, ContainerPart, Part};
use oteryn_client_ui_bevy as source;

pub mod containers;
pub mod context_menu;
pub mod dock;
pub mod float;
pub mod heights;
pub mod room;
pub mod scroll;
pub mod widget;

/// These actions stay accessible when the list is scrolled or its filters are hidden.
#[derive(Component, Clone, Copy)]
pub enum BattleHeader {
    Menu,
    Filters,
}

/// SidebarWidget.qml geometry.
pub const HEADER: f32 = 15.;

#[derive(Component)]
pub struct BattleFilterHost;
pub const BORDER: f32 = 4.;
/// The titles of the original: the battle list stands out from the other widgets.
const TITLE_MAIN: Color = Color::srgb(223. / 255., 223. / 255., 223. / 255.);
const TITLE: Color = Color::srgb(144. / 255., 144. / 255., 144. / 255.);
pub const MINIMISED: f32 = 19.;
pub const MIN_CONTENT: f32 = 38.;
pub const MAX_CONTENT: f32 = 600.;
/// The add and remove sidebar arrows beside the game window.
pub(super) const ARROW: Vec2 = Vec2::new(9., 27.);

/// A sidebar column (left, second right or right).
#[derive(Component)]
pub struct Column;
/// The dockable widget pane of a column.
#[derive(Component)]
pub(super) struct WidgetPane;
/// The fill pane that closes every widget pane.
#[derive(Component)]
pub struct FillPane;

/// The dockable widgets with chrome.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Widget {
    BattleList,
    Containers,
    Skills,
    Vip,
    AnalyticsSelector,
    /// The window of one open container, by its number.
    Container(u8),
}
/// The column a widget is docked in.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dock {
    Left,
    Extra,
    Right,
}
/// The side of the game window an arrow pair sits on: left adds the left sidebar, right
/// adds the second right sidebar.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Left,
    Right,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Entry {
    pub widget: Widget,
    pub dock: Dock,
    pub open: bool,
    pub minimised: bool,
    pub height: Option<f32>,
    /// Floating in its own window instead of its dock.
    pub floating: bool,
    /// A container window got its first place already and is only moved by the player.
    pub placed: bool,
    /// A locked container window cannot be dragged.
    pub locked: bool,
}
/// The open set, order, dock, minimised state and content height of every widget, and the
/// optional sidebars.
#[derive(Resource, Clone, Debug)]
pub struct SidebarWidgets {
    pub entries: Vec<Entry>,
    pub left: bool,
    pub extra: bool,
    /// The regions (minimap, chat) floating in their own window.
    pub floating: Vec<&'static str>,
    pub placements: Vec<(Widget, Dock, Option<Widget>)>,
    pub reset_pending: bool,
    pub saved_revision: Option<std::sync::Arc<[u8]>>,
}
impl SidebarWidgets {
    #[cfg(feature = "live-ui")]
    pub fn preview_layout(&mut self) {
        self.set_sidebar(Side::Left, true);
        self.set_sidebar(Side::Right, true);
        self.set_open(Widget::AnalyticsSelector, false);
        // Include the offline training line and all eight progress bars.
        for (widget, height) in [(Widget::Skills, 372.), (Widget::Vip, 150.)] {
            self.place(widget, Dock::Extra, None);
            self.set_open(widget, true);
            if let Some(entry) = self.entry_mut(widget) {
                entry.height = Some(height);
            }
        }
    }

    pub fn entry(&self, widget: Widget) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.widget == widget)
    }
    pub fn entry_mut(&mut self, widget: Widget) -> Option<&mut Entry> {
        self.entries.iter_mut().find(|entry| entry.widget == widget)
    }
    /// Opens a closed widget (restoring it if minimised) or closes an open one.
    pub fn toggle(&mut self, widget: Widget) -> bool {
        let Some(entry) = self.entry_mut(widget) else {
            return false;
        };
        entry.open = !entry.open || entry.minimised;
        entry.minimised = false;
        entry.open
    }
    pub fn set_open(&mut self, widget: Widget, open: bool) {
        if let Some(entry) = self.entry_mut(widget) {
            entry.open = open;
            entry.minimised &= open;
        }
    }
    /// Moves `widget` into `dock` before `before` (or to the end of the dock).
    pub fn place(&mut self, widget: Widget, dock: Dock, before: Option<Widget>) {
        let Some(index) = self.entries.iter().position(|entry| entry.widget == widget) else {
            return;
        };
        let prev_dock = self.entries[index].dock;
        self.entries[index].dock = dock;
        self.entries[index].floating = false;
        self.entries[index].placed = matches!(widget, Widget::Container(_));
        let at = self.reorder(index, dock, before);
        if index != at || dock != prev_dock {
            self.placements.push((widget, dock, before));
        }
    }

    fn reorder(&mut self, index: usize, dock: Dock, before: Option<Widget>) -> usize {
        let entry = self.entries.remove(index);
        let at = before
            .and_then(|before| self.entries.iter().position(|entry| entry.widget == before))
            .or_else(|| {
                self.entries
                    .iter()
                    .rposition(|entry| entry.dock == dock)
                    .map(|index| index + 1)
            })
            .unwrap_or(self.entries.len());
        self.entries.insert(at, entry);
        at
    }
    /// Shows or hides an optional sidebar; the widgets of a removed sidebar go back to the
    /// right sidebar.
    pub fn set_sidebar(&mut self, side: Side, shown: bool) {
        let dock = match side {
            Side::Left => {
                self.left = shown;
                Dock::Left
            }
            Side::Right => {
                self.extra = shown;
                Dock::Extra
            }
        };
        if !shown {
            for entry in &mut self.entries {
                if entry.dock == dock {
                    entry.dock = Dock::Right;
                }
            }
        }
    }
}

/// The outer node of a widget.
#[derive(Component, Clone, Copy)]
pub struct WidgetFrame(pub Widget);
#[derive(Component, Clone, Copy)]
pub struct Body(pub Widget);
#[derive(Component, Clone, Copy)]
pub struct Handle(pub Widget);
#[derive(Component, Clone, Copy)]
pub struct TitleBar {
    pub widget: Widget,
    pub pointer: Option<PointerId>,
}
#[derive(Component, Clone, Copy)]
pub struct Resize {
    pub widget: Widget,
    gesture: Option<(PointerId, f32)>,
}
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub enum TitleButton {
    /// Locks a container window in its place or frees it again.
    Lock(Widget),
    Float(Widget),
    Minimise(Widget),
    Close(Widget),
}
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub struct SidebarArrow {
    pub side: Side,
    pub add: bool,
}

#[cfg(feature = "live-ui")]
#[derive(Component)]
pub struct PreviewTracker;

#[cfg(feature = "live-ui")]
#[path = "hud_preview_order.rs"]
mod preview_order;

// Open the actual panel owners once. Their normal close/toggle controls stay authoritative.
#[cfg(feature = "live-ui")]
fn open_preview_trackers(owner: NonSend<HostOwner>, mut prey: ResMut<super::PreyTracker>) {
    let Some(play) = &owner.play else { return };
    play.link.open_quest_tracker();
    play.link.open_imbue_tracker();
    prey.visible = Some(owner.generation());
}

#[cfg(feature = "live-ui")]
fn dock_preview_trackers(
    mut commands: Commands,
    sidebar: Option<Res<super::Sidebar>>,
    layout: Res<SidebarWidgets>,
    trackers: Query<(Entity, Option<&ChildOf>), With<PreviewTracker>>,
) {
    let Some(sidebar) = sidebar else { return };
    let pane = if layout.extra {
        sidebar.extra_widgets
    } else if layout.left {
        sidebar.left_widgets
    } else {
        sidebar.right_widgets
    };
    for (entity, parent) in &trackers {
        if parent.map(ChildOf::parent) != Some(pane) {
            commands.entity(pane).add_child(entity);
        }
    }
}

pub fn install(app: &mut App) {
    #[cfg(feature = "live-ui")]
    {
        use crate::bevy_shell::preview_mode::Preview;
        app.add_systems(
            PostStartup,
            open_preview_trackers.run_if(resource_exists::<Preview>),
        )
        .add_systems(
            PostUpdate,
            dock_preview_trackers
                .before(bevy::ui::UiSystems::Prepare)
                .run_if(resource_exists::<Preview>),
        );
    }
    app.add_systems(PreStartup, super::viewport::install_sidebar_skin);
    art::install(app);
    app.add_message::<bevy::input::keyboard::KeyboardInput>()
        .init_resource::<SidebarWidgets>()
        .init_resource::<dock::Persistence>()
        .init_resource::<containers::ContainerPanes>()
        .add_message::<bevy::window::WindowResized>()
        .add_systems(PostUpdate, context_menu::close)
        .add_systems(Last, dock::persist)
        .add_systems(
            Update,
            (
                context_menu::layout,
                sidebar_arrows,
                scroll::repeat,
                scroll::shade,
                (
                    containers::place,
                    project,
                    float::project,
                    (containers::locks, containers::minimise_icons),
                    room::fit,
                )
                    .chain(),
                float::escape,
                super::super::ui::toolbar::grid::project,
            ),
        )
        .add_observer(activate)
        .add_observer(dock::reset)
        .add_observer(float::toggle)
        .add_observer(cancel);
}

/// Wraps `content` in the chrome of `widget`; returns the outer node.
pub fn frame(
    commands: &mut Commands,
    skins: &Skins,
    widget: Widget,
    content: Entity,
    panel_skin: bevy::asset::Handle<Image>,
) -> Entity {
    let outer = commands
        .spawn((
            WidgetFrame(widget),
            crate::bevy_shell::ui::toolbar::widget_styles::DockHeight,
            Name::new(widget.title()),
            WindowId(widget.window_id()),
            Scaled::default(),
            source::frame(panel_skin, [BORDER, HEADER + 2., BORDER, BORDER]),
            crate::bevy_shell::local_art::skin::Dress::Widget,
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                flex_direction: FlexDirection::Column,
                padding: UiRect::horizontal(px(BORDER)),
                overflow: Overflow::clip(),
                ..default()
            },
        ))
        .id();
    let bar = commands
        .spawn((
            BorderColor::all(Color::srgb_u8(25, 25, 24)),
            TitleBar {
                widget,
                pointer: None,
            },
            Node {
                width: percent(100.),
                height: px(HEADER),
                // Two rows of frame edge, twelve of buttons, one dividing line.
                padding: UiRect::top(px(2.)),
                border: UiRect::bottom(px(1.)),
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                ..default()
            },
        ))
        .observe(move_start)
        .observe(carry::follow)
        .observe(move_end)
        .observe(containers::title_click)
        .id();
    let container = match widget {
        Widget::Container(view) => Some(view),
        _ => None,
    };
    let badge = match widget {
        Widget::BattleList => "widget-battle",
        Widget::Containers | Widget::Container(_) => "widget-container",
        Widget::Skills => "widget-skills",
        Widget::Vip => "control-vip",
        Widget::AnalyticsSelector => "control-analysers",
    };
    if let Some(view) = container {
        containers::holder(commands, bar, view, Part::Icon);
    } else {
        let icon = art::fixed(commands, &skins.font, badge, Vec2::splat(12.));
        commands.entity(icon).try_insert(Pickable::IGNORE);
        commands.entity(bar).add_child(icon);
    }
    let font = source::font(skins.font.clone(), false);
    let title = commands
        .spawn((
            source::text(oteryn_client_ui::localization::tr(widget.title()), font),
            Node {
                flex_grow: 1.,
                min_width: px(0.),
                // The line is a row taller than the buttons: capitals keep two rows above them.
                margin: UiRect::new(px(4.), px(2.), px(-1.), px(0.)),
                overflow: Overflow::clip_x(),
                ..default()
            },
        ))
        .id();
    commands.entity(title).try_insert((
        Pickable::IGNORE,
        TextColor(if widget == Widget::BattleList {
            TITLE_MAIN
        } else {
            TITLE
        }),
    ));
    commands.entity(bar).add_child(title);
    if let Some(view) = container {
        commands
            .entity(title)
            .try_insert(ContainerPart(view, Part::Title));
        let lock = art::fixed(commands, &skins.font, "widget-lock", Vec2::splat(12.));
        commands
            .entity(lock)
            .try_insert((TitleButton::Lock(widget), Button));
        commands.entity(bar).add_child(lock);
        containers::holder(commands, bar, view, Part::Tools);
    }
    // A container leaves its sidebar only by dragging.
    if container.is_none() {
        let float = art::fixed(commands, &skins.font, "widget-float", Vec2::splat(12.));
        commands
            .entity(float)
            .try_insert((TitleButton::Float(widget), Button));
        commands.entity(bar).add_child(float);
    }
    if widget == Widget::BattleList {
        for (marker, key, label) in [
            (BattleHeader::Menu, "battle-sort", "Battle list menu"),
            (
                BattleHeader::Filters,
                "battle-fold",
                "Toggle battle filters",
            ),
        ] {
            let slot = art::spawn(
                commands,
                &skins.font,
                key,
                if key == "battle-sort" { "=" } else { "v" },
                Vec2::splat(12.),
            );
            commands
                .entity(slot)
                .try_insert((
                    marker,
                    Button,
                    bevy::input_focus::tab_navigation::TabIndex(0),
                ))
                .entry::<bevy::a11y::AccessibilityNode>()
                .and_modify(move |mut node| node.set_label(label));
            commands.entity(bar).add_child(slot);
        }
    }
    for (button, key) in [
        (TitleButton::Minimise(widget), "widget-minimise"),
        (TitleButton::Close(widget), "widget-close"),
    ] {
        // The inventory binds the close button of a container to the container it shows.
        if let (Some(view), TitleButton::Close(_)) = (container, button) {
            containers::holder(commands, bar, view, Part::Close);
            continue;
        }
        let slot = art::fixed(commands, &skins.font, key, Vec2::splat(12.));
        commands.entity(slot).try_insert((button, Button));
        if matches!(button, TitleButton::Minimise(_)) {
            commands
                .entity(slot)
                .entry::<Node>()
                .and_modify(|mut node| node.margin.left = px(4.));
        }
        commands.entity(bar).add_child(slot);
    }
    let scrollable = matches!(
        widget,
        Widget::BattleList
            | Widget::Skills
            | Widget::Vip
            | Widget::AnalyticsSelector
            | Widget::Container(_)
    );
    let body = commands
        .spawn((
            Body(widget),
            Node {
                width: percent(100.),
                flex_direction: FlexDirection::Column,
                padding: UiRect::right(px(if scrollable {
                    super::otui::SCROLL_W
                } else {
                    0.
                })),
                overflow: Overflow::scroll_y(),
                height: widget.content_height().map_or(Val::Auto, px),
                ..default()
            },
            bevy::ui_widgets::ScrollArea,
        ))
        .id();
    // The filter panel and the creature viewport are siblings in battle.otui.
    // Keep the resize handle on the whole body, including the pinned filters.
    let scroll_target = if widget == Widget::BattleList {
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
                BattleFilterHost,
                Node {
                    width: percent(100.),
                    min_height: px(0.),
                    flex_direction: FlexDirection::Column,
                    flex_shrink: 1.,
                    ..default()
                },
            ))
            .id();
        let rows = commands
            .spawn((
                // `battle::menu` opens here instead of the window menu.
                crate::bevy_shell::ui::window_layout::ContentMenu,
                bevy::ui_widgets::ScrollArea,
                Node {
                    width: percent(100.),
                    flex_basis: px(22.),
                    flex_grow: 1.,
                    flex_shrink: 0.,
                    min_height: px(22.),
                    padding: UiRect {
                        top: px(super::otui::BATTLE_FIRST + super::otui::BATTLE_TOP),
                        right: px(super::otui::SCROLL_W),
                        ..default()
                    },
                    flex_direction: FlexDirection::Column,
                    overflow: Overflow::scroll_y(),
                    ..default()
                },
            ))
            .id();
        commands.entity(body).add_children(&[filters, rows]);
        commands.entity(rows).add_child(content);
        rows
    } else {
        commands.entity(body).add_child(content);
        body
    };
    let handle = commands
        .spawn((
            Handle(widget),
            Resize {
                widget,
                gesture: None,
            },
            Name::new("Resize widget"),
            Node {
                width: percent(100.),
                height: px(BORDER),
                flex_shrink: 0.,
                ..default()
            },
        ))
        .observe(resize_start)
        .observe(resize)
        .observe(resize_end)
        .id();
    commands.entity(outer).add_children(&[bar, body]);
    if let Some(view) = container {
        commands.entity(body).try_insert((
            ContainerPart(view, Part::Body),
            Name::new(format!("inventory.container.{view}.body")),
        ));
        commands
            .entity(content)
            .try_insert(ContainerPart(view, Part::Content));
        containers::holder(commands, outer, view, Part::Pages);
    }
    commands.entity(outer).add_child(handle);
    if scrollable {
        scroll::spawn(commands, outer, Some(widget), scroll_target);
    }
    outer
}

/// The arrow pair on one side of the game window.
pub fn arrows(commands: &mut Commands, skins: &Skins, side: Side) -> Entity {
    let strip = commands
        .spawn(Node {
            width: px(ARROW.x),
            height: percent(100.),
            flex_shrink: 0.,
            flex_direction: FlexDirection::Column,
            row_gap: px(2.),
            ..default()
        })
        .id();
    for add in [true, false] {
        let key = if add == (side == Side::Left) {
            "sidebar-add"
        } else {
            "sidebar-remove"
        };
        let slot = art::fixed(commands, &skins.font, key, ARROW);
        commands
            .entity(slot)
            .try_insert((SidebarArrow { side, add }, Button));
        commands.entity(strip).add_child(slot);
    }
    strip
}

/// `updateSidePanelButtons`: an arrow that has nothing to add or to remove is dimmed and dead.
fn sidebar_arrows(
    mut commands: Commands,
    state: Res<SidebarWidgets>,
    mut arrows: Query<(
        Entity,
        &SidebarArrow,
        &mut ImageNode,
        Has<bevy::ui::InteractionDisabled>,
    )>,
) {
    for (entity, arrow, mut image, disabled) in &mut arrows {
        let shown = match arrow.side {
            Side::Left => state.left,
            Side::Right => state.extra,
        };
        let dead = arrow.add == shown;
        let color = Color::WHITE.with_alpha(if dead { 0.4 } else { 1. });
        // A picture that is not loaded yet is transparent.
        if image.color.alpha() > 0. && image.color != color {
            image.color = color;
        }
        if dead == disabled {
            continue;
        }
        if dead {
            commands
                .entity(entity)
                .try_insert(bevy::ui::InteractionDisabled);
        } else {
            commands
                .entity(entity)
                .try_remove::<bevy::ui::InteractionDisabled>();
        }
    }
}

/// Whether `widget` is shown: its own open flag and, for battle, VIP and containers, the
/// settings panel that the control buttons toggle.
pub fn shown(
    owner: &HostOwner,
    state: &SidebarWidgets,
    panes: Option<&ContainerPanes>,
    widget: Widget,
) -> bool {
    if let Widget::Container(view) = widget {
        return panes.is_some_and(|panes| panes.views.contains_key(&view));
    }
    if widget == Widget::Containers && panes.is_some_and(|panes| panes.idle) {
        return false;
    }
    let Some(entry) = state.entry(widget) else {
        return false;
    };
    entry.open
        && widget.panel().is_none_or(|id| {
            owner.settings.preferences.panel_visible(id)
                || id == "vip"
                    && owner
                        .play
                        .as_ref()
                        .is_some_and(|play| play.link.vip_is_open())
        })
}

pub fn activate(
    event: On<Activate>,
    buttons: Query<&TitleButton>,
    arrows: Query<&SidebarArrow>,
    guard: ModalGuard,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<SidebarWidgets>,
) {
    if !guard.allows(event.entity) || owner.input_locked() {
        return;
    }
    if let Ok(arrow) = arrows.get(event.entity) {
        state.set_sidebar(arrow.side, arrow.add);
        return;
    }
    let Ok(button) = buttons.get(event.entity) else {
        return;
    };
    match *button {
        TitleButton::Lock(widget) => {
            if let Some(entry) = state.entry_mut(widget) {
                entry.locked = !entry.locked;
            }
        }
        TitleButton::Float(widget) => {
            if let Some(entry) = state.entry_mut(widget) {
                entry.floating = !entry.floating;
                entry.minimised = false;
            }
        }
        TitleButton::Minimise(widget) => {
            if let Some(entry) = state.entry_mut(widget) {
                entry.minimised = !entry.minimised;
            }
        }
        TitleButton::Close(widget) => close(&mut owner, &mut state, widget),
    }
}
/// Battle and VIP close through the same owner the control buttons use, so the VIP
/// subscription ends and the setting is saved.
pub fn close(owner: &mut HostOwner, state: &mut SidebarWidgets, widget: Widget) {
    if let Widget::Container(view) = widget {
        containers::close(owner, view);
    } else if let Some(id @ ("battle" | "vip")) = widget.panel() {
        if owner.settings.preferences.panel_visible(id)
            || owner
                .play
                .as_ref()
                .is_some_and(|play| id == "vip" && play.link.vip_is_open())
        {
            super::super::ui::toolbar::open_toolbar(owner, super::super::ui::Control::Panel(id));
        }
    } else {
        state.set_open(widget, false);
    }
}

pub mod carry;
pub mod drag;
use drag::{cancel, move_end, move_start, resize, resize_end, resize_start};
use heights::body_height;

/// The container content seen on the last frame.
#[derive(Default)]
struct Seen {
    views: Vec<u8>,
    panel: Option<bool>,
}
/// Whether a container or corpse was opened, a new view appeared, or the inventory panel is shown
/// again. Only that opens a closed Containers widget, so its close button stays in force.
fn containers_revealed(owner: &HostOwner, seen: &mut Seen) -> bool {
    let (views, opened): (Vec<u8>, bool) = owner
        .play
        .as_ref()
        .map_or_else(Default::default, |play| play.link.take_containers_reveal());
    let panel = owner.settings.preferences.panel_visible("inventory");
    let revealed = opened
        || views.iter().any(|id| !seen.views.contains(id))
        || panel && seen.panel == Some(false);
    *seen = Seen {
        views,
        panel: Some(panel),
    };
    revealed
}

/// Applies the widget state: open and minimised widgets, content heights, the order of every
/// widget pane and the optional sidebars.
// Disjoint node roles of one widget are updated together from one state snapshot.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    mut state: ResMut<SidebarWidgets>,
    mut seen: Local<Seen>,
    (layouts, panes): (Option<Res<WindowLayouts>>, Option<Res<ContainerPanes>>),
    sidebar: Option<Res<super::Sidebar>>,
    #[cfg(feature = "live-ui")] preview: Option<Res<crate::bevy_shell::preview_mode::Preview>>,
    #[cfg(feature = "live-ui")] names: Query<&Name>,
    styles: Option<Res<crate::bevy_shell::ui::toolbar::widget_styles::Current>>,
    frames: Query<(Entity, &WidgetFrame)>,
    mut nodes: ParamSet<(
        Query<(&WidgetFrame, &mut Node)>,
        Query<(&Body, &mut Node)>,
        Query<(&Handle, &mut Node)>,
        Query<&mut Node, With<Column>>,
    )>,
    children: Query<&Children>,
    fills: Query<(), With<FillPane>>,
    spells: Query<(), With<super::spell_dock_state::Root>>,
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
    ui_scale: Option<Res<UiScale>>,
) {
    let available = windows.single().map_or(0., |window| window.height())
        / ui_scale.as_deref().map_or(1., |scale| scale.0.max(0.01));
    if let Some(play) = &owner.play
        && play.link.take_skills_widget_open_request()
        && let Some(entry) = state.entry_mut(Widget::Skills)
    {
        entry.open = true;
        entry.minimised = false;
    }
    // A mutable access marks the dock layout changed, so it happens only on a reveal.
    if containers_revealed(&owner, &mut seen)
        && state
            .entry(Widget::Containers)
            .is_some_and(|entry| !entry.open)
    {
        state.set_open(Widget::Containers, true);
    }
    for (frame, mut node) in &mut nodes.p0() {
        let display = if shown(&owner, &state, panes.as_deref(), frame.0) {
            Display::Flex
        } else {
            Display::None
        };
        let minimised = state.entry(frame.0).is_some_and(|entry| entry.minimised);
        let height = if minimised { px(MINIMISED) } else { Val::Auto };
        let grow = if state.entry(frame.0).is_some_and(|entry| entry.floating) {
            1.
        } else {
            0.
        };
        if node.display != display || node.height != height || node.flex_grow != grow {
            node.display = display;
            node.height = height;
            node.flex_grow = grow;
        }
    }
    let compact = owner
        .play
        .as_ref()
        .and_then(|play| {
            owner
                .settings
                .preferences
                .battle_lists
                .get(play.link.active_battle_list())
        })
        .is_some_and(|list| list.filters_collapsed);
    for (body, mut node) in &mut nodes.p1() {
        let Some(entry) = state.entry(body.0) else {
            continue;
        };
        let display = if entry.minimised {
            Display::None
        } else {
            Display::Flex
        };
        let zoom = dock::zoom(layouts.as_deref(), body.0);
        let fills = entry.floating
            && layouts
                .as_deref()
                .and_then(|layouts| layouts.0.get(body.0.window_id()))
                .is_some_and(|layout| layout.size.is_some());
        let (height, grow) = if fills {
            (Val::Auto, 1.)
        } else {
            let container = containers::body(body.0, entry.height, panes.as_deref());
            (
                container.or(entry.height).map_or(Val::Auto, |height| {
                    let adjusted = if compact && body.0 == Widget::BattleList {
                        height
                    } else {
                        body_height(body.0, height, entry.floating, available)
                    };
                    px(adjusted * zoom)
                }),
                0.,
            )
        };
        // Preserve manual resizing, and the lower defaults where the sidebar has no room for these.
        let height = if !entry.floating
            && available >= heights::TALL_WINDOW
            && !entry.minimised
            && entry.height == body.0.content_height()
            && (body.0 != Widget::BattleList || !compact)
            && let Some(outer) = styles
                .as_deref()
                .and_then(|sheet| sheet.height(body.0.title()))
        {
            px((outer - HEADER - BORDER).clamp(MIN_CONTENT, MAX_CONTENT) * zoom)
        } else {
            height
        };
        if node.display != display || node.height != height || node.flex_grow != grow {
            node.display = display;
            node.height = height;
            node.flex_grow = grow;
        }
    }
    for (handle, mut node) in &mut nodes.p2() {
        let display = if state.entry(handle.0).is_some_and(|entry| entry.minimised) {
            Display::None
        } else {
            Display::Flex
        };
        if node.display != display {
            node.display = display;
        }
    }
    let Some(sidebar) = sidebar else {
        return;
    };
    let mut columns = nodes.p3();
    for (column, shown) in [(sidebar.left, state.left), (sidebar.extra, state.extra)] {
        if let Ok(mut node) = columns.get_mut(column) {
            let display = if shown { Display::Flex } else { Display::None };
            if node.display != display {
                node.display = display;
            }
        }
    }
    // `replace_children` skips the relationship hook for added children, so a widget moving
    // between panes leaves its old pane first; otherwise the old pane's replace detaches it.
    let mut replaced = Vec::with_capacity(3);
    for (pane, dock) in [
        (sidebar.left_widgets, Dock::Left),
        (sidebar.extra_widgets, Dock::Extra),
        (sidebar.right_widgets, Dock::Right),
    ] {
        let current: Vec<Entity> = children
            .get(pane)
            .map(|children| children.iter().collect())
            .unwrap_or_default();
        let mut desired: Vec<Entity> = state
            .entries
            .iter()
            .filter(|entry| entry.dock == dock && !entry.floating)
            .filter_map(|entry| {
                frames
                    .iter()
                    .find(|(_, frame)| frame.0 == entry.widget)
                    .map(|(entity, _)| entity)
            })
            .collect();
        desired.extend(
            current
                .iter()
                .filter(|entity| !frames.contains(**entity) && !fills.contains(**entity)),
        );
        if let Some(index) = desired.iter().position(|id| spells.contains(*id)) {
            let spell = desired.remove(index);
            let after = desired
                .iter()
                .position(|id| {
                    frames
                        .get(*id)
                        .is_ok_and(|(_, frame)| frame.0 == Widget::BattleList)
                })
                .map_or(0, |pos| pos + 1);
            desired.insert(after, spell);
        }
        #[cfg(feature = "live-ui")]
        if preview.is_some() && dock == Dock::Extra {
            desired.sort_by_key(|id| {
                preview_order::rank(
                    frames.get(*id).ok().map(|(_, frame)| frame.0),
                    names.get(*id).ok().map(Name::as_str),
                )
            });
        }
        desired.extend(current.iter().filter(|entity| fills.contains(**entity)));
        if desired != current {
            for arriving in desired.iter().filter(|entity| !current.contains(entity)) {
                commands.entity(*arriving).try_remove::<ChildOf>();
            }
            replaced.push((pane, desired));
        }
    }
    for (pane, desired) in replaced {
        commands.queue(move |world: &mut World| replace_live_widgets(world, pane, desired));
    }
}

// A panel may be rebuilt between projection and application of deferred commands.
fn replace_live_widgets(world: &mut World, pane: Entity, mut desired: Vec<Entity>) {
    desired.retain(|id| world.entities().contains(*id));
    if let Ok(mut parent) = world.get_entity_mut(pane) {
        parent.replace_children(&desired);
    }
}

#[cfg(test)]
mod dock_tests;
