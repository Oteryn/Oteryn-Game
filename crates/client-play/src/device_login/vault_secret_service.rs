//! Store Linux device credentials in the user's Secret Service collection.
use super::Vault;
use std::{
    io::{Read, Write},
    process::{Child, Command, ExitStatus, Stdio},
    time::{Duration, Instant},
};

pub(super) struct SecretService {
    target: String,
    kind: &'static str,
    label: &'static str,
    #[cfg(any(test, feature = "test-support"))]
    tool: Option<std::path::PathBuf>,
    #[cfg(any(test, feature = "test-support"))]
    sandbox: Option<bool>,
}

impl SecretService {
    pub(super) fn login(target: String) -> Self {
        Self {
            target,
            kind: "device-session",
            label: "--label=Oteryn remembered sign-in",
            #[cfg(any(test, feature = "test-support"))]
            tool: None,
            #[cfg(any(test, feature = "test-support"))]
            sandbox: None,
        }
    }

    pub(super) fn revocation(target: String) -> Self {
        Self {
            target,
            kind: "revocation",
            label: "--label=Oteryn pending device revocation",
            #[cfg(any(test, feature = "test-support"))]
            tool: None,
            #[cfg(any(test, feature = "test-support"))]
            sandbox: None,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn with_tool(path: std::path::PathBuf) -> Self {
        Self {
            tool: Some(path),
            ..Self::login("Oteryn/test".into())
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn with_sandboxed_tool(path: std::path::PathBuf, environment: &str) -> Self {
        Self {
            sandbox: Some(sandboxed(|key| key == environment, false)),
            ..Self::with_tool(path)
        }
    }

    fn sandboxed(&self) -> bool {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(sandbox) = self.sandbox {
            return sandbox;
        }
        in_sandbox()
    }

    fn tool_path(&self) -> &std::path::Path {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(tool) = &self.tool {
            return tool;
        }
        std::path::Path::new("secret-tool")
    }

    fn command(&self, operation: &str) -> Result<Command, String> {
        if self.sandboxed() {
            return Err("Secret Service storage is disabled in this sandbox".into());
        }
        let mut command = Command::new(self.tool_path());
        command.arg(operation);
        if operation == "store" {
            command.arg(self.label);
        }
        command.args(["application", "Oteryn", self.kind, &self.target]);
        command
            .env("SECRET_BACKEND", "service")
            .stderr(Stdio::null());
        Ok(command)
    }

    fn login_request(&self, operation: &str, capture: bool) -> Result<Option<Vec<u8>>, String> {
        let mut child = self
            .command(operation)?
            .stdin(Stdio::null())
            .stdout(if capture {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| error.to_string())?;
        let status = wait(&mut child)?;
        if status.success() {
            let mut bytes = Vec::new();
            if let Some(output) = child.stdout.take() {
                output
                    .take(1025)
                    .read_to_end(&mut bytes)
                    .map_err(|error| error.to_string())?;
            }
            return Ok(Some(bytes));
        }
        // libsecret uses exit 1 for both an absent item and a service error.
        // Only the error emits a diagnostic. Never surface helper output.
        let mut diagnostic = [0];
        if status.code() == Some(1)
            && let Some(mut stderr) = child.stderr.take()
            && stderr.read(&mut diagnostic).is_ok_and(|length| length == 0)
        {
            return Ok(None);
        }
        Err("Secret Service request failed".into())
    }

    fn proves_absence(&self) -> Result<bool, String> {
        const SERVICE: &str = "org.freedesktop.Secret.Service";
        const PATH: &str = "/org/freedesktop/secrets";
        let alias = self.busctl(&["call", PATH, SERVICE, "ReadAlias", "s", "default"])?;
        let collection = alias["data"][0]
            .as_str()
            .filter(|path| *path != "/")
            .ok_or("Secret Service has no default collection")?;
        let locked = self.busctl(&[
            "get-property",
            collection,
            "org.freedesktop.Secret.Collection",
            "Locked",
        ])?;
        // SearchItems returns separate arrays for unlocked and locked items.
        // A successful read of the default collection alone cannot rule out another locked item.
        let matches = self.busctl(&[
            "call",
            PATH,
            SERVICE,
            "SearchItems",
            "a{ss}",
            "2",
            "application",
            "Oteryn",
            self.kind,
            &self.target,
        ])?;
        Ok(alias["type"] == "o"
            && locked["type"] == "b"
            && locked["data"] == false
            && matches["type"] == "aoao"
            && matches["data"] == serde_json::json!([[], []]))
    }

    fn busctl(&self, args: &[&str]) -> Result<serde_json::Value, String> {
        let [op, args @ ..] = args else {
            return Err("Missing Secret Service operation".into());
        };
        #[cfg(any(test, feature = "test-support"))]
        let tool = self.tool.as_ref().map_or_else(
            || std::path::PathBuf::from("busctl"),
            |fixture| fixture.with_file_name("busctl"),
        );
        #[cfg(not(any(test, feature = "test-support")))]
        let tool = "busctl";
        let mut child = Command::new(tool)
            .args(["--user", "--json=short", op, "org.freedesktop.secrets"])
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .stdin(Stdio::null())
            .spawn()
            .map_err(|error| error.to_string())?;
        success(wait(&mut child)?)?;
        let mut bytes = Vec::new();
        child
            .stdout
            .take()
            .ok_or("Secret Service reply unavailable")?
            .take(4096)
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        serde_json::from_slice(&bytes).map_err(|_| "Invalid Secret Service reply".into())
    }
}

impl Vault for SecretService {
    fn available(&self) -> bool {
        self.kind == "revocation" || self.login_request("lookup", false).is_ok()
    }

    fn process_only(&self) -> bool {
        use rustix::fs::{Access, access};
        use std::path::Path;
        let executable = |path: &Path| path.is_file() && access(path, Access::EXEC_OK).is_ok();
        if self.sandboxed() {
            return true;
        }
        let tool = self.tool_path();
        if tool.components().count() > 1 {
            return !executable(tool);
        }
        let path = std::env::var_os("PATH").unwrap_or_else(|| "/bin:/usr/bin".into());
        !std::env::split_paths(&path).any(|entry| executable(&entry.join(tool)))
    }

    fn probe_write(&self) -> bool {
        let probe = Self {
            target: self.target.clone(),
            kind: "device-session-probe",
            label: "--label=Oteryn credential storage check",
            #[cfg(any(test, feature = "test-support"))]
            tool: self.tool.clone(),
            #[cfg(any(test, feature = "test-support"))]
            sandbox: self.sandbox,
        };
        // Clearing the login item later needs a provable absence, so require it here.
        probe.write(b"storage check").is_ok()
            && probe.clear().is_ok()
            && matches!(probe.proves_absence(), Ok(true))
    }

    fn read(&self) -> Result<Option<Vec<u8>>, String> {
        if self.kind == "device-session" {
            return self.login_request("lookup", true);
        }
        let mut child = self
            .command("lookup")?
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|error| error.to_string())?;
        success(wait(&mut child)?)?;
        let mut bytes = Vec::new();
        child
            .stdout
            .take()
            .ok_or_else(|| "Secret Service stdout unavailable".to_owned())?
            .take(87)
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        if bytes.last() == Some(&b'\n') {
            bytes.pop();
        }
        // Rotation entries add a space and the 36-byte family UUID.
        if !matches!(bytes.len(), 48 | 85) {
            return Err("Secret Service returned an invalid revocation credential".into());
        }
        Ok(Some(bytes))
    }

    fn write(&self, bytes: &[u8]) -> Result<(), String> {
        let mut child = self
            .command("store")?
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .map_err(|error| error.to_string())?;
        let write = child
            .stdin
            .take()
            .ok_or_else(|| "Secret Service stdin unavailable".to_owned())
            .and_then(|mut input| input.write_all(bytes).map_err(|error| error.to_string()));
        let status = wait(&mut child);
        write?;
        success(status?)
    }

    fn write_process(&self, _: &[u8]) -> Result<bool, String> {
        // Process-only credentials do not need a persistent revocation entry.
        Ok(false)
    }

    fn credential_absent(&self) -> Result<bool, String> {
        Ok(self.read()?.is_none() && self.proves_absence()?)
    }

    fn clear(&self) -> Result<(), String> {
        if self.kind == "device-session" {
            self.login_request("clear", false)?;
            if self.credential_absent()? {
                return Ok(());
            }
            return Err("Secret Service could not confirm credential removal".into());
        }
        let mut child = self
            .command("clear")?
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .map_err(|error| error.to_string())?;
        success(wait(&mut child)?)
    }
}

fn in_sandbox() -> bool {
    sandboxed(
        |name| std::env::var_os(name).is_some(),
        std::path::Path::new("/.flatpak-info").exists(),
    )
}

fn sandboxed(has_env: impl Fn(&str) -> bool, flatpak_info: bool) -> bool {
    flatpak_info || has_env("FLATPAK_ID") || has_env("SNAP")
}

fn success(status: ExitStatus) -> Result<(), String> {
    if status.success() {
        Ok(())
    } else {
        Err("Secret Service request failed".into())
    }
}

fn wait(child: &mut Child) -> Result<ExitStatus, String> {
    let deadline = Instant::now() + Duration::from_secs(1);
    loop {
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            return Ok(status);
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Secret Service request timed out".into());
        }
        std::thread::sleep(remaining.min(Duration::from_millis(10)));
    }
}

#[cfg(any(test, feature = "test-support"))]
mod tests {
    use super::*;

    #[test]
    fn linux_probe_without_busctl_does_not_offer_remembering() -> Result<(), String> {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().map_err(|error| error.to_string())?;
        let tool = root.path().join("secret-tool");
        std::fs::write(&tool, "#!/bin/sh\nexit 0\n").map_err(|error| error.to_string())?;
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o700))
            .map_err(|error| error.to_string())?;
        let mut vault = SecretService::with_tool(tool);
        vault.sandbox = Some(false);
        assert!(!vault.probe_write());
        Ok(())
    }

    #[test]
    fn linux_sandbox_refuses_enrollment_and_revocation_store() {
        for (environment, flatpak_info) in [
            (Some("FLATPAK_ID"), false),
            (Some("SNAP"), false),
            (None, true),
        ] {
            let restricted = sandboxed(|key| environment == Some(key), flatpak_info);
            assert!(restricted);
            for mut vault in [
                SecretService::login("test".into()),
                SecretService::revocation("test".into()),
            ] {
                vault.sandbox = Some(restricted);
                assert!(vault.command("store").is_err());
                assert!(vault.write(b"fixture").is_err());
                assert_eq!(vault.write_process(b"fixture"), Ok(false));
            }
        }
    }

    #[test]
    fn linux_all_secret_tool_operations_pin_the_service_backend() -> Result<(), String> {
        for mut vault in [
            SecretService::login("test".into()),
            SecretService::revocation("test".into()),
        ] {
            vault.sandbox = Some(false);
            for operation in ["lookup", "clear", "store"] {
                assert!(vault.command(operation)?.get_envs().any(|(key, value)| {
                    key == "SECRET_BACKEND" && value == Some(std::ffi::OsStr::new("service"))
                }));
            }
        }
        Ok(())
    }
}
