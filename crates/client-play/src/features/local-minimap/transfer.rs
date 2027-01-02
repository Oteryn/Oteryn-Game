//! Portable exploration is bound to the same world and content generation as the active cache.
use super::*;
use std::{
    io::{BufWriter, Read, Write},
    path::Path,
};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Portable {
    world: String,
    binding: Binding,
    saved: Saved,
}
pub(super) fn cache_busy() -> io::Error {
    io::Error::new(
        io::ErrorKind::WouldBlock,
        "The minimap is busy in another client",
    )
}

#[cfg(bevy_shell)]
impl crate::play::PlayView {
    pub fn require_minimap_preferences_writer(&self) -> io::Result<()> {
        let map = lock(&self.minimap);
        if let Some(path) = map.path() {
            return map.require_cache_owner(&path);
        }
        Ok(())
    }
}

/// Unlocks before it closes. A child process that starts at that moment holds a duplicate of
/// the file until its exec, and closing alone would keep the cache busy until then.
#[derive(Debug)]
pub(super) struct CacheLock(pub(super) std::fs::File);

impl Drop for CacheLock {
    fn drop(&mut self) {
        // Closing the file still releases the lock if the unlock fails.
        let _ = self.0.unlock();
    }
}

impl CacheAccess {
    pub(super) fn open(path: &Path) -> Self {
        match Saved::lock_cache(path) {
            Ok(lock) => Self::Owner { _lock: Arc::new(lock) },
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => Self::ReadOnly(error),
            Err(error) => Self::ReadOnly(io::Error::new(error.kind(), format!("Minimap storage is read-only: {error}"))),
        }
    }
}

impl Saved {
    pub(super) fn normalize_floor_sign(&mut self) {
        // Local files written before Global z used a signed floor.
        for [floor, ..] in &mut self.cells {
            *floor = floor.saturating_abs();
        }
        for marker in &mut self.markers {
            marker.floor = marker.floor.saturating_abs();
        }
    }

    pub(super) fn lock_cache(path: &Path) -> io::Result<CacheLock> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        // The cache is atomically replaced, so lock a stable sibling across writes.
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension("lock"))?;
        lock.try_lock().map_err(|error| match error {
            std::fs::TryLockError::WouldBlock => cache_busy(),
            std::fs::TryLockError::Error(error) => error,
        })?;
        Ok(CacheLock(lock))
    }

    pub(super) fn write_to(&self, path: &Path) -> io::Result<()> {
        write_atomic(path, self)
    }
}

pub(super) fn read_json<T: serde::de::DeserializeOwned>(file: std::fs::File) -> io::Result<T> {
    if file.metadata()?.len() > MAX_BYTES {
        return Err(io::Error::other(tr!("Minimap file is too large")));
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(io::Error::other(tr!("Minimap file is too large")));
    }
    serde_json::from_slice(&bytes).map_err(io::Error::other)
}

fn write_atomic(path: &Path, value: &impl Serialize) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension("tmp");
    let result = (|| {
        let mut file = BufWriter::new(std::fs::File::create(&temporary)?);
        serde_json::to_writer(&mut file, value).map_err(io::Error::other)?;
        file.flush()?;
        file.get_ref().sync_all()?;
        drop(file);
        std::fs::rename(&temporary, path)
    })();
    if result.is_err() && temporary.is_file() {
        let _ = std::fs::remove_file(temporary);
    }
    result
}

impl Portable {
    /// Never replaces a file of the player.
    pub(super) fn write_new(&self, path: &Path) -> io::Result<()> {
        self.saved.validate()?;
        let mut file = BufWriter::new(
            std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(path)?,
        );
        let result = serde_json::to_writer(&mut file, self)
            .map_err(io::Error::other)
            .and_then(|()| file.flush())
            .and_then(|()| file.get_ref().sync_all());
        if result.is_err() {
            drop(file);
            let _ = std::fs::remove_file(path);
        }
        result
    }
}

impl Minimap {
    pub fn export_to(&self, path: &Path) -> io::Result<()> {
        self.portable()?.write_new(path)
    }

    pub(super) fn portable(&self) -> io::Result<Portable> {
        let world = self
            .world
            .clone()
            .ok_or_else(|| io::Error::other(tr!("Join a world before exporting its minimap")))?;
        let binding = self
            .binding
            .ok_or_else(|| io::Error::other(tr!("Wait for the server map before exporting")))?;
        let active = self
            .path()
            .ok_or_else(|| io::Error::other("Minimap storage is unavailable"))?;
        self.require_cache_owner(&active)?;
        Ok(Portable {
            world,
            binding,
            saved: self.snapshot(self.markers.clone()),
        })
    }

    pub fn import_from(&mut self, path: &Path) -> io::Result<()> {
        let active = self.path().ok_or_else(|| {
            io::Error::other(tr!("Join a world with minimap storage before importing"))
        })?;
        self.require_cache_owner(&active)?;
        let saved = Self::read_import(path, self.world.as_deref(), self.binding)?;
        saved.write_to(&active)?;
        self.install_import(saved);
        Ok(())
    }

    pub(super) fn read_import(path: &Path, world: Option<&str>, binding: Option<Binding>) -> io::Result<Saved> {
        let mut portable: Portable = read_json(std::fs::File::open(path)?)?;
        if world != Some(portable.world.as_str()) || binding != Some(portable.binding) {
            return Err(io::Error::other(tr!(
                "This minimap belongs to a different world or content generation"
            )));
        }
        portable.saved.normalize_floor_sign();
        portable.saved.validate()?;
        Ok(portable.saved)
    }

    pub(super) fn install_import(&mut self, saved: Saved) {
        self.cells = saved_cells(saved.cells);
        self.markers = saved.markers;
        self.load_failed = false;
        #[cfg(bevy_shell)]
        {
            self.marker_save_queued = false;
        }
        self.cells_dirty = false;
        self.saved_at = Instant::now();
        self.retry_delay = Duration::from_secs(5);
    }
}

impl Saved {
    pub(super) fn validate(&self) -> io::Result<()> {
        if self.version != 1
            || self.cells.len() > MAX_CELLS
            || (!self.legacy_observed_at.is_empty()
                && self.legacy_observed_at.len() != self.cells.len())
            || self.markers.len() > MAX_MARKERS
            || self
                .cells
                .iter()
                .any(|[f, x, y, c]| !super::cache_position(*f, *x, *y) || u8::try_from(*c).is_err())
            || self.markers.iter().any(|m| {
                !(0..=65535).contains(&m.x)
                    || !(0..=65535).contains(&m.y)
                    || !(0..=15).contains(&m.floor)
                    || usize::from(m.color) >= Marker::ICONS.len()
                    || !super::valid_marker_description(&m.label)
            })
        {
            return Err(io::Error::other(tr!("Invalid minimap file")));
        }
        Ok(())
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl crate::play::PlayView {
    /// Binds the minimap to a test world and content generation under `root`, with one
    /// remembered cell, as a joined world does.
    pub fn bind_test_minimap(&mut self, root: std::path::PathBuf) {
        let mut map = Minimap::default();
        map.root = Some(root);
        map.bind_world("11111111-1111-4111-8111-111111111111");
        map.binding = Some(([1; 32], [2; 32], 1));
        if let Err(error) = map.load() {
            map.load_failed = true;
            map.feedback = error.to_string();
        }
        map.cells.insert((7, 500, 500), 55);
        self.minimap = std::sync::Arc::new(std::sync::Mutex::new(map));
    }
}

#[cfg(any(test, feature = "test-support"))]
mod tests {
    use super::*;

    #[test]
    fn minimap_cache_validation_accepts_exactly_the_crystal_icon_ids() {
        let mut map = Minimap::default();
        // Exercise the editor and cache validator over the entire range of serialized values.
        for id in 0..=u8::MAX {
            let valid = id < 20;
            assert_eq!(
                map.edit_marker(100, 200, 7, "Camp".into(), id).is_ok(),
                valid,
                "editor ID {id}"
            );
            let saved = map.snapshot(vec![Marker {
                x: 100,
                y: 200,
                floor: 7,
                label: "Camp".into(),
                color: id,
            }]);
            assert_eq!(saved.validate().is_ok(), valid, "cache ID {id}");
        }
    }
}
