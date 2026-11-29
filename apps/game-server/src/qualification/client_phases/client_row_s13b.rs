//! Diagnostic mana observations for S13b while live wire replay is unavailable.
use super::*;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let result = async {
        use std::io::Write;
        let root = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("S13b capture directory missing")?;
        let observed = super::client_row_s13c::observed(clients)
            .await
            .as_ref()
            .map_err(|error| error.clone())?;
        let path = std::path::Path::new(&root).join("s13b-expected.txt");
        let mut file = std::fs::File::create_new(path)?;
        writeln!(file, "{}\n{}", observed.vitals_before, observed.vitals_after)?;
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(observed)
    }
    .await;
    match result {
        Ok(value) => {
            verdict::Harness::global().shared_failure("S13b-client-replay-unavailable");
            evidence(&format!(
                "e2e_all scenario=S13b.client status=FAIL evidence=live_wire_replay_unavailable mana={}->{} spent={}",
                value.mana_before,
                value.mana_after,
                value.mana_before - value.mana_after,
            ));
        }
        Err(error) => {
            verdict::Harness::global().shared_failure("S13b-client-capture");
            let error = error.to_string().replace(' ', "_");
            evidence(&format!("e2e_all scenario=S13b.client status=FAIL evidence={error}"));
        }
    }
}
