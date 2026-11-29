//! Live Exiva whitelist, relog and client replay.
use super::*;
use full_row_c05::logout;
use oteryn_dev_client::{ChatDisposition, DevClientSession};
use oteryn_protocol_oteryn::exiva;
use std::cell::Cell;

const INITIAL_MODES: u8 = 30;
const WHITELIST_ONLY: u8 = 2;
const REPLAY_TEST: &str = "play::feature_0147_exiva_settings::protocol::replay_c05::e2e_c05_replays_exiva_mode_change_and_player_list";

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    // This is a journey budget for several admissions and logout drains.
    // Cast observation windows remain local to the individual commands.
    const JOURNEY_BUDGET: Duration = Duration::from_secs(120);
    let stage = Cell::new("setup");
    let started = tokio::time::Instant::now();
    let result =
        verdict::indexed_timeout(JOURNEY_BUDGET, verdict::observe(journey(clients, &stage))).await;
    match result.unwrap_or_else(|_| {
        evidence(&format!(
            "C05_WATCHDOG stage={} elapsed_ms={} budget_ms={}",
            stage.get(),
            started.elapsed().as_millis(),
            JOURNEY_BUDGET.as_millis()
        ));
        Err(format!("C05 client qualification timed out at {}", stage.get()).into())
    }) {
        Ok(()) => evidence(
            "e2e_all scenario=C05.client status=PASS evidence=exiva-whitelist-relog-and-live-ui-replay",
        ),
        Err(error) => evidence(&format!(
            "e2e_all scenario=C05.client status=FAIL evidence={error}"
        )),
    }
}

async fn settings(
    client: &mut DevClientSession,
    payload: &[u8],
) -> TestResult<oteryn_dev_client::native_session::GatedCommandResult> {
    Ok(settings_wire(client, payload).await?.0)
}

async fn settings_wire(
    client: &mut DevClientSession,
    payload: &[u8],
) -> TestResult<(
    oteryn_dev_client::native_session::GatedCommandResult,
    Vec<u8>,
)> {
    let (reply, wire) = client
        .session_mut()
        .gated_command_with_wire(
            exiva::CAPABILITY_EXIVA_SETTINGS_V1,
            exiva::COMMAND_TYPE_EXIVA_SETTINGS,
            payload,
        )
        .await?;
    if reply.status == CommandStatus::Rejected
        && reply.payload == oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL
    {
        return Err(format!(
            "C05 settings opcode={} COMMAND_BUSY_REFUSAL sequence={}",
            payload[0], reply.server_sequence
        )
        .into());
    }
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "C05 settings opcode={} refused: {:?}",
            payload[0], reply.status
        )
        .into());
    }
    Ok((reply, wire))
}

async fn require_list(
    client: &mut DevClientSession,
    modes: u8,
    players: &[([u8; 16], String)],
) -> TestResult<(
    oteryn_dev_client::native_session::GatedCommandResult,
    Vec<u8>,
)> {
    let (reply, wire) = client
        .session_mut()
        .gated_command_with_wire(
            exiva::CAPABILITY_EXIVA_SETTINGS_V1,
            exiva::COMMAND_TYPE_EXIVA_SETTINGS,
            &[5],
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "C05 List refused command={} sequence={} status={:?} payload={:?}",
            reply.command_id, reply.server_sequence, reply.status, reply.payload
        )
        .into());
    }
    let list = exiva::PlayerList::decode(&reply.payload).ok_or("C05 server List undecodable")?;
    if list.modes != modes || list.players != players {
        return Err(format!("C05 expected modes={modes} players={players:?}; got {list:?}").into());
    }
    Ok((reply, wire))
}

async fn require_protected(
    caster: &mut DevClientSession,
    target_name: &str,
    step: &str,
) -> TestResult {
    let before_refusal = caster
        .actor_vitals()
        .copied()
        .ok_or("C05 caster vitals absent")?;
    let (refusal, feedback) =
        full_row_c05::cast(caster, target_name, CommandStatus::Rejected, false).await?;
    if refusal.status != CommandStatus::Rejected
        || refusal.disposition != ChatDisposition::Rejected
        || caster
            .actor_vitals()
            .is_none_or(|after| after.mana < before_refusal.mana)
        || feedback
            != [
                "The character you are trying to find with Exiva is currently protected from your spell.",
            ]
    {
        return Err(format!(
            "C05 {step} expected protected refusal and no debit; got {refusal:?} {feedback:?}"
        )
        .into());
    }

    Ok(())
}

async fn journey(clients: &SeamClients<'_>, stage: &Cell<&'static str>) -> TestResult {
    let capture_root =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("C05 capture directory required")?;
    let replay_binary =
        std::env::var_os("OTERYN_C05_REPLAY_BIN").ok_or("C05 replay executable required")?;
    let caster_identity =
        character_prep::dedicated_character(clients, "NODE_BOOT_EXIVA_ACCOUNT_ID").await?;
    let target_identity =
        character_prep::dedicated_character(clients, "NODE_BOOT_C05_TARGET_ACCOUNT").await?;
    let caster_clients = caster_identity.clients(clients);
    let target_clients = target_identity.clients(clients);
    character_prep::declare_seeded("C05.client", "level-8-exiva-build", "learn and cast Exiva");
    stage.set("caster-admission");
    let mut caster = full_row_c05::connect_caster(&caster_clients).await?;
    let caster_name = full_row_c05::own_name(&caster)?;
    let caster_id = caster_clients.characters[0];
    stage.set("initial-target-admission");
    let mut target = full_row_c05::connect_target(&target_clients, 0xc6).await?;
    let target_name = full_row_c05::own_name(&target)?;
    let old_session = target.join_snapshot().game_session_id;
    require_list(&mut target, INITIAL_MODES, &[]).await?;
    stage.set("untouched-target-refusal");
    require_protected(&mut caster, &target_name, "untouched target").await?;
    stage.set("mixed-mode-round-trip");
    let (mixed_mode_edit, mixed_mode_edit_wire) = settings_wire(&mut target, &[0, 21]).await?;
    if mixed_mode_edit.payload != [1] {
        return Err("C05 mixed-mode settings lacked an accepted receipt".into());
    }
    let (mixed_modes, mixed_modes_wire) = require_list(&mut target, 21, &[]).await?;
    caster.session_mut().begin_chat_wire_capture();
    let (reply, feedback) =
        full_row_c05::cast(&mut caster, &target_name, CommandStatus::Accepted, false).await?;
    if reply.disposition != ChatDisposition::Ok
        || feedback != [format!("{target_name} is standing next to you.")]
    {
        return Err("C05 mixed Allow Everyone did not admit an unrelated caster".into());
    }
    let cast_wire = caster
        .session_mut()
        .take_chat_wire_capture()
        .ok_or("missing C05 cast capture")?;
    let selected = caster
        .session_mut()
        .selected_capabilities()
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let caster_session = uuid_text(caster.join_snapshot().game_session_id.as_bytes());
    let rooms = caster
        .session_mut()
        .chat_log()
        .ok_or("C05 missing chat rooms")?
        .rooms();
    let rooms = oteryn_protocol_oteryn::chat::encode_chat_rooms(rooms);
    let mut add = vec![6];
    add.extend(caster_name.as_bytes());
    let expected = [(caster_id, caster_name.clone())];
    let (mixed_add_edit, mixed_add_edit_wire) = settings_wire(&mut target, &add).await?;
    if mixed_add_edit.payload != [1] {
        return Err("C05 mixed-mode AddName lacked an accepted receipt".into());
    }
    let (mixed_added, mixed_added_wire) = require_list(&mut target, 21, &expected).await?;
    let mut remove = vec![2];
    remove.extend(caster_id);
    if settings(&mut target, &remove).await?.payload != [1] {
        return Err("C05 mixed-mode cleanup lacked an accepted receipt".into());
    }
    require_list(&mut target, 21, &[]).await?;
    stage.set("enable-whitelist");
    let (mode_edit, mode_edit_wire) = settings_wire(&mut target, &[0, WHITELIST_ONLY]).await?;
    if mode_edit.payload != [1] {
        return Err("C05 SetModes lacked an accepted receipt".into());
    }
    let (modes, modes_wire) = require_list(&mut target, WHITELIST_ONLY, &[]).await?;
    stage.set("empty-whitelist-refusal");
    require_protected(&mut caster, &target_name, "empty whitelist").await?;
    let mana_anchor = *caster
        .actor_vitals()
        .ok_or("C05 missing vitals after empty-whitelist refusal")?;

    stage.set("add-name");
    let (add_edit, add_edit_wire) = settings_wire(&mut target, &add).await?;
    if add_edit.payload != [1] {
        return Err("C05 AddName lacked an accepted receipt".into());
    }
    let (added, added_wire) = require_list(&mut target, WHITELIST_ONLY, &expected).await?;
    if mixed_modes.server_sequence >= mixed_added.server_sequence
        || mixed_added.server_sequence >= modes.server_sequence
        || modes.server_sequence >= added.server_sequence
    {
        return Err("C05 List sequence did not advance".into());
    }
    stage.set("grant-logout-and-relog");
    logout(&mut target).await?;
    drop(target);
    let mut target = full_row_c05::connect_target(&target_clients, 0xc7).await?;
    if target.join_snapshot().game_session_id == old_session {
        return Err("C05 relog reused the settings session".into());
    }
    require_list(&mut target, WHITELIST_ONLY, &expected).await?;

    let caster_position = caster.world_spatial().actor_position;
    let target_position = target.world_spatial().actor_position;
    if caster_position.floor != target_position.floor
        || caster_position
            .x
            .abs_diff(target_position.x)
            .max(caster_position.y.abs_diff(target_position.y))
            >= 5
    {
        return Err(format!(
            "C05 expected adjacent spawn positions, got {caster_position:?} and {target_position:?}"
        )
        .into());
    }
    full_row_c05::verify_durable_privacy(
        &target_clients.characters[0],
        WHITELIST_ONLY,
        &[caster_id],
    )
    .await?;
    stage.set("granted-locate");
    let (locate, feedback) = full_row_c05::cast_from_mana(
        &mut caster,
        &target_name,
        CommandStatus::Accepted,
        false,
        Some(mana_anchor),
    )
    .await?;
    if locate.status != CommandStatus::Accepted
        || locate.disposition != ChatDisposition::Ok
        || feedback != [format!("{target_name} is standing next to you.")]
    {
        return Err(
            format!("C05 persisted whitelist locate failed: {locate:?} {feedback:?}").into(),
        );
    }

    stage.set("remove-name");
    let mut remove = vec![2];
    remove.extend(caster_id);
    if settings(&mut target, &remove).await?.payload != [1] {
        return Err("C05 RemovePlayer lacked an accepted receipt".into());
    }
    require_list(&mut target, WHITELIST_ONLY, &[]).await?;
    require_protected(&mut caster, &target_name, "removed whitelist entry").await?;
    stage.set("revocation-logout-and-relog");
    let granted_session = target.join_snapshot().game_session_id;
    logout(&mut target).await?;
    drop(target);
    let mut target = full_row_c05::connect_target(&target_clients, 0xc8).await?;
    let revoked_session = target.join_snapshot().game_session_id;
    if [old_session, granted_session].contains(&revoked_session) {
        return Err("C05 revocation relog reused an earlier session".into());
    }
    require_list(&mut target, WHITELIST_ONLY, &[]).await?;
    full_row_c05::verify_durable_privacy(&target_clients.characters[0], WHITELIST_ONLY, &[])
        .await?;
    stage.set("persisted-revocation-refusal");
    require_protected(&mut caster, &target_name, "persisted revocation").await?;
    stage.set("restore-modes");
    if settings(&mut target, &[0, INITIAL_MODES]).await?.payload != [1] {
        return Err("C05 mode restore lacked an accepted receipt".into());
    }
    require_list(&mut target, INITIAL_MODES, &[]).await?;
    stage.set("restoration-logout-and-relog");
    logout(&mut target).await?;
    drop(target);
    let mut target = full_row_c05::connect_target(&target_clients, 0xc9).await?;
    if [old_session, granted_session, revoked_session]
        .contains(&target.join_snapshot().game_session_id)
    {
        return Err("C05 restoration relog reused an earlier session".into());
    }
    require_list(&mut target, INITIAL_MODES, &[]).await?;
    full_row_c05::verify_durable_privacy(&target_clients.characters[0], INITIAL_MODES, &[]).await?;
    stage.set("persisted-restoration-refusal");
    require_protected(&mut caster, &target_name, "persisted restoration").await?;
    stage.set("final-logouts");
    logout(&mut target).await?;
    full_row_c05::logout_caster(&mut caster).await?;

    stage.set("write-live-captures");
    let session = uuid_text(old_session.as_bytes());
    let capture = Path::new(&capture_root).join(format!("c05-{session}"));
    std::fs::create_dir(&capture)?;
    std::fs::write(capture.join("c05-mixed-modes.bin"), &mixed_modes_wire)?;
    std::fs::write(capture.join("c05-mixed-list.bin"), &mixed_added_wire)?;
    std::fs::write(capture.join("c05-modes.bin"), &modes_wire)?;
    std::fs::write(capture.join("c05-list.bin"), &added_wire)?;
    let hex: String = caster_id.iter().map(|byte| format!("{byte:02x}")).collect();
    let results = [
        &mixed_mode_edit,
        &mixed_modes,
        &mixed_add_edit,
        &mixed_added,
        &mode_edit,
        &modes,
        &add_edit,
        &added,
    ];
    let edits = [
        &mixed_mode_edit_wire,
        &mixed_add_edit_wire,
        &mode_edit_wire,
        &add_edit_wire,
    ];
    for (index, wire) in edits.iter().enumerate() {
        std::fs::write(capture.join(format!("c05-edit-{index}.bin")), wire)?;
    }
    let sequences = results
        .iter()
        .map(|result| format!("{}:{}", result.command_id, result.server_sequence))
        .collect::<Vec<_>>()
        .join(",");
    std::fs::write(
        capture.join("c05-expected.txt"),
        format!(
            "modes={WHITELIST_ONLY}\nplayer={hex} {caster_name}\nsession={session}\nsequences={sequences}\n"
        ),
    )?;
    use sha2::{Digest, Sha256};
    let hashes = [
        &mixed_mode_edit_wire,
        &mixed_modes_wire,
        &mixed_add_edit_wire,
        &mixed_added_wire,
        &mode_edit_wire,
        &modes_wire,
        &add_edit_wire,
        &added_wire,
    ]
    .map(|wire| {
        Sha256::digest(wire)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    })
    .join(",");
    let [(line_sequence, line)] = cast_wire.lines.as_slice() else {
        return Err("C05 cast replay requires exactly one observed chat line".into());
    };
    if cast_wire.command.is_empty()
        || cast_wire.result.is_empty()
        || cast_wire.result_sequence != reply.result_server_sequence
        || *line_sequence <= cast_wire.result_sequence
    {
        return Err("C05 missing or out-of-order cast wire capture".into());
    }
    let (cooldown_sequence, cooldown) = cast_wire
        .cooldowns
        .iter()
        .find(|(sequence, _)| *sequence > cast_wire.result_sequence)
        .ok_or("C05 missing live cooldown delta for the replayed cast")?;
    evidence(&format!("C05_REPLAY_COOLDOWN capture_sequence={cooldown_sequence}"));
    let cast_frames = [
        ("c05-cast-command.bin", cast_wire.command.as_slice()),
        ("c05-cast-result.bin", cast_wire.result.as_slice()),
        ("c05-cast-line.bin", line.as_slice()),
        ("c05-chat-rooms.bin", rooms.as_slice()),
        ("c05-cast-cooldown.bin", cooldown.as_slice()),
    ];
    let cast_hashes = cast_frames
        .iter()
        .map(|(name, bytes)| {
            std::fs::write(capture.join(name), bytes)?;
            Ok::<_, std::io::Error>(
                Sha256::digest(bytes)
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<String>(),
            )
        })
        .collect::<Result<Vec<_>, _>>()?
        .join(",");
    let cast_sequences = format!(
        "{}:{}:{}:{}",
        reply.command_id, reply.result_server_sequence, line_sequence, cooldown_sequence
    );
    stage.set("named-ui-replay");
    let output = tokio::task::spawn_blocking(move || {
        std::process::Command::new(replay_binary)
            .env("E2E_ALL_CAPTURE_DIR", capture)
            .env("OTERYN_C05_REPLAY_SESSION", session)
            .env("OTERYN_C05_REPLAY_SEQUENCES", sequences)
            .env("OTERYN_C05_REPLAY_HASHES", hashes)
            .env("OTERYN_C05_CAST_HASHES", cast_hashes)
            .env("OTERYN_C05_CAST_SEQUENCES", cast_sequences)
            .env("OTERYN_C05_CAST_CAPABILITIES", selected)
            .env("OTERYN_C05_CAST_SESSION", caster_session)
            .env("OTERYN_C05_CAST_TARGET", target_name)
            .args([REPLAY_TEST, "--exact", "--ignored"])
            .output()
    })
    .await??;
    let stdout = String::from_utf8(output.stdout)?;
    if !output.status.success()
        || stdout
            .lines()
            .filter(|line| *line == format!("test {REPLAY_TEST} ... ok"))
            .count()
            != 1
        || stdout
            .lines()
            .filter(|line| line.starts_with("test result: ok. 1 passed; 0 failed; 0 ignored;"))
            .count()
            != 1
    {
        return Err(format!(
            "C05 UI replay failed: {stdout} {}",
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    evidence(&format!("C05_REPLAY PASS test={REPLAY_TEST}"));
    Ok(())
}
