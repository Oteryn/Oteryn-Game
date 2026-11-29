//! Capture the interrupted Store purchase for native client replay.
use super::*;
use std::path::PathBuf;

pub(super) const CLIENT_ROW: usize = 306;

pub(super) fn capture_dir() -> Option<PathBuf> {
    std::env::var_os("E2E_ALL_CAPTURE_DIR").map(PathBuf::from)
}

pub(super) async fn run_packet(clients: &SeamClients<'_>, full: Option<bool>) {
    let capture = async {
        let root = capture_dir().ok_or("G22 capture directory missing")?;
        match full {
            Some(true) => Ok(()),
            Some(false) => Err("G22.full did not complete the live capture".into()),
            None => full_row_g22::capture_disconnect(clients, &root).await,
        }
    };
    match verdict::indexed_timeout(Duration::from_secs(90), verdict::observe(capture)).await {
        Ok(Ok(())) => evidence(
            "e2e_all scenario=G22.client status=CAPTURED evidence=reconfirmed-store-purchase",
        ),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=G22.client status=FAIL evidence={}",
            full_row_g22::compact(&error.to_string())
        )),
        Err(_) => evidence("e2e_all scenario=G22.client status=FAIL evidence=timeout"),
    }
}
