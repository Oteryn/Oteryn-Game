//! PARITY-REPORT-1 player reports composed from the admitted actor and current Channel owner.
//! The reporter identity and position are server facts; the client supplies only the report.

macro_rules! authority_methods {
    () => {
        fn player_report_command(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _id: u64,
            _kind: u32,
            _payload: &[u8],
        ) -> impl std::future::Future<
            Output = $crate::gameplay_transport::player_report::PlayerReportOutcome,
        > {
            async { $crate::gameplay_transport::player_report::PlayerReportOutcome::Rejected }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn player_report_command(
            &self,
            admitted: connection::AdmittedSession,
            id: u64,
            kind: u32,
            payload: &[u8],
        ) -> player_report::PlayerReportOutcome {
            self.player_report_wire(admitted, id, kind, payload).await
        }
    };
}
pub(super) use composed_methods;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::player_report::PlayerReportOutcome;
