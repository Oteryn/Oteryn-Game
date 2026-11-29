//! W11 replay: the Soul War / Rotten Blood taint projection and the Goshnar's Cruelty lever reply
//! applied by the production client reducer `apply_result` (`protocol.rs`), projected by
//! `panel_text` (`view.rs`). Requests are built by the production `request`.
use super::*;
use oteryn_client_runtime::boss_encounter::encode_boss_key;
use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};
use sha2::{Digest, Sha256};

type Error = Box<dyn std::error::Error>;
type CapturedFrame = (u64, u64, String, Vec<u8>);
type Capture = (String, (u16, u16, i8), [CapturedFrame; 2]);
const BOSS: &str = "oteryn:creature.goshnar_s_cruelty";

fn result(
    (command_id, server_sequence, observed_status, payload): CapturedFrame,
) -> Result<GatedCommandResult, Error> {
    Ok(GatedCommandResult {
        command_id,
        server_sequence,
        status: status(&observed_status)?,
        payload,
    })
}

fn status(name: &str) -> Result<CommandStatus, Error> {
    match name {
        "Accepted" => Ok(CommandStatus::Accepted),
        "Rejected" => Ok(CommandStatus::Rejected),
        other => Err(format!("unexpected lever status {other}").into()),
    }
}

#[test]
#[ignore = "requires a fresh node-boot capture"]
fn e2e_w11_replays_taint_projection_and_lever_refusal() -> Result<(), Error> {
    let run_session = std::env::var("W11_CAPTURE_SESSION")?;
    let run_digest = std::env::var("W11_CAPTURE_SHA256")?;
    let root = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("W11 capture directory missing")?;
    let bytes = std::fs::read(std::path::Path::new(&root).join("w11-live.json"))?;
    let digest: String = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(digest, run_digest);
    let (session, slot, [query_frame, lever_frame]): Capture = serde_json::from_slice(&bytes)?;
    assert_eq!(session, run_session);
    assert_eq!(slot, (33854, 31854, -6));
    let [taints, lever] = [result(query_frame)?, result(lever_frame)?];
    assert_eq!((taints.command_id, lever.command_id), (1, 2));
    assert!(taints.server_sequence > 0 && taints.server_sequence < lever.server_sequence);
    assert_eq!(taints.status, CommandStatus::Accepted);
    assert_eq!(lever.status, CommandStatus::Rejected);
    assert_eq!(
        oteryn_client_runtime::boss_encounter::decode_boss_activity_reply(&lever.payload),
        Ok(
            oteryn_client_runtime::boss_encounter::BossActivityReply::Refused(
                oteryn_client_runtime::boss_encounter::BossActivityRefusal::Level,
            )
        ),
    );
    let mut panel = BossEncounterPanel {
        selected: true,
        ..BossEncounterPanel::default()
    };
    let query = request(&mut panel, Intent::Refresh).ok_or("taint query")?;
    assert_eq!((query.capability, query.kind), (117, 133));
    assert_eq!(query.payload, [16, 1]);
    assert!(panel.snapshot.is_none());
    assert!(apply_result(&mut panel, &taints));
    let taint = panel
        .snapshot
        .as_ref()
        .and_then(|snapshot| snapshot.taints)
        .ok_or("taints absent")?;
    assert_eq!(
        (
            taint.soul_war,
            taint.rotten_blood,
            taint.rotten_blood_flags,
            taint.rotten_blood_final
        ),
        (0, 0, 0, false)
    );
    let text = panel_text(&panel);
    for (prefix, expected) in [
        ("Soul War taints:", "Soul War taints: 0"),
        (
            "Rotten Blood taints:",
            "Rotten Blood taints: 0; final taint: no",
        ),
        (
            "Rotten Blood bosses defeated:",
            "Rotten Blood bosses defeated: none",
        ),
    ] {
        assert_eq!(
            text.lines()
                .filter(|line| line.starts_with(prefix))
                .collect::<Vec<_>>(),
            [expected]
        );
    }
    panel.fields[0] = BOSS.into();
    let enter = request(&mut panel, Intent::Enter).ok_or("lever request")?;
    assert_eq!(enter.kind, 178);
    assert_eq!(
        enter.payload,
        encode_boss_key(BOSS).map_err(|error| format!("{error:?}"))?
    );
    let before = panel.snapshot.clone();
    assert_ne!(
        panel.summary,
        "A party member does not meet the level requirement."
    );
    assert!(apply_result(&mut panel, &lever));
    assert_eq!(
        panel.summary,
        "A party member does not meet the level requirement."
    );
    assert_eq!(panel.feedback, Some("The server refused the boss request"));
    assert_eq!(panel.snapshot, before);

    assert_eq!(
        panel_text(&panel)
            .lines()
            .filter(|line| *line == "A party member does not meet the level requirement.")
            .count(),
        1
    );
    Ok(())
}
