//! A22: creatures and NPCs turn, appear, wander, flee and die as in Crystal. Select with rows=328:1.
use super::*;
use full_row_a17::Steps;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut steps = Steps::new("A22");
    Box::pin(journey(&mut steps, clients)).await;
    steps.finish("a22");
}

async fn journey(steps: &mut Steps, _clients: &SeamClients<'_>) {
    steps
        .check("written", 1, async {
            Err::<(), _>("this row has no steps yet".into())
        })
        .await;
}
