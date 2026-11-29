//! Replay the exact Cyclopedia traffic recorded by the live P12b journey.
use super::{Kind, Tab, click, command, fixture, texts};
use oteryn_client_runtime::raw_feature::{self, CommandStatus};
use oteryn_protocol_oteryn::{CharacterId, GameSessionId};
use oteryn_session::{
    Admission, CLIENT_SUPPORTED_CAPABILITIES, qualification_replay::replay_production_path,
};
use std::time::Duration;

type ReplayResult = Result<(), Box<dyn std::error::Error>>;

// The wrapper discovers this named test and requires its single PASS.
#[test]
fn e2e_p12b_native_badges_from_live_cyclopedia_replies() -> ReplayResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(replay())
}

async fn replay() -> ReplayResult {
    let directory = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("missing P12b live capture")?;
    let directory = std::path::Path::new(&directory);
    for (file, label) in [
        ("p12b-age.bin", "Fledgeling Hero"),
        ("p12b-earned.bin", "Global Player (Grade 1)"),
        ("p12b-after-loss.bin", "Global Player (Grade 1)"),
        ("p12b-cross-character.bin", "Global Player (Grade 1)"),
    ] {
        let bytes = std::fs::read(directory.join(file))?;
        let (identity, body) = bytes
            .split_at_checked(16)
            .ok_or("missing capture identity")?;
        let (session_id, body) = body.split_at_checked(16).ok_or("missing capture session")?;
        let session_id = GameSessionId::decode(session_id)?;
        let (command_id, body) = body
            .split_at_checked(8)
            .ok_or("missing capture command id")?;
        let command_id = u64::from_be_bytes(command_id.try_into()?);
        let (sequence, body) = body
            .split_at_checked(8)
            .ok_or("missing capture server sequence")?;
        let sequence = u64::from_be_bytes(sequence.try_into()?);
        let (length, frames) = body.split_at_checked(4).ok_or("missing server length")?;
        let length = u32::from_be_bytes(length.try_into()?) as usize;
        let (server, client) = frames
            .split_at_checked(length)
            .ok_or("truncated transcript")?;
        let admission = Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: CharacterId::decode(identity)?,
            // The production replay omits the signed bootstrap from the live transcript.
            admission_material: b"offline transcript",
            client_build_id: "oteryn-dev-client/world-qualification",
            supported_capabilities: CLIENT_SUPPORTED_CAPABILITIES,
            deadline: Duration::from_secs(2),
        };
        replay_production_path(server, client, admission, async |session| {
            assert_eq!(session.join_snapshot().game_session_id, session_id);
            assert!(session.selected_capabilities().contains(&199));
            let (mut app, mut commands, outbox) = fixture()?;
            let general = command(&mut commands)?;
            assert_eq!(
                (general.kind, general.payload.as_slice()),
                (388, &[1, 0, 0, 20][..])
            );
            let general_reply = raw_feature::send(session, &general).await?;
            assert_eq!(general_reply.status, CommandStatus::Accepted);
            outbox.bevy_cyclopedia_result(&general_reply);
            app.update();

            click(&mut app, Kind::Tab(Tab::Badges))?;
            let query = command(&mut commands)?;
            assert_eq!(query.kind, 387);
            assert_eq!(query.payload, [0xf0, 0]);
            assert!(commands.try_recv().is_err());
            assert!(
                texts(&mut app)
                    .iter()
                    .all(|text| !text.contains(" — Earned")),
                "{file}: stale badge row"
            );

            let result = raw_feature::send(session, &query).await?;
            assert_eq!(result.status, CommandStatus::Accepted);
            assert_eq!(
                (result.command_id, result.server_sequence),
                (command_id, sequence)
            );
            outbox.bevy_cyclopedia_result(&result);
            app.update();
            let earned: Vec<_> = texts(&mut app)
                .into_iter()
                .filter(|text| text.contains(" — Earned"))
                .collect();
            assert_eq!(earned, [format!("{label} — Earned; public")], "{file}");
            Ok(())
        })
        .await?;
    }
    Ok(())
}
