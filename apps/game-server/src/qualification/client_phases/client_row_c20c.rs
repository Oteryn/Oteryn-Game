//! Capture the immutable protection receipt after the live blessing-death journey.

use super::*;
use oteryn_dev_client::{DevClientSession, native_session::GatedCommandResult};
use oteryn_protocol_oteryn::death_protection::{
    CAPABILITY_DEATH_PROTECTION_V1, COMMAND_TYPE_DEATH_PROTECTION_QUERY, DeathProtectionReply,
};
use sha2::{Digest, Sha256};
use std::io::Write;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::observe(capture(clients)).await {
        Ok(binding) => {
            evidence(&format!(
                "C20c_CHECK packet-and-fresh-admission PASS {binding}"
            ));
            evidence("e2e_capture scenario=C20c.client status=CAPTURED");
        }
        Err(error) => evidence(&format!(
            "e2e_all scenario=C20c.client status=FAIL evidence={error}"
        )),
    }
}

async fn capture(clients: &SeamClients<'_>) -> TestResult<String> {
    // full_e2ef6 leaves Character 1's latest receipt at the Twist-only PvP death.
    let mut client = connect_character(clients, 0xc2, 1).await?;
    let (reply, result, frame) = read_protection(&mut client).await?;
    let receipt = reply
        .0
        .ok_or("death-protection server returned no latest death")?;
    let visible = receipt.consumed.join("\n");
    if visible != "oteryn:blessing.twist_of_fate" {
        return Err(format!("latest real death consumed unexpected protection: {visible}").into());
    }

    let directory =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("C20c capture directory required")?;
    let directory = Path::new(&directory);
    let binding = format!(
        "session={} command={} sequence={} frame_sha256={} payload_sha256={} expected_sha256={}",
        uuid_text(client.join_snapshot().game_session_id.as_bytes()),
        result.command_id,
        result.server_sequence,
        oteryn_world_bundle::npc::hex(&Sha256::digest(&frame)),
        oteryn_world_bundle::npc::hex(&Sha256::digest(&result.payload)),
        oteryn_world_bundle::npc::hex(&Sha256::digest(visible.as_bytes())),
    );
    harness_support::asserted_logout(&mut client, clients.url).await?;
    for (name, bytes) in [
        ("c20c-command-result.bin", frame.as_slice()),
        ("c20c-death-protection.bin", result.payload.as_slice()),
        ("c20c-expected.txt", visible.as_bytes()),
        ("c20c-binding.txt", binding.as_bytes()),
    ] {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(directory.join(name))?
            .write_all(bytes)?;
    }
    Ok(binding)
}

pub(super) async fn read_protection(
    client: &mut DevClientSession,
) -> TestResult<(DeathProtectionReply, GatedCommandResult, Vec<u8>)> {
    let (result, frame) = client
        .session_mut()
        .gated_command_with_frame(
            CAPABILITY_DEATH_PROTECTION_V1,
            COMMAND_TYPE_DEATH_PROTECTION_QUERY,
            &[],
        )
        .await?;
    if result.status != CommandStatus::Accepted {
        return Err(format!("death-protection query refused: {:?}", result.status).into());
    }
    let reply = DeathProtectionReply::decode(&result.payload)
        .ok_or("death-protection server payload was not canonical")?;
    Ok((reply, result, frame))
}
