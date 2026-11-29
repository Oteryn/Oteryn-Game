//! P14 replay: the server's OFFLINE_TRAINING replies applied by the production client reducer.
//!
//! The consumer is `apply` in `apps/client/src/features/0054-training/protocol.rs`; the request is
//! built by the production `command`, so the reducer sees the exact kind the app sends.
use super::*;
use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};
use oteryn_client_ui::training::panel_text;

fn field<'a>(expected: &'a str, key: &str) -> Result<&'a str, Box<dyn std::error::Error>> {
    expected
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{key}=")))
        .ok_or_else(|| format!("expected capture line {key} absent").into())
}

fn value(expected: &str, key: &str) -> Result<u64, Box<dyn std::error::Error>> {
    field(expected, key)?.parse().map_err(Into::into)
}

fn hex_bytes(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn verify_capture(bytes: &[u8], expected_hex: &str) -> Result<(), Box<dyn std::error::Error>> {
    if hex_bytes(bytes) != expected_hex {
        return Err("P14 capture bytes differ from the live run marker".into());
    }
    Ok(())
}

#[test]
fn capture_binding_rejects_a_substituted_positive_revision()
-> Result<(), Box<dyn std::error::Error>> {
    let original = [8, 3, 16, 6, 24, 192, 209, 2, 32, 0];
    let mut substituted = original;
    substituted[3] = 7;
    let marker = hex_bytes(&original);
    verify_capture(&original, &marker)?;
    assert!(verify_capture(&substituted, &marker).is_err());
    Ok(())
}

/// (refused reply, selected reply, expected file text).
type Replies = (Vec<u8>, Vec<u8>, String);

fn replies() -> Result<Replies, Box<dyn std::error::Error>> {
    if let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        let root = std::path::Path::new(&root);
        return Ok((
            std::fs::read(root.join("p14-refused.bin"))?,
            std::fs::read(root.join("p14-selected.bin"))?,
            std::fs::read_to_string(root.join("p14-expected.txt"))?,
        ));
    }
    let encode = |disposition, revision, pool_seconds, charges| {
        adapter::loop_training::encode_training_result(adapter::loop_training::TrainingResult {
            disposition,
            revision,
            pool_seconds,
            charges,
        })
        .map_err(|error| format!("{error:?}"))
    };
    Ok((
        encode(4, 0, 0, 0)?,
        encode(3, 12, 5400, 0)?,
        "refused_disposition=4\nselected_disposition=3\nselected_pool_seconds=5400\nselected_charges=0\n"
            .into(),
    ))
}

fn result(status: CommandStatus, payload: &[u8]) -> GatedCommandResult {
    GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status,
        payload: payload.to_vec(),
    }
}

fn pending() -> Panel {
    let mut panel = Panel {
        selected: true,
        open: true,
        pending: true,
        pending_kind: 66,
        ..Panel::default()
    };
    panel.fields[0] = "4242".into();
    panel
}

#[test]
fn e2e_p14_replays_offline_training_replies() -> Result<(), Box<dyn std::error::Error>> {
    let (refused, selected, expected) = replies()?;
    assert!(!refused.is_empty() && !selected.is_empty());
    let panel = pending();
    let command = command(&panel, Intent::Offline)?;
    assert_eq!((command.capability, command.kind), (54, 66));
    assert_eq!(command.payload, [8, 0x92, 0x21]);

    // The refused reply: the server's wire says disposition 4 and nothing changes in the pool.
    assert_eq!(value(&expected, "refused_disposition")?, 4);
    let mut after_refusal = panel.clone();
    apply(
        &mut after_refusal,
        &command,
        &result(CommandStatus::Accepted, &refused),
    );
    assert!(!after_refusal.pending);
    assert_eq!(
        after_refusal.feedback,
        "The server refused the training request"
    );
    assert_eq!(after_refusal.charges, None);
    assert_eq!(after_refusal.pool_seconds, None);
    assert!(after_refusal.summary.is_empty());

    // The statue reply: disposition 3 with the durable pool the server granted.
    assert_eq!(value(&expected, "selected_disposition")?, 3);
    let pool = u32::try_from(value(&expected, "selected_pool_seconds")?)?;
    let charges = u32::try_from(value(&expected, "selected_charges")?)?;
    assert!(pool > 0);
    let mut after_select = panel.clone();
    apply(
        &mut after_select,
        &command,
        &result(CommandStatus::Accepted, &selected),
    );
    assert!(!after_select.pending);
    assert_eq!(
        after_select.feedback,
        "Offline training selected; the server is logging you out"
    );
    assert_eq!(after_select.pool_seconds, Some(pool));
    assert_eq!(after_select.charges, Some(charges));
    assert_eq!(
        after_select.summary,
        format!("Remaining charges: {charges}\r\nOffline pool: {pool} seconds")
    );
    assert_eq!(
        panel_text(&after_select),
        format!(
            "Training\r\n\r\nRemaining charges: {charges}\r\nOffline pool: {pool} seconds\r\nOffline training selected; the server is logging you out"
        )
    );

    // A rejected status never reads the payload as a pool grant.
    let mut rejected = panel.clone();
    apply(
        &mut rejected,
        &command,
        &result(CommandStatus::Rejected, &selected),
    );
    assert_eq!(rejected.feedback, "The server refused the training request");
    assert_eq!((rejected.charges, rejected.pool_seconds), (None, None));

    // A truncated payload is an invalid reply and leaves the pool and summary unchanged.
    for payload in [&selected[..selected.len() - 1], &[8][..], &[]] {
        let mut invalid = panel.clone();
        apply(
            &mut invalid,
            &command,
            &result(CommandStatus::Accepted, payload),
        );
        assert_eq!(invalid.feedback, "Invalid training reply");
        assert_eq!((invalid.charges, invalid.pool_seconds), (None, None));
        assert!(invalid.summary.is_empty());
    }

    // A reply for another request kind, or with nothing pending, changes nothing.
    let mut other_kind = Panel {
        pending_kind: 67,
        ..panel.clone()
    };
    let before = other_kind.clone();
    apply(
        &mut other_kind,
        &command,
        &result(CommandStatus::Accepted, &selected),
    );
    assert_eq!(other_kind, before);
    let mut idle = Panel {
        pending: false,
        ..panel
    };
    let before = idle.clone();
    apply(
        &mut idle,
        &command,
        &result(CommandStatus::Accepted, &selected),
    );
    assert_eq!(idle, before);
    Ok(())
}

#[test]
#[ignore = "requires fresh node-boot capture"]
fn e2e_p14_replays_live_offline_training_replies() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::path::PathBuf::from(
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("missing live capture directory")?,
    );
    let expected = std::fs::read_to_string(root.join("p14-expected.txt"))?;
    assert_eq!(
        expected.replace('\n', ";"),
        std::env::var("P14_CAPTURE_EXPECTED")?
    );
    use oteryn_protocol_oteryn::{
        Direction, MessageType, decode_command_result, decode_wire_envelope,
    };
    let frame = |name: &str| -> Result<_, Box<dyn std::error::Error>> {
        let bytes = std::fs::read(root.join(format!("p14-{name}.bin")))?;
        verify_capture(&bytes, field(&expected, &format!("{name}_envelope"))?)?;
        let envelope = decode_wire_envelope(&bytes).map_err(|error| format!("{error:?}"))?;
        envelope
            .validate(Direction::ServerToClient, true)
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(envelope.message_type(), MessageType::CommandResult);
        let result =
            decode_command_result(envelope.payload()).map_err(|error| format!("{error:?}"))?;
        let server_sequence = envelope.server_sequence();
        assert_eq!(
            result.command_id,
            value(&expected, &format!("{name}_command_id"))?
        );
        assert_eq!(
            server_sequence,
            value(&expected, &format!("{name}_sequence"))?
        );
        assert_eq!(
            result.status as u64,
            value(&expected, &format!("{name}_status"))?
        );
        Ok((
            envelope.connection_generation(),
            GatedCommandResult {
                command_id: result.command_id,
                server_sequence,
                status: result.status,
                payload: result.payload.to_vec(),
            },
        ))
    };
    let (refused_generation, refused) = frame("refused")?;
    let (selected_generation, selected) = frame("selected")?;
    assert_eq!(refused_generation, selected_generation);
    assert_eq!(refused.status, CommandStatus::Rejected);
    assert_eq!(selected.status, CommandStatus::Accepted);
    assert!(refused.command_id > 0 && refused.command_id < selected.command_id);
    assert!(refused.server_sequence > 0 && refused.server_sequence < selected.server_sequence);
    assert_eq!(
        adapter::training_result(&refused.payload),
        Some(adapter::loop_training::TrainingResult::REFUSED)
    );
    let decoded = adapter::training_result(&selected.payload).ok_or("malformed selected frame")?;
    assert_eq!(decoded.disposition, 3);
    assert_eq!(decoded.revision, value(&expected, "selected_revision")?);
    assert!(decoded.revision > 0 && decoded.pool_seconds > 0);
    assert_eq!(
        u64::from(decoded.pool_seconds / 60),
        value(&expected, "relog_pool_minutes")?
    );
    assert_eq!(
        u64::from(decoded.pool_seconds),
        value(&expected, "selected_pool_seconds")?
    );
    assert_eq!(
        u64::from(decoded.charges),
        value(&expected, "selected_charges")?
    );

    use crate::combat_input::PlayCommand;
    use crate::play::{mailbox::lock, play_channel};

    let (link, mut requests, outbox) = play_channel();
    lock(&link.mailbox).properties.training.selected = true;
    link.training_open();
    let replay = |requests: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
                  handle: String,
                  name: &str,
                  reply: &GatedCommandResult|
     -> Result<_, Box<dyn std::error::Error>> {
        link.training_edit(0, handle);
        link.training_request(Intent::Offline);
        assert!(link.training_panel().pending);
        let PlayCommand::Feature(command) = requests.try_recv()? else {
            return Err("training handler did not submit a feature command".into());
        };
        assert_eq!((command.capability, command.kind), (54, 66));
        assert_eq!(
            hex_bytes(&command.payload),
            field(&expected, &format!("{name}_request"))?
        );
        outbox.properties_result(&command, reply);
        assert!(requests.try_recv().is_err());
        Ok(link.training_panel())
    };
    let panel = replay(&mut requests, u64::MAX.to_string(), "refused", &refused)?;
    assert!(!panel.pending && !panel.offline_confirmed);
    assert_eq!(panel.feedback, "The server refused the training request");
    assert_eq!((panel.pool_seconds, panel.charges), (None, None));

    let panel = replay(
        &mut requests,
        value(&expected, "selected_handle")?.to_string(),
        "selected",
        &selected,
    )?;
    assert!(!panel.pending && panel.offline_confirmed);
    assert_eq!(
        panel.feedback,
        "Offline training selected; the server is logging you out"
    );
    assert_eq!(
        (panel.pool_seconds, panel.charges),
        (Some(decoded.pool_seconds), Some(decoded.charges))
    );
    assert_eq!(
        panel_text(&panel),
        format!(
            "Training\r\n\r\nRemaining charges: {}\r\nOffline pool: {} seconds\r\nOffline training selected; the server is logging you out",
            decoded.charges, decoded.pool_seconds
        )
    );
    Ok(())
}
