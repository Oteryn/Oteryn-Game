//! A23: every item USE shows the words, effects and refusals of Crystal. Select with rows=329:1.
use super::*;
use full_row_a17::Steps;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut steps = Steps::new("A23");
    Box::pin(journey(&mut steps, clients)).await;
    steps.finish("a23");
}

async fn journey(steps: &mut Steps, _clients: &SeamClients<'_>) {
    steps
        .check("written", 1, async {
            Err::<(), _>("this row has no steps yet".into())
        })
        .await;
}
