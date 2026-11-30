use crate::combat_input::PlayCommand;
use crate::play::{FeatureForm, Stepper, play_channel};
use oteryn_session::{Admission, CharacterId, EntityKind, EntityRef, Session, read_frame};
use std::time::Duration;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
#[ignore = "requires a fresh G19 node-boot wire capture"]
fn e2e_g19_replays_live_battle_metadata() -> TestResult {
    let root = std::path::PathBuf::from(
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("G19 requires a fresh wire capture")?,
    );
    let server = std::fs::read(root.join("g19-server.bin"))?;
    let client = std::fs::read(root.join("g19-client.bin"))?;
    let meta: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join("g19-meta.json"))?)?;
    let number = |key: &str| {
        meta[key]
            .as_u64()
            .ok_or_else(|| format!("invalid G19 {key}"))
    };
    let bytes = |key: &str| serde_json::from_value::<[u8; 16]>(meta[key].clone());
    let peer = EntityRef {
        identity: bytes("peer")?,
        generation: number("generation")?,
    };
    let name = match std::env::var("NODE_BOOT_PROFILE")?.as_str() {
        "explorer" | "knight" => "knight",
        "sorcerer" => "sorcerer",
        "druid" => "druid",
        "paladin" => "paladin",
        "monk" => "monk",
        _ => return Err("invalid G19 bootstrap profile".into()),
    };
    let expected_family = match name {
        "sorcerer" => 1,
        "druid" => 2,
        "paladin" => 3,
        "knight" => 4,
        "monk" => 5,
        _ => return Err("invalid G19 vocation".into()),
    };
    assert_eq!(number("family")?, u64::from(expected_family));
    let admission = Admission {
        appearance_items: None,
        schema_revision: 1,
        character_id: CharacterId::decode(&bytes("character")?)?,
        admission_material: b"offline replay bootstrap",
        client_build_id: "oteryn-dev-client/world-qualification",
        supported_capabilities: oteryn_session::CLIENT_SUPPORTED_CAPABILITIES,
        deadline: Duration::from_secs(2),
    };

    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let mut incoming = server.as_slice();
            let mut outgoing = Vec::new();
            {
                let transport = tokio::io::join(&mut incoming, &mut outgoing);
                let mut session = Session::admit(transport, admission).await?;
                assert_eq!(
                    session.join_snapshot().game_session_id.as_bytes(),
                    &bytes("session")?
                );
                let sequence = number("sequence")?;
                while session.last_server_sequence() < sequence {
                    session.service_next_frame(Duration::from_secs(2)).await?;
                }
                assert_eq!(session.last_server_sequence(), sequence);

                let (link, mut commands, outbox) = play_channel();
                crate::play::session_initialize::initialize(&session, &outbox)?;
                let mut visible = Vec::new();
                if crate::play::session_stepper::publish(&mut session, &outbox, &mut visible) {
                    link.scope_presented(*session.join_snapshot().game_session_id.as_bytes());
                    crate::play::session_initialize::initialize(&session, &outbox)?;
                    assert!(!crate::play::session_stepper::publish(
                        &mut session,
                        &outbox,
                        &mut visible
                    ));
                }
                let rendered_players = || {
                    link.filtered_battle_rows(0)
                        .into_iter()
                        .filter(|row| row.kind == EntityKind::Player)
                        .collect::<Vec<_>>()
                };
                let inspect_peer = |players: &[oteryn_session::WorldSpatialEntity]| {
                    assert_eq!(
                        players.iter().map(|row| row.entity).collect::<Vec<_>>(),
                        [peer]
                    );
                    assert_eq!(
                        players[0]
                            .display_name
                            .as_ref()
                            .and_then(|name| name.as_str().ok()),
                        Some("Packet Two")
                    );
                };
                inspect_peer(&rendered_players());

                link.battle_list_editor_open();
                let form = FeatureForm::all()
                    .iter()
                    .copied()
                    .find(|form| form.title(&link) == "Battle lists")
                    .ok_or("battle list editor missing")?;
                let mut fields = link.feature_form_view(form).fields;
                fields[8] = name.to_owned();
                link.feature_form_submit(form, 0, fields);
                assert!(
                    rendered_players().is_empty(),
                    "filtered player leaked before the first reply"
                );
                let PlayCommand::ServerMechanic(command) = commands.try_recv()? else {
                    return Err("battle list editor did not issue a metadata command".into());
                };
                let reply = session.server_mechanic(&command).await?;
                assert_eq!(reply.command_id, number("command_id")?);
                assert_eq!(reply.server_sequence, number("reply_sequence")?);
                assert_eq!(reply.status, oteryn_session::CommandStatus::Accepted);
                let observed = oteryn_session::battle_metadata::decode_reply(&reply.payload)
                    .ok_or("bad live G19 reply")?;
                assert_eq!(
                    observed,
                    [oteryn_session::battle_metadata::PlayerMetadata {
                        entity: peer,
                        vocation: Some(expected_family),
                        same_guild: Some(false),
                    }]
                );
                outbox.battle_metadata_result(&reply);
                assert!(
                    rendered_players().is_empty(),
                    "filtered player leaked after the first reply"
                );

                link.battle_list_editor_open();
                let mut fields = link.feature_form_view(form).fields;
                fields[6] = name.to_owned();
                fields[8].clear();
                link.feature_form_submit(form, 0, fields);
                inspect_peer(&rendered_players());
                assert!(
                    commands.try_recv().is_err(),
                    "unexpected extra metadata request"
                );

                let logout = session.logout().await?;
                session.drain_through_logout(logout).await?;
            }
            assert!(incoming.is_empty(), "unconsumed captured G19 bytes");
            let mut commands = outgoing.as_slice();
            read_frame(&mut commands).await?;
            assert_eq!(
                commands,
                client.as_slice(),
                "replayed commands differ from live capture"
            );
            Ok(())
        })
}
