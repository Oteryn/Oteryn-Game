#[macro_use]
extern crate oteryn_client_ui;

/// Build the process runtime once for the pre-native entry.
#[cfg(not(any(windows, all(target_os = "linux", feature = "bevy-shell"))))]
fn native_client() -> Option<oteryn_client::ClientBootstrap> {
    match oteryn_client::ClientBootstrap::new() {
        Ok(client) => Some(client),
        Err(error) => {
            lprintln!("Oteryn: {error}", error = error);
            None
        }
    }
}

/// Installation checks finish before a login runtime or presentation package can be loaded.
fn installation_check() -> Option<std::process::ExitCode> {
    let requested = std::env::args_os().any(|argument| argument == "--check-packages");
    #[cfg(windows)]
    let smoke = std::env::args_os().any(|argument| argument == "--smoke");
    match oteryn_client::package_integrity::verify_current(requested) {
        Ok(report) if requested => {
            println!("{report}");
            Some(std::process::ExitCode::SUCCESS)
        }
        Ok(_) => None,
        Err(error) => {
            eprintln!("Oteryn installation check failed: {error}");
            #[cfg(windows)]
            if !requested && !smoke {
                oteryn_client::package_integrity::show_repair_required(&error);
            }
            Some(std::process::ExitCode::FAILURE)
        }
    }
}

/// Acquires the platform instance guard, then runs the Bevy desktop host.
#[cfg(any(windows, all(target_os = "linux", feature = "bevy-shell")))]
fn main() -> std::process::ExitCode {
    #[cfg(windows)]
    if let Some(result) = oteryn_client::updater::login_update_requested() {
        return result;
    }
    oteryn_client::crash_report::install_hook();
    #[cfg(windows)]
    let _instance = match oteryn_client::win_mutex::acquire_client_instance() {
        Ok(instance) => instance,
        Err(error) => {
            leprintln!("Oteryn: {error}", error = error);
            return std::process::ExitCode::from(3);
        }
    };
    if let Some(result) = installation_check() {
        return result;
    }
    #[cfg(target_os = "linux")]
    let _instance = match oteryn_client::linux_instance::acquire_client_instance() {
        Ok(instance) => instance,
        Err(error) => {
            leprintln!("Oteryn: {error}", error = error);
            return std::process::ExitCode::from(3);
        }
    };
    if std::env::args().any(|arg| arg == "--watch") {
        return match oteryn_client::cast_watch::run() {
            Ok(()) => std::process::ExitCode::SUCCESS,
            Err(error) => {
                leprintln!("Oteryn Watch: {error}", error = error);
                std::process::ExitCode::FAILURE
            }
        };
    }

    match oteryn_client::bevy_shell::run(std::env::args_os().skip(1)) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            oteryn_client::crash_report::record_startup_failure(
                "client",
                &format!("Bevy host failed: {error}"),
            );
            leprintln!("Error: {error:?}", error = error);
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(not(any(windows, all(target_os = "linux", feature = "bevy-shell"))))]
fn main() -> std::process::ExitCode {
    oteryn_client::crash_report::install_hook();
    if let Some(result) = installation_check() {
        return result;
    }
    #[cfg(bevy_shell)]
    if std::env::args().any(|arg| arg == "--watch") {
        return match oteryn_client::cast_watch::run() {
            Ok(()) => std::process::ExitCode::SUCCESS,
            Err(error) => {
                leprintln!("Oteryn Watch: {error}", error = error);
                std::process::ExitCode::FAILURE
            }
        };
    }
    #[cfg(not(bevy_shell))]
    if std::env::args().any(|arg| arg == "--watch") {
        leprintln!("Oteryn Watch uses the native Windows desktop shell");
        return std::process::ExitCode::SUCCESS;
    }

    if let Some(client) = native_client()
        && let Ok(Some(config)) =
            oteryn_client::NativeLoginConfig::from_env(|name| std::env::var(name).ok())
    {
        let mut entry = oteryn_client::reentry::Reentry::new(client.with_native_login(config));
        entry.request();
        let result = loop {
            if let Some(result) = entry.poll() {
                break result;
            }
            std::thread::park_timeout(std::time::Duration::from_millis(10));
        };
        entry.shutdown();
        use oteryn_client::GameplayEntryError;
        use oteryn_platform_client::native_login::PublicClass;
        if let Err(
            error @ (GameplayEntryError::ClientUpdateRequired { .. }
            | GameplayEntryError::Rejected(PublicClass::ClientUpdateRequired)),
        ) = result
        {
            eprintln!("{}", oteryn_client::native_login::error_text(error));
            return std::process::ExitCode::FAILURE;
        }
    }
    lprintln!("Oteryn pre-native client: Windows desktop target only");
    std::process::ExitCode::SUCCESS
}
