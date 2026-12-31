//! Where a client without an option finds the pictures of its interface.
use std::path::PathBuf;

/// Cargo places a local build in target/{debug,release}. Prefer a packaged
/// directory, even if incomplete: validation must report damaged installations.
pub(super) fn default_ui_root(directory: &std::path::Path) -> PathBuf {
    let packaged = directory.join("ui-assets");
    if !packaged.exists()
        && matches!(
            directory.file_name().and_then(|s| s.to_str()),
            Some("debug" | "release")
        )
        && let Some(target) = directory.parent()
        && target.ends_with("target")
        && let Some(workspace) = target.parent()
        && workspace.join("apps/client/Cargo.toml").is_file()
    {
        return workspace.join("apps/client/installer/ui-assets");
    }
    packaged
}

#[test]
fn cargo_build_uses_installer_assets_but_never_masks_a_broken_package() -> std::io::Result<()> {
    let root = tempfile::tempdir()?;
    let client = root.path().join("apps/client");
    std::fs::create_dir_all(&client)?;
    std::fs::write(client.join("Cargo.toml"), "")?;
    let exe_dir = root.path().join("target/release");
    assert_eq!(
        default_ui_root(&exe_dir),
        client.join("installer/ui-assets")
    );
    let packaged = exe_dir.join("ui-assets");
    std::fs::create_dir_all(&packaged)?;
    assert_eq!(default_ui_root(&exe_dir), packaged);
    Ok(())
}
