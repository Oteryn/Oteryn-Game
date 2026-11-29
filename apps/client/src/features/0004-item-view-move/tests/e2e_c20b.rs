use oteryn_session::test_support::wire::item_view::STATE_DOMAIN_CHARACTER_INVENTORY;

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
    let exchange: Vec<(bool, Vec<u8>)> =
        serde_json::from_slice(&std::fs::read(directory.join("c20b-exchange.json"))?)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        use oteryn_session::test_support::wire;
        use std::time::Duration;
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
        let expected_commands = exchange.iter().filter(|(command, _)| *command)
            .map(|(_, frame)| {
                let envelope = wire::decode_wire_envelope(frame)?;
                envelope.client_command(accepted.connection_generation)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let [open] = expected_commands.as_slice() else {
            return Err("C20b capture must contain exactly one native command".into());
        };
        assert_eq!(open.command_id, accepted.next_command_id);
        assert_eq!(open.command_type, wire::container_tree::COMMAND_TYPE_CONTAINER_VIEW_INTENT);
        let replies = exchange.iter().filter(|(command, _)| !*command)
            .map(|(_, frame)| wire::decode_wire_envelope(frame))
            .collect::<Result<Vec<_>, _>>()?;
        let results = replies.iter()
            .filter(|reply| reply.message_type() == wire::MessageType::CommandResult)
            .map(|reply| wire::decode_command_result(reply.payload()))
            .collect::<Result<Vec<_>, _>>()?;
        assert!(results.iter().map(|reply| reply.command_id)
            .eq(expected_commands.iter().map(|command| command.command_id)));
        let opened = results.last().ok_or("C20b captured open reply missing")?;
        assert_eq!(opened.command_id, open.command_id);
        assert_eq!(opened.status, wire::CommandStatus::Accepted);
        assert_eq!(
            wire::container_tree::decode_container_view_result(opened.payload),
            Ok(wire::container_tree::ContainerViewOutcome::Opened)
        );
        let (stream, mut server) = tokio::io::duplex(64 * 1024);
        let (finished, wait_for_panel) = tokio::sync::oneshot::channel();
        let peer = tokio::spawn(async move {
            let bootstrap = read_frame(&mut server).await?;
            assert_eq!(
                wire::decode_wire_envelope(&bootstrap)?.message_type(),
                wire::MessageType::ClientBootstrap
            );
            for frame in frames {
                write_frame(&mut server, &frame).await?;
            }
            for (command, frame) in exchange {
                if command {
                    loop {
                        let outgoing = read_frame(&mut server).await?;
                        let decoded = wire::decode_wire_envelope(&outgoing)?;
                        if decoded.message_type() == wire::MessageType::LivenessAck {
                            continue;
                        }
                        assert_eq!(outgoing, frame, "native command must match the live session and sequence");
                        break;
                    }
                } else {
                    write_frame(&mut server, &frame).await?;
                }
            }
            wait_for_panel.await?;
            Ok::<(), crate::play::capture_test_support::Error>(())
        });
        let replay = Session::admit(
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
        let (link, commands, outbox) = crate::play::play_channel();
        let runner = tokio::spawn(crate::play::run_session(replay, commands, outbox));
        tokio::time::timeout(Duration::from_secs(5), async {
            while link.inventory_panel().inventory.is_none() {
                tokio::task::yield_now().await;
            }
        }).await?;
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
        assert_eq!(backpack.sub_type, 0);
        assert!(inventory.entries.is_empty());
        assert_eq!(panel.rows(), vec![backpack]);
        assert!(link.inventory_select(backpack.handle));
        let selected = link.inventory_panel();
        assert_eq!(selected.selected_item(), Some(backpack));
        assert_eq!(selected.text(), format!(
            "Selected: {} ×1 (handle {}, subtype 0)",
            backpack.item_definition_ref, backpack.handle,
        ));
        assert_eq!(field("entries")?.parse::<usize>()?, 0);
        assert_eq!(
            inventory.equipment.len(),
            field("equipment")?.parse::<usize>()?
        );
        assert!(inventory.equipment.is_empty());
        let initial_containers = link.container_panel();
        assert!(initial_containers.active.is_none());
        assert!(initial_containers.views.is_some_and(|views| views.views.is_empty()));
        assert!(link.container_open(backpack.handle));
        let container = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let panel = link.container_panel();
                if panel.open && !panel.pending && panel.active.is_some() {
                    return panel;
                }
                tokio::task::yield_now().await;
            }
        }).await?;
        let views = container.views.ok_or("C20b native container panel has no views")?;
        let [root] = views.views.as_slice() else {
            return Err("C20b rendered container must contain exactly one root".into());
        };
        assert_eq!(root.container_handle, backpack.handle);
        assert_eq!(container.active, Some(root.view_id));
        assert!(root.parent_handle.is_none());
        assert!(root.browse.is_none());
        assert!(root.entries.is_empty());
        drop(link);
        finished.send(()).map_err(|_| "C20b replay peer closed before panel verification")?;
        peer.await??;
        tokio::time::timeout(Duration::from_secs(5), runner).await??;
        Ok(())
    })
}
