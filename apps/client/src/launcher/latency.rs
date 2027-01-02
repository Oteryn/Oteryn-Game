//! TCP connection time to the gateway used by native login. No login request is sent.
use bevy::prelude::*;
use bevy_tasks::{IoTaskPool, Task, futures::check_ready};
use oteryn_platform_client::PlatformClientConfig;
use std::{
    net::TcpStream,
    time::{Duration, Instant},
};
use url::Url;

const REFRESH: Duration = Duration::from_secs(30);
const DEADLINE: Duration = Duration::from_secs(3);
const ADDRESS_TIMEOUT: Duration = Duration::from_secs(1);

#[derive(Resource, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum LoginLatency {
    #[default]
    Checking,
    Unconfigured,
    Unavailable,
    Measured(Duration),
}

/// The integrated client supplies its live gateway. No address means the form is hidden.
#[derive(Resource, Default, PartialEq)]
pub(super) struct LoginGateway(pub(super) Option<String>);
pub(super) struct LoginLatencyPlugin;

impl Plugin for LoginLatencyPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<LoginLatency>()
            .add_systems(Update, poll);
    }
}

#[derive(Default)]
struct Schedule {
    pending: Option<(Instant, Task<LoginLatency>)>,
    refresh_at: Option<Instant>,
}

fn poll(
    gateway: Res<LoginGateway>,
    mut schedule: Local<Schedule>,
    mut status: ResMut<LoginLatency>,
) {
    if gateway.is_changed() {
        *schedule = Schedule::default();
        status.set_if_neq(LoginLatency::Checking);
    }
    let Some(address) = gateway.0.as_ref() else {
        return;
    };
    let now = Instant::now();
    if let Some((deadline, task)) = &mut schedule.pending {
        if let Some(result) = check_ready(task) {
            status.set_if_neq(result);
            schedule.pending = None;
            schedule.refresh_at = Some(now + REFRESH);
        } else if now >= *deadline {
            // The system resolver may outlive the deadline. Keep the same worker until it
            // returns so a stalled lookup cannot queue more lookups or delay the UI.
            status.set_if_neq(LoginLatency::Unavailable);
        }
        return;
    }
    if schedule.refresh_at.is_some_and(|at| now < at) {
        return;
    }
    let deadline = now + DEADLINE;
    let url = address.clone();
    schedule.pending = Some((
        deadline,
        IoTaskPool::get().spawn(async move { connect(&url, deadline) }),
    ));
}

fn connect(gateway: &str, deadline: Instant) -> LoginLatency {
    if gateway.is_empty() {
        return LoginLatency::Unconfigured;
    }
    if gateway.contains(['@', '?', '#'])
        || gateway.chars().any(char::is_whitespace)
        || PlatformClientConfig::new(gateway).is_err()
    {
        return LoginLatency::Unavailable;
    }
    let Some(addresses) = Url::parse(gateway)
        .ok()
        .and_then(|url| url.socket_addrs(|| None).ok())
    else {
        return LoginLatency::Unavailable;
    };
    for address in addresses {
        let start = Instant::now();
        let remaining = deadline.saturating_duration_since(start);
        if remaining.is_zero() {
            break;
        }
        if TcpStream::connect_timeout(&address, remaining.min(ADDRESS_TIMEOUT)).is_ok() {
            let connected = Instant::now();
            if connected <= deadline {
                return LoginLatency::Measured(connected.duration_since(start));
            }
        }
    }
    LoginLatency::Unavailable
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Read, net::TcpListener};

    #[test]
    fn measures_tcp_without_sending_login_data() -> std::io::Result<()> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let url = format!("http://{}/v1/login", listener.local_addr()?);
        assert!(matches!(
            connect(&url, Instant::now() + DEADLINE),
            LoginLatency::Measured(_)
        ));
        let (mut client, _) = listener.accept()?;
        assert_eq!(client.read(&mut [0_u8; 1])?, 0);
        drop(listener);
        assert!(matches!(
            connect(&url, Instant::now() + DEADLINE),
            LoginLatency::Unavailable
        ));
        assert!(matches!(
            connect("", Instant::now() + DEADLINE),
            LoginLatency::Unconfigured
        ));
        Ok(())
    }
}
