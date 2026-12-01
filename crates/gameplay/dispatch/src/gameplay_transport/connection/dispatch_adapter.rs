use super::*;
use oteryn_gameplay_dispatch_connection::admission;
use oteryn_gameplay_dispatch_core::connection_seam::{ConnectionAdmission, ConnectionTransport};

pub(in crate::gameplay_transport) struct DispatchTransport;

impl ConnectionTransport for DispatchTransport {
    fn refuse_observer_bootstrap<S: AsyncWrite + Unpin>(
        stream: &mut S,
        frame: &[u8],
    ) -> impl Future<Output = Result<(), ConnectionEnd>> {
        super::super::spectate_session::refuse_observer_bootstrap(stream, frame)
    }

    fn report_admission_refusal(refusal: AdmissionRefusal) {
        super::report_admission_refusal(refusal);
    }

    fn operator_event(line: &str) {
        super::super::operator_event(line);
    }

    fn write_frame<S: AsyncWrite + Unpin>(
        stream: &mut S,
        frame: &[u8],
    ) -> impl Future<Output = std::io::Result<()>> {
        write_frame(stream, frame)
    }
}

impl<A: FreshAdmissionAuthority> ConnectionAdmission for CoreAuthority<'_, A> {
    type Transport = DispatchTransport;

    fn fresh_capability_selection(
        &self,
        supported: &[u32],
    ) -> impl Future<Output = Option<SelectedCapabilities>> {
        fresh_capability_selection(self.0, supported)
    }

    fn activity_scope_snapshot(
        &self,
        admitted: AdmittedSession,
    ) -> impl Future<Output = Result<Option<Vec<u8>>, ()>> {
        self.0.activity_scope_snapshot(admitted)
    }

    fn house_scope_ack(
        &self,
        admitted: AdmittedSession,
    ) -> impl Future<Output = Result<Option<(u64, Vec<u8>)>, ()>> {
        self.0.house_scope_ack(admitted)
    }

    fn client_bulletin(&self) -> impl Future<Output = Option<String>> {
        self.0.client_bulletin()
    }
}

#[allow(
    clippy::result_large_err,
    reason = "the terminal outcome carries the existing admitted connection for loss recovery"
)]
pub(in crate::gameplay_transport) async fn admit_frame_by<S, A, I>(
    stream: &mut S,
    frame: &[u8],
    authority: &A,
    identifiers: &I,
    deadline: tokio::time::Instant,
) -> Result<AdmittedSession, ConnectionEnd>
where
    S: AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
    I: ConnectionIdentifiers,
{
    admission::admit_frame_by(
        stream,
        frame,
        &CoreAuthority(authority),
        identifiers,
        deadline,
    )
    .await
}

pub(in crate::gameplay_transport) async fn hold_refused<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    admitted: AdmittedSession,
    policy: LivenessPolicy,
) -> ConnectionEnd {
    admission::hold_refused::<DispatchTransport, _>(stream, admitted, policy).await
}

#[cfg(test)]
pub(super) async fn hold_admitted<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    admitted: AdmittedSession,
) -> ConnectionEnd {
    admission::hold_admitted::<DispatchTransport, _>(stream, admitted).await
}

pub(super) async fn close_admitted<S: AsyncWrite + Unpin>(
    stream: &mut S,
    admitted: AdmittedSession,
    error: FoundationProtocolError,
) -> ConnectionEnd {
    admission::close_admitted::<DispatchTransport, _>(stream, admitted, error).await
}

pub(super) async fn send_join_unavailable<S: AsyncWrite + Unpin>(stream: &mut S, generation: u64) {
    admission::send_join_unavailable::<DispatchTransport, _>(stream, generation).await
}

pub(super) fn join_unavailable<S: AsyncWrite + Unpin>(
    stream: &mut S,
    admitted: AdmittedSession,
    generation: u64,
) -> std::pin::Pin<Box<impl Future<Output = ConnectionEnd>>> {
    admission::join_unavailable::<DispatchTransport, _>(stream, admitted, generation)
}

pub(super) async fn send_error<S: AsyncWrite + Unpin>(
    stream: &mut S,
    error: FoundationProtocolError,
    generation: u64,
) -> std::io::Result<()> {
    admission::send_error::<DispatchTransport, _>(stream, error, generation).await
}
