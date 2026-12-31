use super::*;
use bevy_tasks::{IoTaskPool, Task, futures::check_ready};

type Load = Task<(Option<CacheAccess>, io::Result<Option<Saved>>)>;
/// An import with the cells seen while it runs.
type Import = (Task<io::Result<Saved>>, BTreeMap<CellPosition, Seen>);

/// What the player last saw of one cell.
#[derive(Debug, Clone, Copy)]
pub(super) enum Seen {
    Cleared,
    Colour(u8),
    /// Ground without a known colour, with the colour remembered for it.
    Ground(u8),
}

#[derive(Default, Debug)]
pub(super) struct CacheIo {
    load: Option<(PathBuf, Load)>,
    retry_at: Option<Instant>,
    imports: BTreeMap<PathBuf, Import>,
    /// The cells seen before this client has read the cache as its owner.
    seen: BTreeMap<CellPosition, Seen>,
    export: Option<Task<io::Result<()>>>,
}

/// Remembers what the player saw while a file is read.
fn remember(seen: &mut BTreeMap<CellPosition, Seen>, cells: &[(CellPosition, Seen)]) {
    for &(position, cell) in cells {
        // A later glimpse without a colour keeps the colour seen before it.
        if matches!(cell, Seen::Ground(_)) && matches!(seen.get(&position), Some(Seen::Colour(_))) {
            continue;
        }
        seen.insert(position, cell);
    }
}

impl Minimap {
    pub(super) fn background_io_owns_cache(&self) -> bool {
        self.path().is_some_and(|path| {
            self.cache_io
                .load
                .as_ref()
                .is_some_and(|(loading, _)| loading == &path)
                || self.cache_io.imports.contains_key(&path)
        })
    }

    pub(super) fn background_io_pending(&self) -> bool {
        self.cache_io.load.is_some()
            || !self.cache_io.imports.is_empty()
            || self.cache_io.export.is_some()
    }

    /// Whether the cache that another client holds is read again when it is free.
    fn waits_for_cache(&self) -> bool {
        self.path().is_some_and(|path| {
            matches!(self.cache_access.get(&path), Some(CacheAccess::ReadOnly(error)) if error.kind() == io::ErrorKind::WouldBlock)
        })
    }

    /// Another binding has its own cache.
    pub(super) fn forget_seen(&mut self) {
        self.cache_io.seen.clear();
    }

    pub(super) fn load_in_background(&mut self, path: PathBuf) {
        if self.cache_io.imports.contains_key(&path) {
            return;
        }
        let already_owned = matches!(
            self.cache_access.get(&path),
            Some(CacheAccess::Owner { .. })
        );
        let reload_busy = self.is_read_only();
        let source = path.clone();
        self.cache_io.load = Some((
            path,
            IoTaskPool::get().spawn(async move {
                let access = (!already_owned).then(|| CacheAccess::open(&source));
                let saved = if reload_busy && matches!(access, Some(CacheAccess::ReadOnly(_))) {
                    Ok(None)
                } else {
                    Saved::read_from(&source)
                };
                (access, saved)
            }),
        ));
    }

    pub(super) fn poll_cache_load(&mut self) -> bool {
        let mut changed = false;
        if let Some((path, task)) = &mut self.cache_io.load
            && let Some((access, loaded)) = check_ready(task)
        {
            let path = path.clone();
            self.cache_io.load = None;
            if self.path().as_ref() == Some(&path) {
                if let Some(access) = access {
                    self.cache_access.insert(path, access);
                }
                match loaded {
                    Ok(Some(saved)) => {
                        self.cells = saved_cells(saved.cells);
                        // Only what this client saw itself is newer than the file.
                        let seen = std::mem::take(&mut self.cache_io.seen);
                        self.apply_seen(&seen);
                        if self.waits_for_cache() {
                            self.cache_io.seen = seen;
                        }
                        self.load_failed = false;
                        self.markers = saved.markers;
                        changed = true;
                    }
                    Ok(None) => {}
                    Err(error) => {
                        self.load_failed = true;
                        self.feedback = lfmt!("Could not load minimap: {error}", error = error);
                    }
                }
            }
        }
        if let Some(path) = self.path()
            && self.waits_for_cache()
            && !self.background_io_owns_cache()
            && self.cache_io.retry_at.is_none_or(|at| at <= Instant::now())
        {
            self.cache_io.retry_at = Some(Instant::now() + Duration::from_millis(100));
            self.load_in_background(path);
        }
        changed
    }

    pub(in crate::play) fn start_background_import(&mut self, source: &Path) -> io::Result<bool> {
        if !self.background_save {
            return Ok(false);
        }
        let path = self
            .path()
            .ok_or_else(|| io::Error::other("Minimap storage is unavailable"))?;
        self.require_cache_owner(&path)?;
        let Some(CacheAccess::Owner { _lock }) = self.cache_access.get(&path) else {
            return Err(io::Error::other("Minimap storage is unavailable"));
        };
        let lock = _lock.clone();
        let previous = self.save_task.take();
        self.cells_dirty |= previous.is_some();
        let active = path.clone();
        let source = source.to_owned();
        let world = self.world.clone();
        let binding = self.binding;
        let task = IoTaskPool::get().spawn(async move {
            let _lock = lock;
            if let Some(previous) = previous {
                let _ = previous.await;
            }
            let saved = Self::read_import(&source, world.as_deref(), binding)?;
            saved.write_to(&active)?;
            Ok(saved)
        });
        self.cache_io
            .imports
            .insert(path, (task, BTreeMap::new()));
        Ok(true)
    }

    pub(super) fn record_seen(&mut self, cells: Vec<(CellPosition, Seen)>) {
        if self.cache_io.load.is_some() || self.waits_for_cache() {
            remember(&mut self.cache_io.seen, &cells);
        }
        if let Some(path) = self.path()
            && let Some((_, seen)) = self.cache_io.imports.get_mut(&path)
        {
            remember(seen, &cells);
        }
    }

    fn apply_seen(&mut self, seen: &BTreeMap<CellPosition, Seen>) {
        for (&position, &seen) in seen {
            let read = self.cells.get(&position).copied();
            let color = match seen {
                Seen::Cleared => None,
                Seen::Colour(color) => Some(color),
                Seen::Ground(color) => read.or(Some(color)),
            };
            if color == read {
                continue;
            }
            if let Some(color) = color {
                if read.is_none() && self.cells.len() >= MAX_CELLS {
                    continue;
                }
                self.cells.insert(position, color);
            } else {
                self.cells.remove(&position);
            }
            self.cells_dirty = true;
        }
    }

    /// Writes the export on a worker, so that a large map does not stop the frames.
    pub(in crate::play) fn start_background_export(&mut self, path: &Path) -> io::Result<bool> {
        if !self.background_save {
            return Ok(false);
        }
        if self.cache_io.export.is_some() {
            return Err(io::Error::other("Wait for minimap storage to finish"));
        }
        let portable = self.portable()?;
        let path = path.to_owned();
        self.cache_io.export = Some(
            IoTaskPool::get().spawn(async move { portable.write_new(&path) }),
        );
        Ok(true)
    }

    pub(in crate::play) fn poll_background_export(&mut self) -> Option<io::Result<()>> {
        let result = check_ready(self.cache_io.export.as_mut()?)?;
        self.cache_io.export = None;
        Some(result)
    }

    pub(in crate::play) fn poll_background_import(&mut self) -> Option<io::Result<()>> {
        let active = self.path();
        let mut result = None;
        self.cache_io.imports.retain(|path, (task, seen)| {
            let Some(completed) = check_ready(task) else {
                return true;
            };
            if active.as_ref() == Some(path) {
                result = Some(completed.map(|saved| (saved, std::mem::take(seen))));
            } else if let Err(error) = completed {
                eprintln!("Minimap import failed: {error}");
            }
            false
        });
        result.map(|completed| {
            completed.map(|(saved, seen)| {
                // Ground seen while the import ran is newer than the file.
                self.install_import(saved);
                self.apply_seen(&seen);
            })
        })
    }
    pub(super) fn detach_imports(&mut self) {
        if let Some(task) = self.cache_io.export.take() {
            IoTaskPool::get()
                .spawn(async move {
                    if let Err(error) = task.await {
                        eprintln!("Minimap export failed: {error}");
                    }
                })
                .detach();
        }
        for (task, _) in std::mem::take(&mut self.cache_io.imports).into_values() {
            IoTaskPool::get()
                .spawn(async move {
                    if let Err(error) = task.await {
                        eprintln!("Minimap import failed: {error}");
                    }
                })
                .detach();
        }
    }
}
