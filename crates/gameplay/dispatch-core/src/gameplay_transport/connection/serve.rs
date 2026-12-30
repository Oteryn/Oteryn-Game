//! Core part of `gameplay_transport::connection::serve`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod house_transfer;
pub mod integrity;
pub mod result;
pub mod step_clock_trace;
pub mod wake_exit;

use super::*;
use crate::gameplay_transport::operator_event;
pub use wake_exit::discarded_guard_refusal;

pub enum ServeEnd {
    Transferred(Box<AdmittedSession>),
    Disconnected,
    CommandFailure(CommandFailure),
    FrameReadFailed(std::io::ErrorKind),
    CommandRecovery(&'static str),
    ControlLost(&'static str),
    LoggedOut,
    Closed(FoundationProtocolError),
}

pub struct CommandFailure {
    pub stage: &'static str,
    pub kind: String,
}

impl ServeEnd {
    pub fn log_command_close(
        &self,
        admitted: AdmittedSession,
        command: Option<u32>,
        failure: Option<CommandFailure>,
    ) {
        let (stage, kind) = if let Some(failure) = failure {
            (failure.stage, failure.kind)
        } else {
            match self {
                Self::CommandFailure(failure) => (failure.stage, failure.kind.clone()),
                Self::CommandRecovery(stage) => (*stage, "OutcomeUnavailable".into()),
                Self::ControlLost(stage) => (*stage, "ControlLost".into()),
                Self::Disconnected => ("command", "OutcomeUnavailable".into()),
                Self::Closed(error) => ("command", format!("{error:?}")),
                Self::FrameReadFailed(error) => ("command", format!("{error:?}")),
                Self::LoggedOut | Self::Transferred(_) => return,
            }
        };
        let command = command.map_or_else(|| "unknown".into(), |kind| kind.to_string());
        operator_event(&format!(
            "event=serve_command_close stage={stage} kind={kind} command={command} next_command_id={}",
            admitted.continuity.next_command_id,
        ));
    }

    pub fn command_recovery(woken: bool, reason: &'static str) -> Self {
        if woken {
            Self::ControlLost(reason)
        } else {
            Self::CommandRecovery(reason)
        }
    }

    #[track_caller]
    pub fn finish(self, admitted: AdmittedSession) -> ConnectionEnd {
        self.finish_with_phase(admitted, None)
    }

    #[track_caller]
    pub fn finish_with_phase(
        self,
        admitted: AdmittedSession,
        phase: Option<&'static str>,
    ) -> ConnectionEnd {
        if let Self::Closed(error) = &self {
            crate::gameplay_transport::listener::transport_owner(admitted);
            crate::durability::set_holder_session_generations(
                admitted.continuity.connection_generation,
                admitted
                    .item_fence
                    .map(|fence| fence.character_lease_generation),
            );

            crate::gameplay_transport::tcp_tls::record_protocol_failure(error);
        }
        let reason = match &self {
            Self::Transferred(_) => "transferred",
            Self::Disconnected | Self::CommandFailure(_) => "disconnected",
            Self::FrameReadFailed(_) => "frame_read_failed",
            Self::CommandRecovery(_) => "command_recovery",
            Self::ControlLost(_) => "control_lost",
            Self::LoggedOut => "logged_out",
            Self::Closed(_) => "protocol_error",
        };
        let path = match &self {
            Self::CommandRecovery(path) | Self::ControlLost(path) => format!(" path={path}"),
            _ => String::new(),
        };
        let phase = phase.map_or_else(String::new, |phase| format!(" phase={phase}"));
        // Without its build directory, which would push the line number out of the log field.
        let caller = std::panic::Location::caller();
        let file = caller
            .file()
            .rsplit_once("gameplay_transport/")
            .map_or(caller.file(), |(_, file)| file);
        operator_event(&format!(
            "event=serve_end reason={reason}{path}{phase} source={} next_command_id={} server_sequence={}",
            format_args!("{file}:{}", caller.line()),
            admitted.continuity.next_command_id,
            admitted.continuity.server_sequence,
        ));
        match self {
            Self::Transferred(next) => ConnectionEnd::AdmittedThenDisconnected(*next),
            Self::Disconnected | Self::CommandFailure(_) | Self::CommandRecovery(_) => {
                ConnectionEnd::AdmittedThenDisconnected(admitted)
            }
            Self::FrameReadFailed(kind) => {
                ConnectionEnd::AdmittedThenFrameReadFailed(admitted, kind)
            }
            Self::ControlLost(_) => ConnectionEnd::AdmittedThenControlLost(admitted),
            Self::LoggedOut => ConnectionEnd::AdmittedThenLoggedOut(admitted),
            Self::Closed(error) => ConnectionEnd::AdmittedThenClosed(admitted, error),
        }
    }
}

/// Routes a storage refusal through the ordinary sequenced USE result.
pub fn reject_unavailable_use() -> UseOutcome {
    UseOutcome::rejected()
}
