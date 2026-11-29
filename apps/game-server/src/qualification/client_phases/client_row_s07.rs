//! S07 client journey through the fixed pillow and offline training modal.
use super::*;
use oteryn_protocol_oteryn::world_object::UseDisposition;

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let (accounts, characters) = full_row_s07::fixture_ids(clients).await?;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    full_row_s07::prepare_house(clients).await?;
    let mut sleeper = connect_character(clients, 0x60, 0).await?;
    character_prep::grant_premium(&sleeper).await?;
    full_row_s07::authorize_peer(&mut sleeper, clients).await?;
    full_row_s07::travel(clients, &mut sleeper, "step-sleeper-walk").await?;
    let (slept, _) = full_row_s07::sleep(&mut sleeper, "step-sleep").await?;
    if slept != UseDisposition::OfflineTraining {
        return Err(format!("step=sleep observed {slept:?}, expected OfflineTraining").into());
    }
    let mut peer = connect_character(clients, 0x61, 1).await?;
    character_prep::grant_premium(&peer).await?;
    full_row_s07::travel(clients, &mut peer, "step-peer-walk").await?;
    let (occupied, _) = full_row_s07::sleep(&mut peer, "step-occupied").await?;
    full_row_s07::logout(&mut peer, "peer logout").await?;
    if occupied != UseDisposition::BedOccupied {
        return Err(format!("step=occupied observed {occupied:?}, expected BedOccupied").into());
    }
    // Wake the sleeper through an ordinary fresh admission.
    let mut woke = connect_character(clients, 0x62, 0).await?;
    full_row_s07::logout(&mut woke, "wake logout").await?;
    Ok(format!("sleep={slept:?} occupied={occupied:?}"))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let Some(_capture_dir) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        evidence("e2e_all scenario=S07.client status=FAIL evidence=missing-capture-directory");
        return;
    };
    match verdict::indexed_timeout(Duration::from_secs(180), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_all scenario=S07.client status=FAIL evidence=live-frame-recording-unavailable {observed}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=S07.client status=FAIL evidence={}",
            error.to_string().replace(' ', "_")
        )),
        Err(_) => evidence("e2e_all scenario=S07.client status=FAIL evidence=timeout"),
    }
}
