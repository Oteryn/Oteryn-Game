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
    #[cfg(test)]
    tool: Option<std::path::PathBuf>,
}

impl SecretService {
    pub(super) fn login(target: String) -> Self {
        Self {
            target,
            kind: "device-session",
            label: "--label=Oteryn remembered sign-in",
            #[cfg(test)]
            tool: None,
        }
    }

    pub(super) fn revocation(target: String) -> Self {
        Self {
            target,
            kind: "revocation",
            label: "--label=Oteryn pending device revocation",
            #[cfg(test)]
            tool: None,
        }
    }

    #[cfg(test)]
    pub(super) fn without_tool(path: std::path::PathBuf) -> Self {
        Self {
            tool: Some(path),
            ..Self::login("Oteryn/test".into())
        }
    }

    fn command(&self, operation: &str) -> Command {
        #[cfg(test)]
        let tool = self
            .tool
            .as_deref()
            .unwrap_or(std::path::Path::new("secret-tool"));
        #[cfg(not(test))]
        let tool = "secret-tool";
        let mut command = Command::new(tool);
        command.arg(operation);
        if operation == "store" {
            command.arg(self.label);
        }
        command.args(["application", "Oteryn", self.kind, &self.target]);
        if self.kind == "device-session" {
            command.env("SECRET_BACKEND", "service");
        }
        command.stderr(Stdio::null());
        command
    }

    fn login_request(&self, operation: &str, capture: bool) -> Result<Option<Vec<u8>>, String> {
        let mut child = self
            .command(operation)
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
}

impl Vault for SecretService {
    fn available(&self) -> bool {
        self.kind == "revocation" || self.login_request("lookup", false).is_ok()
    }

    fn read(&self) -> Result<Option<Vec<u8>>, String> {
        if self.kind == "device-session" {
            return self.login_request("lookup", true);
        }
        let mut child = self
            .command("lookup")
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
            .take(50)
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        if bytes.last() == Some(&b'\n') {
            bytes.pop();
        }
        if bytes.len() != 48 {
            return Err("Secret Service returned an invalid revocation credential".into());
        }
        Ok(Some(bytes))
    }

    fn write(&self, bytes: &[u8]) -> Result<(), String> {
        let mut child = self
            .command("store")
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

    fn write_process(&self, bytes: &[u8]) -> Result<bool, String> {
        Ok(self.write(bytes).is_ok())
    }

    fn clear(&self) -> Result<(), String> {
        if self.kind == "device-session" {
            return self.login_request("clear", false).map(|_| ());
        }
        let mut child = self
            .command("clear")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .map_err(|error| error.to_string())?;
        success(wait(&mut child)?)
    }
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
