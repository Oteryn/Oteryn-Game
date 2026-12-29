//! An update to a release in which one file changed.
use super::{install::*, read_release_pointer};
use oteryn_platform_client::updates::UpdateError;
use std::{error::Error, fs, io::Write, path::Path};

const CLIENT: &str = "oteryn-client.exe";
const ASSET: &str = "assets/ui/theme.bin";
const NOTICE: &str = "NOTICE.txt";

/// Writes a stored (not compressed) package, so a changed byte stays one changed byte.
fn package(path: &Path, client: &[u8]) -> Result<(), Box<dyn Error>> {
    let mut zip = zip::ZipWriter::new(fs::File::create(path)?);
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, bytes) in [
        (CLIENT, client),
        (ASSET, b"same theme".as_slice()),
        (NOTICE, b"same notice".as_slice()),
    ] {
        zip.start_file(name, options)?;
        zip.write_all(bytes)?;
    }
    zip.finish()?;
    Ok(())
}

fn assert_release(slot: &Path, client: &[u8]) -> Result<(), Box<dyn Error>> {
    assert_eq!(fs::read(slot.join(CLIENT))?, client);
    assert_eq!(fs::read(slot.join(ASSET))?, b"same theme");
    assert_eq!(fs::read(slot.join(NOTICE))?, b"same notice");
    Ok(())
}

#[test]
fn an_update_with_one_changed_file_starts_the_new_build_and_a_damaged_one_does_not()
-> Result<(), Box<dyn Error>> {
    let fixture = tempfile::tempdir()?;
    let root = fixture.path();
    let releases = root.join("releases");
    let zip = root.join("package.zip");

    package(&zip, b"client build one")?;
    install(&zip, root, "rel-a", None)?;
    assert_eq!(read_release_pointer(root)?.trim(), "rel-a");

    package(&zip, b"client build two")?;
    install(&zip, root, "rel-b", None)?;
    // The launcher starts the release this pointer names.
    assert_eq!(read_release_pointer(root)?.trim(), "rel-b");
    assert_release(&releases.join("rel-b"), b"client build two")?;
    assert_release(&releases.join("rel-a"), b"client build one")?;
    // The old build is not taken for the new package.
    verify_archive(&zip, &releases.join("rel-b"))?;
    assert_eq!(
        verify_archive(&zip, &releases.join("rel-a")),
        Err(UpdateError::Verification)
    );

    package(&zip, b"client build three")?;
    let mut bytes = fs::read(&zip)?;
    let at = bytes
        .windows(b"build three".len())
        .position(|part| part == b"build three")
        .ok_or("the client bytes are not in the package")?;
    bytes[at] = b'B';
    fs::write(&zip, bytes)?;
    assert_eq!(
        install(&zip, root, "rel-c", None),
        Err(UpdateError::Verification)
    );
    assert_eq!(read_release_pointer(root)?.trim(), "rel-b");
    assert_release(&releases.join("rel-b"), b"client build two")?;
    // Neither the damaged release nor its unpacked files stay behind.
    let mut left = fs::read_dir(&releases)?
        .map(|entry| entry.map(|entry| entry.file_name()))
        .collect::<Result<Vec<_>, _>>()?;
    left.sort();
    assert_eq!(left, ["rel-a", "rel-b"]);
    Ok(())
}
