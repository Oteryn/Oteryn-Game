//! C16c client summon replay.
//!
//! c16c-snapshot.bin is the unmodified world-entities snapshot payload.
//! c16c-deltas.bin starts with ASCII OTR1, a u64 baseline server sequence, two
//! counted u32 lists (selected capabilities and appearance item references),
//! and a u32 snapshot count. Each snapshot entry is a u32 domain, u64 revision,
//! u32 snapshot type and length-prefixed payload. The world entry has length
//! zero and uses c16c-snapshot.bin instead. Each remaining record until EOF is
//! a length-prefixed StateDelta envelope in original server-sequence order,
//! with generation 1 and the original domain, revisions, type and payload.
//! All lengths and list counts are u32 and integers are little-endian.
//! c16c-expected.txt is "32 hex identity digits, decimal generation, decimal
//! EntityKind discriminant", separated by spaces, followed by a newline.

use super::{replay_input::*, *};
use replay_capture::C16C_FILES;
use world_spatial_entities::{
    EntityFields, EntityLights, encode_world_spatial_entities_delta_with_fields,
    encode_world_spatial_entities_snapshot_with_fields,
};

#[test]
fn e2e_c16c_summon_delta_replay() -> Result<(), BoxError> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| block_on(replay_summon())?)?
        .join()
        .map_err(|_| "C16c replay thread")?
}

async fn replay_summon() -> Result<(), BoxError> {
    let fixture = summon_fixture()?;
    let mut session = fixture.admit().await?;
    let corrupt = encode_state_delta(1, 42, WORLD, 5, 6, 2, &[0])?;
    assert!(matches!(
        apply_frame(&mut session, &corrupt),
        Err(SessionError::WorldSpatial(_))
    ));
    assert!(session.raw_world_entity_deltas().is_empty());

    assert!(
        session
            .world_entities()
            .ok_or("C16c entities absent")?
            .get(&fixture.entity)
            .is_none()
    );
    assert_summon(&fixture, &mut session)?;
    let raw = session.raw_world_entity_deltas();
    assert_eq!(raw.len(), 1);
    let envelope = decode_wire_envelope(&fixture.deltas[0])?;
    let original = decode_state_delta(envelope.payload())?;
    assert_eq!(raw[0].payload.as_ref(), original.payload);
    assert_eq!(raw[0].server_sequence, envelope.server_sequence());
    assert_eq!(raw[0].delta_type, original.delta_type);

    let files = session
        .c16c_capture_files(fixture.entity)
        .ok_or("C16c capture missing")?;
    assert_eq!(files[0].1, fixture.snapshots[0].payload);
    let input = round_trip(files, C16C_FILES, WORLD)?;
    assert_eq!(input.deltas, fixture.deltas);
    assert_summon(&input, &mut input.admit().await?)?;
    let corpse = EntityRef {
        identity: [0xc0; 16],
        generation: 0,
    };
    assert_conversion(&input, corpse, at(1, 0), &mut input.admit().await?)?;
    assert!(assert_conversion(&input, corpse, at(2, 0), &mut input.admit().await?).is_err());
    let wrong = EntityRef {
        identity: [0xc1; 16],
        generation: 0,
    };
    assert!(assert_conversion(&input, wrong, at(1, 0), &mut input.admit().await?).is_err());

    if let Some(path) = std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        let path = std::path::Path::new(&path);
        let input = ReplayInput::read(path, C16C_FILES, WORLD)?;
        let conversion = std::fs::read_to_string(path.join("c16c-conversion.txt"))?;
        let fields: Vec<_> = conversion.split_ascii_whitespace().collect();
        let [identity, generation, x, y, floor] = fields.as_slice() else {
            return Err("C16c malformed conversion manifest".into());
        };
        if identity.len() != 32 || !identity.is_ascii() {
            return Err("C16c invalid corpse identity".into());
        }
        let mut bytes = [0u8; 16];
        for (index, byte) in bytes.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&identity[index * 2..index * 2 + 2], 16)?;
        }
        let corpse = EntityRef {
            identity: bytes,
            generation: generation.parse()?,
        };
        let position = ActorPosition {
            x: x.parse()?,
            y: y.parse()?,
            floor: floor.parse()?,
        };
        assert_conversion(&input, corpse, position, &mut input.admit().await?)?;
    }
    Ok(())
}

fn assert_conversion(
    input: &ReplayInput,
    corpse: EntityRef,
    position: ActorPosition,
    session: &mut Session<DuplexStream>,
) -> Result<(), BoxError> {
    let before = session
        .world_entities()
        .ok_or("C16c conversion baseline absent")?;
    let original = before
        .get(&corpse)
        .ok_or("C16c exact corpse missing from capture baseline")?;
    if original.kind != EntityKind::Corpse
        || original.position != position
        || before.get(&input.entity).is_some()
    {
        return Err("C16c incorrect conversion baseline".into());
    }
    let events = input.apply(session)?;
    if !events.iter().any(|event| matches!(
        event, SessionEvent::WorldSpatialEntities(delta)
            if delta.value.leave.contains(&corpse)
                && delta.value.enter.iter().any(|actor| actor.entity == input.entity
                    && actor.kind == EntityKind::Creature
                    && actor.display_name.as_ref().and_then(|name| name.as_str().ok()) == Some("Skeleton")
                    && actor.position.floor == position.floor
                    && actor.position.x.abs_diff(position.x).max(actor.position.y.abs_diff(position.y)) <= 1)
    )) {
        return Err("C16c replay lacks exact corpse-to-Skeleton conversion".into());
    }
    let after = session
        .world_entities()
        .ok_or("C16c conversion final state absent")?;
    assert!(after.get(&corpse).is_none());
    assert_eq!(
        after.get(&input.entity).map(|actor| actor.kind),
        Some(EntityKind::Creature)
    );
    Ok(())
}

fn assert_summon(input: &ReplayInput, session: &mut Session<DuplexStream>) -> Result<(), BoxError> {
    let events = input.apply(session)?;
    assert!(events.iter().any(|event| matches!(
        event, SessionEvent::WorldSpatialEntities(delta)
            if delta.value.enter.iter().any(|e| e.entity == input.entity && e.kind as u8 == input.expected)
    )));
    let entity = session
        .world_entities()
        .and_then(|world| world.get(&input.entity))
        .ok_or("C16c summon not visible after replay")?;
    assert_eq!(entity.kind, EntityKind::Creature);
    assert_eq!(entity.kind as u8, input.expected);
    Ok(())
}

fn summon_fixture() -> Result<ReplayInput, BoxError> {
    use oteryn_protocol_oteryn::world_clock::{self, WorldClock};
    let selected = vec![4, 6, 19, 286];
    let fields = EntityFields::selected(&selected);
    let lights = EntityLights::new();
    let mut summon = actor(EntityKind::Creature, 0xb0, 1, at(1, 0));
    summon.display_name = Some(EntityDisplayName::new("Skeleton").map_err(|e| format!("{e:?}"))?);
    let mut player = own(at(0, 0));
    player.display_name = Some(EntityDisplayName::new("Summoner").map_err(|e| format!("{e:?}"))?);
    let corpse = WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind: EntityKind::Corpse,
        entity: EntityRef {
            identity: [0xc0; 16],
            generation: 0,
        },
        position: at(1, 0),
        detail: EntityDetail::Object {
            item_definition_ref: 9,
            quantity: 1,
            item_handle: Some(oteryn_protocol_oteryn::item_view::ItemHandle::MIN),
        },
    };
    let snapshot = WorldSpatialEntitiesSnapshot {
        content_generation: CONTENT_GENERATION,
        actor_position: at(0, 0),
        own_identity: OWN,
        entities: vec![player, corpse],
    };
    let payload = encode_world_spatial_entities_snapshot_with_fields(&snapshot, fields, &lights)
        .map_err(|e| format!("{e:?}"))?;
    let delta = entities_delta(at(0, 0), vec![summon], vec![], vec![corpse.entity]);
    let change = encode_world_spatial_entities_delta_with_fields(&delta, fields, &lights)
        .map_err(|e| format!("{e:?}"))?;
    let clock = world_clock::encode_world_clock(WorldClock {
        tibian_minute: 0,
        light_level: 40,
        light_color: 215,
    })
    .map_err(|e| format!("{e:?}"))?;
    Ok(ReplayInput {
        sequence: 40,
        selected,
        refs: vec![],
        snapshots: vec![
            GatedSnapshot {
                domain_id: WORLD,
                revision: 5,
                snapshot_type: 2,
                payload,
            },
            GatedSnapshot {
                domain_id: world_clock::STATE_DOMAIN_WORLD_CLOCK,
                revision: 3,
                snapshot_type: world_clock::SNAPSHOT_TYPE_WORLD_CLOCK_V1,
                payload: clock,
            },
        ],
        deltas: vec![encode_state_delta(1, 42, WORLD, 5, 6, 2, &change)?],
        entity: summon.entity,
        expected: summon.kind as u8,
    })
}
