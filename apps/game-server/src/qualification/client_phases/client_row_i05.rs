//! I05 native-client replay capture.
//!
//! The real consumer is `crates/session/src/domain_dispatch.rs`,
//! `Session::apply_delta`'s `STATE_DOMAIN_CHARACTER_INVENTORY` arm. It decodes
//! the domain-9 payload, replaces `Session::inventory`, and exposes that state
//! through `crates/session/src/session_access.rs::Session::inventory` (and thus
//! `tools/dev-client/src/lib.rs::DevClientSession::inventory`).
use super::*;
use oteryn_dev_client::client_runtime::inventory::MoveRequest;
use oteryn_dev_client::native_session as native;
use oteryn_protocol_oteryn::item_view as items;
use std::num::NonZeroU32;

const ENERGY_RING: u32 = 3051;
const ACTIVE_ENERGY_RING: u32 = 3088;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let result = verdict::observe(capture(clients)).await;
    evidence(&format!(
        "e2e_all scenario=I05.client status={}{}",
        if result.is_ok() { "PASS" } else { "FAIL" },
        result
            .as_ref()
            .err()
            .map_or(String::new(), |error| format!(" evidence={error}"))
    ));
}

async fn capture(clients: &SeamClients<'_>) -> TestResult {
    let identity = character_prep::dedicated_character(clients, "NODE_BOOT_Q_I05_ACCOUNT").await?;
    let clients = &identity.clients(clients);
    let index = provisioning::item_index()?;
    let base = provisioning::item_reference(&index, ENERGY_RING)?;
    let active = provisioning::item_reference(&index, ACTIVE_ENERGY_RING)?;

    character_prep::declare_seeded("I05.client", "one base energy ring", "equipment transform");
    let client = connect_character(clients, 0xb2, 0).await?;
    character_prep::grant_item(&client, ENERGY_RING, 1).await?;
    logout(client).await?;

    let mut client = connect_character(clients, 0xb3, 0).await?;
    let inventory = client.inventory().ok_or("i05-grant-inventory-missing")?;
    let handle = ring_custody(inventory, base, active, false)?;
    let slot = items::ItemMoveDestination::Equipment(items::EquipmentSlot::Ring);
    let delta = move_ring(client.session_mut(), handle, slot).await?;
    verify_move_custody(&delta.value, base, active, true, handle)?;
    logout(client).await?;

    let (live, frames) = native::test_support::capture_inbound(async {
        let mut client = connect_character(clients, 0xb4, 0).await?;
        let session = client.session_mut();
        let id = session.join_snapshot().game_session_id;
        let handle = unequip(session, base, active).await?;
        let split = native::test_support::captured_frame_count();
        let delta = move_ring(session, handle, slot).await?;
        verify_move_custody(&delta.value, base, active, true, handle)?;
        Ok::<_, Box<dyn std::error::Error>>((client, id, delta.server_sequence, split))
    })
    .await;
    let (client, id, sequence, split) = live?;
    logout(client).await?;

    let client = connect_character(clients, 0xb5, 0).await?;
    ring_custody(
        client
            .inventory()
            .ok_or("i05-final-equipped-inventory-missing")?,
        base,
        active,
        true,
    )?;
    logout(client).await?;
    replay(
        clients.characters[0],
        id,
        sequence,
        (frames, split),
        base,
        active,
    )
    .await?;
    evidence("I05_CLIENT_CHECK PASS observed=base-to-active+active-to-base+active-after-relog");
    Ok(())
}

pub(super) fn ring_custody(
    inventory: &items::CharacterInventory,
    base: NonZeroU32,
    active: NonZeroU32,
    equipped: bool,
) -> TestResult<items::ItemHandle> {
    let ring_entries = inventory
        .entries
        .iter()
        .filter(|entry| entry.item_definition_ref == base || entry.item_definition_ref == active)
        .collect::<Vec<_>>();
    let slots = inventory
        .equipment
        .iter()
        .filter(|entry| {
            entry.slot == items::EquipmentSlot::Ring
                || entry.item.item_definition_ref == base
                || entry.item.item_definition_ref == active
        })
        .collect::<Vec<_>>();
    match (equipped, ring_entries.as_slice(), slots.as_slice()) {
        (true, [], [slot])
            if slot.slot == items::EquipmentSlot::Ring
                && slot.item.item_definition_ref == active
                && slot.item.count.get() == 1
                && !inventory
                    .entries
                    .iter()
                    .any(|entry| entry.handle == slot.item.handle) =>
        {
            Ok(slot.item.handle)
        }
        (false, [entry], []) if entry.item_definition_ref == base && entry.count.get() == 1 => {
            Ok(entry.handle)
        }
        _ => Err(format!(
            "i05-ring-custody-mismatch:equipped={equipped}:carried={ring_entries:?}:slots={slots:?}"
        )
        .into()),
    }
}

pub(super) fn verify_move_custody(
    inventory: &items::CharacterInventory,
    base: std::num::NonZeroU32,
    active: std::num::NonZeroU32,
    equipped: bool,
    source: items::ItemHandle,
) -> TestResult<items::ItemHandle> {
    let observed = ring_custody(inventory, base, active, equipped)?;
    if observed != source {
        return Err(
            format!("i05-move-substituted-ring:source={source}:observed={observed}").into(),
        );
    }
    Ok(observed)
}

fn inventory_applied(
    retained: Option<&items::CharacterInventory>,
    event: &items::CharacterInventory,
) -> bool {
    retained == Some(event)
}

pub(super) async fn move_ring<S: native::SessionStream>(
    client: &mut native::Session<S>,
    source: items::ItemHandle,
    destination: items::ItemMoveDestination,
) -> TestResult<oteryn_dev_client::AppliedDelta<items::CharacterInventory>> {
    client.take_events();
    let moved = client
        .move_item_counted(MoveRequest {
            source,
            destination,
            count: None,
        })
        .await?;
    if moved.outcome != items::ItemMoveOutcome::Moved {
        return Err(format!("i05-ring-move-refused:{moved:?}").into());
    }
    let result_sequence = client.last_server_sequence();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        for event in client.take_events() {
            if let oteryn_dev_client::SessionEvent::Inventory(delta) = event {
                if delta.server_sequence <= result_sequence {
                    return Err("i05-inventory-delta-precedes-move-result".into());
                }
                if !inventory_applied(client.inventory(), &delta.value) {
                    return Err("i05-inventory-event-not-applied-to-session".into());
                }
                return Ok(delta);
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("i05-ring-move-inventory-delta-missing".into());
        }
        client.service_liveness(Duration::from_millis(20)).await?;
    }
}

async fn logout(mut client: oteryn_dev_client::DevClientSession) -> TestResult {
    let logout = client.session_mut().logout().await?;
    if logout.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("i05-client-capture-logout-refused:{:?}", logout.result).into());
    }
    Ok(())
}

async fn unequip<S: native::SessionStream>(
    session: &mut native::Session<S>,
    base: std::num::NonZeroU32,
    active: std::num::NonZeroU32,
) -> TestResult<items::ItemHandle> {
    let handle = ring_custody(
        session
            .inventory()
            .ok_or("i05-initial-equipped-inventory-missing")?,
        base,
        active,
        true,
    )?;
    let removed = move_ring(session, handle, items::ItemMoveDestination::MainBackpack).await?;
    verify_move_custody(&removed.value, base, active, false, handle)
}

fn persist_capture(
    id: oteryn_protocol_oteryn::GameSessionId,
    (frames, split): (Vec<Vec<u8>>, usize),
) -> TestResult<(Vec<u8>, usize)> {
    use std::io::Write as _;

    let root = std::env::var_os("E2E_ALL_CAPTURE_DIR")
        .map_or_else(std::env::temp_dir, std::path::PathBuf::from);
    let path = root.join(format!("i05-{}.wire", uuid_text(id.as_bytes())));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut capture = options.open(&path)?;
    let mut boundary = 0;
    for (index, frame) in frames.into_iter().enumerate() {
        if index == split {
            boundary = usize::try_from(std::io::Seek::stream_position(&mut capture)?)?;
        }
        capture.write_all(&(u32::try_from(frame.len())?).to_be_bytes())?;
        capture.write_all(&frame)?;
    }
    drop(capture);
    Ok((std::fs::read(&path)?, boundary))
}

pub(super) async fn replay_equip(
    character: [u8; 16],
    id: oteryn_protocol_oteryn::GameSessionId,
    sequence: u64,
    frames: Vec<Vec<u8>>,
    base: NonZeroU32,
    active: NonZeroU32,
) -> TestResult {
    let (bytes, _) = persist_capture(id, (frames, usize::MAX))?;
    let (stream, mut peer) = tokio::io::duplex(bytes.len().max(65_536));
    use tokio::io::AsyncWriteExt as _;
    peer.write_all(&bytes).await?;
    let mut session = replay_admission(stream, character, id).await?;
    let source = ring_custody(
        session.inventory().ok_or("i05-replay-inventory-missing")?,
        base,
        active,
        false,
    )?;
    let delta = move_ring(
        &mut session,
        source,
        items::ItemMoveDestination::Equipment(items::EquipmentSlot::Ring),
    )
    .await?;
    verify_move_custody(&delta.value, base, active, true, source)?;
    verify_replay_sequence(id, sequence, delta.server_sequence)
}

async fn replay(
    character: [u8; 16],
    id: oteryn_protocol_oteryn::GameSessionId,
    sequence: u64,
    capture_frames: (Vec<Vec<u8>>, usize),
    base: std::num::NonZeroU32,
    active: std::num::NonZeroU32,
) -> TestResult {
    let (bytes, boundary) = persist_capture(id, capture_frames)?;
    if boundary == 0 {
        return Err("i05-capture-missing-move-boundary".into());
    }
    let (stream, mut peer) = tokio::io::duplex(bytes.len().max(65_536));
    use tokio::io::AsyncWriteExt as _;
    peer.write_all(&bytes[..boundary]).await?;
    let mut session = replay_admission(stream, character, id).await?;
    let handle = unequip(&mut session, base, active).await?;
    peer.write_all(&bytes[boundary..]).await?;
    let delta = move_ring(
        &mut session,
        handle,
        items::ItemMoveDestination::Equipment(items::EquipmentSlot::Ring),
    )
    .await?;
    verify_move_custody(&delta.value, base, active, true, handle)?;
    verify_replay_sequence(id, sequence, delta.server_sequence)
}

async fn replay_admission(
    stream: tokio::io::DuplexStream,
    character: [u8; 16],
    id: oteryn_protocol_oteryn::GameSessionId,
) -> TestResult<native::Session<tokio::io::DuplexStream>> {
    let session = native::Session::admit(
        stream,
        native::Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: oteryn_protocol_oteryn::CharacterId::decode(&character)?,
            admission_material: b"i05-local-replay",
            client_build_id: "oteryn-dev-client/world-qualification",
            supported_capabilities: native::CLIENT_SUPPORTED_CAPABILITIES,
            deadline: Duration::from_secs(5),
        },
    )
    .await?;
    if session.join_snapshot().game_session_id != id {
        return Err("i05-replay-session-mismatch".into());
    }
    Ok(session)
}

fn verify_replay_sequence(
    id: oteryn_protocol_oteryn::GameSessionId,
    sequence: u64,
    observed: u64,
) -> TestResult {
    if observed != sequence {
        return Err("i05-replay-sequence-mismatch".into());
    }
    evidence(&format!(
        "I05_REPLAY session={} sequence={sequence} status=PASS",
        uuid_text(id.as_bytes())
    ));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replay_rejects_inventory_event_without_reducer_update() -> TestResult {
        let (before, after, _) = ring_move()?;
        assert!(inventory_applied(Some(&after), &after));
        assert!(!inventory_applied(Some(&before), &after));
        assert!(!inventory_applied(None, &after));
        Ok(())
    }

    #[test]
    fn move_rejects_equipped_substitute_and_duplicated_source() -> TestResult {
        let (before, mut after, source) = ring_move()?;
        let base = before.entries[0].item_definition_ref;
        let active = after.equipment[0].item.item_definition_ref;
        assert_eq!(
            verify_move_custody(&after, base, active, true, source)?,
            source
        );
        after.entries = before.entries;
        assert!(verify_move_custody(&after, base, active, true, source).is_err());
        after.entries.clear();
        after.equipment[0].item.handle = items::ItemHandle::new(2).ok_or("substitute handle")?;
        assert!(verify_move_custody(&after, base, active, true, source).is_err());
        Ok(())
    }

    fn ring_move() -> TestResult<(
        items::CharacterInventory,
        items::CharacterInventory,
        items::ItemHandle,
    )> {
        let source = items::ItemHandle::MIN;
        let inactive = items::ItemEntry {
            appearance_id: 0,
            handle: source,
            item_definition_ref: NonZeroU32::new(ENERGY_RING).ok_or("base item reference")?,
            count: NonZeroU32::MIN,
            sub_type: 0,
        };
        Ok((
            items::CharacterInventory {
                entries: vec![inactive],
                ..Default::default()
            },
            items::CharacterInventory {
                equipment: vec![items::EquippedItem {
                    slot: items::EquipmentSlot::Ring,
                    item: items::ItemEntry {
                        item_definition_ref: NonZeroU32::new(ACTIVE_ENERGY_RING)
                            .ok_or("active item reference")?,
                        ..inactive
                    },
                }],
                ..Default::default()
            },
            source,
        ))
    }
}
