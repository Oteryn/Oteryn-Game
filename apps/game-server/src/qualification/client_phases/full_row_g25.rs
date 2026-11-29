//! G25: coin transfer quotes and coin market.
use super::*;

#[path = "coin_market_journey.rs"]
mod coin_market_journey;

pub(super) async fn run_packet(clients: &SeamClients<'_>, world: &BundleWorld) {
    let started = std::time::Instant::now();
    let result = verdict::indexed_timeout(
        Duration::from_secs(120),
        verdict::observe(coin_market_journey::run(clients, world)),
    )
    .await;
    let (status, detail) = match result {
        Ok(Ok(detail)) => ("PASS", token(detail)),
        Ok(Err(error)) => ("FAIL", token(&error.to_string())),
        Err(_) => ("FAIL", "step=journey;observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=G25.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn token(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join("-")
}
