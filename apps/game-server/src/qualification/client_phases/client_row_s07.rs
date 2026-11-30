//! S07 client journey through the fixed pillow and offline training modal.
use super::*;
use oteryn_protocol_oteryn::world_object::UseDisposition;

async fn capture_sleep(
    client: &mut oteryn_dev_client::DevClientSession,
    directory: &Path,
    name: &str,
) -> TestResult<(UseDisposition, String)> {
    use sha2::{Digest, Sha256};
    use std::io::Write;

    let session_id = client.join_snapshot().game_session_id;
    let sequence = client.session_mut().last_server_sequence();
    let command = client.session_mut().next_command_id();
    client.session_mut().begin_command_frame_capture();
    let (disposition, result_command) = full_row_s07::sleep(client, name).await?;
    let frames = client
        .session_mut()
        .take_command_frame_capture()
        .filter(|frames| !frames.is_empty())
        .ok_or("S07 command exchange recorded no server frames")?;
    let end_sequence = client.session_mut().last_server_sequence();
    let mut recording = b"S07F1".to_vec();
    recording.extend_from_slice(session_id.as_bytes());
    for value in [sequence, command, result_command, end_sequence] {
        recording.extend_from_slice(&value.to_le_bytes());
    }
    recording.extend_from_slice(&frames);
    std::fs::File::create_new(directory.join(name))?.write_all(&recording)?;
    let digest = Sha256::digest(&recording)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok((disposition, digest))
}

async fn journey(clients: &SeamClients<'_>, directory: &Path) -> TestResult<String> {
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
    let (slept, sleep_sha) =
        capture_sleep(&mut sleeper, directory, "s07-pillow-sleep.frames").await?;
    if slept != UseDisposition::OfflineTraining {
        return Err(format!("step=sleep observed {slept:?}, expected OfflineTraining").into());
    }
    let mut peer = connect_character(clients, 0x61, 1).await?;
    character_prep::grant_premium(&peer).await?;
    full_row_s07::travel(clients, &mut peer, "step-peer-walk").await?;
    let (occupied, occupied_sha) =
        capture_sleep(&mut peer, directory, "s07-pillow-occupied.frames").await?;
    full_row_s07::logout(&mut peer, clients.url, "peer logout").await?;
    if occupied != UseDisposition::BedOccupied {
        return Err(format!("step=occupied observed {occupied:?}, expected BedOccupied").into());
    }
    // Wake the sleeper through an ordinary fresh admission.
    let mut woke = connect_character(clients, 0x62, 0).await?;
    full_row_s07::logout(&mut woke, clients.url, "wake logout").await?;
    Ok(format!(
        "sleep={slept:?} occupied={occupied:?} sleep_sha={sleep_sha} occupied_sha={occupied_sha}"
    ))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let Some(capture_dir) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        evidence("e2e_all scenario=S07.client status=FAIL evidence=missing-capture-directory");
        return;
    };
    let directory = Path::new(&capture_dir).join("s07");
    if let Err(error) = std::fs::create_dir(&directory) {
        evidence(&format!(
            "e2e_all scenario=S07.client status=FAIL evidence=capture-create-{error}"
        ));
        return;
    }
    match verdict::indexed_timeout(
        Duration::from_secs(180),
        verdict::observe(journey(clients, &directory)),
    )
    .await
    {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_all scenario=S07.client status=CAPTURED evidence={observed}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=S07.client status=FAIL evidence={}",
            error.to_string().replace(' ', "_")
        )),
        Err(_) => evidence("e2e_all scenario=S07.client status=FAIL evidence=timeout"),
    }
}
