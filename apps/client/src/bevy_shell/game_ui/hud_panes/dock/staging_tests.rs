use super::*;

#[test]
fn c2c_stale_dock_move_preserves_disjoint_move() -> io::Result<()> {
    use Widget::*;
    let root = tempfile::tempdir()?;
    let path = root.path().join("dock.json");
    let mut first = SidebarWidgets::load(&path)?;
    let mut second = first.clone();
    first.place(BattleList, Dock::Right, None);
    first.save(&path)?;
    second.place(Vip, Dock::Right, Some(Containers));
    second.save(&path)?;
    let order: Vec<_> = SidebarWidgets::load(&path)?
        .entries
        .into_iter()
        .map(|e| e.widget)
        .filter(|widget| !matches!(widget, Container(_) | BattleExtra(_)))
        .collect();
    assert_eq!(
        order,
        [Vip, Containers, Skills, AnalyticsSelector, BattleList]
    );
    Ok(())
}

#[test]
fn c2c_contended_reset_retries_on_settle() -> Result<(), Box<dyn std::error::Error>> {
    let root = tempfile::tempdir()?;
    let mut owner = HostOwner::new(Some(root.path().join("preferences.json")))?;
    owner.enter_character(Some([3; 16]));
    let path = owner.dock_layout_path().ok_or("missing dock path")?;
    let mut edited = SidebarWidgets {
        extra: true,
        ..Default::default()
    };
    edited.save(&path)?;
    bevy_tasks::IoTaskPool::get_or_init(|| bevy_tasks::TaskPoolBuilder::new().build());
    let mut app = App::new();
    app.insert_non_send(owner)
        .init_resource::<Persistence>()
        .init_resource::<SidebarWidgets>()
        .init_resource::<Time<Real>>()
        .add_observer(reset)
        .add_systems(Last, persist);
    app.update();
    let lock = crate::atomic_file::try_lock(&path)?;
    app.world_mut().trigger(LayoutReset);
    app.update();
    drop(lock);
    app.world_mut()
        .resource_mut::<Time<Real>>()
        .advance_by(SAVE_DELAY);
    app.update();
    super::super::tests::settle_dock(&mut app);
    assert_eq!(SidebarWidgets::load(&path)?, SidebarWidgets::default());
    Ok(())
}

#[test]
fn review_3376_stale_dock_saves_and_resets_rebase() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("dock.json");
    let mut first = SidebarWidgets::load(&path)?;
    let mut second = SidebarWidgets::load(&path)?;
    first.left = true;
    first.save(&path)?;
    second.extra = true;
    assert!(second.save(&path).is_ok(), "stale save should rebase");
    let combined = SidebarWidgets::load(&path)?;
    assert!(combined.left && combined.extra);
    first.reset(Some(&path))?;
    assert_eq!(SidebarWidgets::load(&path)?, SidebarWidgets::default());
    Ok(())
}

#[test]
fn review_3376_malformed_dock_is_recovered_on_save() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("dock.json");
    std::fs::write(&path, b"{")?;
    let mut edited = SidebarWidgets::load(&path).unwrap_or_default();
    edited.extra = true;
    assert!(edited.save(&path).is_ok());
    assert!(SidebarWidgets::load(&path)?.extra);
    Ok(())
}

#[test]
fn dock_save_uses_its_own_staging_path() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("dock.json");
    let in_progress = path.with_extension("json.tmp");
    std::fs::write(&in_progress, b"another writer")?;
    SidebarWidgets::default().save(&path)?;
    assert_eq!(std::fs::read(&in_progress)?, b"another writer");
    assert!(path.is_file());
    Ok(())
}
