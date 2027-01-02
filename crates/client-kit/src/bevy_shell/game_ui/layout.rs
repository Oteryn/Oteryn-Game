//! The native console splitter (the Tibia sidebar has a fixed width); its height and the main window geometry are kept
//! in the local layout file across sessions.
//! Behaviour: Tibia manual §3.1 (docs/reference/tibia-manual/interface.md).
//! Structural reference: edubart/otclient gameinterface.otui:70-77,
//! revision dab86e610991092fe8b2471f7de55a7c986b3cd2; implemented with Bevy picking.
use super::modal::ModalGuard;
use crate::bevy_shell::ui::{sheet, window_layout::ResizeCursor};
use crate::window_layout::{WINDOW, WINDOW_EXTENT, WindowLayout};
use bevy::{
    camera::NormalizedRenderTarget,
    picking::{
        events::*,
        hover::Hovered,
        pointer::{PointerButton, PointerId},
    },
    prelude::*,
    window::{
        Monitor, MonitorSelection, PrimaryWindow, SystemCursorIcon, WindowFocused, WindowMode,
        WindowPosition, WindowRef,
    },
};
use std::path::PathBuf;

/// The local layout file and what it holds; without a path the layout stays transient.
#[derive(Resource, Default)]
pub struct LayoutStore {
    pub path: Option<PathBuf>,
    pub layout: WindowLayout,
    baseline: WindowLayout,
    pending_save: bool,
    pub writing: Option<bevy_tasks::Task<std::io::Result<WindowLayout>>>,
    #[cfg(any(test, feature = "test-support"))]
    pub rejection_count: usize,
    retry_after: std::time::Duration,
    rejected: std::collections::HashMap<&'static str, [i32; 4]>,
}
impl LayoutStore {
    /// Reads the layout file; a missing or invalid file starts from the default layout.
    pub fn load(path: Option<PathBuf>) -> Self {
        let layout = path
            .as_deref()
            .and_then(|path| WindowLayout::load(path).ok())
            .unwrap_or_default();
        Self {
            path,
            baseline: layout.clone(),
            layout,
            pending_save: false,
            writing: None,
            #[cfg(any(test, feature = "test-support"))]
            rejection_count: 0,
            retry_after: Default::default(),
            rejected: Default::default(),
        }
    }
    pub fn primary_window_plugin(&self) -> WindowPlugin {
        let mut window = Window {
            title: "Oteryn".into(),
            resolution: (1024, 720).into(),
            resize_constraints: bevy::window::WindowResizeConstraints {
                min_width: 1020.,
                min_height: 650.,
                ..default()
            },
            ..default()
        };
        if let Some([x, y, width, height]) = self.window()
            && let (Ok(width), Ok(height)) = (u32::try_from(width), u32::try_from(height))
        {
            window.position = bevy::window::WindowPosition::At(IVec2::new(x, y));
            window.resolution = (width, height).into();
        }
        if self
            .layout
            .bounds("window.maximized")
            .is_some_and(|bounds| bounds[0] == 1)
        {
            window.set_maximized(true);
        }
        WindowPlugin {
            close_when_requested: false,
            primary_window: Some(window),
            ..default()
        }
    }
    /// The remembered main window physical desktop position and logical size.
    pub fn window(&self) -> Option<[i32; 4]> {
        // The original key already stored logical dimensions.
        self.layout
            .bounds_with_extent(WINDOW, WINDOW_EXTENT)
            .or_else(|| self.layout.bounds_with_extent("window", "window.extent"))
    }
    /// Keeps where the window is, and whether it is maximised. A minimised window keeps its
    /// earlier values: the system parks it far outside the desktop.
    fn remember_window(&mut self, window: &Window, native: Option<Shown>) {
        if native == Some(Shown::Minimised) {
            return;
        }
        if let Some(shown) = native {
            let maximised = i32::from(shown == Shown::Maximised);
            self.remember_bounds("window.maximized", [maximised, 0, 1, 1]);
        }
        if native != Some(Shown::Maximised)
            && let WindowPosition::At(position) = window.position
        {
            self.remember_bounds(WINDOW, window_bounds(position, window));
        }
    }
    pub fn remember_bounds(&mut self, id: &'static str, bounds: [i32; 4]) {
        if self.rejected.get(id) == Some(&bounds) {
            return;
        }
        self.rejected.remove(id);
        let result = if id == WINDOW {
            if self.layout.bounds_with_extent(WINDOW, WINDOW_EXTENT) == Some(bounds) {
                return;
            }
            self.layout.record_window(bounds)
        } else {
            if self.layout.bounds(id) == Some(bounds) {
                return;
            }
            self.layout.record(id, bounds)
        };
        match result {
            Ok(()) => self.pending_save = true,
            Err(error) => {
                #[cfg(any(test, feature = "test-support"))]
                {
                    self.rejection_count += 1;
                }
                self.rejected.insert(id, bounds);
                leprintln!("Could not save window layout: {error}", error = error);
            }
        }
    }
    /// Drops what is remembered of `id`, in the file too.
    pub fn forget(&mut self, id: &str) {
        self.rejected.remove(id);
        self.pending_save |= self.layout.0.remove(id).is_some();
    }
}

impl Drop for LayoutStore {
    fn drop(&mut self) {
        if let Some(task) = self.writing.take() {
            match bevy_tasks::block_on(task) {
                Ok(before) => self.baseline = before,
                Err(error) => {
                    self.pending_save = true;
                    eprintln!("Could not save window geometry: {error}");
                }
            }
        }
        if self.pending_save
            && let Some(path) = &self.path
            && let Err(error) = self.layout.save_edits(path, &self.baseline)
        {
            eprintln!("Could not flush window geometry: {error}");
        }
    }
}

#[derive(Component, Clone, Copy)]
pub struct Splitter {
    pub id: &'static str,
    pub target: Entity,
    gesture: Option<Gesture>,
}
#[derive(Clone, Copy)]
struct Gesture {
    pointer: PointerId,
    size: f32,
    scale: f32,
    window_size: Vec2,
    dpi: f32,
}

pub fn install(app: &mut App) {
    app.add_message::<WindowFocused>()
        .init_resource::<LayoutStore>()
        .init_resource::<Time<Real>>()
        .add_observer(cancel)
        .add_systems(Startup, restore.after(super::setup))
        .add_systems(Update, (maintain, bring_on_screen, remember).chain())
        .add_systems(Update, project_upper_pane);
}
fn project_upper_pane(
    owner: Option<NonSend<super::super::owner::HostOwner>>,
    bar: Option<Res<super::StatusBar>>,
    mut nodes: Query<&mut Node>,
) {
    if let (Some(owner), Some(bar)) = (owner, bar)
        && let Ok(mut node) = nodes.get_mut(bar.0)
    {
        let display = if owner.settings.preferences.status_bar_visible {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
        let height = owner.settings.preferences.game_window.upper_pane_height;
        let height = if height == 0 {
            Val::Auto
        } else {
            px(f32::from(height))
        };
        if node.height != height {
            node.height = height;
        }
    }
}
/// Applies the remembered console height within the same bounds a drag allows.
fn restore(store: Res<LayoutStore>, splitters: Query<&Splitter>, mut nodes: Query<&mut Node>) {
    for splitter in &splitters {
        let Some([_, _, _, height]) = store.layout.bounds(splitter.id) else {
            continue;
        };
        let Ok(mut node) = nodes.get_mut(splitter.target) else {
            continue;
        };
        node.height = px((height as f32).clamp(90., 600.));
    }
}
/// The place and size to remember. A new window takes its size in units of the desktop scale,
/// whatever scale the interface is drawn at.
pub fn window_bounds(position: IVec2, window: &Window) -> [i32; 4] {
    let scale = window.resolution.base_scale_factor();
    let size = (window.physical_size().as_vec2() / scale)
        .round()
        .as_ivec2();
    [position.x, position.y, size.x, size.y]
}
/// How the desktop shows a window.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shown {
    Normal,
    Maximised,
    Minimised,
}
/// `None` without a native window; call it on the main thread.
fn shown(entity: Entity) -> Option<Shown> {
    bevy::winit::WINIT_WINDOWS.with(|windows| {
        let windows = windows.borrow();
        let native = windows.get_window(entity)?;
        Some(if native.is_minimized() == Some(true) {
            Shown::Minimised
        } else if native.is_maximized() {
            Shown::Maximised
        } else {
            Shown::Normal
        })
    })
}
/// Whether enough of the window to take hold of is on the monitor, in physical pixels. The
/// invisible frame of a window that lies beside the monitor does not count.
fn reaches(monitor: &Monitor, position: IVec2, size: UVec2) -> bool {
    let start = position.max(monitor.physical_position);
    let end = (position + size.as_ivec2())
        .min(monitor.physical_position + monitor.physical_size().as_ivec2());
    (end - start).cmpge(IVec2::new(64, 32)).all()
}
/// The place of the last session can lie on a monitor that is gone; the window then opens in
/// the middle of the main one.
fn bring_on_screen(
    monitors: Query<&Monitor>,
    mut windows: Query<(Entity, &mut Window), With<PrimaryWindow>>,
    mut done: Local<bool>,
    _main_thread: bevy::ecs::system::NonSendMarker,
) {
    if *done || monitors.is_empty() {
        return;
    }
    let Ok((entity, mut window)) = windows.single_mut() else {
        return;
    };
    // A move would end these states, so the check waits for the plain window.
    if window.mode != WindowMode::Windowed
        || matches!(shown(entity), Some(Shown::Maximised | Shown::Minimised))
    {
        return;
    }
    *done = true;
    if let WindowPosition::At(position) = window.position
        && !monitors
            .iter()
            .any(|monitor| reaches(monitor, position, window.physical_size()))
    {
        window.position = WindowPosition::Centered(MonitorSelection::Primary);
    }
}
/// Writes the region sizes and the windowed main window geometry when they change; a drag
/// in progress is written once it ends.
pub fn remember(
    mut store: ResMut<LayoutStore>,
    time: Res<Time<Real>>,
    splitters: Query<&Splitter>,
    nodes: Query<&Node>,
    windows: Query<(Entity, Ref<Window>), With<PrimaryWindow>>,
    _main_thread: bevy::ecs::system::NonSendMarker,
) {
    if store.path.is_none() || splitters.iter().any(|splitter| splitter.gesture.is_some()) {
        return;
    }
    for splitter in &splitters {
        let Ok(node) = nodes.get(splitter.target) else {
            continue;
        };
        let Val::Px(size) = node.height else {
            continue;
        };
        let size = size.round() as i32;
        let bounds = [0, 0, 1, size];
        store.remember_bounds(splitter.id, bounds);
    }
    if let Ok((entity, window)) = windows.single()
        && window.is_changed()
        && window.mode == WindowMode::Windowed
    {
        store.remember_window(&window, shown(entity));
    }
    if let Some(result) = store
        .writing
        .as_mut()
        .and_then(bevy_tasks::futures::check_ready)
    {
        store.writing = None;
        match result {
            Ok(baseline) => store.baseline = baseline,
            Err(error) => {
                store.pending_save = true;
                store.retry_after = time.elapsed() + std::time::Duration::from_secs(1);
                leprintln!("Could not save window layout: {error}", error = error);
            }
        }
    }
    if store.pending_save
        && store.writing.is_none()
        && time.elapsed() >= store.retry_after
        && let Some(path) = store.path.clone()
    {
        let edited = store.layout.clone();
        let before = store.baseline.clone();
        store.pending_save = false;
        store.writing = Some(
            bevy_tasks::IoTaskPool::get_or_init(|| {
                bevy_tasks::TaskPoolBuilder::new().num_threads(1).build()
            })
            .spawn(async move {
                edited.save_edits(&path, &before)?;
                Ok(edited)
            }),
        );
    }
}
fn maintain(
    mut focus: MessageReader<WindowFocused>,
    mut splitters: Query<(Entity, &mut Splitter)>,
    windows: Query<&Window, With<PrimaryWindow>>,
    scale: Res<UiScale>,
    guard: ModalGuard,
) {
    // Drain every message so a queued loss cannot cancel a fresh gesture next frame.
    let mut lost_focus = false;
    for event in focus.read() {
        lost_focus |= !event.focused;
    }
    for (entity, mut splitter) in &mut splitters {
        if splitter.gesture.is_some_and(|gesture| {
            lost_focus
                || !guard.allows(entity)
                || windows.single().map_or(true, |window| {
                    !window.focused
                        || window.size() != gesture.window_size
                        || scale.0 != gesture.scale
                        || window.scale_factor() != gesture.dpi
                })
        }) {
            splitter.gesture = None;
        }
    }
}
pub fn spawn(commands: &mut Commands, target: Entity, id: &'static str) -> Entity {
    commands
        .spawn((
            Splitter {
                id,
                target,
                gesture: None,
            },
            ResizeCursor(SystemCursorIcon::NsResize),
            Hovered::default(),
            sheet::named("Resize console"),
            sheet::background("Resize console"),
        ))
        .observe(start)
        .observe(drag)
        .observe(end)
        .id()
}
fn start(
    mut event: On<PointerDragStart>,
    mut splitters: Query<&mut Splitter>,
    nodes: Query<&ComputedNode>,
    windows: Query<(Entity, &Window), With<PrimaryWindow>>,
    scale: Res<UiScale>,
    guard: ModalGuard,
) {
    let Ok(mut splitter) = splitters.get_mut(event.entity) else {
        return;
    };
    if splitter.gesture.is_some() {
        return;
    }
    let Ok((window_entity, window)) = windows.single() else {
        return;
    };
    if event.button != PointerButton::Primary
        || !window.focused
        || !guard.allows(event.entity)
        || WindowRef::Entity(window_entity)
            .normalize(None)
            .map(NormalizedRenderTarget::Window)
            .as_ref()
            != Some(&event.pointer.target)
    {
        return;
    }
    let Ok(node) = nodes.get(splitter.target) else {
        return;
    };
    let size = node.size().y * node.inverse_scale_factor();
    if !size.is_finite() || size <= 0. {
        return;
    }
    splitter.gesture = Some(Gesture {
        pointer: event.pointer.id,
        size,
        scale: scale.0,
        window_size: window.size(),
        dpi: window.scale_factor(),
    });
    event.propagate(false);
}
fn drag(
    mut event: On<PointerDrag>,
    mut splitters: Query<&mut Splitter>,
    windows: Query<(Entity, &Window), With<PrimaryWindow>>,
    scale: Res<UiScale>,
    mut ui: ParamSet<(ModalGuard, Query<&mut Node>)>,
) {
    let Ok(mut splitter) = splitters.get_mut(event.entity) else {
        return;
    };
    let Some(gesture) = splitter.gesture else {
        return;
    };
    let Ok((window_entity, window)) = windows.single() else {
        return;
    };
    if !window.focused
        || scale.0 != gesture.scale
        || window.size() != gesture.window_size
        || window.scale_factor() != gesture.dpi
        || WindowRef::Entity(window_entity)
            .normalize(None)
            .map(NormalizedRenderTarget::Window)
            .as_ref()
            != Some(&event.pointer.target)
        || !ui.p0().allows(event.entity)
    {
        splitter.gesture = None;
        return;
    }
    if event.button != PointerButton::Primary
        || event.pointer.id != gesture.pointer
        || !event.distance.is_finite()
        || !scale.0.is_finite()
        || scale.0 <= 0.
    {
        return;
    }
    let mut nodes = ui.p1();
    let Ok(mut node) = nodes.get_mut(splitter.target) else {
        return;
    };
    node.height = px((gesture.size - event.distance.y / scale.0).clamp(90., 600.));
    event.propagate(false);
}
fn end(event: On<PointerDragEnd>, mut splitters: Query<&mut Splitter>) {
    if let Ok(mut splitter) = splitters.get_mut(event.entity)
        && splitter
            .gesture
            .is_some_and(|gesture| gesture.pointer == event.pointer.id)
        && event.button == PointerButton::Primary
    {
        splitter.gesture = None;
    }
}
fn cancel(event: On<PointerCancel>, mut splitters: Query<&mut Splitter>) {
    for mut splitter in &mut splitters {
        if splitter
            .gesture
            .is_some_and(|gesture| gesture.pointer == event.pointer.id)
        {
            splitter.gesture = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window_at(x: i32, y: i32) -> Window {
        Window {
            position: WindowPosition::At(IVec2::new(x, y)),
            resolution: (1024, 720).into(),
            ..default()
        }
    }

    /// Where a window of the last session stands on one 1920x1080 monitor.
    fn opened_at(x: i32, y: i32) -> Option<WindowPosition> {
        let mut app = App::new();
        app.add_systems(Update, bring_on_screen);
        let window = app.world_mut().spawn((window_at(x, y), PrimaryWindow)).id();
        // The monitors are known only some time after the window.
        app.update();
        app.world_mut().spawn(Monitor {
            name: None,
            physical_height: 1080,
            physical_width: 1920,
            physical_position: IVec2::ZERO,
            refresh_rate_millihertz: None,
            scale_factor: 1.,
            video_modes: Vec::new(),
        });
        app.update();
        app.world()
            .get::<Window>(window)
            .map(|window| window.position)
    }

    #[test]
    fn a_window_of_a_monitor_that_is_gone_opens_on_the_main_one() {
        let centred = Some(WindowPosition::Centered(MonitorSelection::Primary));
        assert_eq!(opened_at(2500, 100), centred);
        assert_eq!(opened_at(1912, 0), centred, "only its frame is visible");
        for (x, y) in [(300, 200), (-500, 100)] {
            let kept = Some(WindowPosition::At(IVec2::new(x, y)));
            assert_eq!(opened_at(x, y), kept);
        }
    }

    #[test]
    fn a_minimised_window_keeps_its_place_and_its_maximised_state() {
        let mut store = LayoutStore::default();
        store.remember_window(&window_at(300, 200), Some(Shown::Normal));
        store.remember_window(&window_at(0, 0), Some(Shown::Maximised));
        store.remember_window(&window_at(-32000, -32000), Some(Shown::Minimised));
        assert_eq!(store.window(), Some([300, 200, 1024, 720]));
        assert_eq!(store.layout.bounds("window.maximized"), Some([1, 0, 1, 1]));
    }
}
