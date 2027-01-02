//! The Bevy host for non-Windows development builds (`--features bevy-shell`); on Windows
//! `oteryn-client` runs the same host.
fn main() -> std::process::ExitCode {
    #[cfg(windows)]
    if let Some(result) = oteryn_client::updater::login_update_requested() {
        return result;
    }
    oteryn_client::crash_report::install_hook();
    oteryn_client::updater::install_login_update();
    #[cfg(windows)]
    let _instance = match oteryn_client::win_mutex::acquire_client_instance() {
        Ok(instance) => instance,
        Err(error) => {
            eprintln!("Oteryn: {error}");
            return std::process::ExitCode::from(3);
        }
    };
    let requested = std::env::args_os().any(|arg| arg == "--check-packages");
    match oteryn_client::package_integrity::verify_current(requested) {
        Ok(report) if requested => {
            println!("{report}");
            return std::process::ExitCode::SUCCESS;
        }
        Ok(_) => {}
        Err(error) => {
            eprintln!("Oteryn installation check failed: {error}");
            #[cfg(windows)]
            if !requested {
                oteryn_client::package_integrity::show_repair_required(&error);
            }
            return std::process::ExitCode::FAILURE;
        }
    }
    #[cfg(target_os = "linux")]
    let _instance = match oteryn_client::linux_instance::acquire_client_instance() {
        Ok(instance) => instance,
        Err(error) => {
            eprintln!("Oteryn: {error}");
            return std::process::ExitCode::from(3);
        }
    };
    if std::env::args_os().any(|arg| arg == "--watch") {
        return match oteryn_client::cast_watch::run() {
            Ok(()) => std::process::ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("Oteryn Watch: {error}");
                std::process::ExitCode::FAILURE
            }
        };
    }
    match oteryn_client::bevy_shell::run(std::env::args_os().skip(1)) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Oteryn Bevy host: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
