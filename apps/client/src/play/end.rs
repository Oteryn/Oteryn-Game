//! Play session end reasons and the diagnostics returned to login.

use oteryn_platform_client::native_login::PublicClass;
use oteryn_session::SessionError;
use std::fmt;

/// Any session error ends play and returns to login with this public class.
#[must_use]
pub const fn public_class(_error: &SessionError) -> PublicClass {
    PublicClass::SessionUnavailable
}

/// The code and optional trace from a terminal server protocol error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProtocolErrorDiagnostic {
    pub(super) code: u32,
    pub(super) connection_trace: Option<[u8; 16]>,
}

impl fmt::Display for ProtocolErrorDiagnostic {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "E{:04}", self.code)?;
        if let Some(trace) = self.connection_trace {
            write!(formatter, " (trace ")?;
            for byte in trace {
                write!(formatter, "{byte:02x}")?;
            }
            write!(formatter, ")")?;
        }
        Ok(())
    }
}

/// How a play session ended: a failure returns to login and a committed logout
/// returns to character selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayEnd {
    Ended(PublicClass),
    ProtocolError(ProtocolErrorDiagnostic),
    LoggedOut,
}
