use super::*;
use std::{
    fs,
    os::unix::fs::{MetadataExt as _, PermissionsExt, symlink},
    path::PathBuf,
    time::Duration,
};

struct Fixture {
    root: PathBuf,
    store: StagedReleases,
}

impl Fixture {
    fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let root = std::env::temp_dir().join(format!("adm-stage-{}", Uuid::now_v7()));
        fs::create_dir(&root)?;
        fs::create_dir(root.join("activation"))?;
        fs::create_dir(root.join("releases"))?;
        let directory = Dir::open_ambient_dir(&root, ambient_authority())?;
        let store = StagedReleases::open_at(&directory, fs::metadata(&root)?.uid())
            .map_err(|error| format!("{error:?}"))?;
        Ok(Self { root, store })
    }

    fn package(&self, manifest: &str) -> Result<(HostHash, PathBuf), Box<dyn std::error::Error>> {
        let package = digest(&Sha256::digest(manifest)).map_err(|error| format!("{error:?}"))?;
        let name = digest_text(&package).map_err(|error| format!("{error:?}"))?;
        let release = self.root.join("releases").join(name);
        fs::create_dir(&release)?;
        fs::write(release.join(MANIFEST), manifest)?;
        Ok((package, release))
    }

    fn stage(&self, bytes: &[u8]) -> Result<(HostHash, PathBuf), Box<dyn std::error::Error>> {
        let binary = digest(&Sha256::digest(bytes)).map_err(|error| format!("{error:?}"))?;
        let binary = digest_text(&binary).map_err(|error| format!("{error:?}"))?;
        let (package, release) = self.package(&format!("{binary}  {GAME_BINARY}\n"))?;
        fs::create_dir(release.join("bin"))?;
        fs::write(release.join(GAME_BINARY), bytes)?;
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
        .switch(None, &old, deadline())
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
        fixture.store.switch(None, &new, deadline()),
        Err(SwitchError::ActiveChanged)
    ));
    let next = fixture
        .store
        .switch(Some(&old), &new, deadline())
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
        .switch(Some(&new), &new, deadline())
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
        .switch(None, &old, deadline())
        .map_err(|e| format!("{e:?}"))?;
    fs::write(staged.join(GAME_BINARY), b"changed game data")?;
    assert!(matches!(
        fixture.store.switch(Some(&old), &new, deadline()),
        Err(SwitchError::NotIssued(StagedError::DigestMismatch))
    ));
    assert_eq!(
        fixture.store.current().map_err(|e| format!("{e:?}"))?,
        Some(old)
    );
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
    fs::write(staged.join("unlisted"), b"unmanifested")?;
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
        fixture.store.switch(None, &missing, deadline()),
        Err(SwitchError::NotIssued(StagedError::Missing))
    ));
    let (build, _) = fixture.stage(b"test game")?;
    assert!(matches!(
        fixture.store.switch(None, &build, Instant::now()),
        Err(SwitchError::NotIssued(StagedError::Deadline))
    ));
    assert_eq!(fixture.store.current().map_err(|e| format!("{e:?}"))?, None);
    Ok(())
}
