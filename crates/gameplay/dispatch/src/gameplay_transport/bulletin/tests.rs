use super::*;
use crate::gameplay_transport::tests::BulletinFixture;
use std::os::unix::fs::{PermissionsExt, symlink};
type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn operator_file_reload_publishes_future_events_and_rejects_invalid_replacements() -> TestResult {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let fixture = BulletinFixture::new()?;
    let path = fixture.path().join("bulletin.json");
    let source = BulletinSource::new(path.clone())
        .map_err(|error| std::io::Error::other(format!("{error:?}")))?;
    let first = r#"{"news":[{"title":"First","body":"Operator publication"}],"events":[]}"#;
    BulletinFixture::write(&path, first)?;
    assert_eq!(runtime.block_on(source.load()).as_deref(), Some(first));
    let future = r#"{"news":[],"events":[{"year":2027,"month":1,"day":12,"title":"Gathering","body":"Town square"}]}"#;
    BulletinFixture::write(&path, future)?;
    assert_eq!(runtime.block_on(source.load()).as_deref(), Some(future));
    for invalid in [
        future.replace("\"month\":1", "\"month\":13"),
        future.replace("\"day\":12", "\"day\":32"),
        first.replace("\"news\"", "\"credentials\""),
        "x".repeat(256 * 1024 + 1),
    ] {
        BulletinFixture::write(&path, invalid)?;
        assert!(runtime.block_on(source.load()).is_none());
    }
    std::fs::remove_file(path)?;
    assert!(runtime.block_on(source.load()).is_none());
    Ok(())
}

#[test]
fn operator_file_rejects_writable_and_symlink_replacements() -> TestResult {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let fixture = BulletinFixture::new()?;
    let path = fixture.path().join("bulletin.json");
    let attacker_path = fixture.path().join("attacker.json");
    let document = r#"{"news":[{"title":"Trusted","body":"Operator publication"}],"events":[]}"#;
    BulletinFixture::write(&path, document)?;
    let source = BulletinSource::new(path.clone())
        .map_err(|error| std::io::Error::other(format!("{error:?}")))?;
    assert_eq!(runtime.block_on(source.load()).as_deref(), Some(document));

    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o666))?;
    assert!(runtime.block_on(source.load()).is_none());
    std::fs::remove_file(&path)?;
    BulletinFixture::write(&attacker_path, document)?;
    symlink(&attacker_path, &path)?;
    assert!(runtime.block_on(source.load()).is_none());

    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn operator_file_keeps_the_validated_directory_when_the_path_is_replaced() -> TestResult {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let fixture = BulletinFixture::new()?;
    let directory = fixture.path().join("active");
    let retained_directory = fixture.path().join("retained");
    BulletinFixture::create_directory(&directory)?;
    let path = directory.join("bulletin.json");
    let trusted = r#"{"news":[{"title":"Trusted","body":"Original directory"}],"events":[]}"#;
    let spoofed = r#"{"news":[{"title":"Spoofed","body":"Replacement directory"}],"events":[]}"#;
    BulletinFixture::write(&path, trusted)?;
    let source = BulletinSource::new(path.clone())
        .map_err(|error| std::io::Error::other(format!("{error:?}")))?;

    assert_eq!(runtime.block_on(source.load()).as_deref(), Some(trusted));
    std::fs::rename(&directory, &retained_directory)?;
    BulletinFixture::create_directory(&directory)?;
    BulletinFixture::write(&path, spoofed)?;
    assert_eq!(runtime.block_on(source.load()).as_deref(), Some(trusted));

    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn operator_source_recovers_when_its_directory_is_created_later() -> TestResult {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let fixture = BulletinFixture::new()?;
    let directory = fixture.path().join("operator");
    let path = directory.join("bulletin.json");
    let source = BulletinSource::new(path.clone())
        .map_err(|error| std::io::Error::other(format!("{error:?}")))?;
    assert!(runtime.block_on(source.load()).is_none());

    BulletinFixture::create_directory(&directory)?;
    let document = r#"{"news":[],"events":[]}"#;
    BulletinFixture::write(&path, document)?;
    assert_eq!(runtime.block_on(source.load()).as_deref(), Some(document));
    assert_eq!(runtime.block_on(source.load()).as_deref(), Some(document));
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn relative_bulletin_uses_the_startup_working_directory() -> TestResult {
    let source = BulletinSource::new(PathBuf::from("bulletin.json"))
        .map_err(|error| std::io::Error::other(format!("{error:?}")))?;
    assert_eq!(source.parent, std::env::current_dir()?);
    Ok(())
}
