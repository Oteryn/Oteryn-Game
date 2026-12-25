//! Capture the immutable protection receipt after the live blessing-death journey.

use super::*;
use oteryn_dev_client::{DevClientSession, native_session::GatedCommandResult};
use oteryn_protocol_oteryn::death_protection::{
    CAPABILITY_DEATH_PROTECTION_V1, COMMAND_TYPE_DEATH_PROTECTION_QUERY, DeathProtectionReply,
};
use sha2::{Digest, Sha256};
use std::io::Write;

pub(super) async fn run_packet(
    death_verified: Option<bool>,
    journey: impl std::future::Future<Output = bool>,
) {
    let death_verified = match death_verified {
        Some(verified) => verified,
        None => journey.await,
    };
    if !death_verified {
        evidence("e2e_all scenario=C20c.client status=FAIL evidence=blessing-death-journey-required");
    } else if std::env::var_os("E2E_ALL_CAPTURE_DIR").is_some() {
        evidence("e2e_capture scenario=C20c.client status=CAPTURED");
    } else {
        evidence("e2e_all scenario=C20c.client status=PASS evidence=fresh-twist-receipt");
    }
}

pub(super) fn capture(
    client: &DevClientSession,
    result: &GatedCommandResult,
    frame: &[u8],
    visible: &str,
) -> TestResult {
    let binding = format!(
        "session={} command={} sequence={} frame_sha256={} payload_sha256={} expected_sha256={}",
        uuid_text(client.join_snapshot().game_session_id.as_bytes()),
        result.command_id,
        result.server_sequence,
        oteryn_world_bundle::npc::hex(&Sha256::digest(frame)),
        oteryn_world_bundle::npc::hex(&Sha256::digest(&result.payload)),
        oteryn_world_bundle::npc::hex(&Sha256::digest(visible.as_bytes())),
    );
    if let Some(directory) = std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        let directory = Path::new(&directory);
        for (name, bytes) in [
            ("c20c-command-result.bin", frame),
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
    }
    evidence(&format!(
        "C20c_CHECK packet-and-fresh-admission PASS {binding}"
    ));
    Ok(())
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
