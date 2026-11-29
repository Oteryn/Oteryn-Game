use oteryn_session::test_support::wire::item_view::{self, STATE_DOMAIN_CHARACTER_INVENTORY};

/// Replay only the admitted server's exact domain payload and negotiated layout.
#[test]
#[ignore = "requires a fresh C20b live capture"]
fn c20b_inventory_loss_renders_in_live_panel()
-> Result<(), crate::play::capture_test_support::Error> {
    let directory = std::env::var_os("E2E_ALL_CAPTURE_DIR")
        .ok_or("C20b replay requires a fresh capture directory")?;
    let directory = std::path::Path::new(&directory);
    let payload = std::fs::read(directory.join("c20b-inventory.bin"))?;
    let metadata = std::fs::read_to_string(directory.join("c20b-expected.txt"))?;
    let field = |key: &str| -> Result<&str, crate::play::capture_test_support::Error> {
        let mut values = metadata.lines().filter_map(|line| {
            let (name, value) = line.split_once('=')?;
            (name == key).then_some(value)
        });
        let value = values.next().ok_or_else(|| format!("C20b missing {key}"))?;
        if values.next().is_some() {
            return Err(format!("C20b duplicate {key}").into());
        }
        Ok(value)
    };
    let session = field("session")?;
    assert_eq!(session, std::env::var("OTERYN_C20B_REPLAY_SESSION")?);
    assert_eq!(
        field("domain")?.parse::<u32>()?,
        STATE_DOMAIN_CHARACTER_INVENTORY
    );
    assert_eq!(field("sequence")?.parse::<u64>()?, 0);
    assert!(field("revision")?.parse::<u64>()? > 0);
    assert!(!payload.is_empty());
    assert_eq!(payload.len(), field("bytes")?.parse::<usize>()?);
    let frames: Vec<Vec<u8>> =
        serde_json::from_slice(&std::fs::read(directory.join("c20b-admission.json"))?)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        use oteryn_session::test_support::wire;
        use oteryn_session::{Admission, CharacterId, Session, read_frame, write_frame};
        let sequence = field("sequence")?.parse::<u64>()?;
        let revision = field("revision")?.parse::<u64>()?;
        let accepted = frames.first().ok_or("C20b captured admission missing")?;
        let accepted = wire::decode_wire_envelope(accepted)?;
        assert_eq!(accepted.message_type(), wire::MessageType::ServerAccepted);
        let accepted = wire::decode_server_accepted(accepted.payload())?;
        let session_bytes = crate::play::capture_test_support::hex(&serde_json::Value::String(
            session.replace('-', ""),
        ))?;
        assert_eq!(
            accepted.game_session_id.as_bytes().as_slice(),
            session_bytes
        );
        let character = crate::play::capture_test_support::hex(&serde_json::Value::String(
            field("character")?.replace('-', ""),
        ))?;
        let character = CharacterId::decode(&character)?;
        let mut malformed = payload.clone();
        malformed.push(0xff);
        let delta = wire::encode_state_delta(
            accepted.connection_generation,
            sequence + 1,
            STATE_DOMAIN_CHARACTER_INVENTORY,
            revision,
            revision + 1,
            item_view::DELTA_TYPE_CHARACTER_INVENTORY_V1,
            &malformed,
        )?;
        let (stream, mut server) = tokio::io::duplex(64 * 1024);
        let (trigger, wait) = tokio::sync::oneshot::channel();
        let peer = tokio::spawn(async move {
            let bootstrap = read_frame(&mut server).await?;
            assert_eq!(
                wire::decode_wire_envelope(&bootstrap)?.message_type(),
                wire::MessageType::ClientBootstrap
            );
            for frame in frames {
                write_frame(&mut server, &frame).await?;
            }
            wait.await?;
            write_frame(&mut server, &delta).await?;
            Ok::<(), crate::play::capture_test_support::Error>(())
        });
        let mut replay = Session::admit(
            stream,
            Admission {
                appearance_items: None,
                schema_revision: accepted.schema_revision,
                character_id: character,
                admission_material: b"c20b-captured-admission",
                client_build_id: "c20b-captured-admission",
                supported_capabilities: &accepted.selected_capabilities,
                deadline: std::time::Duration::from_secs(5),
            },
        )
        .await?;
        assert_eq!(
            replay.raw_inventory_snapshot(),
            Some((sequence, revision, payload.as_slice()))
        );
        let (link, _commands, outbox) = crate::play::play_channel();
        crate::play::initialize_capture_admission(&replay, &outbox)?;
        let panel = link.inventory_panel();
        let inventory = panel
            .inventory
            .as_ref()
            .ok_or("C20b inventory panel unavailable")?;
        let backpack = inventory
            .main_backpack
            .ok_or("C20b replay backpack missing")?;
        assert_eq!(
            backpack.item_definition_ref.get(),
            field("backpack")?.parse::<u32>()?
        );
        assert_eq!(backpack.appearance_id, 2853);
        assert_eq!(backpack.count.get(), 1);
        assert!(inventory.entries.is_empty());
        assert_eq!(panel.rows(), vec![backpack]);
        assert!(link.inventory_select(backpack.handle));
        assert_eq!(link.inventory_panel().selected_item(), Some(backpack));
        assert_eq!(field("entries")?.parse::<usize>()?, 0);
        assert_eq!(
            inventory.equipment.len(),
            field("equipment")?.parse::<usize>()?
        );
        let before = replay.inventory().cloned();
        assert!(before.is_some());
        trigger
            .send(())
            .map_err(|_| "C20b captured admission peer closed")?;
        assert!(matches!(
            replay
                .service_liveness(std::time::Duration::from_secs(1))
                .await,
            Err(oteryn_session::SessionError::ItemView(_)),
        ));
        assert_eq!(replay.inventory(), before.as_ref());
        assert_eq!(link.inventory_panel().inventory, before);
        peer.await??;
        Ok(())
    })
}
