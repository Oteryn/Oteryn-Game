//! N009: the admitted Character's own Platform sanction record, a fenced read of Game's
//! projection (`sanction-record-v1.md`). Platform remains the only sanction authority.

macro_rules! authority_methods {
    () => {
        fn sanction_record_query(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _id: u64,
            _payload: &[u8],
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { None }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn sanction_record_query(
            &self,
            admitted: connection::AdmittedSession,
            id: u64,
            payload: &[u8],
        ) -> Option<Vec<u8>> {
            self.sanction_record_wire(admitted, id, payload).await
        }
    };
}
pub(super) use composed_methods;
