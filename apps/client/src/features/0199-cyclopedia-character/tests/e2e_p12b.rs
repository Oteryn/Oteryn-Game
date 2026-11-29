//! Replay the exact Cyclopedia traffic recorded by the live P12b journey.
use crate::play::{feature_0199_cyclopedia_character::view::native, mailbox::lock, play_channel};
use oteryn_client_runtime::raw_feature::{self, CommandStatus};
use oteryn_client_ui::cyclopedia_character::BadgeFilter;
use oteryn_protocol_oteryn::CharacterId;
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
    for (file, expected, label) in [
        ("p12b-age.bin", 1, "Fledgeling Hero"),
        ("p12b-earned.bin", 9, "Global Player (Grade 1)"),
        ("p12b-after-loss.bin", 9, "Global Player (Grade 1)"),
        ("p12b-cross-character.bin", 9, "Global Player (Grade 1)"),
    ] {
        let bytes = std::fs::read(directory.join(file))?;
        let (identity, body) = bytes
            .split_at_checked(16)
            .ok_or("missing capture identity")?;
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
        let visible = replay_production_path(server, client, admission, async |session| {
            let (_link, _commands, outbox) = play_channel();
            outbox.cyclopedia_character_initialize(session.selected_capabilities().contains(&199));
            let query =
                native::submit(&mut lock(&outbox.0).cyclopedia_character, 154, ["", "", ""])
                    .ok_or("native badge control did not submit")?;
            assert_eq!((query.capability, query.kind), (199, 387));
            assert_eq!(query.payload, [0xf0, 0]);

            let result = raw_feature::send(session, &query).await?;
            assert_eq!(result.status, CommandStatus::Accepted);
            outbox.cyclopedia_character_result(&result);
            let panel = &mut lock(&outbox.0).cyclopedia_character;
            assert!(!panel.pending);
            assert!(panel.badge_visibility_known);
            assert_eq!(panel.badges.as_deref(), Some([expected].as_slice()));
            assert!(panel.server_hidden_badges.is_empty());
            panel.badge_filter = BadgeFilter::Earned;
            Ok(native::display(panel))
        })
        .await?;
        assert!(
            visible.ends_with(&format!(
                "Server-confirmed public visibility\r\n#{expected} {label} — earned\r\n"
            )),
            "{file}: {visible}"
        );
    }
    Ok(())
}
