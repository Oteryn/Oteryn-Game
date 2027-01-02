#[cfg(bevy_shell)]
#[test]
fn replacement_minimap_reloads_after_the_outgoing_writer_releases_ownership()
-> Result<(), Box<dyn std::error::Error>> {
    use std::sync::mpsc;
    let pool = bevy_tasks::IoTaskPool::get_or_init(|| {
        bevy_tasks::TaskPoolBuilder::new().num_threads(1).build()
    });
    let root = tempfile::tempdir()?;
    let mut map = Minimap::default();
    map.root = Some(root.path().to_path_buf());
    let world = "11111111-1111-4111-8111-111111111111";
    map.bind_world(world);
    let window = joined_window(100, 200);
    map.observe(&window);
    map.enable_background_save();
    let path = map.path().ok_or("active cache")?;
    let Some(CacheAccess::Owner { _lock }) = map.cache_access.get(&path) else {
        return Err("cache owner".into());
    };
    let lease = _lock.clone();
    let pending = map.snapshot(vec![Marker {
        x: 100,
        y: 200,
        floor: 7,
        label: "Outgoing".into(),
        color: 1,
    }]);
    let (release, blocked) = tokio::sync::oneshot::channel();
    let (finished, observed) = mpsc::channel();
    let outgoing = path.clone();
    map.cells_dirty = false;
    map.save_task = Some(pool.spawn(async move {
        blocked.await.map_err(io::Error::other)?;
        pending.write_to(&outgoing)?;
        drop(lease);
        let _ = finished.send(());
        Ok(())
    }));
    drop(map);
    let mut replacement = Minimap::default();
    replacement.root = Some(root.path().to_path_buf());
    replacement.bind_world(world);
    replacement.observe(&window);
    replacement.enable_background_save();
    assert!(replacement.is_read_only());
    release.send(()).map_err(|()| "writer dropped")?;
    observed.recv_timeout(Duration::from_secs(2))?;
    let deadline = Instant::now() + Duration::from_secs(2);
    while replacement.is_read_only() && Instant::now() < deadline {
        replacement.poll_background_save();
        std::thread::yield_now();
    }
    assert!(!replacement.is_read_only());
    assert_eq!(replacement.markers[0].label, "Outgoing");
    Ok(())
}

#[cfg(bevy_shell)]
#[test]
fn background_import_keeps_the_old_map_when_the_new_cache_cannot_be_written()
-> Result<(), Box<dyn std::error::Error>> {
    bevy_tasks::IoTaskPool::get_or_init(|| {
        bevy_tasks::TaskPoolBuilder::new().num_threads(1).build()
    });
    let root = tempfile::tempdir()?;
    let mut map = Minimap::default();
    map.root = Some(root.path().into());
    map.bind_world("11111111-1111-4111-8111-111111111111");
    map.observe(&joined_window(100, 200));
    let active = map.path().ok_or("cache path")?;
    assert!(map.create_mark_at((100, 200, 7))?);
    map.edit_marker(100, 200, 7, "Imported".into(), 1)?;
    let source = root.path().join("source.json");
    map.export_to(&source)?;
    map.edit_marker(100, 200, 7, "On disk".into(), 1)?;
    let previous = std::fs::read(&active)?;
    std::fs::create_dir(active.with_extension("tmp"))?;
    map.enable_background_save();
    assert!(map.start_background_import(&source)?);
    assert_eq!(map.markers[0].label, "On disk");
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if let Some(result) = map.poll_background_import() {
            assert!(result.is_err());
            break;
        }
        if Instant::now() >= deadline {
            return Err("import did not finish".into());
        }
        std::thread::yield_now();
    }
    assert_eq!(map.markers[0].label, "On disk");
    assert_eq!(std::fs::read(&active)?, previous);
    Ok(())
}

#[cfg(bevy_shell)]
#[test]
fn background_import_keeps_ground_seen_while_it_ran() -> Result<(), Box<dyn std::error::Error>> {
    bevy_tasks::IoTaskPool::get_or_init(|| {
        bevy_tasks::TaskPoolBuilder::new().num_threads(1).build()
    });
    let root = tempfile::tempdir()?;
    let mut map = Minimap::default();
    map.root = Some(root.path().into());
    map.bind_world("11111111-1111-4111-8111-111111111111");
    map.observe(&joined_window(100, 200));
    map.cells.extend([
        ((7, 300, 300), 30),
        ((7, 101, 200), 77),
        ((7, 103, 200), 90),
        ((7, 400, 400), 91),
    ]);
    let source = root.path().join("source.json");
    map.export_to(&source)?;
    // Forgotten before the import starts, so only the file still has them.
    for position in [(7, 300, 300), (7, 103, 200), (7, 400, 400)] {
        map.cells.remove(&position);
    }
    map.cells.insert((7, 310, 310), 40);
    map.cells.insert((7, 101, 200), 180);
    map.enable_background_save();
    assert!(map.start_background_import(&source)?);
    map.observe(&joined_window(400, 400));
    map.observe_colours(
        &joined_window(101, 200),
        &BTreeMap::from([((7, 101, 200), 180)]),
    );
    // Seen once more without a known colour: the colour seen during the import stays.
    map.observe(&joined_window(101, 200));
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if let Some(result) = map.poll_background_import() {
            result?;
            break;
        }
        if Instant::now() >= deadline {
            return Err("import did not finish".into());
        }
        std::thread::yield_now();
    }
    assert_eq!(map.cells.get(&(7, 300, 300)), Some(&30));
    assert_eq!(
        map.cells.get(&(7, 101, 200)),
        Some(&180),
        "seen again with the colour it had before the import"
    );
    for position in [(7, 100, 200), (7, 103, 200)] {
        assert_eq!(map.cells.get(&position), None, "seen without ground");
    }
    assert_eq!(
        map.cells.get(&(7, 400, 400)),
        Some(&91),
        "ground without a known colour keeps the colour of the file"
    );
    assert_eq!(
        map.cells.get(&(7, 310, 310)),
        None,
        "the import replaces the map it started from"
    );
    assert!(map.cells_dirty, "the new ground is not in the imported file");
    Ok(())
}

#[cfg(bevy_shell)]
#[test]
fn a_released_cache_wins_over_the_older_copy_read_while_it_was_busy()
-> Result<(), Box<dyn std::error::Error>> {
    bevy_tasks::IoTaskPool::get_or_init(|| {
        bevy_tasks::TaskPoolBuilder::new().num_threads(1).build()
    });
    let root = tempfile::tempdir()?;
    let world = "11111111-1111-4111-8111-111111111111";
    let window = joined_window(100, 200);
    let mut map = Minimap::default();
    map.root = Some(root.path().into());
    map.bind_world(world);
    map.observe(&window);
    map.cells.extend([
        ((7, 500, 500), 90),
        ((7, 501, 500), 91),
        ((7, 100, 200), 77),
    ]);
    let path = map.path().ok_or("cache path")?;
    map.snapshot(Vec::new()).write_to(&path)?;

    let mut replacement = Minimap::default();
    replacement.root = Some(root.path().into());
    replacement.bind_world(world);
    replacement.observe(&window);
    replacement.enable_background_save();
    assert!(replacement.is_read_only());
    assert_eq!(replacement.cells.get(&(7, 500, 500)), Some(&90));

    // The other client forgets one distant tile, paints another and leaves.
    map.cells.remove(&(7, 500, 500));
    map.cells.insert((7, 501, 500), 40);
    map.cells.insert((7, 100, 200), 78);
    map.snapshot(Vec::new()).write_to(&path)?;
    map.cells_dirty = false;
    drop(map);
    let deadline = Instant::now() + Duration::from_secs(5);
    while (replacement.is_read_only() || replacement.background_io_pending())
        && Instant::now() < deadline
    {
        replacement.poll_background_save();
        std::thread::yield_now();
    }
    assert!(!replacement.is_read_only());
    assert_eq!(replacement.cells.get(&(7, 500, 500)), None);
    assert_eq!(replacement.cells.get(&(7, 501, 500)), Some(&40));
    Ok(())
}

#[cfg(bevy_shell)]
#[test]
fn a_map_that_cannot_be_saved_is_released_after_logout() -> Result<(), Box<dyn std::error::Error>> {
    bevy_tasks::IoTaskPool::get_or_init(|| {
        bevy_tasks::TaskPoolBuilder::new().num_threads(1).build()
    });
    let root = tempfile::tempdir()?;
    let mut map = Minimap::default();
    map.root = Some(root.path().into());
    map.bind_world("11111111-1111-4111-8111-111111111111");
    map.observe(&joined_window(100, 200));
    let path = map.path().ok_or("cache path")?;
    std::fs::create_dir(path.with_extension("tmp"))?;
    map.enable_background_save();
    map.cells.insert((7, 500, 500), 90);
    map.cells_dirty = true;
    let deadline = Instant::now() + Duration::from_secs(5);
    while map.flush_background() {
        if Instant::now() >= deadline {
            return Err("the failed save is repeated without end".into());
        }
        std::thread::yield_now();
    }
    assert!(map.feedback.contains("Could not save minimap"));
    // The file can be written again: closing the map still keeps the exploration.
    std::fs::remove_dir(path.with_extension("tmp"))?;
    drop(map);
    let deadline = Instant::now() + Duration::from_secs(5);
    while Saved::read_from(&path)?.is_none_or(|saved| saved.cells.is_empty()) {
        if Instant::now() >= deadline {
            return Err("the map was not saved on close".into());
        }
        std::thread::yield_now();
    }
    Ok(())
}
