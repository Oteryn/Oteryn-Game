#[macro_use]
extern crate oteryn_client_ui;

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
    oteryn_client::updater::install_login_update();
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
    if std::env::args_os().any(|arg| arg == "--watch") {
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
    oteryn_client::updater::install_login_update();
    if let Some(result) = installation_check() {
        return result;
    }
    #[cfg(bevy_shell)]
    if std::env::args_os().any(|arg| arg == "--watch") {
        return match oteryn_client::cast_watch::run() {
            Ok(()) => std::process::ExitCode::SUCCESS,
            Err(error) => {
                leprintln!("Oteryn Watch: {error}", error = error);
                std::process::ExitCode::FAILURE
            }
        };
    }
    #[cfg(not(bevy_shell))]
    if std::env::args_os().any(|arg| arg == "--watch") {
        leprintln!("Oteryn Watch uses the native Windows desktop shell");
        return std::process::ExitCode::SUCCESS;
    }

    let config = match oteryn_client::NativeLoginConfig::from_process_env() {
        Ok(Some(config)) => config,
        Ok(None) => {
            lprintln!("Oteryn pre-native client: Windows desktop target only");
            return std::process::ExitCode::SUCCESS;
        }
        Err(error) => {
            eprintln!("Oteryn: {error}");
            return std::process::ExitCode::FAILURE;
        }
    };
    let client = match oteryn_client::ClientBootstrap::new() {
        Ok(client) => client,
        Err(error) => {
            eprintln!("Oteryn: {error}");
            return std::process::ExitCode::FAILURE;
        }
    };

    let mut entry = oteryn_client::reentry::Reentry::new(client.with_native_login(config));
    entry.request();
    let result = loop {
        if let Some(result) = entry.poll_with_admission(|admitted| {
            (
                admitted.world_id().to_owned(),
                admitted.channel_id().to_owned(),
            )
        }) {
            break result.map(|(_, _, route)| route);
        }
        std::thread::park_timeout(std::time::Duration::from_millis(10));
    };
    entry.shutdown();
    report_native_entry(result, std::io::stdout(), std::io::stderr())
}

#[cfg(not(any(windows, all(target_os = "linux", feature = "bevy-shell"))))]
fn report_native_entry(
    result: Result<(String, String), oteryn_client::GameplayEntryError>,
    mut stdout: impl std::io::Write,
    mut stderr: impl std::io::Write,
) -> std::process::ExitCode {
    use std::process::ExitCode;

    match result {
        Ok((world, channel)) => writeln!(
            stdout,
            "Oteryn: admitted to World {world} channel {channel}"
        )
        .map_or(ExitCode::FAILURE, |_| ExitCode::SUCCESS),
        Err(error) => {
            let _ = writeln!(stderr, "{}", oteryn_client::native_login::error_text(error));
            ExitCode::FAILURE
        }
    }
}

#[cfg(all(
    test,
    not(any(windows, all(target_os = "linux", feature = "bevy-shell")))
))]
mod tests {
    use super::report_native_entry;
    use oteryn_client::GameplayEntryError;
    use std::process::ExitCode;

    #[test]
    fn native_entry_reports_admitted_route() {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let status = report_native_entry(
            Ok(("world-id".to_owned(), "channel-id".to_owned())),
            &mut stdout,
            &mut stderr,
        );

        assert_eq!(status, ExitCode::SUCCESS);
        assert_eq!(
            stdout,
            b"Oteryn: admitted to World world-id channel channel-id\n"
        );
        assert!(stderr.is_empty());
    }

    #[test]
    fn native_entry_reports_refusal_and_fails() {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let status = report_native_entry(
            Err(GameplayEntryError::ChannelFull),
            &mut stdout,
            &mut stderr,
        );

        assert_eq!(status, ExitCode::FAILURE);
        assert_eq!(stderr, b"This channel is full.\n");
        assert!(stdout.is_empty());
    }
}
