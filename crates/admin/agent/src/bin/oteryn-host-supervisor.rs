#[cfg(target_os = "linux")]
#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), oteryn_admin_contracts::WireError> {
    oteryn_admin_agent::host_lifecycle::supervisor::run_systemd_connection().await
}

#[cfg(not(target_os = "linux"))]
fn main() -> Result<(), oteryn_admin_contracts::WireError> {
    Err("ADM-03 supervisor requires Linux and systemd".into())
}
