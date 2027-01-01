use std::{
    io,
    path::{Path, PathBuf},
    process::{Command, Output},
};

/// Width, height and the red, green and blue bytes of a saved screenshot.
pub fn saved_pixels(file: &[u8]) -> io::Result<(u32, u32, Vec<u8>)> {
    let mut reader = png::Decoder::new(io::Cursor::new(file))
        .read_info()
        .map_err(io::Error::other)?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| io::Error::other("screenshot size"))?;
    let mut rgb = vec![0; size];
    let frame = reader.next_frame(&mut rgb).map_err(io::Error::other)?;
    rgb.truncate(frame.buffer_size());
    Ok((frame.width, frame.height, rgb))
}

pub struct TestDir(tempfile::TempDir);

impl TestDir {
    pub fn new() -> io::Result<Self> {
        let parent = std::env::temp_dir().canonicalize()?;
        let mut builder = tempfile::Builder::new();
        builder.prefix("oteryn-test-");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(std::fs::Permissions::from_mode(0o700));
        }
        builder.tempdir_in(parent).map(Self)
    }

    #[cfg(bevy_shell)]
    pub fn keep(self) -> PathBuf {
        self.0.keep()
    }

    pub fn path(&self) -> &Path {
        self.0.path()
    }

    pub fn join(&self, name: impl AsRef<Path>) -> PathBuf {
        self.path().join(name)
    }
}

pub fn one_test_passed(output: &Output) -> bool {
    output.status.success()
        && String::from_utf8_lossy(&output.stdout)
            .lines()
            .any(|line| line.starts_with("test result: ok. 1 passed; 0 failed;"))
}

pub fn assert_one_test_passed(output: &Output) {
    assert!(
        one_test_passed(output),
        "Expected one successful child test. Status: {}\n{}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

pub fn with_relative_capture_path(
    check: impl FnOnce(&str, &Path) -> Result<(), Box<dyn std::error::Error>>,
) -> Result<(), Box<dyn std::error::Error>> {
    const CHILD: &str = "OTERYN_TEST_RELATIVE_CAPTURE_CWD";
    let cwd = std::env::current_dir()?.canonicalize()?;
    if std::env::var_os(CHILD).as_deref() == Some(cwd.as_os_str()) {
        let fixture = tempfile::tempdir_in(&cwd)?;
        let target = fixture.path().join("captures");
        return check(target.strip_prefix(&cwd)?.to_str().ok_or("fixture path")?, fixture.path());
    }
    let fixture = TestDir::new()?;
    let output = Command::new(std::env::current_exe()?)
        .args(["--exact", std::thread::current().name().ok_or("test name")?])
        .current_dir(fixture.path())
        .env(CHILD, fixture.path())
        .output()?;
    assert_one_test_passed(&output);
    Ok(())
}

#[test]
fn fixture_reservation_leaves_existing_directory_alone() -> io::Result<()> {
    let parent = TestDir::new()?;
    let occupied = parent.join("occupied");
    std::fs::create_dir(&occupied)?;
    std::fs::write(occupied.join("sentinel"), b"untouched")?;
    let collision = tempfile::Builder::new()
        .prefix("occupied")
        .rand_bytes(0)
        .tempdir_in(parent.path());
    assert!(collision.is_err_and(|error| error.kind() == io::ErrorKind::AlreadyExists));
    let reserved = tempfile::tempdir_in(parent.path())?;
    let available = reserved.path().to_path_buf();
    assert_ne!(available, occupied);
    drop(reserved);
    assert!(!available.exists());
    assert_eq!(std::fs::read(occupied.join("sentinel"))?, b"untouched");
    Ok(())
}

#[test]
fn zero_test_subprocess_is_rejected() -> io::Result<()> {
    let fixture = TestDir::new()?;
    let output = Command::new(std::env::current_exe()?)
        .args(["--exact", "oteryn_missing_test_target"])
        .current_dir(fixture.path())
        .output()?;
    assert!(output.status.success());
    assert!(!one_test_passed(&output));
    Ok(())
}
