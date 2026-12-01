//! Dispatch-owned hooks used by the gameplay connection during admission.

use crate::{
    authority::AdmissionAuthority,
    capabilities::SelectedCapabilities,
    connection::{AdmissionRefusal, AdmittedSession, ConnectionEnd},
};
use std::future::Future;
use tokio::io::AsyncWrite;

/// Admission operations that require dispatch's gameplay composition.
pub trait ConnectionAdmission: AdmissionAuthority {
    type Transport: ConnectionTransport;

    fn fresh_capability_selection(
        &self,
        supported: &[u32],
    ) -> impl Future<Output = Option<SelectedCapabilities>>;

    fn activity_scope_snapshot(
        &self,
        admitted: AdmittedSession,
    ) -> impl Future<Output = Result<Option<Vec<u8>>, ()>>;

    fn house_scope_ack(
        &self,
        admitted: AdmittedSession,
    ) -> impl Future<Output = Result<Option<(u64, Vec<u8>)>, ()>>;

    fn client_bulletin(&self) -> impl Future<Output = Option<String>>;
}

/// Observer admission, diagnostics and the existing dispatch frame-write seam.
pub trait ConnectionTransport {
    fn refuse_observer_bootstrap<S: AsyncWrite + Unpin>(
        stream: &mut S,
        frame: &[u8],
    ) -> impl Future<Output = Result<(), ConnectionEnd>>;

    fn report_admission_refusal(refusal: AdmissionRefusal);

    fn operator_event(line: &str);

    /// Use the same framed write path as the admitted connection, including test fault injection.
    fn write_frame<S: AsyncWrite + Unpin>(
        stream: &mut S,
        frame: &[u8],
    ) -> impl Future<Output = std::io::Result<()>>;
}
