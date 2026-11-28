//! E02 client replay: NPC gold-to-platinum exchange changes the backpack coins. The owning client state is the CharacterInventory domain, decoded
//! by `SnapshotState::decode` and applied by `Session::apply_state_delta`
//! (`crates/session/src/domain_dispatch.rs`), read through `Session::inventory`.
//!
//! The live case admits from the captured server frames, then passes the original inventory
//! deltas through the session reducer. Both replay paths check malformed-delta rejection on the converted inventory.
use super::*;
use crate::tests::{BoxError, admission_with, join_peer_with};
use oteryn_protocol_oteryn::{encode_state_delta, item_view};

const SELECTED: &[u32] = &[
    item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
    CAPABILITY_WORLD_SPATIAL_ENTITIES,
];

struct Capture {
    before: Vec<u8>,
    after: Vec<u8>,
    /// (definition reference, count) of every carried entry, before then after.
    before_units: Vec<(u32, u32)>,
    after_units: Vec<(u32, u32)>,
}

fn units(inventory: Option<&CharacterInventory>) -> Vec<(u32, u32)> {
    inventory.map_or_else(Vec::new, |inventory| {
        inventory
            .entries
            .iter()
            .map(|item| (item.item_definition_ref.get(), item.count.get()))
            .collect()
    })
}

fn entry(handle: u64, reference: u32, count: u32) -> Result<ItemEntry, BoxError> {
    Ok(ItemEntry {
        appearance_id: 0,
        handle: ItemHandle::new(handle).ok_or("handle")?,
        item_definition_ref: std::num::NonZeroU32::new(reference).ok_or("reference")?,
        count: std::num::NonZeroU32::new(count).ok_or("count")?,
        sub_type: 0,
    })
}

fn fixture() -> Result<Capture, BoxError> {
    let encode = |entries: Vec<ItemEntry>| -> Result<Vec<u8>, BoxError> {
        let inventory = CharacterInventory {
            main_backpack: Some(entry(2, 2854, 1)?),
            entries,
            ..CharacterInventory::default()
        };
        item_view::encode_character_inventory(&inventory).map_err(|e| format!("{e:?}").into())
    };
    Ok(Capture {
        before: encode(vec![entry(3, 31, 100)?])?,
        after: encode(vec![entry(4, 35, 1)?])?,
        before_units: vec![(31, 100)],
        after_units: vec![(35, 1)],
    })
}

fn coins(inventory: &CharacterInventory, refs: [u32; 3]) -> Result<[u64; 3], BoxError> {
    let mut counts = [0; 3];
    for entry in &inventory.entries {
        if let Some(index) = refs
            .iter()
            .position(|reference| *reference == entry.item_definition_ref.get())
        {
            let expected = [3031, 3035, 3043][index];
            if entry.appearance_id != expected {
                return Err(format!(
                    "E02 replay coin appearance for item {} expected {expected}, observed {}",
                    entry.item_definition_ref, entry.appearance_id
                )
                .into());
            }
            counts[index] += u64::from(entry.count.get());
        }
    }
    Ok(counts)
}

fn check_transition(
    before: &CharacterInventory,
    after: &CharacterInventory,
    refs: [u32; 3],
    expected: [u64; 3],
    authorized: bool,
) -> Result<(), BoxError> {
    let before_coins = coins(before, refs)?;
    let after_coins = coins(after, refs)?;
    if before == after {
        return Ok(());
    }
    if !authorized || after_coins != expected || before_coins == expected {
        return Err("E02 inventory changed outside its exact confirmed conversion".into());
    }
    let unrelated = |inventory: &CharacterInventory| {
        let mut result = inventory.clone();
        result
            .entries
            .retain(|item| !refs.contains(&item.item_definition_ref.get()));
        result
    };
    if unrelated(before) != unrelated(after) {
        return Err("E02 replay changed unrelated inventory".into());
    }
    Ok(())
}

fn check_replay_kind(kind: MessageType) -> Result<(), BoxError> {
    match kind {
        MessageType::CommandResult | MessageType::StateDelta | MessageType::LivenessProbe => Ok(()),
        _ => Err(format!("E02 unexpected post-admission frame {kind:?}").into()),
    }
}

// Exercise the reducer directly after replay. The captured frame stream remains unmodified.
fn reject_malformed_inventory_delta<S: SessionStream>(
    session: &mut Session<S>,
) -> Result<(), BoxError> {
    let kept = session
        .inventory()
        .cloned()
        .ok_or("E02 converted inventory missing")?;
    let revision = session.inventory_revision;
    let sequence = session
        .last_server_sequence()
        .checked_add(1)
        .ok_or("E02 sequence exhausted")?;
    let malformed = encode_state_delta(
        session.connection_generation,
        sequence,
        STATE_DOMAIN_CHARACTER_INVENTORY,
        revision,
        revision
            .checked_add(1)
            .ok_or("E02 inventory revision exhausted")?,
        item_view::DELTA_TYPE_CHARACTER_INVENTORY_V1,
        &[0xff],
    )?;
    let envelope = decode_wire_envelope(&malformed)?;
    assert!(matches!(
        session.apply_state_delta(sequence, envelope.payload()),
        Err(SessionError::ItemView(
            item_view::ItemViewWireError::Malformed
        ))
    ));
    assert_eq!(session.inventory(), Some(&kept));
    assert_eq!(session.inventory_revision, revision);
    Ok(())
}

async fn replay_live(path: &std::path::Path) -> Result<(), BoxError> {
    let variant = std::env::var("E02_LIVE_VARIANT").unwrap_or_else(|_| "client".to_owned());
    if !matches!(variant.as_str(), "client" | "full") {
        return Err("E02 unknown capture variant".into());
    }
    let expected = std::fs::read_to_string(path.join(format!("e02-{variant}.txt")))?;
    let value = |key: &str| -> Result<&str, BoxError> {
        expected
            .lines()
            .find_map(|line| line.strip_prefix(key))
            .ok_or_else(|| format!("E02 expected lacks {key}").into())
    };
    let session_id = value("session=")?;
    let after_sequence: u64 = value("after_sequence=")?.parse()?;
    let binding = format!("session={session_id} sequence={after_sequence}");
    if let Ok(live_binding) = std::env::var("E02_LIVE_CAPTURE_BINDING")
        && binding != live_binding
    {
        return Err("E02 replay binding differs from live verdict".into());
    }
    let refs: [u32; 3] = value("refs=")?
        .split(',')
        .map(str::parse)
        .collect::<Result<Vec<_>, _>>()?
        .try_into()
        .map_err(|_| "E02 expected three coin refs")?;
    let frames = std::fs::read(path.join(format!("e02-{variant}.frames")))?;
    let (client, mut server) = tokio::io::duplex(256 * 1024);
    let peer = tokio::spawn(async move {
        server.write_all(&frames).await?;
        server.shutdown().await?;
        tokio::io::copy(&mut server, &mut tokio::io::sink()).await?;
        Ok::<(), std::io::Error>(())
    });
    let mut session =
        Session::admit(client, admission_with(CLIENT_SUPPORTED_CAPABILITIES)?).await?;
    let live_session: String = session
        .join_snapshot()
        .game_session_id
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(live_session, session_id.replace('-', ""));

    let mut first = true;
    let mut conversions = 0;
    for checkpoint in expected
        .lines()
        .filter_map(|line| line.strip_prefix("checkpoint="))
    {
        let [end, confirmation, gold, platinum, crystal]: [u64; 5] = checkpoint
            .split(',')
            .map(str::parse)
            .collect::<Result<Vec<_>, _>>()?
            .try_into()
            .map_err(|_| "E02 malformed checkpoint")?;
        let target = [gold, platinum, crystal];
        let prior = session
            .inventory()
            .cloned()
            .ok_or("E02 inventory missing")?;
        if first {
            assert_eq!(end, session.last_server_sequence());
            assert_eq!(confirmation, 0);
            assert_eq!(
                coins(&prior, refs)?,
                if variant == "client" {
                    [100, 0, 0]
                } else {
                    [100, 0, 1]
                }
            );
            first = false;
        } else {
            assert!(end > session.last_server_sequence());
        }
        let mut authorized = false;
        while session.last_server_sequence() < end {
            // read_post_admission would silently install a replacement snapshot.
            let frame = bounded(
                DEADLINE,
                "E02 captured envelope",
                read_frame(&mut session.stream),
            )
            .await?;
            let envelope = decode_wire_envelope(&frame)?;
            envelope.validate(Direction::ServerToClient, true)?;
            session.check_generation(&envelope)?;
            let kind = envelope.message_type();
            check_replay_kind(kind)?;
            if kind == MessageType::LivenessProbe {
                continue;
            }
            let sequence = session.next_sequence(&envelope)?;
            if kind == MessageType::CommandResult {
                let result = oteryn_protocol_oteryn::decode_command_result(envelope.payload())?;
                if confirmation != 0 && result.command_id == confirmation {
                    assert!(!authorized);
                    assert_eq!(result.status, CommandStatus::Accepted);
                    authorized = true;
                }
            } else if decode_state_delta(envelope.payload())?.domain_id
                == STATE_DOMAIN_CHARACTER_INVENTORY
            {
                let previous = session
                    .inventory()
                    .cloned()
                    .ok_or("E02 inventory missing")?;
                session.apply_state_delta(sequence, envelope.payload())?;
                let current = session
                    .inventory()
                    .ok_or("E02 inventory missing after delta")?;
                check_transition(&previous, current, refs, target, authorized)?;
            }
        }
        assert_eq!(session.last_server_sequence(), end);
        assert_eq!(authorized, confirmation != 0);
        assert_eq!(
            coins(
                session
                    .inventory()
                    .ok_or("E02 inventory missing at checkpoint")?,
                refs
            )?,
            target
        );
        conversions += usize::from(coins(&prior, refs)? != target);
    }
    assert_eq!(conversions, if variant == "client" { 1 } else { 9 });
    assert_eq!(session.last_server_sequence(), after_sequence);
    assert_eq!(
        coins(
            session.inventory().ok_or("E02 final inventory missing")?,
            refs
        )?,
        if variant == "client" {
            [0, 1, 0]
        } else {
            [0, 1, 1]
        },
    );
    let mut trailing = Vec::new();
    tokio::time::timeout(
        Duration::from_secs(2),
        session.stream.read_to_end(&mut trailing),
    )
    .await??;
    assert!(
        trailing.is_empty(),
        "frames remain after the live sequence boundary"
    );
    reject_malformed_inventory_delta(&mut session)?;
    // Emit the assertion evidence even when the wrapper runs libtest with output capture.
    use std::io::Write as _;
    writeln!(
        std::io::stderr(),
        "E02_REPLAY_MALFORMED_DELTA variant={variant} sequence={after_sequence} rejected=ItemViewMalformed inventory=unchanged revision=unchanged"
    )?;
    drop(session);
    peer.await??;
    Ok(())
}

#[test]
fn e02_rejects_premature_collateral_and_snapshot_substitution() -> Result<(), BoxError> {
    let refs = [31, 35, 37];
    let before = CharacterInventory {
        entries: vec![entry(1, 31, 100)?, entry(2, 99, 1)?],
        ..CharacterInventory::default()
    };
    let after = CharacterInventory {
        entries: vec![entry(3, 35, 1)?, entry(2, 99, 1)?],
        ..CharacterInventory::default()
    };
    let mut before = before;
    before.entries[0].appearance_id = 3031;
    let mut after = after;
    after.entries[0].appearance_id = 3035;
    let mut wrong_sprite = after.clone();
    wrong_sprite.entries[0].appearance_id = 3031;
    assert!(check_transition(&before, &wrong_sprite, refs, [0, 1, 0], true).is_err());
    assert!(check_transition(&before, &after, refs, [0, 1, 0], true).is_ok());
    assert!(check_transition(&before, &after, refs, [0, 1, 0], false).is_err());
    let mut collateral = after.clone();
    collateral.entries.pop();
    assert!(check_transition(&before, &collateral, refs, [0, 1, 0], true).is_err());
    assert!(check_replay_kind(MessageType::SnapshotBegin).is_err());
    assert!(check_replay_kind(MessageType::SnapshotChunk).is_err());
    Ok(())
}

#[test]
fn e02_coin_inventory_replay() -> Result<(), BoxError> {
    crate::tests::block_on(async {
        if let Some(path) = std::env::var_os("E02_CAPTURE_DIR") {
            return replay_live(std::path::Path::new(&path)).await;
        }
        if std::env::var_os("E02_LIVE_CAPTURE_BINDING").is_some() {
            return Err("E02 live replay requires a capture directory".into());
        }
        let capture = fixture()?;
        let (client, mut server) = tokio::io::duplex(256 * 1024);
        let before = capture.before.clone();
        let after = capture.after.clone();
        let peer = tokio::spawn(async move {
            join_peer_with(
                &mut server,
                SELECTED,
                SELECTED,
                &[],
                entity_snapshot()?,
                &[(
                    STATE_DOMAIN_CHARACTER_INVENTORY,
                    1,
                    item_view::SNAPSHOT_TYPE_CHARACTER_INVENTORY_V1,
                    before,
                )],
            )
            .await?;
            write_frame(
                &mut server,
                &encode_state_delta(
                    1,
                    41,
                    STATE_DOMAIN_CHARACTER_INVENTORY,
                    1,
                    2,
                    item_view::DELTA_TYPE_CHARACTER_INVENTORY_V1,
                    &after,
                )?,
            )
            .await?;
            std::future::pending::<()>().await;
            Ok::<(), BoxError>(())
        });
        let mut session = match Session::admit(client, admission_with(SELECTED)?).await {
            Ok(session) => session,
            Err(error) => {
                peer.abort();
                let peer_error = peer.await;
                return Err(format!("E02 admission: {error:?}; peer={peer_error:?}").into());
            }
        };
        assert_eq!(units(session.inventory()), capture.before_units);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while units(session.inventory()) != capture.after_units {
            if tokio::time::Instant::now() >= deadline {
                return Err("E02 coin delta never reached the inventory".into());
            }
            session.service_liveness(Duration::from_millis(50)).await?;
        }
        assert_eq!(units(session.inventory()), capture.after_units);
        assert_ne!(capture.before_units, capture.after_units);

        reject_malformed_inventory_delta(&mut session)?;
        peer.abort();
        assert!(peer.await.is_err());
        Ok(())
    })?
}

fn entity_snapshot() -> Result<(u32, Vec<u8>), BoxError> {
    let position = ActorPosition {
        x: 0,
        y: 0,
        floor: 0,
    };
    let own_identity = [0xa0; 16];
    let own = WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind: EntityKind::Player,
        entity: EntityRef {
            identity: own_identity,
            generation: 1,
        },
        position,
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
    };
    let payload = world_spatial_entities::encode_world_spatial_entities_snapshot_with_item_handles(
        &world_spatial_entities::WorldSpatialEntitiesSnapshot {
            content_generation: [0x11; 32],
            actor_position: position,
            own_identity,
            entities: vec![own],
        },
    )
    .map_err(|error| format!("{error:?}"))?;
    Ok((
        world_spatial_entities::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
        payload,
    ))
}
