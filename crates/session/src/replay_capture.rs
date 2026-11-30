//! Raw world, inventory and appearance payloads observed at validated session state boundaries.
use super::*;
use oteryn_protocol_oteryn::{
    StateDeltaView, actor_motion, appearance, entity_names, guild_emblem, inventory_capacity,
    party_skull, world_clock,
};
use std::sync::Arc;
use world_spatial_entities::{EntityRef, decode_world_spatial_entities_delta_with_sidecar};

/// Maximum number of retained deltas per replay domain.
pub const REPLAY_DELTA_LIMIT: usize = 32;

/// Original domain payload and revision metadata of one applied delta.
#[derive(Clone, Debug)]
pub struct RawReplayDelta {
    pub server_sequence: u64,
    pub base_revision: u64,
    pub new_revision: u64,
    pub delta_type: u32,
    pub payload: Arc<[u8]>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct ReplayRetention {
    pub(super) inventory_snapshot: Option<(u64, u64, Arc<[u8]>)>,
    pub(super) inventory_frame: Option<(Vec<u8>, std::time::SystemTime)>,
    pub(super) world_snapshot: Option<Arc<GatedSnapshot>>,
    pub(super) world_sequence: u64,
    pub(super) world_deltas: VecDeque<RawReplayDelta>,
    pub(super) appearance_sequence: Option<u64>,
    pub(super) appearance_deltas: VecDeque<RawReplayDelta>,
    exchange: Option<ReplayExchange>,
}

#[derive(Clone, Debug)]
struct ReplayExchange {
    remaining: usize,
    frames: Vec<(bool, Vec<u8>)>,
}

pub(super) fn retain_delta(
    history: &mut VecDeque<RawReplayDelta>,
    server_sequence: u64,
    delta: &StateDeltaView<'_>,
) {
    if history.len() == REPLAY_DELTA_LIMIT {
        history.pop_front();
    }
    history.push_back(RawReplayDelta {
        server_sequence,
        base_revision: delta.base_revision,
        new_revision: delta.new_revision,
        delta_type: delta.delta_type,
        payload: Arc::from(delta.payload),
    });
}

impl<S> Session<S> {
    /// Start retaining original post-admission frame bodies for qualification.
    /// The capture excludes ClientBootstrap and liveness acknowledgements.
    pub fn begin_replay_exchange(&mut self) {
        self.replay.exchange = Some(ReplayExchange {
            remaining: 16 * 1024 * 1024,
            frames: Vec::new(),
        });
    }

    /// Return frames in observed order. A true direction marks ClientCommand.
    pub fn finish_replay_exchange(&mut self) -> Option<Vec<(bool, Vec<u8>)>> {
        self.replay.exchange.take().map(|exchange| exchange.frames)
    }

    pub(super) fn record_replay_exchange(
        &mut self,
        command: bool,
        frame: &[u8],
    ) -> Result<(), SessionError> {
        if let Some(exchange) = &mut self.replay.exchange {
            exchange.remaining = exchange
                .remaining
                .checked_sub(frame.len())
                .ok_or(FoundationProtocolError::FrameTooLarge)?;
            exchange.frames.push((command, frame.to_vec()));
        }
        Ok(())
    }

    /// Original inventory snapshot as (server sequence, revision, payload).
    /// Inventory deltas do not change this capture.
    pub fn raw_inventory_snapshot(&self) -> Option<(u64, u64, &[u8])> {
        self.replay
            .inventory_snapshot
            .as_ref()
            .map(|(sequence, revision, payload)| (*sequence, *revision, payload.as_ref()))
    }

    /// Take the most recent inventory delta envelope received on this session.
    /// The timestamp records when the client finished reading the envelope.
    pub fn take_inventory_frame(&mut self) -> Option<(Vec<u8>, std::time::SystemTime)> {
        self.replay.inventory_frame.take()
    }

    /// Most recent applied world entity deltas, oldest first, since the latest world snapshot.
    /// The oldest entries are evicted at [`REPLAY_DELTA_LIMIT`].
    pub fn raw_world_entity_deltas(&self) -> &VecDeque<RawReplayDelta> {
        &self.replay.world_deltas
    }

    /// Most recent applied appearance deltas, oldest first, since the latest appearance snapshot.
    /// The oldest entries are evicted at [`REPLAY_DELTA_LIMIT`]. Read the snapshot through
    /// `gated_snapshot(STATE_DOMAIN_APPEARANCE)`.
    pub fn raw_appearance_deltas(&self) -> &VecDeque<RawReplayDelta> {
        &self.replay.appearance_deltas
    }
}

pub(super) const C16C_FILES: [&str; 3] =
    ["c16c-snapshot.bin", "c16c-deltas.bin", "c16c-expected.txt"];
pub(super) const C16D_FILES: [&str; 3] = [
    "c16d-entities.bin",
    "c16d-expected.txt",
    "c16d-capabilities.bin",
];
pub(super) const P19_FILES: [&str; 3] = [
    "p19-appearance-snapshot.bin",
    "p19-appearance-deltas.bin",
    "p19-expected.txt",
];

const ENTITY_CAPABILITIES: &[u32] = &[
    CAPABILITY_WORLD_SPATIAL_ENTITIES,
    CAPABILITY_ITEM_VIEW_MOVE_V1,
    world_spatial::CAPABILITY_PACED_MOVEMENT_V1,
    world_clock::CAPABILITY_WORLD_LIGHT_V1,
    party_skull::CAPABILITY_PARTY_SKULL_V1,
    entity_names::CAPABILITY_WORLD_SPATIAL_ENTITIES_V2,
    world_spatial_entities::CAPABILITY_NATIVE_CREATURE_ICONS_V1,
    world_spatial_entities::CAPABILITY_NATIVE_OBJECT_APPEARANCE_V1,
    actor_motion::CAPABILITY_ACTOR_MOTION_V1,
    inventory_capacity::CAPABILITY_INVENTORY_CAPACITY_V1,
    guild_emblem::CAPABILITY_GUILD_EMBLEM_V1,
];

struct ReplayContext<'a> {
    selected: Vec<u32>,
    refs: Vec<u32>,
    snapshots: Vec<&'a GatedSnapshot>,
}

impl<S: SessionStream> Session<S> {
    /// Serialize the three C16c capture files as (file name, bytes) pairs.
    /// Call after observing the summoned creature enter and while it is still visible.
    /// Returns `None` if the summon or a complete replay chain is unavailable.
    pub fn c16c_capture_files(&self, summon: EntityRef) -> Option<[(&'static str, Vec<u8>); 3]> {
        let entity = self.world_entities()?.get(&summon)?;
        let fields = world_spatial_entities::EntityFields::selected(self.selected_capabilities());
        if entity.kind != EntityKind::Creature
            || !self.raw_world_entity_deltas().iter().any(|delta| {
                decode_world_spatial_entities_delta_with_sidecar(&delta.payload, fields)
                    .is_ok_and(|(value, _, _)| value.enter.iter().any(|e| e.entity == summon))
            })
        {
            return None;
        }
        self.replay_files(C16C_FILES, summon, entity.kind as u8, false)
    }

    /// Serialize the three C16d capture files as (file name, bytes) pairs.
    /// Call after admission. `c16d-entities.bin` contains the retained snapshot and
    /// `c16d-expected.txt` its own actor's decimal appearance reference and newline.
    /// `c16d-capabilities.bin` contains OTR1 snapshot metadata, including negotiated
    /// entity capabilities and any companion snapshots needed to admit it.
    /// Returns `None` if the world snapshot or matching replay context is unavailable.
    pub fn c16d_capture_files(&self) -> Option<[(&'static str, Vec<u8>); 3]> {
        let world = self.replay.world_snapshot.as_deref()?;
        let context = self.replay_context(world, false)?;
        let (snapshot, _) =
            world_spatial_entities::decode_world_spatial_entities_snapshot_with_fields(
                &world.payload,
                world_spatial_entities::EntityFields::selected(&context.selected),
            )
            .ok()?;
        let actor = snapshot
            .entities
            .iter()
            .find(|entity| entity.entity.identity == snapshot.own_identity)?;
        let (EntityDetail::Actor { appearance_ref, .. }
        | EntityDetail::ActorWithIcons { appearance_ref, .. }) = actor.detail
        else {
            return None;
        };

        Some([
            (C16D_FILES[0], world.payload.clone()),
            (C16D_FILES[1], format!("{appearance_ref}\n").into_bytes()),
            (
                C16D_FILES[2],
                context.transcript(self.replay.world_sequence, world.domain_id)?,
            ),
        ])
    }

    /// Serialize the three P19 capture files as (file name, bytes) pairs.
    /// Call while the creature's forge marker is visible. The transcript includes
    /// the spatial context needed to project the appearance binding.
    /// Returns `None` if the marker is unavailable, the snapshots start at
    /// different server sequences, or a delta needed for replay was evicted.
    pub fn p19_capture_files(&self, creature: EntityRef) -> Option<[(&'static str, Vec<u8>); 3]> {
        let stacks = self
            .visible_appearances()
            .into_iter()
            .find(|entry| entry.entity.entity == creature)?
            .forge_stacks?;
        self.replay_files(P19_FILES, creature, stacks, true)
    }

    fn replay_files(
        &self,
        names: [&'static str; 3],
        entity: EntityRef,
        expected: u8,
        forge: bool,
    ) -> Option<[(&'static str, Vec<u8>); 3]> {
        let world = self.replay.world_snapshot.as_deref()?;
        let context = self.replay_context(world, forge)?;
        let mut deltas = Vec::new();
        append_chain(&mut deltas, world, self.raw_world_entity_deltas())?;
        let mut primary = world;
        if let Some(appearance) = context
            .snapshots
            .iter()
            .copied()
            .find(|snapshot| snapshot.domain_id == appearance::STATE_DOMAIN_APPEARANCE)
        {
            append_chain(&mut deltas, appearance, self.raw_appearance_deltas())?;
            if forge {
                primary = appearance;
            }
        }
        deltas.sort_unstable_by_key(|(_, delta)| delta.server_sequence);

        let mut transcript = context.transcript(self.replay.world_sequence, primary.domain_id)?;
        for (domain, delta) in deltas {
            let frame = oteryn_protocol_oteryn::encode_state_delta(
                1,
                delta.server_sequence,
                domain,
                delta.base_revision,
                delta.new_revision,
                delta.delta_type,
                &delta.payload,
            )
            .ok()?;
            append_bytes(&mut transcript, &frame)?;
        }
        let mut line = String::new();
        use std::fmt::Write as _;
        for byte in entity.identity {
            write!(line, "{byte:02x}").ok()?;
        }
        writeln!(line, " {} {expected}", entity.generation).ok()?;
        Some([
            (names[0], primary.payload.clone()),
            (names[1], transcript),
            (names[2], line.into_bytes()),
        ])
    }

    fn replay_context<'a>(
        &'a self,
        world: &'a GatedSnapshot,
        forge: bool,
    ) -> Option<ReplayContext<'a>> {
        let mut snapshots = vec![world];
        let mut selected = self
            .selected_capabilities()
            .iter()
            .copied()
            .filter(|id| ENTITY_CAPABILITIES.contains(id))
            .collect::<Vec<_>>();
        let mut refs = Vec::new();
        if forge || selected.contains(&actor_motion::CAPABILITY_ACTOR_MOTION_V1) {
            let appearance = self.gated_snapshot(appearance::STATE_DOMAIN_APPEARANCE)?;
            // Cross-domain validation needs a common starting state.
            if self.replay.appearance_sequence != Some(self.replay.world_sequence) {
                return None;
            }
            selected.push(appearance::CAPABILITY_APPEARANCE_V1);
            snapshots.push(appearance);
            refs = appearance_state::item_references(self.appearance.as_ref()?).unwrap_or_default();
            if forge {
                selected.push(appearance::CAPABILITY_FORGE_CREATURE_V1);
            }
        }
        if selected.contains(&world_clock::CAPABILITY_WORLD_LIGHT_V1) {
            snapshots.push(self.gated_snapshot(world_clock::STATE_DOMAIN_WORLD_CLOCK)?);
        }
        selected.sort_unstable();
        Some(ReplayContext {
            selected,
            refs,
            snapshots,
        })
    }
}

impl ReplayContext<'_> {
    fn transcript(&self, sequence: u64, primary_domain: u32) -> Option<Vec<u8>> {
        let mut transcript = b"OTR1".to_vec();
        transcript.extend(sequence.to_le_bytes());
        for list in [&self.selected, &self.refs] {
            transcript.extend(u32::try_from(list.len()).ok()?.to_le_bytes());
            for value in list {
                transcript.extend(value.to_le_bytes());
            }
        }
        transcript.extend(u32::try_from(self.snapshots.len()).ok()?.to_le_bytes());
        for snapshot in &self.snapshots {
            transcript.extend(snapshot.domain_id.to_le_bytes());
            transcript.extend(snapshot.revision.to_le_bytes());
            transcript.extend(snapshot.snapshot_type.to_le_bytes());
            append_bytes(
                &mut transcript,
                if snapshot.domain_id == primary_domain {
                    &[]
                } else {
                    &snapshot.payload
                },
            )?;
        }
        Some(transcript)
    }
}

fn append_chain<'a>(
    output: &mut Vec<(u32, &'a RawReplayDelta)>,
    snapshot: &GatedSnapshot,
    deltas: &'a VecDeque<RawReplayDelta>,
) -> Option<()> {
    if deltas
        .front()
        .is_some_and(|first| first.base_revision != snapshot.revision)
    {
        return None;
    }
    output.extend(deltas.iter().map(|delta| (snapshot.domain_id, delta)));
    Some(())
}

fn append_bytes(output: &mut Vec<u8>, bytes: &[u8]) -> Option<()> {
    output.extend(u32::try_from(bytes.len()).ok()?.to_le_bytes());
    output.extend(bytes);
    Some(())
}

/// Native Session over the in-memory wire used for qualification replay.
pub type ReplaySession = Session<tokio::io::DuplexStream>;

/// Admit and drive the native Session using exact live bytes. Each read boundary
/// records how many server bytes were returned and how many client bytes had
/// already been written (excluding ClientBootstrap).
pub async fn replay_production_path<R>(
    server_wire: &[u8],
    expected_commands: &[u8],
    read_boundaries: &[(usize, usize)],
    admission: Admission<'_>,
    drive_ui: impl AsyncFnOnce(
        &mut ReplaySession,
    ) -> Result<R, Box<dyn std::error::Error + Send + Sync>>,
) -> Result<R, Box<dyn std::error::Error + Send + Sync>> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    if server_wire.is_empty()
        || expected_commands.is_empty()
        || read_boundaries.last() != Some(&(server_wire.len(), expected_commands.len()))
    {
        return Err("production replay requires complete live wire transcripts".into());
    }
    let (client, mut peer) = tokio::io::duplex(256 * 1024);
    let serve = async {
        read_frame(&mut peer).await?; // The replay's local ClientBootstrap.
        let (mut sent, mut received) = (0, 0);
        for &(server_end, client_end) in read_boundaries {
            let expected = expected_commands
                .get(received..client_end)
                .ok_or("invalid captured client boundary")?;
            if !expected.is_empty() {
                let mut bytes = vec![0; expected.len()];
                peer.read_exact(&mut bytes).await?;
                if bytes != expected {
                    return Err("production replay client bytes differ from capture".into());
                }
            }
            peer.write_all(
                server_wire
                    .get(sent..server_end)
                    .ok_or("invalid captured server boundary")?,
            )
            .await?;
            sent = server_end;
            received = client_end;
        }
        peer.shutdown().await?;
        let mut byte = [0];
        if peer.read(&mut byte).await? != 0 {
            return Err("production replay emitted trailing client bytes".into());
        }
        Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
    };
    let drive = async {
        let mut session = Session::admit(client, admission).await?;
        drive_ui(&mut session).await
    };
    let (_, rendered) = tokio::try_join!(serve, drive)?;
    Ok(rendered)
}
