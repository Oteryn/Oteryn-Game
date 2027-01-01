//! One place for each resizable window's size, minimum and content scale.
//!
//! The numbers are in the section `sizes` of `ui.json`; every window derives its sizes
//! from them and the saved layout state keeps what the player changed.
use bevy::{
    input::mouse::AccumulatedMouseScroll,
    picking::{hover::HoverMap, pointer::PointerId},
    prelude::*,
    text::{FontSize, LineHeight},
    window::PrimaryWindow,
};
use std::{collections::BTreeMap, io, path::Path};

/// Content with its own secondary-click menu, independent of the window frame.
#[derive(Component)]
pub struct ContentMenu;
/// Content that uses Ctrl with the wheel itself, so the window around it keeps its zoom.
#[derive(Component)]
pub struct ContentWheel;
pub mod menu;
pub mod persistence;
pub mod resize;
pub mod sizes;
pub mod stack;
use persistence::{SavedBaseline, load_layouts, persist};
pub use resize::ResizeCursor;
pub use sizes::WINDOWS;
pub use stack::{OpenWindows, WindowLayer, WindowStack};

/// Sizes, zoom, resize grips, persistence, the focus stack and the window menu.
pub fn install(app: &mut App) {
    app.init_resource::<WindowLayouts>()
        .init_resource::<WindowStack>()
        .init_resource::<SavedBaseline>()
        .add_observer(stack::raise_on_press)
        .add_observer(menu::open)
        .add_observer(menu::dismiss)
        .add_systems(PreUpdate, load_layouts)
        .add_systems(Update, (zoom, menu::fit_open))
        .add_systems(Last, persist)
        .add_systems(
            PostUpdate,
            (
                (stack::adopt, project, stack::project)
                    .chain()
                    .before(bevy::ui::UiSystems::Layout),
                menu::close
                    .after(stack::adopt)
                    .before(bevy::ui::UiSystems::Layout),
                resize::anchor.after(bevy::ui::UiSystems::Layout),
            ),
        );
    #[cfg(feature = "live-ui")]
    {
        sizes::watch(app);
        super::window_tree::watch(app);
    }
}

pub const MIN_ZOOM: f32 = 0.75;
pub const MAX_ZOOM: f32 = 2.;

/// The Global initial size (height `None` follows content) and the minimum, at 100%.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    pub width: f32,
    pub height: Option<f32>,
    pub min: Vec2,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub geometry: Geometry,
    /// `None` until the user resizes a content-sized window.
    pub size: Option<Vec2>,
    /// Preferred size at the first grip drag, before a content-sized window had a saved size.
    first_resize_origin: Option<Vec2>,
    pub zoom: f32,
    /// The user's move from the window's laid-out position, in UI pixels.
    pub offset: Vec2,
}

impl Layout {
    pub fn new(geometry: Geometry) -> Self {
        Self {
            geometry,
            size: geometry
                .height
                .map(|height| Vec2::new(geometry.width, height)),
            first_resize_origin: None,
            zoom: 1.,
            offset: Vec2::ZERO,
        }
    }
    /// The size before the player resized the window, at the current zoom.
    fn initial_size(&self) -> Option<Vec2> {
        self.geometry
            .height
            .map(|height| Vec2::new(self.geometry.width, height) * self.zoom)
    }
    /// Whether the player never resized the window; zooming in steps rounds its size.
    fn untouched(&self) -> bool {
        match (self.size, self.initial_size()) {
            (Some(size), Some(initial)) => size.abs_diff_eq(initial, 0.5),
            (size, initial) => size == initial,
        }
    }
    pub fn scaled(&self, value: f32) -> f32 {
        value * self.zoom
    }
    pub fn min(&self) -> Vec2 {
        self.geometry.min * self.zoom
    }
    pub fn width(&self) -> f32 {
        self.size
            .map_or(self.scaled(self.geometry.width), |size| size.x)
    }
    /// A drag on an edge or corner: never below the minimum, never past the screen.
    pub fn resize(&mut self, requested: Vec2, viewport: Vec2) {
        self.size = Some(fit(requested, self.min(), viewport));
    }
    /// Ctrl+wheel or the window menu's Zoom; the size follows the content scale.
    pub fn set_zoom(&mut self, zoom: f32, viewport: Vec2) {
        let zoom = if zoom.is_finite() {
            zoom.clamp(MIN_ZOOM, MAX_ZOOM)
        } else {
            1.
        };
        if zoom == self.zoom {
            return;
        }
        let ratio = zoom / self.zoom;
        self.zoom = zoom;
        if let Some(size) = self.size {
            self.size = Some(fit(size * ratio, self.min(), viewport));
        }
    }
    pub fn reset_zoom(&mut self, viewport: Vec2) {
        self.set_zoom(1., viewport);
    }
    /// The screen resolution or the global UI scale changed.
    pub fn fit(&mut self, viewport: Vec2) {
        if let Some(size) = self.size {
            self.size = Some(fit(size, self.min(), viewport));
        }
    }
    /// The minimum never exceeds a known screen, so a window always fits on it.
    pub fn apply(&self, node: &mut Node, viewport: Option<Vec2>) {
        let viewport = viewport.map(|mut screen| {
            if self.size.is_none() {
                let inset = |value| match value {
                    Val::Percent(p) => screen.x * p / 100.,
                    Val::Px(x) => x,
                    _ => 0.,
                };
                screen.x = (screen.x - inset(node.left) - inset(node.right)).max(1.);
            }
            screen
        });
        let min = viewport.map_or(self.min(), |viewport| self.min().min(viewport));
        node.width = px(viewport
            .filter(|_| self.size.is_none())
            .map_or(self.width(), |screen| self.width().min(screen.x)));
        node.height = self.size.map_or(Val::Auto, |size| px(size.y));
        node.min_width = px(min.x);
        node.min_height = px(min.y);
    }
}

fn fit(requested: Vec2, min: Vec2, viewport: Vec2) -> Vec2 {
    let requested = if requested.is_finite() {
        requested
    } else {
        min
    };
    requested.max(min).min(viewport.max(Vec2::ONE))
}

/// The registry the shared layout state persists: one entry per window id.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct WindowLayouts(pub BTreeMap<&'static str, Layout>);

impl Default for WindowLayouts {
    fn default() -> Self {
        Self(
            WINDOWS
                .iter()
                .map(|(id, geometry)| (*id, Layout::new(*geometry)))
                .collect(),
        )
    }
}

/// The window menu's Reset window layout, for layout state kept outside `WindowLayouts`.
#[derive(Event, Clone, Copy, Debug)]
pub struct LayoutReset;

/// Marks a window root whose node follows its `WindowLayouts` entry.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowId(pub &'static str);

/// Base sizes at 100% for a node inside a window; they follow the window's zoom.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq)]
pub struct Scaled {
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub min_height: Option<f32>,
}

impl Scaled {
    pub fn square(side: f32) -> Self {
        Self {
            width: Some(side),
            height: Some(side),
            min_height: None,
        }
    }
    fn apply(&self, zoom: f32, node: &mut Node) {
        if let Some(width) = self.width {
            node.width = px(width * zoom);
        }
        if let Some(height) = self.height {
            node.height = px(height * zoom);
        }
        if let Some(height) = self.min_height {
            node.min_height = px(height * zoom);
        }
    }
}

/// The window root bundle at its initial size; `project` adds the screen-bounded minimum.
pub fn window(id: &'static str, mut node: Node) -> (WindowId, Node) {
    if let Some((_, geometry)) = WINDOWS.iter().find(|(candidate, _)| *candidate == id) {
        let layout = Layout::new(*geometry);
        node.width = px(layout.width());
        node.height = layout.size.map_or(Val::Auto, |size| px(size.y));
    }
    (WindowId(id), node)
}

/// Base font size and line height at 100% for text inside a window.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct FontBase {
    pub size: f32,
    line: Option<f32>,
}

const ZOOM_STEP: f32 = 0.1;

/// The primary window's size in UI pixels: global UI scale and DPI already applied.
fn viewport(
    screens: &Query<&Window, With<PrimaryWindow>>,
    scale: Option<&UiScale>,
) -> Option<Vec2> {
    let factor = scale.map_or(1., |scale| scale.0);
    screens
        .single()
        .ok()
        .map(|screen| Vec2::new(screen.width(), screen.height()) / factor)
        .filter(|viewport| viewport.is_finite() && viewport.min_element() > 0.)
}

/// While Ctrl is held the wheel zooms the window, so the controls in it keep their values.
pub fn wheel_zooms(keys: Option<&ButtonInput<KeyCode>>) -> bool {
    keys.is_some_and(|keys| keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]))
}

/// Ctrl+wheel over a window zooms its content; Ctrl+0 resets it to 100%.
#[allow(clippy::too_many_arguments)]
pub fn zoom(
    scroll: Option<Res<AccumulatedMouseScroll>>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    hover: Option<Res<HoverMap>>,
    parents: Query<&ChildOf>,
    (ids, own_wheel): (Query<&WindowId>, Query<(), With<ContentWheel>>),
    screens: Query<&Window, With<PrimaryWindow>>,
    scale: Option<Res<UiScale>>,
    mut layouts: ResMut<WindowLayouts>,
) {
    let Some(keys) = keys else {
        return;
    };
    if !wheel_zooms(Some(&keys)) {
        return;
    }
    let reset = keys.just_pressed(KeyCode::Digit0);
    let wheel = scroll.map_or(0., |scroll| scroll.delta.y);
    if !reset && wheel == 0. {
        return;
    }
    let hits = hover
        .as_deref()
        .and_then(|hover| hover.get(&PointerId::Mouse));
    if !reset
        && hits.into_iter().flat_map(|hits| hits.keys()).any(|hit| {
            std::iter::once(*hit)
                .chain(parents.iter_ancestors(*hit))
                .any(|entity| own_wheel.contains(entity))
        })
    {
        return;
    }
    let Some(id) = hits
        .into_iter()
        .flat_map(|hits| hits.keys())
        .find_map(|hit| {
            std::iter::once(*hit)
                .chain(parents.iter_ancestors(*hit))
                .find_map(|entity| ids.get(entity).ok())
        })
    else {
        return;
    };
    let Some(viewport) = viewport(&screens, scale.as_deref()) else {
        return;
    };
    let Some(current) = layouts.0.get(id.0).copied() else {
        return;
    };
    let mut next = current;
    if reset {
        next.reset_zoom(viewport);
    } else {
        let steps = (current.zoom / ZOOM_STEP).round() + wheel.signum();
        next.set_zoom(steps * ZOOM_STEP, viewport);
    }
    if next != current {
        layouts.0.insert(id.0, next);
    }
}

fn zoom_of(
    entity: Entity,
    parents: &Query<&ChildOf>,
    ids: &Query<&WindowId>,
    layouts: &WindowLayouts,
) -> Option<f32> {
    parents
        .iter_ancestors(entity)
        .find_map(|ancestor| ids.get(ancestor).ok())
        .and_then(|id| layouts.0.get(id.0))
        .map(|layout| layout.zoom)
}

// Window roots, zoomed nodes and zoomed text are disjoint projections of one registry.
pub type Roots<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Ref<'static, WindowId>,
        &'static mut Node,
        Option<&'static mut UiTransform>,
    ),
    Without<Scaled>,
>;
pub type Fonts<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut TextFont,
        Option<&'static mut LineHeight>,
        Option<&'static FontBase>,
    ),
>;

/// Clamps every window to the logical screen and projects sizes, position and zoom.
#[allow(clippy::too_many_arguments)]
pub fn project(
    #[cfg(feature = "live-ui")] preview: Option<Res<super::toolbar::widget_styles::Current>>,
    mut commands: Commands,
    mut layouts: ResMut<WindowLayouts>,
    screens: Query<&Window, With<PrimaryWindow>>,
    scale: Option<Res<UiScale>>,
    mut seen: Local<Option<Vec2>>,
    mut roots: Roots,
    mut scaled: Query<(Entity, Ref<Scaled>, &mut Node), Without<WindowId>>,
    mut fonts: Fonts,
    parents: Query<&ChildOf>,
    ids: Query<&WindowId>,
) {
    let viewport = viewport(&screens, scale.as_deref());
    let screen_changed = viewport != *seen;
    *seen = viewport;
    let changed = layouts.is_changed();
    #[cfg(feature = "live-ui")]
    let changed = changed || preview.as_ref().is_some_and(|p| p.is_changed());
    for (entity, id, mut node, transform) in &mut roots {
        let Some(layout) = layouts.0.get(id.0).copied() else {
            continue;
        };
        if id.is_added() {
            resize::spawn(&mut commands, entity);
        }
        if let Some(mut transform) = transform {
            if id.is_added() {
                transform.translation = Val2::px(layout.offset.x, layout.offset.y);
            } else if transform.is_changed()
                && let (Val::Px(x), Val::Px(y)) = (transform.translation.x, transform.translation.y)
                && Vec2::new(x, y) != layout.offset
                && let Some(entry) = layouts.0.get_mut(id.0)
            {
                entry.offset = Vec2::new(x, y);
            } else if changed && transform.translation != Val2::px(layout.offset.x, layout.offset.y)
            {
                transform.translation = Val2::px(layout.offset.x, layout.offset.y);
            }
        }
        if changed || screen_changed || id.is_added() {
            let mut projected = layout;
            // A `window.<id>` rule is a preview of the live sheet alone and is never saved.
            #[cfg(feature = "live-ui")]
            if let Some(size) = preview.as_ref().and_then(|p| p.size(id.0)) {
                projected.size = Some((size * layout.zoom).max(layout.min()));
            }
            if let Some(viewport) = viewport {
                projected.fit(viewport);
            }
            projected.apply(&mut node, viewport);
        }
    }
    for (entity, base, mut node) in &mut scaled {
        if changed || base.is_changed() {
            let zoom = zoom_of(entity, &parents, &ids, &layouts).unwrap_or(1.);
            base.apply(zoom, &mut node);
        }
    }
    for (entity, mut font, line, base) in &mut fonts {
        let base = match base {
            Some(base) if changed => *base,
            // Text spawned outside a window (a docked region) takes its base when the region
            // moves into one, which marks the layouts changed.
            None if font.is_added() || changed => {
                let FontSize::Px(size) = font.font_size else {
                    continue;
                };
                if zoom_of(entity, &parents, &ids, &layouts).is_none() {
                    continue;
                }
                let base = FontBase {
                    size,
                    line: match line.as_deref() {
                        Some(LineHeight::Px(line)) => Some(*line),
                        _ => None,
                    },
                };
                commands.entity(entity).insert(base);
                base
            }
            _ => continue,
        };
        let zoom = zoom_of(entity, &parents, &ids, &layouts).unwrap_or(1.);
        if let (Some(mut line), Some(height)) = (line, base.line) {
            *line = LineHeight::Px(height * zoom);
        }
        font.font_size = FontSize::Px(base.size * zoom);
    }
}
