use super::*;
use crate::host_lifecycle::tests::files;
use std::{
    fs,
    os::unix::fs::{MetadataExt as _, PermissionsExt, symlink},
    path::PathBuf,
    time::Duration,
};
use uuid::Uuid;

struct Fixture {
    root: PathBuf,
    store: StagedReleases,
}

impl Fixture {
    fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let root = std::env::temp_dir().join(format!("adm-stage-{}", Uuid::now_v7()));
        files::create_dir(&root)?;
        files::create_dir(root.join("activation"))?;
        files::create_dir(root.join("releases"))?;
        let directory = Dir::open_ambient_dir(&root, ambient_authority())?;
        let store = StagedReleases::open_at(&directory, fs::metadata(&root)?.uid())
            .map_err(|error| format!("{error:?}"))?;
        Ok(Self { root, store })
    }

    fn package(&self, manifest: &str) -> Result<(HostHash, PathBuf), Box<dyn std::error::Error>> {
        let package = digest(&Sha256::digest(manifest)).map_err(|error| format!("{error:?}"))?;
        let name = package.as_str().to_owned();
        let release = self.root.join("releases").join(name);
        files::create_dir(&release)?;
        files::write(release.join(MANIFEST), manifest)?;
        Ok((package, release))
    }

    fn stage(&self, bytes: &[u8]) -> Result<(HostHash, PathBuf), Box<dyn std::error::Error>> {
        let binary = digest(&Sha256::digest(bytes)).map_err(|error| format!("{error:?}"))?;
        let binary = binary.as_str().to_owned();
        let (package, release) = self.package(&format!("{binary}  {GAME_BINARY}\n"))?;
        files::create_dir(release.join("bin"))?;
        files::write(release.join(GAME_BINARY), bytes)?;
        fs::set_permissions(release.join(GAME_BINARY), fs::Permissions::from_mode(0o755))?;
        Ok((package, release))
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn deadline() -> Instant {
    Instant::now() + Duration::from_secs(5)
}

#[test]
fn switch_changes_only_the_pointer_for_a_verified_staged_build()
-> Result<(), Box<dyn std::error::Error>> {
    let fixture = Fixture::new()?;
    let (old, _) = fixture.stage(b"first game build")?;
    let (new, _) = fixture.stage(b"second game build")?;
    let first = fixture
        .store
        .switch(None, &old, None, deadline())
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        first,
        SwitchReceipt {
            previous: None,
            current: old.clone(),
            changed: true
        }
    );
    assert!(matches!(
        fixture.store.switch(None, &new, None, deadline()),
        Err(SwitchError::ActiveChanged)
    ));
    let next = fixture
        .store
        .switch(Some(&old), &new, None, deadline())
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        next,
        SwitchReceipt {
            previous: Some(old),
            current: new.clone(),
            changed: true
        }
    );
    let duplicate = fixture
        .store
        .switch(Some(&new), &new, None, deadline())
        .map_err(|e| format!("{e:?}"))?;
    assert!(!duplicate.changed);
    assert_eq!(
        fs::read(fixture.root.join("activation/current").join(GAME_BINARY))?,
        b"second game build"
    );
    Ok(())
}

#[test]
fn tampered_package_stops_before_switch_and_leaves_the_old_build_selected()
-> Result<(), Box<dyn std::error::Error>> {
    let fixture = Fixture::new()?;
    let (old, _) = fixture.stage(b"retained game build")?;
    let (new, staged) = fixture.stage(b"staged game build")?;
    fixture
        .store
        .switch(None, &old, None, deadline())
        .map_err(|e| format!("{e:?}"))?;
    files::write(staged.join(GAME_BINARY), b"changed game data")?;
    assert!(matches!(
        fixture.store.switch(Some(&old), &new, None, deadline()),
        Err(SwitchError::NotIssued(StagedError::DigestMismatch))
    ));
    assert_eq!(
        fixture.store.current().map_err(|e| format!("{e:?}"))?,
        Some(old)
    );
    Ok(())
}

/// The service account reads the release through its group and other bits.
#[test]
fn a_release_that_the_service_cannot_read_is_refused() -> Result<(), Box<dyn std::error::Error>> {
    let fixture = Fixture::new()?;
    let (package, staged) = fixture.stage(b"staged game build")?;
    let manifest = fs::read_to_string(staged.join(MANIFEST))?;
    fs::remove_dir_all(&staged)?;
    let data = digest(&Sha256::digest(b"data")).map_err(|error| format!("{error:?}"))?;
    let (listed, staged) =
        fixture.package(&format!("{manifest}{}  world/data\n", data.as_str()))?;
    drop(package);
    for name in ["bin", "world"] {
        files::create_dir(staged.join(name))?;
    }
    files::write(staged.join(GAME_BINARY), b"staged game build")?;
    files::write(staged.join("world/data"), b"data")?;
    let set =
        |path: &str, mode| fs::set_permissions(staged.join(path), fs::Permissions::from_mode(mode));
    set(GAME_BINARY, 0o755)?;
    for (path, open, closed) in [
        ("", 0o755, [0o700, 0o750, 0o705, 0o744]),
        ("world", 0o755, [0o700, 0o750, 0o705, 0o744]),
        ("world/data", 0o644, [0o600, 0o640, 0o604, 0o400]),
        (GAME_BINARY, 0o755, [0o700, 0o750, 0o744, 0o711]),
    ] {
        for mode in closed {
            set(path, mode)?;
            assert!(
                matches!(
                    fixture.store.verify(&listed, deadline()),
                    Err(StagedError::UnsafeLayout)
                ),
                "{path} {mode:o}"
            );
        }
        set(path, open)?;
        fixture
            .store
            .verify(&listed, deadline())
            .map_err(|error| format!("{path}: {error:?}"))?;
    }
    // Read-only modes are enough.
    set("world/data", 0o444)?;
    set(GAME_BINARY, 0o555)?;
    fixture
        .store
        .verify(&listed, deadline())
        .map_err(|error| format!("{error:?}"))?;
    Ok(())
}

#[test]
fn a_paired_configuration_is_verified_under_the_switch_lock()
-> Result<(), Box<dyn std::error::Error>> {
    let fixture = Fixture::new()?;
    let (old, _) = fixture.stage(b"retained game build")?;
    let (new, _) = fixture.stage(b"staged game build")?;
    fixture
        .store
        .switch(None, &old, None, deadline())
        .map_err(|e| format!("{e:?}"))?;
    let name = |bytes: &[u8]| digest(&Sha256::digest(bytes)).map_err(|e| format!("{e:?}"));
    let nodespec = NodespecSwitch {
        previous: name(b"one")?,
        current: name(b"two")?,
    };
    let link = fixture.root.join("activation/nodespec");
    let selected = format!("../nodespecs/{}", nodespec.previous.as_str());
    symlink(&selected, &link)?;
    let staged = fixture
        .root
        .join("nodespecs")
        .join(nodespec.current.as_str());
    files::create_dir_all(&staged)?;
    let staging = Dir::open_ambient_dir(fixture.root.join("nodespecs"), ambient_authority())?;
    let switch = || {
        let paired = Some((&staging, &nodespec));
        fixture.store.switch(Some(&old), &new, paired, deadline())
    };
    // The configuration changed after it was staged.
    files::write(staged.join("node.toml"), b"changed")?;
    assert!(matches!(
        switch(),
        Err(SwitchError::NotIssued(StagedError::DigestMismatch))
    ));
    assert_eq!(fs::read_link(&link)?, PathBuf::from(&selected));
    assert_eq!(
        fixture.store.current().map_err(|e| format!("{e:?}"))?,
        Some(old.clone())
    );
    files::write(staged.join("node.toml"), b"two")?;
    // The service account can no longer read it.
    for (path, closed, open) in [
        (staged.clone(), 0o700, 0o755),
        (staged.join("node.toml"), 0o600, 0o644),
    ] {
        fs::set_permissions(&path, fs::Permissions::from_mode(closed))?;
        assert!(matches!(
            switch(),
            Err(SwitchError::NotIssued(StagedError::UnsafeLayout))
        ));
        assert_eq!(fs::read_link(&link)?, PathBuf::from(&selected));
        fs::set_permissions(&path, fs::Permissions::from_mode(open))?;
    }
    switch().map_err(|e| format!("{e:?}"))?;
    assert_eq!(fs::read(link.join("node.toml"))?, b"two");
    Ok(())
}

#[test]
fn stage_refuses_traversal_symlinks_and_unlisted_entries() -> Result<(), Box<dyn std::error::Error>>
{
    let fixture = Fixture::new()?;
    let (traversal, _) = fixture.package(&format!("{}  ../outside\n", "0".repeat(64)))?;
    assert!(matches!(
        fixture.store.verify(&traversal, deadline()),
        Err(StagedError::UnsafeLayout)
    ));

    let (package, staged) = fixture.stage(b"staged game")?;
    files::write(staged.join("unlisted"), b"unmanifested")?;
    assert!(matches!(
        fixture.store.verify(&package, deadline()),
        Err(StagedError::UnsafeLayout)
    ));
    fs::remove_file(staged.join("unlisted"))?;

    let binary = staged.join(GAME_BINARY);
    fs::rename(&binary, fixture.root.join("outside"))?;
    symlink(fixture.root.join("outside"), binary)?;
    assert!(matches!(
        fixture.store.verify(&package, deadline()),
        Err(StagedError::UnsafeLayout)
    ));
    Ok(())
}

#[test]
fn missing_package_and_expired_switch_do_not_create_an_active_pointer()
-> Result<(), Box<dyn std::error::Error>> {
    let fixture = Fixture::new()?;
    let missing = HostHash::try_from("f".repeat(64))?;
    assert!(matches!(
        fixture.store.switch(None, &missing, None, deadline()),
        Err(SwitchError::NotIssued(StagedError::Missing))
    ));
    let (build, _) = fixture.stage(b"test game")?;
    assert!(matches!(
        fixture.store.switch(None, &build, None, Instant::now()),
        Err(SwitchError::NotIssued(StagedError::Deadline))
    ));
    assert_eq!(fixture.store.current().map_err(|e| format!("{e:?}"))?, None);
    Ok(())
}
