//! G25: coin transfer quotes and coin market.
use super::*;

#[path = "coin_market_journey.rs"]
mod coin_market_journey;

pub(super) async fn run_packet(clients: &SeamClients<'_>, world: &BundleWorld) {
    let started = std::time::Instant::now();
    let result = verdict::observe(coin_market_journey::run(clients, world)).await;
    let (status, detail) = match result {
        Ok(detail) => ("PASS", token(detail)),
        Err(error) => ("FAIL", token(&error.to_string())),
    };
    evidence(&format!(
        "e2e_all scenario=G25.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
    if status == "PASS" {
        evidence("e2e_all scenario=G25.client status=CAPTURED evidence=wallet-listing-gift-frames");
    }
}

fn token(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join("-")
}
