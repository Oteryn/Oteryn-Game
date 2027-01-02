//! Read-only Svargrond challenge catalogue on the admitted session owner.

macro_rules! authority_methods {
    () => {
        $crate::gameplay_transport::item_use::drome_cube::authority_methods!();
        fn arena_catalogue_command(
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
        $crate::gameplay_transport::item_use::drome_cube::composed_methods!();
        async fn arena_catalogue_command(
            &self,
            admitted: connection::AdmittedSession,
            id: u64,
            payload: &[u8],
        ) -> Option<Vec<u8>> {
            self.arena_catalogue_wire(admitted, id, payload).await
        }
    };
}
pub(super) use composed_methods;
