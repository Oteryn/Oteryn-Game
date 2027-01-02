// A35 shares the two-player scene of A34, so it is a child module of that row.
mod full_row_a35 {
    use super::*;

    pub(super) async fn run_packet(clients: &SeamClients<'_>) {
        full_row_a34::run_a35(clients).await;
    }
}
