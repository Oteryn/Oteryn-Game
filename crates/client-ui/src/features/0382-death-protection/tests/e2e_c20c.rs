//! SCENARIO_MATRIX C20c replay coverage.
//!
//! The native client consumes the server command-result payload in
//! `crates/client-ui/src/features/0382-death-protection/protocol.rs::decode`, which delegates to
//! `crates/protocol-oteryn/src/death_protection.rs::DeathProtectionReply::decode`; the visible HUD
//! value is produced by `crates/client-ui/src/features/0382-death-protection/view.rs::notice`.

use super::{decode, notice};

#[test]
#[ignore = "requires this run's live C20c capture"]
fn replays_real_death_protection_receipt() -> Result<(), Box<dyn std::error::Error>> {
    let directory =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("C20c capture directory missing")?;
    let directory = std::path::Path::new(&directory);
    let payload = std::fs::read(directory.join("c20c-death-protection.bin"))?;
    let expected = std::fs::read_to_string(directory.join("c20c-expected.txt"))?;
    let decoded = decode(&payload).ok_or("C20c captured reply failed native decoding")?;
    let receipt = decoded.0.as_ref().ok_or("C20c receipt was absent")?;
    assert_eq!(receipt.consumed.join("\n"), expected);
    assert_eq!(notice(receipt), "Death — consumed: Twist Of Fate");
    Ok(())
}
