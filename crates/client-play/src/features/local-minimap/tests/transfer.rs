use super::*;
use crate::play::{PlayView, SettingsState};

#[test]
fn minimap_settings_transfer_is_bound_validated_and_persistent()
-> Result<(), Box<dyn std::error::Error>> {
    let fixture = tempfile::tempdir()?;
    let root = fixture.path().join("t074");
    let mut map = Minimap::default();
    map.root = Some(root.join("maps"));
    map.bind_world("11111111-1111-4111-8111-111111111111");
    map.binding = Some(([1; 32], [2; 32], 1));
    map.load()?;
    map.set_cell_colour((7, 500, 500), 55);
    map.edit_marker(500, 500, 7, "Home".into(), 1)?;
    let active = map.path().ok_or("active map")?;
    let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 200), 7, &[])?;
    view.minimap = std::sync::Arc::new(std::sync::Mutex::new(map));
    let mut settings = SettingsState::new(Some(root.join("settings.json")));
    let export = root.join("portable.json");
    settings.request_minimap_transfer(false, export.clone());
    assert!(settings.apply_minimap_transfer(&mut view)?);
    settings.request_minimap_transfer(false, export.clone());
    assert!(settings.apply_minimap_transfer(&mut view).is_err());
    lock(&view.minimap).edit_marker(500, 500, 7, "Changed".into(), 2)?;
    settings.request_minimap_transfer(true, export.clone());
    assert!(settings.apply_minimap_transfer(&mut view)?);
    assert_eq!(lock(&view.minimap).markers[0].label, "Home");
    let bytes = std::fs::read(&active)?;
    let mut saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&export)?)?;
    let mut invalid = saved.clone();
    invalid["saved"]["cells"][0][0] = serde_json::json!(100);
    std::fs::write(root.join("invalid.json"), serde_json::to_vec(&invalid)?)?;
    settings.request_minimap_transfer(true, root.join("invalid.json"));
    assert!(settings.apply_minimap_transfer(&mut view).is_err());
    assert_eq!(std::fs::read(&active)?, bytes);
    let mut other_epoch = saved.clone();
    other_epoch["binding"][2] = serde_json::json!(2);
    std::fs::write(root.join("epoch.json"), serde_json::to_vec(&other_epoch)?)?;
    settings.request_minimap_transfer(true, root.join("epoch.json"));
    assert!(settings.apply_minimap_transfer(&mut view).is_err());
    assert_eq!(std::fs::read(&active)?, bytes);
    saved["world"] = serde_json::json!("22222222-2222-4222-8222-222222222222");
    std::fs::write(root.join("wrong.json"), serde_json::to_vec(&saved)?)?;
    settings.request_minimap_transfer(true, root.join("wrong.json"));
    assert!(settings.apply_minimap_transfer(&mut view).is_err());
    assert_eq!(std::fs::read(&active)?, bytes);
    std::fs::create_dir(active.with_extension("tmp"))?;
    settings.request_minimap_transfer(true, export);
    assert!(settings.apply_minimap_transfer(&mut view).is_err());
    assert_eq!(lock(&view.minimap).markers[0].label, "Home");
    assert_eq!(std::fs::read(&active)?, bytes);
    std::fs::remove_dir(active.with_extension("tmp"))?;
    let mut reopened = Minimap::default();
    reopened.root = Some(root.join("maps"));
    reopened.bind_world("11111111-1111-4111-8111-111111111111");
    reopened.binding = Some(([1; 32], [2; 32], 1));
    reopened.load()?;
    assert_eq!(reopened.markers[0].label, "Home");
    assert!(reopened.cells.contains_key(&(7, 500, 500)));
    drop(view);
    drop(reopened);
    Ok(())
}

#[cfg(bevy_shell)]
#[test]
fn a_minimap_export_is_written_beside_the_frames() -> Result<(), Box<dyn std::error::Error>> {
    bevy_tasks::IoTaskPool::get_or_init(|| {
        bevy_tasks::TaskPoolBuilder::new().num_threads(1).build()
    });
    let fixture = tempfile::tempdir()?;
    let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 200), 7, &[])?;
    view.bind_test_minimap(fixture.path().join("maps"));
    view.enable_background_minimap_save();
    let mut settings = SettingsState::new(None);
    let export = fixture.path().join("portable.json");
    // The second export must not replace the file of the first.
    for written in [true, false] {
        settings.request_minimap_transfer(false, export.clone());
        assert!(!settings.apply_minimap_transfer(&mut view)?);
        let deadline = Instant::now() + Duration::from_secs(5);
        let result = loop {
            if let Some(result) = view.poll_background_minimap_save() {
                break result;
            }
            if Instant::now() >= deadline {
                return Err("the export did not finish".into());
            }
            std::thread::yield_now();
        };
        assert_eq!(result.is_ok(), written);
        assert!(export.is_file());
    }
    let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&export)?)?;
    assert_eq!(
        saved["saved"]["cells"][0],
        serde_json::json!([7, 500, 500, 55])
    );
    Ok(())
}
