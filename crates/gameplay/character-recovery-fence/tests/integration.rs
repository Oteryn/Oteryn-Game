use std::fs::{self, DirBuilder};
use std::os::unix::fs::DirBuilderExt;
use std::time::{SystemTime, UNIX_EPOCH};

use oteryn_gameplay_character_recovery_fence::CharacterRecoveryStore;

#[test]
#[allow(
    clippy::expect_used,
    reason = "Setup failures must fail the filesystem test"
)]
fn seal_exposes_the_successor_retained_across_reopen() -> Result<(), Box<dyn std::error::Error>> {
    let parent = std::env::temp_dir().join(format!(
        "oteryn-seal-{}-{}",
        std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos(),
    ));
    DirBuilder::new().mode(0o700).create(&parent)?;
    let directory = parent.join("retained");
    DirBuilder::new().mode(0o700).create(&directory)?;
    let first = [1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 16];
    let mut second = first;
    second[0] = 2;
    {
        let store = CharacterRecoveryStore::open(&directory, "character-primary", "game-ops")
            .expect("open empty retained store");
        drop(
            store
                .authorize_fresh_store(first, 100)
                .expect("authorize initial generation"),
        );
        drop(
            store
                .begin_recovery(1, second, 200)
                .expect("advance to successor"),
        );
    }
    let reopened = CharacterRecoveryStore::open(&directory, "character-primary", "game-ops")
        .expect("reopen retained store");
    let seal = reopened.seal_current().expect("seal retained successor");
    let record = seal.record();
    let observed = (
        record.recovery_generation,
        record.recovery_event_id,
        record.issued_at,
    );
    drop(seal);
    fs::remove_dir_all(parent)?;

    assert_eq!(observed, (2, second, 200));
    Ok(())
}
