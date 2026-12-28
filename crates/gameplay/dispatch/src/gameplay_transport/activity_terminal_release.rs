//! Preserve the existing abandoned/mismatched terminal-release owners across a
//! native Activity return. No session is retired while its room participant
//! still lacks a committed return, and no client command is manufactured.
use super::connection::{AdmittedSession, GraceExpiryResult};
use super::{ComposedFreshAdmission, TerminalRelease};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn release_activity_terminal(
        &self,
        original: AdmittedSession,
        release: TerminalRelease,
    ) -> GraceExpiryResult {
        self.activities()
            .release_activity_terminal(original, release)
            .await
    }
}
