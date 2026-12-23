//! W21.client on its own Character: the levelled, armed Knight starts next to the boss lever.
use super::*;

pub(super) async fn run_packet(row: &'static str, clients: &SeamClients<'_>) {
    character_prep::indexed_with_dedicated_character(
        row,
        clients,
        "NODE_BOOT_W21_ACCOUNT",
        async |clients, fixture| report(clients, fixture).await,
    )
    .await;
}

async fn report(clients: &SeamClients<'_>, fixture: &mut character_prep::PositionFixture) {
    character_prep::declare_seeded(
        "W21.client",
        "level-1000-knight,royal-axe,boss-lever-placement",
        "Enter and win a level-gated difficulty room within the row budget",
    );
    let started = std::time::Instant::now();
    let result = verdict::indexed_timeout(
        Duration::from_secs(300),
        verdict::observe(client_row_w_panels::boss_difficulty(clients, fixture)),
    )
    .await;
    let (status, detail) = match result {
        Ok(Ok(detail)) => ("PASS", detail),
        Ok(Err(error)) => ("FAIL", error.to_string()),
        Err(_) => ("FAIL", "step=journey;observed=timeout".to_owned()),
    };
    let detail = detail.split_whitespace().collect::<Vec<_>>().join("-");
    evidence(&format!(
        "e2e_all scenario=W21.client status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}
