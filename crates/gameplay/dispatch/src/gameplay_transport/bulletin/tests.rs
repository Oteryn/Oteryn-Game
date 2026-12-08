use super::*;
use std::os::unix::fs::{PermissionsExt, symlink};
type TestResult = Result<(), Box<dyn std::error::Error>>;

fn scratch(label: &str) -> Result<PathBuf, std::io::Error> {
    let path = std::env::temp_dir().join(format!(
        "oteryn-bulletin-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or_default()
    ));
    std::fs::create_dir(&path)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700))?;
    Ok(path)
}

#[test]
fn operator_file_reload_publishes_future_events_and_rejects_invalid_replacements() -> TestResult {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let directory = scratch("reload")?;
    let path = directory.join("bulletin.json");
    let source = BulletinSource::new(path.clone())
        .map_err(|error| std::io::Error::other(format!("{error:?}")))?;
    let first = r#"{"news":[{"title":"First","body":"Operator publication"}],"events":[]}"#;
    std::fs::write(&path, first)?;
    assert_eq!(runtime.block_on(source.load()).as_deref(), Some(first));
    let future = r#"{"news":[],"events":[{"year":2027,"month":1,"day":12,"title":"Gathering","body":"Town square"}]}"#;
    std::fs::write(&path, future)?;
    assert_eq!(runtime.block_on(source.load()).as_deref(), Some(future));
    for invalid in [
        future.replace("\"month\":1", "\"month\":13"),
        future.replace("\"day\":12", "\"day\":32"),
        first.replace("\"news\"", "\"credentials\""),
        "x".repeat(256 * 1024 + 1),
    ] {
        std::fs::write(&path, invalid)?;
        assert!(runtime.block_on(source.load()).is_none());
    }
    std::fs::remove_file(path)?;
    assert!(runtime.block_on(source.load()).is_none());
    std::fs::remove_dir(directory)?;
    Ok(())
}

#[test]
fn operator_file_rejects_writable_and_symlink_replacements() -> TestResult {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let directory = scratch("replacement")?;
    let path = directory.join("bulletin.json");
    let attacker_path = directory.join("attacker.json");
    let document = r#"{"news":[{"title":"Trusted","body":"Operator publication"}],"events":[]}"#;
    std::fs::write(&path, document)?;
    let source = BulletinSource::new(path.clone())
        .map_err(|error| std::io::Error::other(format!("{error:?}")))?;
    assert_eq!(runtime.block_on(source.load()).as_deref(), Some(document));

    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o666))?;
    assert!(runtime.block_on(source.load()).is_none());
    std::fs::remove_file(&path)?;
    std::fs::write(&attacker_path, document)?;
    symlink(&attacker_path, &path)?;
    assert!(runtime.block_on(source.load()).is_none());

    std::fs::remove_file(path)?;
    std::fs::remove_file(attacker_path)?;
    std::fs::remove_dir(directory)?;
    Ok(())
}

#[test]
fn operator_file_keeps_the_validated_directory_when_the_path_is_replaced() -> TestResult {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let directory = scratch("ancestor")?;
    let retained_directory = directory.with_extension("retained");
    let path = directory.join("bulletin.json");
    let trusted = r#"{"news":[{"title":"Trusted","body":"Original directory"}],"events":[]}"#;
    let spoofed = r#"{"news":[{"title":"Spoofed","body":"Replacement directory"}],"events":[]}"#;
    std::fs::write(&path, trusted)?;
    let source = BulletinSource::new(path.clone())
        .map_err(|error| std::io::Error::other(format!("{error:?}")))?;

    std::fs::rename(&directory, &retained_directory)?;
    std::fs::create_dir(&directory)?;
    std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o700))?;
    std::fs::write(&path, spoofed)?;
    assert_eq!(runtime.block_on(source.load()).as_deref(), Some(trusted));

    std::fs::remove_file(path)?;
    std::fs::remove_dir(directory)?;
    std::fs::remove_file(retained_directory.join("bulletin.json"))?;
    std::fs::remove_dir(retained_directory)?;
    Ok(())
}
