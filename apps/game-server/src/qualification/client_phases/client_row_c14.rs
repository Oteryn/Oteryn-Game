//! Drive C14 combat progression and capture skill-display and spell-catalog frames
//! from the same admitted client session after the kills.

use super::*;
use oteryn_protocol_oteryn::{actor_spell_catalog, skill_display};
use sha2::{Digest, Sha256};
use std::io::Write;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let Some(path) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        evidence(&format!(
            "e2e_all scenario=C14.client status=FAIL seconds={:.3} evidence=capture-directory-missing",
            started.elapsed().as_secs_f64()
        ));
        return;
    };
    if let Err(error) = verdict::observe(capture(clients, Path::new(&path))).await {
        evidence(&format!(
            "C14_CLIENT_CAPTURE_ERROR {}",
            error.to_string().replace(['\n', '\r'], " ")
        ));
        evidence(&format!(
            "e2e_all scenario=C14.client status=FAIL seconds={:.3} evidence=capture-error",
            started.elapsed().as_secs_f64()
        ));
    } else {
        evidence(&format!(
            "e2e_all scenario=C14.client status=PASS seconds={:.3} evidence=sealed-capture",
            started.elapsed().as_secs_f64()
        ));
    }
}

async fn skill_reply(
    client: &mut oteryn_dev_client::DevClientSession,
) -> TestResult<oteryn_dev_client::native_session::GatedCommandResult> {
    let before = client.last_server_sequence();
    let reply = client
        .session_mut()
        .gated_command(
            skill_display::CAPABILITY_SKILL_DISPLAY_V1,
            skill_display::COMMAND_TYPE_SKILL_DISPLAY_QUERY,
            &[],
        )
        .await?;
    if reply.status != CommandStatus::Accepted || reply.server_sequence <= before {
        return Err(format!("C14 skill-display reply was {reply:?}").into());
    }
    Ok(reply)
}

async fn capture(clients: &SeamClients<'_>, path: &Path) -> TestResult {
    let head = required("C14_EXPECTED_HEAD")?;
    let run = required("C14_RUN_ID")?;
    if head.len() != 40
        || run.len() != 32
        || !head
            .bytes()
            .chain(run.bytes())
            .all(|byte| byte.is_ascii_hexdigit())
    {
        return Err("C14 capture invocation binding is malformed".into());
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    let path = path.canonicalize()?;
    if !path.starts_with(root) {
        return Err("E2E_ALL_CAPTURE_DIR must be inside the Game worktree".into());
    }

    let mut client = connect_character(clients, 0xc1, 0).await?;
    let session = client.join_snapshot().game_session_id;
    let baseline = skill_reply(&mut client).await?;
    let baseline_catalog = client
        .session_mut()
        .gated_snapshot(actor_spell_catalog::STATE_DOMAIN_ACTOR_SPELL_CATALOG)
        .ok_or("C14 baseline catalog was absent")?
        .clone();
    let (expected_level, expected_xp) =
        full_e2ef18::train_for_capture(clients, &mut client).await?;
    let reply = skill_reply(&mut client).await?;
    let display = skill_display::SkillDisplay::decode(&reply.payload)
        .ok_or("C14 skill-display payload was malformed")?;
    if (display.level, display.experience) != (expected_level, expected_xp) {
        return Err(format!("C14 skill-display progression mismatch: got level {} XP {}, expected {expected_level}/{expected_xp}", display.level, display.experience).into());
    }
    let catalog_snapshot = client
        .session_mut()
        .gated_snapshot(actor_spell_catalog::STATE_DOMAIN_ACTOR_SPELL_CATALOG)
        .ok_or("C14 raw spell-catalog snapshot was absent")?
        .clone();
    full_e2ef18::ordinary_logout(&mut client, clients.url).await?;
    drop(client);
    let mut fresh = connect_character(clients, 0xc2, 0).await?;
    if fresh.join_snapshot().game_session_id == session {
        return Err("C14 relog reused its original session".into());
    }
    let persisted = skill_display::SkillDisplay::decode(&skill_reply(&mut fresh).await?.payload)
        .ok_or("C14 relog skill display was malformed")?;
    let persisted_catalog = fresh
        .session_mut()
        .gated_snapshot(actor_spell_catalog::STATE_DOMAIN_ACTOR_SPELL_CATALOG)
        .ok_or("C14 relog catalog was absent")?;
    if (persisted.level, persisted.experience, persisted.trained)
        != (display.level, display.experience, display.trained)
        || persisted_catalog.payload != catalog_snapshot.payload
    {
        return Err(
            "C14 relog did not retain level, XP, trained skills and spell availability".into(),
        );
    }
    full_e2ef18::ordinary_logout(&mut fresh, clients.url).await?;

    let capture_session = uuid_text(session.as_bytes());
    let catalog_metadata = format!(
        "{capture_session} {} {} {} {} {} {} {} {}\n",
        reply.command_id,
        baseline.command_id,
        baseline.server_sequence,
        reply.server_sequence,
        catalog_snapshot.domain_id,
        catalog_snapshot.snapshot_type,
        baseline_catalog.revision,
        catalog_snapshot.revision
    );
    let files = [
        ("c14-skill-before.bin", baseline.payload.as_slice()),
        (
            "c14-catalog-before.bin",
            baseline_catalog.payload.as_slice(),
        ),
        ("c14-skill-display.bin", reply.payload.as_slice()),
        ("c14-spell-catalog.bin", catalog_snapshot.payload.as_slice()),
        ("c14-spell-catalog-meta.txt", catalog_metadata.as_bytes()),
    ];
    for (file, bytes) in files {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path.join(file))?
            .write_all(bytes)?;
    }
    let digest_hex = |bytes: &[u8]| -> String {
        Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    };
    let digests = files.map(|(_, bytes)| digest_hex(bytes)).join(" ");
    evidence(&format!(
        "C14_CLIENT_CAPTURE head={head} run={run} digests={digests}"
    ));
    Ok(())
}
