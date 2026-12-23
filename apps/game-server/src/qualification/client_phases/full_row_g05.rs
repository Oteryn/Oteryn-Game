//! G05 delegates local settings persistence to the native client's app-level test.
use super::*;

const SETTINGS_TEST: &str = "e2e_n05_settings_export_import_backup_defaults_and_corrupt_file";

pub(super) async fn run_packet(_clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result = verdict::observe(client_settings()).await;
    let (status, detail) = match result {
        Ok(()) => ("PASS", SETTINGS_TEST.to_owned()),
        Err(error) => (
            "FAIL",
            error
                .to_string()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join("-"),
        ),
    };
    evidence(&format!(
        "e2e_all scenario=G05.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

async fn client_settings() -> TestResult {
    client_library_tests(SETTINGS_TEST, &[SETTINGS_TEST], Some(1)).await
}

/// Kills a still-running cargo when the row is dropped, e.g. by the no-progress watchdog.
struct Cargo(std::process::Child);

impl Drop for Cargo {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            // GNU `timeout` forwards TERM to cargo's process group; SIGKILL would orphan it.
            let _ = std::process::Command::new("kill")
                .args(["-TERM", &self.0.id().to_string()])
                .status();
            let _ = self.0.wait();
        }
    }
}

/// Runs the native client's library tests matching `filter` and requires every one of `names`
/// to have passed. The wait yields, so the row's watchdog stays live while cargo runs.
pub(super) async fn client_library_tests(
    filter: &str,
    names: &[&str],
    exact_count: Option<usize>,
) -> TestResult {
    let log = std::env::temp_dir().join(format!(
        "oteryn-client-tests-{}-{}.log",
        std::process::id(),
        filter.replace(':', "-"),
    ));
    let file = std::fs::File::create(&log)?;
    let mut cargo = Cargo(
        std::process::Command::new("timeout")
            .args([
                "--kill-after=10s",
                "900s",
                "cargo",
                "+1.100.1",
                "test",
                "--locked",
                "-p",
                "oteryn-client",
                "--lib",
                filter,
                "--",
                "--format",
                "pretty",
            ])
            .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
            .stdout(file.try_clone()?)
            .stderr(file)
            .spawn()?,
    );
    // A cold client build passes no check for minutes; `timeout` above is its only bound.
    verdict::Harness::global().bounded_wait(
        tokio::time::Instant::now() + Duration::from_secs(900),
        "client-tests",
    );
    let status = loop {
        if let Some(status) = cargo.0.try_wait()? {
            break status;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    };
    let output = String::from_utf8_lossy(&std::fs::read(&log)?).into_owned();
    let _ = std::fs::remove_file(&log);
    if !status.success() || !tests_passed(&output, names, exact_count) {
        eprintln!("{output}");
        return Err(format!("step=client-tests observed={status}").into());
    }
    Ok(())
}

/// Every name has its own `ok` line and the summary shows no failed or ignored test.
fn tests_passed(output: &str, names: &[&str], exact_count: Option<usize>) -> bool {
    let named = names.iter().all(|name| {
        let suffix = format!("::{name} ... ok");
        output
            .lines()
            .any(|line| line.starts_with("test ") && line.ends_with(&suffix))
    });
    let summary = output.lines().any(|line| {
        line.starts_with("test result: ok. ")
            && line.contains(" passed; 0 failed; 0 ignored;")
            && exact_count
                .is_none_or(|count| line.starts_with(&format!("test result: ok. {count} passed;")))
    });
    named && summary
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_failed_or_ignored_test_does_not_pass() {
        let ok = "test a::one ... ok\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured";
        assert!(tests_passed(ok, &["one"], Some(1)));
        assert!(tests_passed(ok, &["one"], None));
        assert!(!tests_passed(ok, &["one"], Some(2)));
        assert!(!tests_passed(ok, &["two"], None));
        let ignored = ok.replace("0 ignored", "1 ignored");
        assert!(!tests_passed(&ignored, &["one"], None));
    }
}
