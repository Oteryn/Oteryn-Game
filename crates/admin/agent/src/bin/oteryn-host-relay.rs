#[cfg(target_os = "linux")]
#[tokio::main(flavor = "current_thread")]
async fn main() -> std::process::ExitCode {
    oteryn_admin_agent::host_lifecycle::relay::run_from_args().await
}

#[cfg(not(target_os = "linux"))]
fn main() -> Result<(), oteryn_admin_contracts::WireError> {
    Err("the ADM-03 relay requires Linux and systemd".into())
}
