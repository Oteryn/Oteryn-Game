//! The two TLS sessions' original server frames. Client bootstrap credentials are never recorded.
use super::*;
#[cfg(test)]
use oteryn_dev_client::native_session::Admission;
use std::{pin::Pin, sync::Mutex, task::Context};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

pub(super) const CAPABILITIES: &[u32] = &[
    oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
    oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
    oteryn_protocol_oteryn::world_spatial::CAPABILITY_PACED_MOVEMENT_V1,
    oteryn_protocol_oteryn::world_object::CAPABILITY_ITEM_USE_V1,
    oteryn_protocol_oteryn::attack::CAPABILITY_ATTACK_V1,
    oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
    oteryn_protocol_oteryn::logout::CAPABILITY_LOGOUT_V1,
    oteryn_protocol_oteryn::appearance::CAPABILITY_APPEARANCE_V1,
    oteryn_protocol_oteryn::capability_tables::CAPABILITY_WORLD_SPATIAL_FIELDS,
    charm::CAPABILITY_BESTIARY_CHARM_PROGRESSION_V1,
    // Creature outfit mappings require the Forge Creature capability.
    oteryn_protocol_oteryn::appearance::CAPABILITY_FORGE_CREATURE_V1,
    oteryn_protocol_oteryn::entity_names::CAPABILITY_WORLD_SPATIAL_ENTITIES_V2,
];

#[test]
fn w06_capabilities_encode_for_live_admission() -> TestResult {
    use oteryn_protocol_oteryn::{ClientBootstrapValue, encode_client_bootstrap};

    let mut character = [1; 16];
    character[6] = 0x70;
    character[8] = 0x80;
    encode_client_bootstrap(&ClientBootstrapValue {
        schema_revision: 1,
        character_id: CharacterId::decode(&character)?,
        admission_material: b"qualification",
        client_build_id: "w06-bootstrap-test",
        supported_capabilities: CAPABILITIES,
    })?;
    Ok(())
}

const INITIAL: &str = "w06-initial.bin";
const RELOG: &str = "w06-relog.bin";
const BOUNDARIES: &str = "w06-boundaries.json";
const HEAD: &str = "w06-head.txt";

pub(super) type ObservedWire = Arc<Mutex<Vec<u8>>>;

pub(super) struct Recorder {
    tls: tokio_rustls::client::TlsStream<TcpStream>,
    wire: ObservedWire,
}

impl Recorder {
    pub(super) fn new(tls: tokio_rustls::client::TlsStream<TcpStream>, wire: ObservedWire) -> Self {
        Self { tls, wire }
    }
}

impl AsyncRead for Recorder {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let before = buf.filled().len();
        let result = Pin::new(&mut this.tls).poll_read(cx, buf);
        if let Poll::Ready(Ok(())) = result {
            let mut wire = this
                .wire
                .lock()
                .map_err(|_| io::Error::other("W06 capture lock"))?;
            let bytes = &buf.filled()[before..];
            if wire.len() + bytes.len() > 16 * 1024 * 1024 {
                return Poll::Ready(Err(io::Error::other("W06 capture limit exceeded")));
            }
            wire.extend_from_slice(bytes);
        }
        result
    }
}

impl AsyncWrite for Recorder {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.get_mut().tls).poll_write(cx, bytes)
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().tls).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().tls).poll_shutdown(cx)
    }
}

pub(super) fn len(wire: &ObservedWire) -> TestResult<usize> {
    Ok(wire.lock().map_err(|_| "W06 capture lock")?.len())
}

pub(super) fn tail(wire: &ObservedWire, start: usize) -> TestResult<Vec<u8>> {
    Ok(wire
        .lock()
        .map_err(|_| "W06 capture lock")?
        .get(start..)
        .ok_or("W06 capture offset")?
        .to_vec())
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Death {
    pub(super) identity: [u8; 16],
    pub(super) generation: u64,
    pub(super) corpse: [u8; 16],
    pub(super) map_handle: NonZeroU64,
    pub(super) attack: u64,
    pub(super) reward: u64,
}

impl Death {
    fn entity(&self) -> EntityRef {
        EntityRef {
            identity: self.identity,
            generation: self.generation,
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Hunt {
    pub(super) trigger: Death,
    pub(super) portal_step: u64,
    // Companions are killed in order, followed by the inspected Warden.
    pub(super) companions: Vec<Death>,
    pub(super) warden: Death,
    pub(super) loot_command: u64,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Boundaries {
    character: [u8; 16],
    hunt: Hunt,
    initial_logout: (usize, u64),
    relog_logout: (usize, u64),
}

pub(super) fn save(
    directory: &Path,
    head: &str,
    character: [u8; 16],
    initial: (&ObservedWire, Hunt, (usize, u64)),
    relog: &ObservedWire,
    relog_logout: (usize, u64),
) -> TestResult {
    use std::io::Write;
    let (initial, hunt, initial_logout) = initial;
    let boundaries = serde_json::to_vec(&Boundaries {
        character,
        hunt,
        initial_logout,
        relog_logout,
    })?;
    for (name, contents) in [
        (INITIAL, tail(initial, 0)?),
        (RELOG, tail(relog, 0)?),
        (BOUNDARIES, boundaries),
        (HEAD, head.as_bytes().to_vec()),
    ] {
        std::fs::File::create_new(directory.join(name))?.write_all(&contents)?;
    }
    Ok(())
}

#[derive(Default)]
struct ObservedDeath {
    last_position: Option<ActorPosition>,
    removed: bool,
    corpse_position: Option<ActorPosition>,
    appearance_ref: Option<u32>,
}

#[allow(clippy::too_many_arguments)] // The caller supplies the capture and its negotiated bindings.
pub(super) async fn verify_hunt(
    mut input: &[u8],
    mut map: oteryn_protocol_oteryn::world_map::MapViewBinding,
    fields: oteryn_protocol_oteryn::world_spatial_entities::EntityFields,
    portal: MapDefinition,
    corpse: MapDefinition,
    race: u16,
    hunt: &Hunt,
    drops: &DropReferences,
) -> TestResult {
    use oteryn_protocol_oteryn::{
        appearance, attack::decode_attack_intent_result, decode_command_result, decode_state_delta,
        item_view, world_map, world_object, world_spatial,
        world_spatial_entities::decode_world_spatial_entities_delta_with_sidecar,
    };
    use std::collections::{BTreeMap, BTreeSet};

    let deaths: Vec<_> = std::iter::once(&hunt.trigger)
        .chain(&hunt.companions)
        .chain([&hunt.warden])
        .collect();
    if hunt.companions.len() != COMPANIONS
        || deaths
            .iter()
            .map(|death| death.entity())
            .collect::<BTreeSet<_>>()
            .len()
            != deaths.len()
        || deaths
            .iter()
            .map(|death| death.corpse)
            .collect::<BTreeSet<_>>()
            .len()
            != deaths.len()
        || deaths
            .iter()
            .map(|death| death.map_handle)
            .collect::<BTreeSet<_>>()
            .len()
            != deaths.len()
    {
        return Err("W06 invalid exact raid roster".into());
    }

    // Admission is verified by the Session. Start at the first post-admission frame.
    loop {
        let frame = oteryn_dev_client::native_session::read_frame(&mut input).await?;
        if decode_wire_envelope(&frame)?.message_type() == MessageType::SnapshotCommit {
            break;
        }
    }

    let mut observed: Vec<_> = deaths.iter().map(|_| ObservedDeath::default()).collect();
    let mut mapped_corpses_by_handle = BTreeMap::new();
    let mut looks = BTreeMap::new();
    let mut trigger_look = None;
    let mut used_warden_corpse = false;
    let mut loot_verified = false;
    let mut portal_at = None;
    let mut step_accepted = false;
    let mut entered = false;
    let mut consumed = false;
    let mut current = 0;
    let mut attacked = false;
    let mut read_card = false;
    let mut next_read = 0;
    let mut attempts = 0;
    while !input.is_empty() {
        let frame = oteryn_dev_client::native_session::read_frame(&mut input).await?;
        let envelope = decode_wire_envelope(&frame)?;
        envelope.validate(oteryn_protocol_oteryn::Direction::ServerToClient, true)?;
        if envelope.message_type() == MessageType::CommandResult {
            let reply = decode_command_result(envelope.payload())?;
            if reply.command_id == hunt.loot_command {
                if current != deaths.len()
                    || used_warden_corpse
                    || reply.status != CommandStatus::Accepted
                    || !matches!(
                        world_object::decode_use_result(reply.payload),
                        Ok(UseDisposition::Committed)
                    )
                {
                    return Err("W06 replay Warden corpse USE refused or out of sequence".into());
                }
                used_warden_corpse = true;
            } else if reply.command_id == hunt.portal_step {
                if current != 1
                    || portal_at.is_none()
                    || step_accepted
                    || reply.status != CommandStatus::Accepted
                    || !matches!(
                        world_spatial::decode_step_result_paced(reply.payload, true),
                        Ok(StepDisposition::Moved)
                    )
                {
                    return Err(
                        "W06 replay expected the committed portal step after the triggering death"
                            .into(),
                    );
                }
                step_accepted = true;
            } else if let Some(death) = deaths.get(current) {
                if reply.command_id == death.attack {
                    if attacked
                        || observed[current].last_position.is_none()
                        || (current != 0
                            && (!consumed
                                || observed.iter().any(|actor| actor.last_position.is_none())))
                        || reply.status != CommandStatus::Accepted
                        || decode_attack_intent_result(reply.payload)
                            .map_err(|error| format!("W06 replay attack: {error:?}"))?
                            != AttackIntentDisposition::Ok
                    {
                        return Err(format!(
                            "W06 replay attack does not match {:?}",
                            death.entity()
                        )
                        .into());
                    }
                    let resolve = |id, observed: &ObservedDeath| {
                        let reference = observed.appearance_ref?;
                        match looks.get(&(id, reference)) {
                            Some(Look::Outfit { look_type, .. }) => Some(*look_type),
                            _ => None,
                        }
                    };
                    if current == 0 {
                        trigger_look = resolve(hunt.trigger.entity(), &observed[0]);
                    } else if current == 1 {
                        let warden_look =
                            resolve(hunt.warden.entity(), &observed[deaths.len() - 1])
                                .ok_or("W06 replay Warden outfit missing")?;
                        assert_warden_look(
                            trigger_look.ok_or("W06 replay trigger outfit missing")?,
                            warden_look,
                        )?;
                    }
                    attacked = true;
                    next_read = death.reward;
                } else if attacked && reply.command_id >= death.reward {
                    let actor = &observed[current];
                    let exact_death = actor.removed
                        && actor.corpse_position.is_some_and(|position| {
                            actor.last_position == Some(position)
                                && mapped_corpses_by_handle.get(&death.map_handle)
                                    == Some(&position)
                        });
                    if !exact_death || reply.command_id != next_read {
                        return Err(format!("W06 replay read before exact removal and corpse at last position: {:?}, last={:?}, corpse={:?}", death.entity(), actor.last_position, actor.corpse_position).into());
                    }
                    next_read += 1;
                    attempts += 1;
                    if is_busy_read(reply.status, reply.payload) && attempts < READ_ATTEMPTS {
                        continue;
                    }
                    if reply.status != CommandStatus::Accepted {
                        return Err(
                            format!("W06 replay progression refused: {:?}", reply.status).into(),
                        );
                    }
                    attempts = 0;
                    let earns_award = current + 1 == deaths.len();
                    if read_card {
                        assert_charm_balance(reply.payload, if earns_award { POINTS } else { 0 })?;
                        current += 1;
                        attacked = false;
                    } else {
                        assert_completion_card(reply.payload, race, earns_award)?;
                    }
                    read_card = !read_card;
                }
            }
        }
        if envelope.message_type() != MessageType::StateDelta {
            continue;
        }
        let delta = decode_state_delta(envelope.payload())?;
        match delta.domain_id {
            world_map::STATE_DOMAIN_WORLD_MAP_VIEW => {
                let update = world_map::decode_world_map_delta(&map, delta.payload)
                    .map_err(|error| format!("W06 replay map: {error:?}"))?;
                map = update.header;
                mapped_corpses_by_handle.retain(|_, position| !update.cleared.contains(position));
                for tile in &update.tiles {
                    mapped_corpses_by_handle.retain(|_, position| *position != tile.position);
                    for handle in mapped_corpses(tile, corpse) {
                        mapped_corpses_by_handle.insert(handle, tile.position);
                    }
                    let present = tile.items.iter().any(|item| item.definition == portal);
                    if present {
                        if consumed
                            || observed[0].corpse_position != Some(tile.position)
                            || portal_at.is_some_and(|at| at != tile.position)
                        {
                            return Err("W06 replay unexpected portal at a different tile or after consumption".into());
                        }
                        portal_at = Some(tile.position);
                    } else if portal_at == Some(tile.position) {
                        if !entered {
                            return Err(
                                "W06 replay portal disappeared before a committed entry".into()
                            );
                        }
                        consumed = true;
                    }
                }
            }
            appearance::STATE_DOMAIN_APPEARANCE
                if delta.delta_type == appearance::DELTA_TYPE_APPEARANCE_MAPPINGS =>
            {
                let mappings = appearance::Mappings::decode(delta.payload)
                    .map_err(|error| format!("W06 replay appearance: {error:?}"))?;
                for entity in mappings.forgets {
                    looks.retain(|(id, _), _| *id != entity);
                }
                for binding in mappings.upserts {
                    looks.insert((binding.entity, binding.appearance_ref), binding.look);
                }
            }
            item_view::STATE_DOMAIN_OPEN_CONTAINER if used_warden_corpse => {
                let view = item_view::decode_open_container(delta.payload)
                    .map_err(|error| format!("W06 replay corpse container: {error:?}"))?;
                if loot_verified && view.container_handle.is_none() && view.entries.is_empty() {
                    continue;
                }
                if view.container_handle != Some(hunt.warden.map_handle) {
                    return Err("W06 replay opened a different corpse".into());
                }
                drops.observed(&view)?;
                loot_verified = true;
            }
            world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY => {
                let (update, _, _) =
                    decode_world_spatial_entities_delta_with_sidecar(delta.payload, fields)
                        .map_err(|error| format!("W06 replay visibility: {error:?}"))?;
                // The owner consumes the portal in the committed step. Its visibility
                // delta can carry the first spawns before the following map removal.
                if step_accepted && Some(update.actor_position) == portal_at {
                    entered = true;
                }
                for entry in &update.enter {
                    if entry.kind == EntityKind::Creature {
                        let index = deaths
                            .iter()
                            .position(|death| death.entity() == entry.entity)
                            .ok_or_else(|| {
                                format!(
                                    "W06 replay unexpected creature {:?} name={:?}",
                                    entry.entity,
                                    actor_name(entry)
                                )
                            })?;
                        let name = if entry.entity == hunt.warden.entity() {
                            WARDEN_NAME
                        } else {
                            NAME
                        };
                        if actor_name(entry) != Some(name) {
                            return Err(
                                format!("W06 replay expected creature name {name:?}").into()
                            );
                        }
                        if (index != 0 && !entered) || observed[index].last_position.is_some() {
                            return Err(
                                "W06 replay creature entered before portal consumption or entered twice"
                                    .into(),
                            );
                        }
                        observed[index].last_position = Some(entry.position);
                        observed[index].appearance_ref = appearance_ref(entry);
                    } else if let Some(index) = deaths
                        .iter()
                        .position(|death| death.corpse == entry.entity.identity)
                    {
                        if index != current
                            || !attacked
                            || corpse_handle(entry) != Some(deaths[index].map_handle)
                            || entry.entity.generation != 0
                            || observed[index].corpse_position.is_some()
                        {
                            return Err("W06 replay unexpected exact corpse entry".into());
                        }
                        observed[index].corpse_position = Some(entry.position);
                    }
                }
                for entry in &update.update {
                    if let Some(index) = deaths
                        .iter()
                        .position(|death| death.entity() == entry.entity)
                    {
                        if entry.kind != EntityKind::Creature
                            || observed[index].last_position.is_none()
                            || observed[index].removed
                        {
                            return Err("W06 replay unexpected exact creature update".into());
                        }
                        observed[index].last_position = Some(entry.position);
                        observed[index].appearance_ref = appearance_ref(entry);
                    }
                }
                for target in update.leave {
                    if let Some(index) = deaths.iter().position(|death| death.entity() == target) {
                        if index != current || !attacked || observed[index].removed {
                            return Err(
                                "W06 replay creature removed outside its exact attack window"
                                    .into(),
                            );
                        }
                        observed[index].removed = true;
                    }
                }
            }
            _ => {}
        }
    }
    if !consumed || current != deaths.len() || !loot_verified {
        return Err(
            "W06 replay incomplete portal, raid deaths, reward reads, or Warden corpse contents"
                .into(),
        );
    }
    Ok(())
}

fn appearance_ref(entity: &WorldSpatialEntity) -> Option<u32> {
    match entity.detail {
        EntityDetail::Actor { appearance_ref, .. }
        | EntityDetail::ActorWithIcons { appearance_ref, .. } => Some(appearance_ref),
        _ => None,
    }
}

#[tokio::test]
async fn w06_replay_rejects_unlisted_non_rat_creature() -> TestResult {
    use oteryn_protocol_oteryn::{
        DomainSnapshot, encode_snapshot, encode_state_delta,
        entity_names::EntityDisplayName,
        world_map::MapViewHeader,
        world_spatial::{DELTA_TYPE_WORLD_SPATIAL_V1, STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY},
        world_spatial_entities::{
            EntityFields, EntityLights, WorldSpatialEntitiesDelta,
            encode_world_spatial_entities_delta_with_fields,
        },
    };

    let death = |id| -> TestResult<Death> {
        Ok(Death {
            identity: [id; 16],
            generation: 1,
            corpse: [id + 32; 16],
            map_handle: NonZeroU64::try_from(u64::from(id))?,
            attack: u64::from(id) * 3,
            reward: u64::from(id) * 3 + 1,
        })
    };
    let hunt = Hunt {
        trigger: death(1)?,
        portal_step: 5,
        companions: (2..)
            .take(COMPANIONS)
            .map(death)
            .collect::<TestResult<_>>()?,
        warden: death(20)?,
        loot_command: 64,
    };
    let position = ActorPosition {
        x: 40,
        y: 40,
        floor: 7,
    };
    let fields = EntityFields::selected(CAPABILITIES);
    let mut frames = encode_snapshot(
        1,
        1,
        1,
        &[DomainSnapshot {
            domain_id: 1,
            revision: 1,
            snapshot_type: 1,
            payload: &[],
        }],
    )?;
    let payload = encode_world_spatial_entities_delta_with_fields(
        &WorldSpatialEntitiesDelta {
            content_generation: [1; 32],
            actor_position: position,
            enter: vec![WorldSpatialEntity {
                entity: EntityRef {
                    identity: [99; 16],
                    generation: 1,
                },
                kind: EntityKind::Creature,
                position,
                motion: None,
                display_name: Some(
                    EntityDisplayName::new("Cave Rat").map_err(|error| format!("{error:?}"))?,
                ),
                detail: EntityDetail::Actor {
                    direction: StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 100,
                },
            }],
            update: Vec::new(),
            leave: Vec::new(),
        },
        fields,
        &EntityLights::new(),
    )
    .map_err(|error| format!("W06 test visibility: {error:?}"))?;
    frames.push(encode_state_delta(
        1,
        2,
        STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
        1,
        2,
        DELTA_TYPE_WORLD_SPATIAL_V1,
        &payload,
    )?);
    let mut wire = Vec::new();
    for frame in frames {
        wire.extend_from_slice(&u32::try_from(frame.len())?.to_be_bytes());
        wire.extend_from_slice(&frame);
    }
    let map = MapViewHeader {
        content_generation: [1; 32],
        bundle_digest: [2; 32],
        reset_epoch: 1,
        origin: position,
        first_visible_floor: 7,
    };
    let definition = MapDefinition::Item(std::num::NonZeroU32::try_from(1)?);
    let drops = DropReferences {
        scrolls: Vec::new(),
        catalysts: Vec::new(),
    };
    let Err(error) =
        verify_hunt(&wire, map, fields, definition, definition, 1, &hunt, &drops).await
    else {
        return Err("W06 replay accepted an unlisted Cave Rat".into());
    };
    assert!(
        error
            .to_string()
            .starts_with("W06 replay unexpected creature"),
        "{error}"
    );
    assert!(error.to_string().contains("Cave Rat"), "{error}");
    Ok(())
}

#[cfg(test)]
async fn replay_join(
    wire: &[u8],
    character: [u8; 16],
) -> TestResult<Session<tokio::io::Join<&[u8], tokio::io::Sink>>> {
    // Bootstrap is written to a sink. Every byte consumed by the native client comes
    // from the selected live session, including ServerAccepted and the complete snapshot.
    Ok(Session::admit(
        tokio::io::join(wire, tokio::io::sink()),
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: CharacterId::decode(&character)?,
            admission_material: b"offline replay transport",
            client_build_id: "oteryn-dev-client/w06-replay",
            supported_capabilities: CAPABILITIES,
            deadline: Duration::from_secs(5),
        },
    )
    .await?)
}

#[cfg(test)]
#[tokio::test]
async fn w06_live_raid_and_fresh_admission_replay() -> TestResult {
    let Some(directory) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        // Ordinary unit runs have no server to record. The gate requires fresh files before
        // invoking this test and supplies the exact candidate head.
        return Ok(());
    };
    let directory = Path::new(&directory);
    let head = required("OTERYN_E2E_CAPTURE_HEAD")?;
    assert_eq!(std::fs::read_to_string(directory.join(HEAD))?, head);
    let initial = std::fs::read(directory.join(INITIAL))?;
    let relog = std::fs::read(directory.join(RELOG))?;
    let Boundaries {
        character,
        hunt,
        initial_logout: before_logout,
        relog_logout: after_logout,
    } = serde_json::from_slice(&std::fs::read(directory.join(BOUNDARIES))?)?;
    let mut before = replay_join(&initial, character).await?;
    let race = rat_race()?;
    let binding = before
        .world_map_snapshot()
        .ok_or("W06 replay map missing")?
        .header;
    check_reward(&mut before, race, false, 0).await?;
    let fields = oteryn_protocol_oteryn::world_spatial_entities::EntityFields::selected(
        before.selected_capabilities(),
    );
    // Snapshot transfer and the first query are already validated by the native Session.
    // Scan complete post-admission frames through the last pre-logout publication.
    let packets = initial
        .get(..before_logout.0)
        .ok_or("W06 replay hunt boundary")?;
    let index = provisioning::item_index()?;
    let portal = MapDefinition::Item(provisioning::item_reference(
        &index,
        u32::from(PORTAL_ITEM_ID),
    )?);
    let corpse = MapDefinition::Item(provisioning::item_reference(&index, CORPSE_ITEM)?);
    let drops = DropReferences::load(&index)?;
    verify_hunt(
        packets, binding, fields, portal, corpse, race, &hunt, &drops,
    )
    .await?;
    let mut after = replay_join(&relog, character).await?;
    assert_ne!(
        before.join_snapshot().game_session_id,
        after.join_snapshot().game_session_id
    );
    assert_eq!(after.next_command_id(), 1);
    check_reward(&mut after, race, true, POINTS).await?;
    for (offset, command, bytes) in [
        (before_logout.0, before_logout.1, &initial),
        (after_logout.0, after_logout.1, &relog),
    ] {
        let mut tail = bytes.get(offset..).ok_or("W06 replay logout boundary")?;
        drain_through_logout(&mut tail, command, &[]).await?;
        assert!(
            tail.is_empty(),
            "W06 unexpected bytes after accepted logout"
        );
    }
    println!("W06_REPLAY_EXECUTED head={head}");
    Ok(())
}
