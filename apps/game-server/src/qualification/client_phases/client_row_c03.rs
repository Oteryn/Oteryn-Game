//! C03 client replay capture: request the real native Offence and Defence combat-stat pages and
//! preserve the command-result payloads consumed by the Cyclopedia character panel.

use super::*;
use oteryn_dev_client::client_ui::cyclopedia_character::{
    CyclopediaCharacterPanel, Intent, request,
};
use oteryn_dev_client::client_runtime::raw_feature::GatedCommandResult;
use oteryn_protocol_oteryn::cyclopedia_character as wire;

fn evidence_token(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || "._:-".contains(character) {
                character
            } else {
                '-'
            }
        })
        .collect()
}

async fn combat_page(
    client: &mut oteryn_dev_client::DevClientSession,
    tab: wire::CharacterTab,
) -> TestResult<(GatedCommandResult, wire::combat::CombatStats)> {
    let mut panel = CyclopediaCharacterPanel {
        selected: true,
        tab,
        ..Default::default()
    };
    let command = request(&mut panel, Intent::Tab).ok_or("C03 client request was not built")?;
    let result = client
        .session_mut()
        .gated_command(command.capability, command.kind, &command.payload)
        .await?;
    if result.status != CommandStatus::Accepted {
        return Err(format!("C03 {tab:?} combat page refused: {:?}", result.status).into());
    }
    let stats = wire::combat::CombatStats::decode(&result.payload)
        .map_err(|error| format!("C03 server {tab:?} payload undecodable: {error:?}"))?;
    if stats.tab() != tab {
        return Err(format!("C03 server answered {:?} for {tab:?}", stats.tab()).into());
    }
    Ok((result, stats))
}

fn capture(
    directory: &Path,
    tab: &str,
    reply: &GatedCommandResult,
) -> TestResult {
    use std::io::Write as _;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(directory.join(format!("{tab}.json")))?
        .write_all(&serde_json::to_vec(&serde_json::json!({
            "command_id": reply.command_id,
            "status": reply.status as u8,
            "server_sequence": reply.server_sequence,
            "payload": reply.payload,
        }))?)?;
    Ok(())
}

async fn named_replay(directory: &Path) -> TestResult {
    let executable = std::env::var_os("OTERYN_C03_REPLAY_BIN")
        .ok_or("C03 named replay binary absent")?;
    let replay_dir = directory.to_owned();
    let output = tokio::task::spawn_blocking(move || {
        std::process::Command::new("timeout")
            .args(["--kill-after=1s", "15s"])
            .arg(executable)
            .env("OTERYN_C03_REPLAY_DIR", replay_dir)
            .args([
                "--exact",
                "--ignored",
                "--nocapture",
                "cyclopedia_character::e2e_c03::e2e_c03_replays_combat_pages_with_server_observed_numbers",
            ])
            .output()
    })
    .await??;
    let stdout = String::from_utf8(output.stdout)?;
    let session = directory.file_name().and_then(|name| name.to_str()).ok_or("C03 session directory")?;
    let marker = format!("C03_LIVE_REPLAY {session}");
    if !output.status.success()
        || !stdout.contains(&marker)
        || stdout.lines().filter(|line| *line == "running 1 test").count() != 1
        || stdout.lines().filter(|line| line.starts_with(
            "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured;"
        )).count() != 1
    {
        return Err(format!("C03 named replay failed: {stdout} {}", String::from_utf8_lossy(&output.stderr)).into());
    }
    evidence("C03_NAMED_REPLAY passed=1");
    Ok(())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let result: TestResult = verdict::observe(async {
        let parent = std::env::var_os("E2E_ALL_CAPTURE_DIR")
            .ok_or("C03 live capture directory absent")?;
        let mut client = connect_world(clients, 0xc3).await?;
        let (offence, offence_stats) =
            combat_page(&mut client, wire::CharacterTab::Offence).await?;
        let (defence, defence_stats) =
            combat_page(&mut client, wire::CharacterTab::Defence).await?;
        // Server-owned anchors: Onslaught is always reported on Offence and the Defence skill id
        // is the fixed shielding id, so the numbers the client renders are not placeholders.
        if offence_stats
            .get(wire::combat::CombatStat::Onslaught)
            .is_none()
        {
            return Err("C03 server Offence page lacks the Onslaught total".into());
        }
        if defence_stats.get(wire::combat::CombatStat::DefenceSkillId) != Some(6) {
            return Err("C03 server Defence page lacks the shielding skill id".into());
        }
        let session = client.join_snapshot().game_session_id;
        let session_hex: String = session.as_bytes().iter().map(|byte| format!("{byte:02x}")).collect();
        let directory = Path::new(&parent).canonicalize()?.join(format!("c03-{session_hex}"));
        std::fs::create_dir(&directory)?;
        if defence.server_sequence <= offence.server_sequence {
            return Err("C03 Defence reply sequence did not follow Offence".into());
        }
        capture(&directory, "offence", &offence)?;
        capture(&directory, "defence", &defence)?;
        verdict::indexed_timeout(Duration::from_secs(20), named_replay(&directory))
            .await.map_err(|_| "C03 named replay timed out")??;
        evidence("e2e_all scenario=C03.client status=PASS payload=cyclopedia-combat-pages");
        Ok(())
    })
    .await;
    if let Err(error) = result {
        evidence(&format!(
            "e2e_all scenario=C03.client status=FAIL evidence={}",
            evidence_token(&error.to_string())
        ));
    }
}
