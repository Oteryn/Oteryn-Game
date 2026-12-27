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
use oteryn_client_ui_bevy as source;

pub(super) mod context_menu;
mod dock;
pub(in crate::bevy_shell) mod float;
pub(super) mod scroll;

/// These actions stay accessible when the list is scrolled or its filters are hidden.
#[derive(Component, Clone, Copy)]
pub(super) enum BattleHeader {
    Menu,
    Filters,
}

/// SidebarWidget.qml geometry.
pub(super) const HEADER: f32 = 15.;

#[derive(Component)]
pub(super) struct BattleFilterHost;
pub(super) const BORDER: f32 = 4.;
pub(super) const MINIMISED: f32 = 19.;
pub(super) const MIN_CONTENT: f32 = 38.;
const MAX_CONTENT: f32 = 600.;
/// The add and remove sidebar arrows beside the game window.
pub(super) const ARROW: Vec2 = Vec2::new(9., 27.);

/// A sidebar column (left, second right or right).
#[derive(Component)]
pub(in crate::bevy_shell) struct Column;
/// The dockable widget pane of a column.
#[derive(Component)]
pub(super) struct WidgetPane;
/// The fill pane that closes every widget pane.
#[derive(Component)]
pub(super) struct FillPane;

/// The dockable widgets with chrome.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::bevy_shell) enum Widget {
    BattleList,
    Containers,
    Skills,
    Vip,
    AnalyticsSelector,
}
impl Widget {
    pub(super) const ALL: [Self; 5] = [
        Self::BattleList,
        Self::Containers,
        Self::Skills,
        Self::Vip,
        Self::AnalyticsSelector,
    ];
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::BattleList => "Battle List",
            Self::Containers => "Containers",
            Self::Skills => "Skills",
            Self::Vip => "VIP",
            Self::AnalyticsSelector => "Analytics Selector",
        }
    }
    /// The initial content height of the QML widget; `None` sizes to the content.
    pub(super) fn content_height(self) -> Option<f32> {
        match self {
            Self::BattleList => Some(75.),
            Self::Skills | Self::Vip => Some(200.),
            Self::AnalyticsSelector => Some(super::otui::SELECTOR_H - HEADER - BORDER),
            Self::Containers => None,
        }
    }
    /// Tibia sidebars.json opens battleList, container, skills and vip; analysers stay closed.
    fn open_by_default(self) -> bool {
        !matches!(self, Self::AnalyticsSelector)
    }
    /// The settings panel id that also decides whether the widget is shown.
    fn panel(self) -> Option<&'static str> {
        match self {
            Self::BattleList => Some("battle"),
            Self::Vip => Some("vip"),
            Self::Containers => Some("inventory"),
            Self::Skills | Self::AnalyticsSelector => None,
        }
    }
}
/// The column a widget is docked in.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Dock {
    Left,
    Extra,
    Right,
}
/// The side of the game window an arrow pair sits on: left adds the left sidebar, right
/// adds the second right sidebar.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Side {
    Left,
    Right,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Entry {
    pub widget: Widget,
    pub dock: Dock,
    pub open: bool,
    pub minimised: bool,
    pub height: Option<f32>,
    /// Floating in its own window instead of its dock.
    pub floating: bool,
}
/// The open set, order, dock, minimised state and content height of every widget, and the
/// optional sidebars.
#[derive(Resource, Clone, Debug)]
pub(in crate::bevy_shell) struct SidebarWidgets {
    pub(super) entries: Vec<Entry>,
    pub(super) left: bool,
    pub(super) extra: bool,
    /// The regions (minimap, chat) floating in their own window.
    pub(super) floating: Vec<&'static str>,
    placements: Vec<(Widget, Dock, Option<Widget>)>,
    reset_pending: bool,
    saved_revision: Option<std::sync::Arc<[u8]>>,
}
impl SidebarWidgets {
    #[cfg(feature = "live-ui")]
    pub(in crate::bevy_shell) fn preview_layout(&mut self) {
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

    pub(super) fn entry(&self, widget: Widget) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.widget == widget)
    }
    fn entry_mut(&mut self, widget: Widget) -> Option<&mut Entry> {
        self.entries.iter_mut().find(|entry| entry.widget == widget)
    }
    /// Opens a closed widget (restoring it if minimised) or closes an open one.
    pub(in crate::bevy_shell) fn toggle(&mut self, widget: Widget) -> bool {
        let Some(entry) = self.entry_mut(widget) else {
            return false;
        };
        entry.open = !entry.open || entry.minimised;
        entry.minimised = false;
        entry.open
    }
    pub(in crate::bevy_shell) fn set_open(&mut self, widget: Widget, open: bool) {
        if let Some(entry) = self.entry_mut(widget) {
            entry.open = open;
            entry.minimised &= open;
        }
    }
    /// Moves `widget` into `dock` before `before` (or to the end of the dock).
    pub(super) fn place(&mut self, widget: Widget, dock: Dock, before: Option<Widget>) {
        let Some(index) = self.entries.iter().position(|entry| entry.widget == widget) else {
            return;
        };
        let prev_dock = self.entries[index].dock;
        self.entries[index].dock = dock;
        self.entries[index].floating = false;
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
    pub(super) fn set_sidebar(&mut self, side: Side, shown: bool) {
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
pub(super) struct WidgetFrame(pub Widget);
#[derive(Component, Clone, Copy)]
struct Body(Widget);
#[derive(Component, Clone, Copy)]
struct Handle(Widget);
#[derive(Component, Clone, Copy)]
struct TitleBar {
    widget: Widget,
    pointer: Option<PointerId>,
}
#[derive(Component, Clone, Copy)]
struct Resize {
    widget: Widget,
    gesture: Option<(PointerId, f32)>,
}
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
enum TitleButton {
    Float(Widget),
    Minimise(Widget),
    Close(Widget),
}
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct SidebarArrow {
    side: Side,
    add: bool,
}

#[cfg(feature = "live-ui")]
#[derive(Component)]
pub(super) struct PreviewTracker;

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

pub(super) fn install(app: &mut App) {
    #[cfg(feature = "live-ui")]
    {
        use crate::bevy_shell::hud_preview::Preview;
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
    art::install(app);
    app.add_message::<bevy::input::keyboard::KeyboardInput>()
        .init_resource::<SidebarWidgets>()
        .init_resource::<dock::Persistence>()
        .add_systems(Last, dock::persist)
        .add_systems(
            Update,
            (
                context_menu::layout,
                scroll::shade,
                (project, float::project).chain(),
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
pub(super) fn frame(
    commands: &mut Commands,
    skins: &Skins,
    widget: Widget,
    content: Entity,
    panel_skin: bevy::asset::Handle<Image>,
) -> Entity {
    let outer = commands
        .spawn((
            WidgetFrame(widget),
            #[cfg(feature = "live-ui")]
            crate::bevy_shell::ui::toolbar::widget_styles::DockHeight,
            Name::new(widget.title()),
            WindowId(widget.window_id()),
            Scaled::default(),
            source::frame(panel_skin, [BORDER, HEADER + 2., BORDER, BORDER]),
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
                border: UiRect::bottom(px(1.)),
                flex_shrink: 0.,
                column_gap: px(2.),
                align_items: AlignItems::Center,
                ..default()
            },
        ))
        .observe(move_start)
        .observe(move_end)
        .id();
    let badge = match widget {
        Widget::BattleList => "widget-battle",
        Widget::Containers => "widget-container",
        Widget::Skills => "widget-skills",
        Widget::Vip => "control-vip",
        Widget::AnalyticsSelector => "control-analysers",
    };
    let icon = art::fixed(commands, &skins.font, badge, Vec2::splat(12.));
    commands.entity(icon).try_insert(Pickable::IGNORE);
    commands.entity(bar).add_child(icon);
    let font = source::font(skins.font.clone(), false);
    let title = commands
        .spawn((
            source::text(oteryn_client_ui::localization::tr(widget.title()), font),
            Node {
                flex_grow: 1.,
                min_width: px(0.),
                overflow: Overflow::clip_x(),
                ..default()
            },
        ))
        .id();
    commands
        .entity(title)
        .try_insert((Pickable::IGNORE, TextColor(Color::srgb_u8(224, 222, 216))));
    commands.entity(bar).add_child(title);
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
        (TitleButton::Float(widget), "widget-float"),
        (TitleButton::Minimise(widget), "widget-minimise"),
        (TitleButton::Close(widget), "widget-close"),
    ] {
        let slot = art::fixed(commands, &skins.font, key, Vec2::splat(12.));
        commands.entity(slot).try_insert((button, Button));
        commands.entity(bar).add_child(slot);
    }
    let scrollable = matches!(
        widget,
        Widget::BattleList | Widget::Skills | Widget::Vip | Widget::AnalyticsSelector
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
    if widget == Widget::BattleList {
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
        scroll::spawn(commands, body, Some(widget), rows);
    } else {
        commands.entity(body).add_child(content);
    }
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
    commands.entity(outer).add_children(&[bar, body, handle]);
    if scrollable && widget != Widget::BattleList {
        scroll::spawn(commands, outer, Some(widget), body);
    }
    outer
}

/// The arrow pair on one side of the game window.
pub(super) fn arrows(commands: &mut Commands, skins: &Skins, side: Side) -> Entity {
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

/// Whether `widget` is shown: its own open flag and, for battle, VIP and containers, the
/// settings panel that the control buttons toggle.
fn shown(owner: &HostOwner, state: &SidebarWidgets, widget: Widget) -> bool {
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

fn activate(
    event: On<Activate>,
    buttons: Query<&TitleButton>,
    arrows: Query<&SidebarArrow>,
    guard: ModalGuard,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<SidebarWidgets>,
) {
    if !guard.allows(event.entity) || owner.modal_active() {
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
fn close(owner: &mut HostOwner, state: &mut SidebarWidgets, widget: Widget) {
    if let Some(id @ ("battle" | "vip")) = widget.panel() {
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

mod drag;
use drag::{cancel, move_end, move_start, resize, resize_end, resize_start};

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

// OTUI gives the outer size. Older profiles store a 75px body for the
// default collapsed list. Keep custom sizes and independent floating layouts.
fn body_height(widget: Widget, saved: f32, floating: bool, available: f32) -> f32 {
    if Some(saved) != widget.content_height() {
        return saved;
    }
    let outer = match widget {
        Widget::BattleList if !floating && available >= 720. => super::otui::BATTLE_H,
        Widget::Skills => super::otui::SKILLS_H,
        Widget::Vip => super::otui::VIP_H,
        Widget::AnalyticsSelector => super::otui::SELECTOR_H,
        _ => return saved,
    };
    (outer - HEADER - BORDER).max(MIN_CONTENT)
}

#[cfg(test)]
#[test]
fn selector_scroll_viewport_keeps_the_nine_standard_tools_visible() {
    let widget = Widget::AnalyticsSelector;
    let saved = widget.content_height().unwrap_or_default();
    for floating in [false, true] {
        let body = body_height(widget, saved, floating, 900.);
        let frame = HEADER + BORDER;
        assert_eq!(body + frame, 237.);
        let last_bottom = super::otui::SELECTOR_Y - HEADER + 9. * 20. + 8. * 2.;
        assert!(body >= last_bottom && body <= last_bottom + 2. + 22.);
        assert_eq!(body_height(widget, 180., floating, 900.), 180.);
    }
}

#[cfg(test)]
#[test]
fn native_height_respects_manual_heights_and_floating_battle_lists() {
    for id in [Widget::Skills, Widget::Vip] {
        assert_eq!(body_height(id, 200., false, 900.) + HEADER + BORDER, 150.);
        assert_eq!(body_height(id, 200., true, 900.) + HEADER + BORDER, 150.);
        assert_eq!(body_height(id, 189., false, 900.), 189.);
    }
    let list = Widget::BattleList;
    for viewport in [900., 1152., 1440.] {
        assert_eq!(
            body_height(list, 75., false, viewport) + HEADER + BORDER,
            166.
        );
    }
    assert_eq!(body_height(list, 75., false, 540.), 75.);
    assert_eq!(body_height(list, 99., false, 1152.), 99.);
    assert_eq!(body_height(list, 75., true, 1152.), 75.);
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
    layouts: Option<Res<WindowLayouts>>,
    sidebar: Option<Res<super::Sidebar>>,
    #[cfg(feature = "live-ui")] preview: Option<Res<crate::bevy_shell::hud_preview::Preview>>,
    #[cfg(feature = "live-ui")] names: Query<&Name>,
    #[cfg(feature = "live-ui")] styles: Option<
        Res<crate::bevy_shell::ui::toolbar::widget_styles::Current>,
    >,
    frames: Query<(Entity, &WidgetFrame)>,
    mut nodes: ParamSet<(
        Query<(&WidgetFrame, &mut Node)>,
        Query<(&Body, &mut Node)>,
        Query<(&Handle, &mut Node)>,
        Query<&mut Node, With<Column>>,
    )>,
    children: Query<&Children>,
    fills: Query<(), With<FillPane>>,
    spells: Query<(), With<super::spell_dock::Root>>,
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
        let display = if shown(&owner, &state, frame.0) {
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
            (
                entry.height.map_or(Val::Auto, |height| {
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
        #[cfg(feature = "live-ui")]
        let height = if !entry.floating
            && !entry.minimised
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
#[path = "hud_panes_context_menu_tests.rs"]
mod context_menu_tests;
#[cfg(test)]
#[path = "hud_panes_tests.rs"]
pub(super) mod tests;

#[test]
fn dock_survives_widget_despawn_before_apply() {
    let mut world = World::new();
    let pane = world.spawn_empty().id();
    let old = world.spawn_empty().id();
    let keep = world.spawn_empty().id();
    world.despawn(old);
    let unrelated = world.spawn_empty().id();
    replace_live_widgets(&mut world, pane, vec![old, keep]);
    assert_eq!(world.get::<ChildOf>(keep).map(ChildOf::parent), Some(pane));
    assert!(world.get::<ChildOf>(unrelated).is_none());
    world.despawn(pane);
    replace_live_widgets(&mut world, pane, vec![unrelated]);
}

#[cfg(all(test, feature = "live-ui"))]
#[test]
fn preview_dock_preserves_tracker_controls_and_fits_full_skill_rows()
-> Result<(), Box<dyn std::error::Error>> {
    let mut host = HostOwner::new(None)?;
    let (link, _commands, _outbox) = crate::play::play_channel();
    host.preview_hud(link)?;
    let generation = host.generation();
    let mut app = App::new();
    app.insert_non_send(host)
        .init_resource::<super::PreyTracker>()
        .add_systems(PostStartup, open_preview_trackers);
    app.update();
    let host = app.world().non_send::<HostOwner>();
    let link = &host.play.as_ref().ok_or("play")?.link;
    assert!(link.quest_tracker_visible());
    assert!(link.imbue_panel().tracker_open);
    assert_eq!(
        app.world().resource::<super::PreyTracker>().visible,
        Some(generation)
    );
    link.quest_close_tracker();
    link.imbue_tracker_close();
    app.world_mut()
        .resource_mut::<super::PreyTracker>()
        .toggle(generation);
    app.update();
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    assert!(!link.quest_tracker_visible());
    assert!(!link.imbue_panel().tracker_open);
    assert!(
        app.world()
            .resource::<super::PreyTracker>()
            .visible
            .is_none()
    );
    let mut layout = SidebarWidgets::default();
    layout.preview_layout();
    assert!(layout.left && layout.extra);
    assert_eq!(
        layout.entry(Widget::Skills).and_then(|e| e.height),
        Some(372.)
    );
    assert!(
        layout
            .entry(Widget::AnalyticsSelector)
            .is_some_and(|e| !e.open)
    );
    Ok(())
}
