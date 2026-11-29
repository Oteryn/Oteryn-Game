//! S13a party-gate observation. The disposition summary is diagnostic evidence.
use super::*;
use std::io::Write;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = tokio::time::Instant::now();
    let result = match std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        Some(root) => observe_and_write(clients, Path::new(&root)).await,
        None => Err("missing_capture_directory".into()),
    };
    let seconds = started.elapsed().as_secs_f64();
    match result {
        Ok(()) => evidence(&format!(
            "e2e_all scenario=S13a.client status=CAPTURED seconds={seconds:.3} evidence=disposition_summary"
        )),
        Err(error) => {
            let reason = error.to_string().split_whitespace().collect::<Vec<_>>().join("_");
            evidence(&format!(
                "e2e_all scenario=S13a.client status=FAIL seconds={seconds:.3} evidence={reason}"
            ));
        }
    }
}

async fn observe_and_write(clients: &SeamClients<'_>, root: &Path) -> TestResult {
    let observed = verdict::indexed_timeout(
        Duration::from_secs(420),
        super::client_row_s13c::flow(clients),
    )
    .await
    .map_err(|_| "party observation timed out")??;
    let summary = format!(
        "solo\tstatus={:?}\tdisposition={:?}\nrefusal\tstatus={:?}\tdisposition={:?}\n",
        observed.solo_status,
        observed.solo_disposition,
        observed.refusal_status,
        observed.refusal_disposition
    );
    write_summary(root, summary.as_bytes())?;
    Ok(())
}

fn write_summary(root: &Path, summary: &[u8]) -> std::io::Result<()> {
    let mut file = std::fs::File::create_new(root.join("s13a-expected.txt"))?;
    file.write_all(summary)?;
    file.sync_all()
}

#[test]
fn s13a_summary_write_rejects_missing_directory_and_existing_capture() -> TestResult {
    let directory = std::env::temp_dir().join(format!("oteryn-s13a-capture-{}", std::process::id()));
    std::fs::create_dir(&directory)?;
    let checked = (|| -> TestResult {
        assert_eq!(write_summary(&directory.join("missing"), b"data").unwrap_err().kind(), std::io::ErrorKind::NotFound);
        write_summary(&directory, b"first")?;
        assert_eq!(write_summary(&directory, b"second").unwrap_err().kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(directory.join("s13a-expected.txt"))?, b"first");
        Ok(())
    })();
    std::fs::remove_dir_all(directory)?;
    checked
}
