//! The modular dock: the sidebar modules are saved per character, follow Reset window layout
//! and take their zoom from the shared window layer (`module.*` window ids).
use super::{Dock, Entry, SidebarWidgets, Widget};
use crate::bevy_shell::{
    owner::HostOwner,
    ui::window_layout::{LayoutReset, WindowLayouts},
};
use bevy::prelude::*;
use serde::{Deserialize, Serialize};
use std::{
    io::{self, Read},
    path::{Path, PathBuf},
    time::Duration,
};

impl Widget {
    /// The window layer id that carries the module's zoom.
    pub fn window_id(self) -> &'static str {
        match self {
            Self::BattleList => "module.battle_list",
            Self::Containers => "module.containers",
            Self::Skills => "module.skills",
            Self::Vip => "module.vip",
            Self::AnalyticsSelector => "module.analytics_selector",
            Self::Container(view) => super::containers::window_id(view),
            Self::BattleExtra(list) => super::battle_lists::window_id(list),
        }
    }
    fn from_window_id(id: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|widget| widget.window_id() == id)
    }
}

/// The zoom of a module from the shared window layer; 100% without one.
pub fn zoom(layouts: Option<&WindowLayouts>, widget: Widget) -> f32 {
    layouts
        .and_then(|layouts| layouts.0.get(widget.window_id()))
        .map_or(1., |layout| layout.zoom)
}

#[derive(Serialize, Deserialize)]
struct SavedEntry {
    module: String,
    dock: Dock,
    open: bool,
    minimised: bool,
    height: Option<f32>,
    #[serde(default)]
    floating: bool,
    #[serde(default)]
    placed: bool,
    #[serde(default)]
    locked: bool,
}
#[derive(Serialize, Deserialize)]
struct Saved {
    left: bool,
    #[serde(default)]
    left_inner: bool,
    extra: bool,
    modules: Vec<SavedEntry>,
    /// The floating regions (minimap, chat).
    #[serde(default)]
    floating: Vec<String>,
}

impl Default for SidebarWidgets {
    fn default() -> Self {
        Self {
            entries: Widget::ALL
                .into_iter()
                .map(|widget| Entry {
                    widget,
                    dock: Dock::Right,
                    open: widget.open_by_default(),
                    minimised: false,
                    height: widget.content_height(),
                    floating: false,
                    placed: false,
                    locked: false,
                })
                .collect(),
            left: false,
            left_inner: false,
            extra: false,
            floating: Vec::new(),
            placements: Vec::new(),
            reset_pending: false,
            saved_revision: None,
        }
    }
}

impl PartialEq for SidebarWidgets {
    fn eq(&self, other: &Self) -> bool {
        self.entries == other.entries
            && self.left == other.left
            && self.left_inner == other.left_inner
            && self.extra == other.extra
            && self.floating == other.floating
    }
}

impl SidebarWidgets {
    /// Whether the player left every fixed module in its default place, with or without the second
    /// right sidebar. The first place of a container or an added battle list is not a choice of the player.
    fn pristine(&self, extra: bool) -> bool {
        let fixed = |entries: &[Entry]| {
            entries
                .iter()
                .filter(|entry| !entry.widget.comes_and_goes())
                .copied()
                .collect::<Vec<_>>()
        };
        let default = Self::default();
        fixed(&self.entries) == fixed(&default.entries)
            && !self.left
            && self.extra == extra
            && self.floating.is_empty()
    }
    /// A missing file is the character's first start: the Global default dock.
    pub fn load(path: &Path) -> io::Result<Self> {
        let Some(revision) = read_revision(path)? else {
            return Ok(Self::default());
        };
        let mut widgets = serde_json::from_slice(&revision)
            .map(Self::sanitize)
            .unwrap_or_default();
        widgets.saved_revision = Some(revision);
        Ok(widgets)
    }

    /// Unknown or repeated modules are dropped and missing ones keep their default place,
    /// so a stale or hand-edited file always yields every module exactly once.
    fn sanitize(saved: Saved) -> Self {
        let mut entries: Vec<Entry> = Vec::with_capacity(Widget::ALL.len());
        for saved_entry in saved.modules {
            let Some(widget) = Widget::from_window_id(&saved_entry.module) else {
                continue;
            };
            if entries.iter().any(|entry| entry.widget == widget) {
                continue;
            }
            let dock = match saved_entry.dock {
                Dock::Left if !saved.left => Dock::Right,
                Dock::LeftInner if !(saved.left && saved.left_inner) => Dock::Right,
                Dock::Extra if !saved.extra => Dock::Right,
                dock => dock,
            };
            let (low, high) = widget.range(None);
            entries.push(Entry {
                widget,
                dock,
                open: saved_entry.open,
                minimised: saved_entry.open && saved_entry.minimised,
                height: saved_entry
                    .height
                    .filter(|height| height.is_finite())
                    .map(|height| height.clamp(low, high))
                    .or(widget.content_height()),
                floating: saved_entry.floating,
                placed: saved_entry.placed,
                locked: saved_entry.locked,
            });
        }
        let defaults = Self::default();
        for entry in defaults.entries {
            if !entries.iter().any(|known| known.widget == entry.widget) {
                entries.push(entry);
            }
        }
        Self {
            entries,
            placements: Vec::new(),
            reset_pending: false,
            saved_revision: None,
            left: saved.left,
            left_inner: saved.left && saved.left_inner,
            extra: saved.extra,
            floating: super::float::REGIONS
                .into_iter()
                .filter(|region| saved.floating.iter().any(|saved| saved == region))
                .collect(),
        }
    }
    /// Writes beside the target and renames, so a crash never leaves half a file.
    pub fn save(&mut self, path: &Path) -> io::Result<()> {
        let _lock = crate::atomic_file::lock(path)?;
        let mut active = Self::load_for_write(path)?;
        if self.reset_pending || self.saved_revision == active.saved_revision {
            self.publish(path)?;
            self.reset_pending = false;
            self.placements.clear();
            return Ok(());
        }
        let before = self
            .saved_revision
            .as_deref()
            .and_then(|bytes| serde_json::from_slice(bytes).ok())
            .map(Self::sanitize)
            .unwrap_or_default();
        active.apply_edits(&before, self);
        active.publish(path)?;
        *self = active;
        Ok(())
    }

    fn load_for_write(path: &Path) -> io::Result<Self> {
        let active = Self::load(path)?;
        if active
            .saved_revision
            .as_deref()
            .is_some_and(|bytes| serde_json::from_slice::<Saved>(bytes).is_err())
        {
            crate::atomic_file::preserve_malformed(path)?;
        }
        Ok(active)
    }

    fn apply_edits(&mut self, before: &Self, edited: &Self) {
        if edited.left != before.left {
            self.left = edited.left;
        }
        if edited.left_inner != before.left_inner {
            self.left_inner = edited.left_inner;
        }
        self.left_inner &= self.left;
        if edited.extra != before.extra {
            self.extra = edited.extra;
        }
        for region in super::float::REGIONS {
            if edited.floating.contains(&region) != before.floating.contains(&region) {
                self.floating.retain(|current| *current != region);
                if edited.floating.contains(&region) {
                    self.floating.push(region);
                }
            }
        }
        for edit in &edited.entries {
            let Some(previous) = before.entry(edit.widget) else {
                continue;
            };
            let Some(active_index) = self
                .entries
                .iter()
                .position(|entry| entry.widget == edit.widget)
            else {
                continue;
            };
            let active = &mut self.entries[active_index];
            if edit.dock != previous.dock {
                active.dock = edit.dock;
            }
            if edit.open != previous.open {
                active.open = edit.open;
            }
            if edit.minimised != previous.minimised {
                active.minimised = edit.minimised;
            }
            if edit.height != previous.height {
                active.height = edit.height;
            }
            if edit.floating != previous.floating {
                active.floating = edit.floating;
            }
            if edit.placed != previous.placed {
                active.placed = edit.placed;
            }
            if edit.locked != previous.locked {
                active.locked = edit.locked;
            }
        }
        let placements = edited
            .placements
            .strip_prefix(before.placements.as_slice())
            .unwrap_or(&edited.placements);
        for &(widget, dock, before) in placements {
            if let Some(index) = self.entries.iter().position(|entry| entry.widget == widget) {
                self.reorder(index, dock, before);
                self.placements.push((widget, dock, before));
            }
        }
        // One client may have closed the sidebar that the other put a module into.
        for entry in &mut self.entries {
            let shown = match entry.dock {
                Dock::Left => self.left,
                Dock::LeftInner => self.left_inner,
                Dock::Extra => self.extra,
                Dock::Right => true,
            };
            if !shown {
                entry.dock = Dock::Right;
            }
        }
    }

    fn publish(&mut self, path: &Path) -> io::Result<()> {
        let saved = Saved {
            left: self.left,
            left_inner: self.left_inner,
            extra: self.extra,
            modules: self
                .entries
                .iter()
                .map(|entry| SavedEntry {
                    module: entry.widget.window_id().into(),
                    dock: entry.dock,
                    open: entry.open,
                    minimised: entry.minimised,
                    height: entry.height,
                    floating: entry.floating,
                    placed: entry.placed,
                    locked: entry.locked,
                })
                .collect(),
            floating: self.floating.iter().map(|id| (*id).into()).collect(),
        };
        let bytes = serde_json::to_vec_pretty(&saved)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        crate::atomic_file::replace(path, &bytes, false)?;
        self.placements.clear();
        self.saved_revision = Some(bytes.into());
        Ok(())
    }
    /// Reset window layout: the Global default dock, saved at once.
    #[cfg(any(test, feature = "test-support"))]
    pub fn reset(&mut self, path: Option<&Path>) -> io::Result<()> {
        *self = Self::default();
        if let Some(path) = path {
            self.reset_pending = true;
            self.save(path)?;
        }
        Ok(())
    }
}

/// Far more than the panes of a character take.
const MAX_BYTES: u64 = 1 << 20;

fn read_revision(path: &Path) -> io::Result<Option<std::sync::Arc<[u8]>>> {
    let mut buffer = Vec::new();
    match crate::play_trace::timed("dock_read", || {
        // A longer file ends within its text, so it is refused as a damaged one.
        std::fs::File::open(path)?
            .take(MAX_BYTES)
            .read_to_end(&mut buffer)
    })
    .map(|_| buffer)
    {
        Ok(bytes) => Ok(Some(bytes.into())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
#[test]
fn a_module_never_stays_in_a_sidebar_another_client_closed() -> io::Result<()> {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("dock.json");
    SidebarWidgets {
        left: true,
        ..default()
    }
    .save(&path)?;
    let mut first = SidebarWidgets::load(&path)?;
    let mut second = SidebarWidgets::load(&path)?;
    first.left = false;
    first.save(&path)?;
    second.place(Widget::Skills, Dock::Left, None);
    second.save(&path)?;
    assert!(!second.left);
    assert_eq!(
        second.entry(Widget::Skills).map(|entry| entry.dock),
        Some(Dock::Right),
        "the module stays where the player sees it"
    );
    Ok(())
}

#[test]
fn a_huge_dock_file_is_read_up_to_the_limit_and_opens_the_default_panes() -> io::Result<()> {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("dock.json");
    let mut file = SidebarWidgets {
        left: true,
        ..default()
    };
    file.save(&path)?;
    let mut bytes = vec![b' '; MAX_BYTES as usize];
    bytes.extend(std::fs::read(&path)?);
    std::fs::write(&path, bytes)?;
    assert!(read_revision(&path)?.is_some_and(|bytes| bytes.len() as u64 == MAX_BYTES));
    assert!(!SidebarWidgets::load(&path)?.left);
    Ok(())
}

fn install_snapshot(widgets: &mut ResMut<SidebarWidgets>, snapshot: SidebarWidgets) {
    if **widgets != snapshot {
        widgets.set_changed();
    }
    *widgets.bypass_change_detection() = snapshot;
}

/// How long the dock must stay unchanged before it is written, so a drag writes once.
pub const SAVE_DELAY: Duration = Duration::from_secs(1);

#[derive(Resource, Default)]
pub struct Persistence {
    user_layout: bool,
    pub path: Option<PathBuf>,
    dirty: Option<Duration>,
    writes: std::collections::BTreeMap<PathBuf, DockWrite>,
}

struct DockWrite {
    snapshot: SidebarWidgets,
    reset: bool,
    due: Duration,
    task: Option<bevy_tasks::Task<io::Result<SidebarWidgets>>>,
    submitted: SidebarWidgets,
    submitted_reset: bool,
    changed: bool,
}

impl SidebarWidgets {
    fn write_snapshot(&mut self, path: &Path, reset: bool) -> io::Result<()> {
        if reset {
            let _lock = crate::atomic_file::lock(path)?;
            Self::load_for_write(path)?;
            self.publish(path)
        } else {
            self.save(path)
        }
    }
}

impl Drop for Persistence {
    fn drop(&mut self) {
        for (path, write) in &mut self.writes {
            if let Some(task) = write.task.take() {
                match bevy_tasks::block_on(task) {
                    Ok(mut saved) => {
                        if !write.changed {
                            continue;
                        }
                        if !write.reset {
                            saved.apply_edits(&write.submitted, &write.snapshot);
                            write.snapshot = saved;
                        }
                    }
                    Err(error) => {
                        eprintln!("Could not save dock: {error}");
                        write.reset |= write.submitted_reset;
                    }
                }
            }
            if let Err(error) = write.snapshot.write_snapshot(path, write.reset) {
                eprintln!("Could not flush dock: {error}");
            }
        }
    }
}

impl Persistence {
    #[cfg(any(test, feature = "test-support"))]
    pub fn writing(&self) -> bool {
        !self.writes.is_empty()
    }

    fn queue(&mut self, path: PathBuf, snapshot: SidebarWidgets, reset: bool, now: Duration) {
        let write = self.writes.entry(path).or_insert_with(|| DockWrite {
            submitted: snapshot.clone(),
            submitted_reset: false,
            snapshot: snapshot.clone(),
            reset: false,
            due: now,
            task: None,
            changed: false,
        });
        write.snapshot = snapshot;
        write.reset |= reset;
        write.changed = true;
        write.due = now;
    }
}

/// `showLeftPanel` of OTClient: the left sidebar is there from the start, here on a screen that
/// has room for it. The second right sidebar, which such a screen used to start with, goes when
/// the player left it empty and changed nothing else.
fn wide_layout(mut snapshot: SidebarWidgets, width: f32) -> SidebarWidgets {
    let first = snapshot.saved_revision.is_none() && snapshot.pristine(false);
    // A container that the player keeps in the second sidebar uses it too.
    let former = snapshot.pristine(true)
        && !snapshot
            .entries
            .iter()
            .any(|entry| entry.dock == Dock::Extra);
    if width >= 1600. && (first || former) {
        snapshot.left = true;
        snapshot.extra = false;
    }
    snapshot
}

#[test]
fn wide_dock_preserves_explicit_single_column() {
    let sides = |layout: SidebarWidgets| (layout.left, layout.extra);
    assert_eq!(
        sides(wide_layout(SidebarWidgets::default(), 1280.)),
        (false, false)
    );
    assert_eq!(
        sides(wide_layout(SidebarWidgets::default(), 1920.)),
        (true, false)
    );
    let saved = SidebarWidgets {
        saved_revision: Some(Vec::new().into()),
        ..default()
    };
    assert_eq!(sides(wide_layout(saved, 1920.)), (false, false));
}

#[test]
fn a_saved_copy_of_the_former_wide_default_gets_the_left_sidebar() {
    let mut former = SidebarWidgets {
        extra: true,
        saved_revision: Some(Vec::new().into()),
        ..default()
    };
    let shown = wide_layout(former.clone(), 1920.);
    assert_eq!((shown.left, shown.extra), (true, false));
    // Also a container alone keeps it, or the container would open where nobody sees it.
    let mut bag = former.clone();
    bag.place(Widget::Container(0), Dock::Extra, None);
    let shown = wide_layout(bag, 1920.);
    assert_eq!((shown.left, shown.extra), (false, true));
    // A sidebar that the player uses stays.
    former.place(Widget::Skills, Dock::Extra, None);
    let shown = wide_layout(former, 1920.);
    assert_eq!((shown.left, shown.extra), (false, true));
}

pub fn persist(
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
    scale: Option<Res<UiScale>>,
    owner: NonSend<HostOwner>,
    time: Res<Time<Real>>,
    mut widgets: ResMut<SidebarWidgets>,
    mut state: ResMut<Persistence>,
) {
    // The launcher enters the character before resizing the game viewport.
    // Re-evaluate only pristine layouts while the window settles.
    if state.path.is_some()
        && widgets.saved_revision.is_none()
        && !widgets.left
        && windows
            .single()
            .is_ok_and(|w| w.width() / scale.as_deref().map_or(1., |s| s.0.max(0.01)) >= 1600.)
        && !state.user_layout
        && widgets.pristine(false)
    {
        widgets.left = true;
    }
    if widgets.extra || widgets.left || widgets.saved_revision.is_some() {
        state.user_layout = true;
    }
    let now = time.elapsed();
    let path = owner.dock_layout_path();
    let closing = owner.phase == crate::bevy_shell::owner::Phase::Closed;
    if widgets.is_changed() {
        state.dirty = Some(now);
    }
    if state.dirty.is_some_and(|since| {
        closing || path != state.path || now.saturating_sub(since) >= SAVE_DELAY
    }) {
        if let Some(previous) = state.path.clone() {
            state.queue(previous, widgets.clone(), false, now);
        }
        state.dirty = None;
    }
    if path != state.path {
        state.user_layout = false;
        let next = path.as_ref().map_or_else(SidebarWidgets::default, |p| {
            if let Some(write) = state.writes.get(p) {
                return write.snapshot.clone();
            }
            SidebarWidgets::load(p).unwrap_or_else(|error| {
                eprintln!("Could not load window layouts: {error}");
                SidebarWidgets::default()
            })
        });
        let next = if path.is_some() {
            wide_layout(
                next,
                windows.single().map_or(0., Window::width)
                    / scale.as_deref().map_or(1., |s| s.0.max(0.01)),
            )
        } else {
            next
        };
        install_snapshot(&mut widgets, next);
        state.path.clone_from(&path);
        state.dirty = None;
    }
    state.writes.retain(|target, write| {
        if let Some(result) = write
            .task
            .as_mut()
            .and_then(bevy_tasks::futures::check_ready)
        {
            write.task = None;
            match result {
                Ok(mut saved) => {
                    if !write.reset {
                        saved.apply_edits(&write.submitted, &write.snapshot);
                        if path.as_ref() == Some(target) {
                            saved.apply_edits(&write.snapshot, &widgets);
                            install_snapshot(&mut widgets, saved.clone());
                        }
                        write.snapshot = saved;
                    }
                    if !write.changed {
                        return false;
                    }
                }
                Err(error) => {
                    leprintln!("Could not save window layout: {error}", error = error);
                    write.reset |= write.submitted_reset;
                    write.due = now + SAVE_DELAY;
                }
            }
        }
        if write.task.is_none() && (closing || now >= write.due) {
            let mut edited = write.snapshot.clone();
            let target = target.clone();
            let reset = write.reset;
            write.submitted_reset = reset;
            write.submitted = edited.clone();
            write.changed = false;
            write.task = Some(bevy_tasks::IoTaskPool::get().spawn(async move {
                edited.write_snapshot(&target, reset)?;
                Ok(edited)
            }));
            write.reset = false;
        }
        true
    });
}

pub fn reset(
    _: On<LayoutReset>,
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
    scale: Option<Res<UiScale>>,
    owner: NonSend<HostOwner>,
    mut widgets: ResMut<SidebarWidgets>,
    mut state: ResMut<Persistence>,
    time: Res<Time<Real>>,
) {
    *widgets = wide_layout(
        SidebarWidgets::default(),
        windows.single().map_or(0., Window::width) / scale.as_deref().map_or(1., |s| s.0.max(0.01)),
    );
    if let Some(path) = owner.dock_layout_path() {
        state.queue(path, widgets.clone(), true, time.elapsed());
    }
}
