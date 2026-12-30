//! A26: every spell and rune shows the effects, missiles and refusals of Crystal. Select with rows=332:1.
use super::*;
use full_row_a17::Steps;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut steps = Steps::new("A26");
    Box::pin(journey(&mut steps, clients)).await;
    steps.finish("a26");
}

async fn journey(steps: &mut Steps, _clients: &SeamClients<'_>) {
    steps
        .check("written", 1, async {
            Err::<(), _>("this row has no steps yet".into())
        })
        .await;
}
