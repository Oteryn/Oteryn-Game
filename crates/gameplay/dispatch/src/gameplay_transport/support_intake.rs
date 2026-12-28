//! Consented support intake from the current admitted session, without identity enrichment.
macro_rules! authority_methods {
    () => {
        fn support_intake_command(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _id: u64,
            _kind: u32,
            _payload: &[u8],
        ) -> impl std::future::Future<
            Output = $crate::gameplay_transport::support_intake::SupportIntakeOutcome,
        > {
            async { $crate::gameplay_transport::support_intake::SupportIntakeOutcome::Rejected }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn support_intake_command(
            &self,
            admitted: connection::AdmittedSession,
            id: u64,
            kind: u32,
            payload: &[u8],
        ) -> support_intake::SupportIntakeOutcome {
            self.support_intake_wire(admitted, id, kind, payload).await
        }
    };
}
pub(super) use composed_methods;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::support_intake::SupportIntakeOutcome;
