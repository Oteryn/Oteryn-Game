//! The native client refuses entry when Obscura disappears from the owner directory.
use url::Url;

#[path = "support/client_directory_game.rs"]
mod fixture;

#[test]
fn removed_directory_channel_shows_login_refusal()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let client = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| fixture::enter(tempfile::tempdir()?.path(), None, || Ok(())))?;
    fixture::join_before_deadline(client, "native client")?
}
