//! A25: advance, refusal and combat messages and damage colours. Select with rows=331:1.
use super::*;
use full_row_a17::Steps;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut steps = Steps::new("A25");
    Box::pin(journey(&mut steps, clients)).await;
    steps.finish("a25");
}

async fn journey(steps: &mut Steps, _clients: &SeamClients<'_>) {
    steps
        .check("written", 1, async {
            Err::<(), _>("this row has no steps yet".into())
        })
        .await;
}
