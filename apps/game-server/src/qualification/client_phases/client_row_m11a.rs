//! Records the actual inbound frames of the Levitate journey, including admission.
use super::*;
use oteryn_dev_client::native_session::{Session, SessionStream, capture_inbound_frames};
use oteryn_dev_client::{ChatIntent, ChatSpeechMode};

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::observe(capture(clients)).await {
        Ok(()) => evidence("e2e_all scenario=M11a.client status=CAPTURED evidence=levitate-wire"),
        Err(error) => evidence(&format!(
            "e2e_all scenario=M11a.client status=FAIL evidence={error}"
        )),
    }
}

async fn capture(clients: &SeamClients<'_>) -> TestResult {
    let directory = std::env::var_os("E2E_ALL_CAPTURE_DIR")
        .ok_or("M11a.client requires a fresh capture directory")?;
    let run = required("OTERYN_M11A_CAPTURE_RUN")?;
    let head = required("OTERYN_M11A_CAPTURE_HEAD")?;
    let directory = Path::new(&directory);
    if std::fs::read_dir(directory)?.next().is_some() {
        return Err("M11a capture directory has already been used".into());
    }
    full_row_m11a::provision_eligibility(clients, 0xb3, 0, "M11a.client").await?;
    let (client, admission) = capture_inbound_frames(connect_character(clients, 0xb3, 0)).await;
    let mut client = client?;
    if !full_row_m11a::levitate_entry(&mut client)?.available {
        return Err("Levitate unavailable on captured admission".into());
    }
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let character = uuid_text(&clients.characters[0]);
    let mut manifest = format!("{run}\n{head}\n{character}\n{session}\n");
    std::fs::write(directory.join("m11a-admission.bin"), admission)?;
    for (name, words) in [("up", "exani hur up"), ("down", "exani hur down")] {
        let (result, wire) = capture_inbound_frames(cast(client.session_mut(), words)).await;
        let (command, sequence) = result?;
        manifest.push_str(&format!("{command} {sequence}\n"));
        std::fs::write(directory.join(format!("m11a-{name}.bin")), wire)?;
    }
    let (result, wire) = capture_inbound_frames(full_row_m11a::logout(&mut client)).await;
    result?;
    full_row_m11a::check_collateral(&client.take_events())?;
    std::fs::write(directory.join("m11a-logout.bin"), wire)?;
    std::fs::write(directory.join("m11a-manifest.txt"), manifest)?;
    Ok(())
}

async fn cast<S: SessionStream>(client: &mut Session<S>, words: &str) -> TestResult<(u64, u64)> {
    full_row_m11a::check_collateral(&client.take_events())?;
    let reply = client
        .chat(&ChatIntent::Say {
            mode: ChatSpeechMode::Say,
            text: words.into(),
        })
        .await?;
    if reply.status != CommandStatus::Accepted
        || reply.disposition != oteryn_dev_client::ChatDisposition::Ok
    {
        evidence(&format!(
            "M11A_REFUSAL command={words} command_id={} server_sequence={} disposition={:?}",
            reply.command_id, reply.result_server_sequence, reply.disposition,
        ));
        return Err(format!("asserted Levitate cast refused: {reply:?}").into());
    }
    client
        .service_liveness(Duration::from_millis(2_100))
        .await?;
    full_row_m11a::check_collateral(&client.take_events())?;
    Ok((reply.command_id, client.last_server_sequence()))
}
