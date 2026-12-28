//! The committed play disposition and the compatibility result returned from a view tick.

use super::feature_0512_channel_switch::view::SwitchTarget;
use oteryn_platform_client::native_login::PublicClass;
use oteryn_session::SessionError;

/// Any session error ends play and returns to login with this public class.
#[must_use]
pub const fn public_class(_error: &SessionError) -> PublicClass {
    PublicClass::SessionUnavailable
}

/// How a play session ended: the server ended it (back to login with this public class), or the
/// player logged out and the server committed it (back to character selection).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayEnd {
    Ended(PublicClass),
    LoggedOut,
    /// The connection ended with a logout request still awaiting confirmation.
    LogoutUnconfirmed,
}

#[derive(Clone, Debug)]
pub(crate) struct TerminalReport {
    pub(crate) end: PlayEnd,
    pub(crate) switch: Option<SwitchTarget>,
    pub(crate) training: bool,
    pub(crate) diagnostic: Option<Diagnostic>,
    pub(crate) transport_lost: bool,
}

#[derive(Clone, Copy, Debug)]
#[cfg_attr(
    not(bevy_shell),
    allow(dead_code, reason = "diagnostics are presented by the Bevy shell")
)]
pub(crate) struct Diagnostic {
    pub(crate) code: u32,
    pub(crate) trace: Option<[u8; 16]>,
}

impl TerminalReport {
    pub(in crate::play) fn new(end: PlayEnd) -> Self {
        Self {
            end,
            switch: None,
            training: false,
            diagnostic: None,
            transport_lost: false,
        }
    }
}
