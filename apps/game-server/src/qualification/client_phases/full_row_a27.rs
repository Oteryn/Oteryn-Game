//! A27: item behaviours no other row checks: look, trade, containers, throw, forge. Select with rows=333:1.
use super::*;
use full_row_a17::Steps;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut steps = Steps::new("A27");
    Box::pin(journey(&mut steps, clients)).await;
    steps.finish("a27");
}

async fn journey(steps: &mut Steps, _clients: &SeamClients<'_>) {
    steps
        .check("written", 1, async {
            Err::<(), _>("this row has no steps yet".into())
        })
        .await;
}
