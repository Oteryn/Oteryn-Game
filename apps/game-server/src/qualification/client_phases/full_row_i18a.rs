//! I18a: browse field, open a tile's browse container with walk-to.
//! Drops two distinct backpack stacks, verifies the debit after relog, and walks away.
//! A different-floor request must be refused without changing game state.
//! One request for the actual tile must walk the actor back into reach and open the
//! browse view. The ordered stacks are picked up and the original backpack is verified
//! again after relog.
use super::*;
use oteryn_dev_client::{
    CharacterInventory, SessionEvent,
    native_session::{Admission, Session},
};
use oteryn_protocol_oteryn::item_view::ItemEntry;
use oteryn_protocol_oteryn::world_spatial_entities::{
    EntityDetail, EntityFields, EntityKind, WorldSpatialEntity,
    decode_world_spatial_entities_delta_with_sidecar,
};
use oteryn_protocol_oteryn::{FrameLength, MessageType, decode_state_delta, decode_wire_envelope};
use std::{
    io,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

type BrowseSession = Session<ObservedStream>;
type BrowseTls = Arc<Mutex<tokio_rustls::client::TlsStream<TcpStream>>>;

type Capacity = oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity;

#[derive(Default)]
struct SpatialFrames {
    armed: bool,
    capacity: Option<Capacity>,
    capacity_frames: Vec<(u64, Capacity)>,
    command_results: Vec<Vec<u8>>,
    capacity_audit: Option<harness_support::CapacityAssertions>,
    committed_weight: u64,
    logout_wire: Option<Vec<u8>>,
    replay_frames: Option<Vec<Vec<u8>>>,
    replay_sent: Vec<u8>,
    capture_commands: bool,
    fields: Option<EntityFields>,
    positions: std::collections::BTreeMap<u64, ActorPosition>,
}

impl SpatialFrames {
    fn observe(&mut self, bytes: &[u8]) {
        if let Some(frames) = &mut self.replay_frames {
            frames.push(bytes.to_vec());
        }
        let Some(fields) = self.fields else { return };
        let Ok(frame) = decode_wire_envelope(bytes) else {
            return;
        };
        if frame.message_type() == MessageType::CommandResult {
            self.command_results.push(bytes.to_vec());
        }
        if frame.message_type() != MessageType::StateDelta {
            return;
        }
        let Ok(delta) = decode_state_delta(frame.payload()) else {
            return;
        };
        if delta.domain_id
            != oteryn_protocol_oteryn::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY
        {
            return;
        }
        if let Ok((delta, _, Some(sidecar))) =
            decode_world_spatial_entities_delta_with_sidecar(delta.payload, fields)
        {
            if let oteryn_protocol_oteryn::world_spatial_entities::DeltaSidecar::InventoryCapacity(
                capacity,
            ) = sidecar
            {
                self.capacity = Some(capacity);
                self.capacity_frames.push((frame.server_sequence(), capacity));
            }
            if self.armed {
                self.positions
                    .insert(frame.server_sequence(), delta.actor_position);
            }
        }
    }
}

/// Read-only observation of the same TLS bytes that the session validates and applies.
struct ObservedStream {
    stream: BrowseTls,
    pending: Vec<u8>,
    observed: Arc<Mutex<SpatialFrames>>,
}

impl AsyncRead for ObservedStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let start = buf.filled().len();
        {
            let mut stream = self
                .stream
                .lock()
                .map_err(|_| io::Error::other("browse TLS lock poisoned"))?;
            std::task::ready!(Pin::new(&mut *stream).poll_read(cx, buf))?;
        }
        let bytes = &buf.filled()[start..];
        {
            let mut observed = self
                .observed
                .lock()
                .map_err(|_| io::Error::other("browse observer lock poisoned"))?;
            if let Some(wire) = &mut observed.logout_wire {
                if wire.is_empty() {
                    wire.extend_from_slice(&self.pending);
                }
                wire.extend_from_slice(bytes);
            }
        }
        self.pending.extend_from_slice(bytes);
        while self.pending.len() >= 4 {
            let length = FrameLength::from_prefix(&self.pending[..4])
                .map_err(io::Error::other)?
                .get() as usize
                + 4;
            if self.pending.len() < length {
                break;
            }
            self.observed
                .lock()
                .map_err(|_| io::Error::other("browse observer lock poisoned"))?
                .observe(&self.pending[4..length]);
            self.pending.drain(..length);
        }
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for ObservedStream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let mut stream = self
            .stream
            .lock()
            .map_err(|_| io::Error::other("browse TLS lock poisoned"))?;
        let written = std::task::ready!(Pin::new(&mut *stream).poll_write(cx, buf))?;
        let mut observed = self
            .observed
            .lock()
            .map_err(|_| io::Error::other("browse observer lock poisoned"))?;
        if observed.capture_commands {
            observed.replay_sent.extend_from_slice(&buf[..written]);
        }
        Poll::Ready(Ok(written))
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let mut stream = self
            .stream
            .lock()
            .map_err(|_| io::Error::other("browse TLS lock poisoned"))?;
        Pin::new(&mut *stream).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let mut stream = self
            .stream
            .lock()
            .map_err(|_| io::Error::other("browse TLS lock poisoned"))?;
        Pin::new(&mut *stream).poll_shutdown(cx)
    }
}

async fn connect_browse(
    clients: &SeamClients<'_>,
    capture_replay: bool,
) -> TestResult<(BrowseSession, Arc<Mutex<SpatialFrames>>)> {
    let index = 1;

    let account = &clients.accounts[index];
    let character = &clients.characters[index];
    let generation = platform_generation(clients.descriptor, account).await?;
    let (nonce, attempt) = fresh_grant_material(0xf1)?;
    let token = sign_grant(
        &Grant {
            signing: clients.signing,
            key_id: clients.key_id,
            account_id: account,
            character_id: *character,
            world_id: clients.world,
            channel_id: clients.channel,
            security_generation: generation,
            scope_generation: clients.scope_generation,
            nonce,
            attempt,
        },
        now_seconds()?,
    );
    let deadline = Duration::from_secs(20);
    let tcp = tokio::time::timeout(deadline, TcpStream::connect(clients.address)).await??;
    let stream = tokio::time::timeout(
        deadline,
        connector(clients.certificate, &EXACT)?.connect(ServerName::try_from("localhost")?, tcp),
    )
    .await??;
    let stream = Arc::new(Mutex::new(stream));
    let observed = Arc::new(Mutex::new(SpatialFrames { replay_frames: capture_replay.then(Vec::new), ..Default::default() }));
    let mut session = Session::admit(
        ObservedStream {
            stream: Arc::clone(&stream),
            pending: Vec::new(),
            observed: Arc::clone(&observed),
        },
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: crate::foundation::CharacterId::decode(character)?,
            admission_material: token.as_bytes(),
            client_build_id: "oteryn-dev-client/world-qualification",
            supported_capabilities: oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES,
            deadline,
        },
    )
    .await?;
    observed
        .lock()
        .map_err(|_| "browse observer lock poisoned")?
        .fields = Some(EntityFields::selected(session.selected_capabilities()));
    observed.lock().map_err(|_| "browse observer lock poisoned")?.capture_commands = capture_replay;
    let initial_sequence = session.last_server_sequence() + 1;
    let (limit, carried) = committed_capacity(clients).await?;
    let expected = harness_support::capacity_from_weights(limit, carried)?;
    {
        let mut state = observed.lock().map_err(|_| "browse observer lock poisoned")?;
        state.capacity_audit = Some(harness_support::capacity_baseline(
            session.selected_capabilities(), expected, carried, initial_sequence,
        )?);
        state.committed_weight = carried;
    }
    wait_capacity_baseline(&mut session, &observed).await?;
    check_capacity_frames(&observed, &mut None)?;
    verdict::Harness::global().progress("admission");
    Ok((session, observed))
}

async fn committed_capacity(clients: &SeamClients<'_>) -> TestResult<(u64, u64)> {
    use oteryn_gameplay_content::content::{ReferenceItemField::Known, native_gameplay::ItemProfilesDocument};
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let profile = native_input()?.item_profiles.as_ref().ok_or("missing pinned item weights")?;
    let profiles: ItemProfilesDocument = serde_json::from_slice(&profile.bytes)?;
    let (level, vocation): (i64, String) = sqlx::query_as(
        "SELECT p.level, coalesce(b.vocation,'none')
         FROM game_character_progression_state p LEFT JOIN game_character_build_state b USING(character_id)
         WHERE p.character_id=encode($1,'hex')::uuid",
    ).bind(clients.characters[1].as_slice()).fetch_one(&mut database).await?;
    let level = u64::try_from(level)?;
    // Global Newhaven's rookie curve is 600 oz at level 2, +20 oz/level.
    // The vocation rows use the pinned Formulae coefficients plus the 200 oz
    // Newhaven offset documented in D1199.
    let limit = if vocation == "none" {
        56_000 + 2_000 * level
    } else {
        let formulae: serde_json::Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tools/content-schema/spell-authoring/samples/vocation-vitals-candidate-2026-09-28.json"
        )))?;
        let profile = &formulae["vocations"][&vocation];
        let rookie = profile["rookie_until_level"].as_u64().ok_or("missing Global rookie limit")?;
        let curve = &profile["capacity"][if level < rookie { "rookie_total" } else { "total" }];
        let factor = curve["level_factor"].as_i64().ok_or("missing Global capacity factor")?;
        let offset = curve["offset"].as_i64().ok_or("missing Global capacity offset")?;
        u64::try_from((i64::try_from(level)? * factor + offset + 200) * 100)?
    };
    let items: Vec<(String, String, String)> = sqlx::query_as(
        "WITH RECURSIVE carried(id) AS (
            (SELECT item_instance_id FROM game_item_container_slots WHERE character_id=encode($1,'hex')::uuid
             UNION SELECT item_instance_id FROM game_character_equipment_slots WHERE character_id=encode($1,'hex')::uuid
             UNION SELECT n.item_instance_id FROM game_item_character_inbox_locations p
                JOIN game_item_instances pouch ON pouch.item_instance_id=p.item_instance_id
                JOIN game_item_nested_entries n ON n.parent_item_instance_id=p.item_instance_id
                WHERE p.character_id=encode($1,'hex')::uuid AND pouch.definition_production_key='oteryn:item.tibia.i23721')
            UNION SELECT e.item_instance_id FROM carried c JOIN (
                SELECT item_instance_id,parent_item_instance_id FROM game_item_container_entries
                UNION SELECT item_instance_id,parent_item_instance_id FROM game_item_nested_entries
            ) e ON e.parent_item_instance_id=c.id
         )
         SELECT definition_production_key,definition_revision_ref,quantity::text
         FROM carried JOIN game_item_instances i ON i.item_instance_id=carried.id",
    ).bind(clients.characters[1].as_slice()).fetch_all(&mut database).await?;
    let mut carried = 0_u64;
    for (key, revision, count) in items {
        let record = profiles.records.iter().find(|record|
            record.production_definition.production_key == key
                && record.production_definition.revision_ref == revision
        ).ok_or_else(|| format!("missing pinned item weight: {key}/{revision}"))?;
        let Known(physical) = &record.semantics.physical else {
            return Err(format!("unknown item physical data: {key}").into());
        };
        let Known(weight) = physical.weight else {
            return Err(format!("unknown item weight: {key}").into());
        };
        carried = carried.checked_add(u64::from(weight) * count.parse::<u64>()?)
            .ok_or("carried weight overflow")?;
    }
    Ok((limit, carried))
}

fn check_capacity_frames(
    observed: &Mutex<SpatialFrames>,
    change: &mut Option<harness_support::CapacityChange>,
) -> TestResult<Option<u64>> {
    let mut state = observed.lock().map_err(|_| "browse observer lock poisoned")?;
    let frames = std::mem::take(&mut state.capacity_frames);
    let audit = state.capacity_audit.as_mut().ok_or("missing capacity audit")?;
    let mut attributed = None;
    for (sequence, value) in frames {
        let was_pending = change.is_some();
        audit.observe_capacity(value, sequence, change)?;
        if was_pending && change.is_none() {
            attributed = Some(sequence);
        }
    }
    Ok(attributed)
}

async fn check_move_capacity(
    clients: &SeamClients<'_>,
    client: &mut BrowseSession,
    observed: &Mutex<SpatialFrames>,
    command: u64,
    pickup: bool,
) -> TestResult<()> {
    let (_, carried) = committed_capacity(clients).await?;
    let mut change = {
        let state = observed.lock().map_err(|_| "browse observer lock poisoned")?;
        let weight_delta = i64::try_from(carried)? - i64::try_from(state.committed_weight)?;
        if weight_delta == 0 || (weight_delta > 0) != pickup {
            return Err(format!("command {command} committed unexpected weight delta {weight_delta}").into());
        }
        let frame = state.command_results.iter().find(|bytes| {
            decode_wire_envelope(bytes).ok().and_then(|frame| {
                oteryn_protocol_oteryn::decode_command_result(frame.payload()).ok()
            }).is_some_and(|result| result.command_id == command)
        }).ok_or("missing live item move command result")?;
        Some(harness_support::CapacityChange::from_command(frame, command, weight_delta)?)
    };
    let sequence = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            if let Some(sequence) = check_capacity_frames(observed, &mut change)? {
                return Ok::<_, Box<dyn std::error::Error>>(sequence);
            }
            client.service_liveness(Duration::from_millis(100)).await?;
        }
    }).await.map_err(|_| format!("command {command} missing committed capacity update"))??;
    harness_support::wire_witness(
        "CAPACITY_COMMAND_SEND",
        client.join_snapshot().game_session_id.as_bytes(),
        command,
        sequence,
    ).await?;
    observed.lock().map_err(|_| "browse observer lock poisoned")?.committed_weight = carried;
    Ok(())
}

async fn wait_capacity_baseline(
    client: &mut BrowseSession,
    observed: &Mutex<SpatialFrames>,
) -> TestResult {
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            if observed
                .lock()
                .map_err(|_| "browse observer lock poisoned")?
                .capacity
                .is_some()
            {
                return Ok(());
            }
            client.service_liveness(Duration::from_millis(100)).await?;
        }
    })
    .await
    .map_err(|_| "step=admission observed=missing-inventory-capacity-baseline")?
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(240), verdict::observe(journey(clients)))
            .await;
    let (status, detail) = match result {
        Ok(Ok(detail)) => ("PASS", token(&detail)),
        Ok(Err(error)) => ("FAIL", token(&error.to_string())),
        Err(_) => ("FAIL", "step=journey;observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=I18a.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn token(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join("-")
}

fn inventory(client: &BrowseSession) -> TestResult<&CharacterInventory> {
    client
        .inventory()
        .ok_or_else(|| "inventory snapshot absent".into())
}

fn item_properties(item: &ItemEntry) -> ItemEntry {
    ItemEntry {
        handle: std::num::NonZeroU64::MIN,
        ..*item
    }
}

fn persisted_inventory(inventory: &CharacterInventory) -> CharacterInventory {
    let mut inventory = inventory.clone();
    inventory.main_backpack = inventory.main_backpack.as_ref().map(item_properties);
    inventory
        .entries
        .iter_mut()
        .for_each(|item| *item = item_properties(item));
    inventory
        .equipment
        .iter_mut()
        .for_each(|equipped| equipped.item = item_properties(&equipped.item));
    inventory
}

fn require_after_result(sequence: u64, result: u64) -> TestResult {
    if sequence <= result {
        return Err(
            format!("step=item-effect sequence={sequence} must-follow-result={result}").into(),
        );
    }
    Ok(())
}

fn verify_inventory_effect(
    delta: &oteryn_dev_client::AppliedDelta<oteryn_dev_client::CharacterInventory>,
    result: u64,
    expected: &CharacterInventory,
) -> TestResult {
    require_after_result(delta.server_sequence, result)?;
    if &delta.value != expected {
        return Err(format!(
            "inventory-delta sequence={} expected={expected:?} observed={:?}",
            delta.server_sequence, delta.value
        )
        .into());
    }
    Ok(())
}

async fn wait_inventory(
    client: &mut BrowseSession,
    result: u64,
    expected: &CharacterInventory,
) -> TestResult {
    unopened_view_barrier(client).await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let mut checked = false;
        for event in client.take_events() {
            match event {
                SessionEvent::Inventory(delta) => {
                    if checked {
                        return Err("step=drop observed=duplicate-inventory-delta".into());
                    }
                    verify_inventory_effect(&delta, result, expected)?;
                    checked = true;
                }
                SessionEvent::ContainerViews(_) | SessionEvent::GatedSnapshotReplaced(_) => {
                    return Err("step=drop observed=unexpected-view-update".into());
                }
                _ => {}
            }
        }
        if checked {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("inventory-missing-delta expected={expected:?}").into());
        }
        client.service_liveness(Duration::from_millis(20)).await?;
    }
}

async fn logout(
    clients: &SeamClients<'_>,
    client: &mut BrowseSession,
    observed: &Mutex<SpatialFrames>,
    phase: &str,
) -> TestResult {
    let before = inventory(client)?.clone();
    observed
        .lock()
        .map_err(|_| "browse observer lock poisoned")?
        .logout_wire = Some(Vec::new());
    check_capacity_frames(observed, &mut None)?;
    let outcome = harness_support::asserted_logout(client, clients.url)
        .await
        .map_err(|error| format!("step=logout phase={phase} {error}"))?;
    let command_id = outcome.command_id;
    let wire = observed
        .lock()
        .map_err(|_| "browse observer lock poisoned")?
        .logout_wire
        .take()
        .ok_or("logout wire capture missing")?;
    let mut tail = wire.as_slice();
    let mut capacity_audit = observed.lock().map_err(|_| "browse observer lock poisoned")?
        .capacity_audit.take().ok_or("missing logout capacity audit")?;
    harness_support::drain_through_logout(&mut tail, command_id, &[], &mut capacity_audit, None)
        .await
        .map_err(|error| format!("step=logout phase={phase} {error}"))?;
    if !tail.is_empty() {
        return Err(format!("step=logout phase={phase} observed=frames-after-accepted").into());
    }
    if !client.take_duplicate_outcomes().is_empty()
        || client.take_events().iter().any(|event| match event {
            SessionEvent::Inventory(delta) => delta.value != before,
            SessionEvent::GatedSnapshotReplaced(_) => true,
            _ => false,
        })
        || inventory(client)? != &before
    {
        return Err(
            format!("step=logout phase={phase} observed=unexpected-pre-close-effect").into(),
        );
    }

    Ok(())
}



async fn open_world(clients: &SeamClients<'_>) -> TestResult<&'static BundleWorld> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )
}

use oteryn_dev_client::client_runtime::inventory::MoveRequest;
use oteryn_dev_client::{ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome};
use oteryn_protocol_oteryn::browse_field as browse;
use oteryn_protocol_oteryn::container_tree as tree;
use oteryn_protocol_oteryn::item_view::WorldTilePosition;

async fn browse_command(
    client: &mut BrowseSession,
    intent: browse::BrowseFieldIntent,
) -> TestResult<(tree::ContainerViewOutcome, u64)> {
    let payload = browse::encode_browse_field_intent(&intent)
        .map_err(|error| format!("step=browse-encode observed={error:?}"))?;
    let command = client.next_command_id();
    let reply = client
        .gated_command(
            browse::CAPABILITY_BROWSE_FIELD_V1,
            browse::COMMAND_TYPE_BROWSE_FIELD_INTENT,
            &payload,
        )
        .await?;
    if reply.status != oteryn_protocol_oteryn::CommandStatus::Accepted {
        evidence(&format!("BrowseRefusal command_id={command} server_sequence={} status={:?}", reply.server_sequence, reply.status));
        require_accepted(reply.status)?;
    }
    let outcome = tree::decode_container_view_result(&reply.payload)
        .map_err(|error| format!("step=browse-reply observed={error:?}"))?;
    if outcome != tree::ContainerViewOutcome::Opened {
        evidence(&format!("BrowseOutcome command_id={command} server_sequence={} outcome={outcome:?}", reply.server_sequence));
    }
    Ok((outcome, reply.server_sequence))
}

fn require_accepted(status: oteryn_protocol_oteryn::CommandStatus) -> TestResult {
    if status != oteryn_protocol_oteryn::CommandStatus::Accepted {
        return Err(format!("step=browse observed=command-status-{status:?}").into());
    }
    Ok(())
}

fn verify_walk(
    mut current: TilePos,
    target: TilePos,
    landings: &[(u64, TilePos)],
    opened_sequence: u64,
    enterable: impl Fn(TilePos) -> bool,
) -> TestResult<TilePos> {
    let mut previous_sequence = 0;
    let mut visited = std::collections::BTreeSet::from([(current.x, current.y, current.floor)]);
    for &(sequence, next) in landings {
        if sequence <= previous_sequence
            || sequence >= opened_sequence
            || current
                .x
                .abs_diff(target.x)
                .max(current.y.abs_diff(target.y))
                <= 1
            || !visited.insert((next.x, next.y, next.floor))
            || current.x.abs_diff(next.x).max(current.y.abs_diff(next.y)) != 1
            || next.floor != target.floor
            || !enterable(next)
        {
            return Err(format!("step=browse-walk-to invalid-step={current:?}->{next:?} sequence={sequence} opened={opened_sequence}").into());
        }
        current = next;
        previous_sequence = sequence;
    }
    if landings.is_empty()
        || current
            .x
            .abs_diff(target.x)
            .max(current.y.abs_diff(target.y))
            > 1
    {
        return Err("step=browse-walk-to observed=no-walk-into-reach-before-opened".into());
    }
    Ok(current)
}

fn require_walk_delay(elapsed: Duration) -> TestResult {
    if elapsed < Duration::from_millis(400) {
        return Err(format!("step=browse-open observed=early-open delay={elapsed:?}").into());
    }
    Ok(())
}

#[test]
fn browse_audit_rejects_early_open() -> TestResult {
    assert!(require_walk_delay(Duration::from_millis(399)).is_err());
    require_walk_delay(Duration::from_millis(400))
}

fn ordinary_landing(floor_change: bool, teleport: bool) -> bool {
    !floor_change && !teleport
}

fn sidecar_sequence(event: &SessionEvent) -> Option<u64> {
    match event {
        SessionEvent::PartyIcons(delta) => Some(delta.server_sequence),
        SessionEvent::GuildEmblems(delta) => Some(delta.server_sequence),
        SessionEvent::InventoryCapacity(delta) => Some(delta.server_sequence),
        _ => None,
    }
}

fn check_sidecar_position(
    positions: &mut std::collections::BTreeMap<u64, ActorPosition>,
    sequence: u64,
    expected: TilePos,
) -> TestResult {
    let position = tile(
        positions
            .remove(&sequence)
            .ok_or("step=browse missing-wire-sidecar-position")?,
    )?;
    if position != expected {
        return Err(format!(
            "step=browse observed=sidecar-moved-actor sequence={sequence} position={position:?}"
        )
        .into());
    }
    Ok(())
}

fn arm_spatial_observer(observed: &Mutex<SpatialFrames>, client: &BrowseSession) -> TestResult {
    let mut frames = observed
        .lock()
        .map_err(|_| "browse observer lock poisoned")?;
    if frames.armed || !frames.positions.is_empty() {
        return Err("step=browse observed=observer-already-armed".into());
    }
    frames.fields = Some(EntityFields::selected(client.selected_capabilities()));
    frames.armed = true;
    Ok(())
}

fn take_spatial_positions(
    observed: &Mutex<SpatialFrames>,
) -> TestResult<std::collections::BTreeMap<u64, ActorPosition>> {
    let mut frames = observed
        .lock()
        .map_err(|_| "browse observer lock poisoned")?;
    frames.armed = false;
    Ok(std::mem::take(&mut frames.positions))
}

fn invalid_open_event(event: &SessionEvent) -> bool {
    matches!(
        event,
        SessionEvent::GatedSnapshotReplaced(_)
            | SessionEvent::ContainerViews(_)
            | SessionEvent::Inventory(_)
            | SessionEvent::PartyIcons(_)
            | SessionEvent::GuildEmblems(_)
            | SessionEvent::InventoryCapacity(_)
    )
}

async fn browse_open(
    client: &mut BrowseSession,
    observed: &Mutex<SpatialFrames>,
    world: &BundleWorld,
    at: WorldTilePosition,
    target: TilePos,
    expect_walk: bool,
) -> TestResult<tree::ContainerView> {
    client.take_events();
    let start = tile(client.world_spatial().actor_position)?;
    let mut original_map = client.world_map_snapshot().ok_or("missing Browse map baseline")?;
    arm_spatial_observer(observed, client)?;
    let capacity_before = observed.lock().map_err(|_| "browse observer lock poisoned")?.capacity;
    let command = client.next_command_id();
    let (outcome, reply_sequence) =
        browse_command(client, browse::BrowseFieldIntent::Open { position: at }).await?;
    if outcome != tree::ContainerViewOutcome::Opened {
        return Err(format!("step=browse-open observed={outcome:?};needed=Opened").into());
    }
    let mut positions = take_spatial_positions(observed)?;
    let mut landings = Vec::new();
    for event in client.take_events() {
        match event {
            SessionEvent::WorldSpatial(update) => {
                landings.push((update.server_sequence, tile(update.value.actor_position)?));
            }
            SessionEvent::WorldSpatialEntities(update) => {
                let position = tile(update.value.actor_position)?;
                if position != landings.last().map_or(start, |&(_, at)| at) {
                    landings.push((update.server_sequence, position));
                }
            }
            event if sidecar_sequence(&event).is_some() => {
                let sequence =
                    sidecar_sequence(&event).ok_or("step=browse missing-sidecar-sequence")?;
                check_sidecar_position(
                    &mut positions,
                    sequence,
                    landings.last().map_or(start, |&(_, at)| at),
                )?;
                if let SessionEvent::InventoryCapacity(delta) = event
                    && Some(delta.value) != capacity_before
                {
                    return Err(format!(
                        "step=browse-open observed=capacity-change-before-reply before={capacity_before:?} after={:?}",
                        delta.value
                    ).into());
                }
            }
            SessionEvent::WorldMap(update) if expect_walk => {
                let landing = landings.last().map_or(start, |&(_, at)| at);
                verify_browse_walk_map(&mut original_map, &update.value, landing, |at| {
                    world.base().tile(at.x, at.y, at.floor).is_some_and(|tile| tile.ground().is_some())
                })?;
            }
            event if invalid_open_event(&event) || browse_map_changed(&event, &original_map) => {
                return Err("step=browse-open observed=replacement-or-premature-view".into());
            }
            _ => {}
        }
    }
    if !positions.is_empty() {
        return Err("step=browse observed=unpaired-wire-sidecar".into());
    }
    let expected = if expect_walk {
        let session = client.join_snapshot().game_session_id;
        let landed = harness_support::wire_witness("BROWSE_LANDING", session.as_bytes(), command, 0).await?;
        let sent = harness_support::wire_witness("BROWSE_SEND", session.as_bytes(), command, reply_sequence).await?;
        let elapsed = u64::try_from(sent.checked_sub(landed).ok_or("Browse witness time overflow")?)?;
        require_walk_delay(Duration::from_micros(elapsed))?;
        let plan = route(world, start, |cell| {
            cell.floor == target.floor && cell.x.abs_diff(target.x).max(cell.y.abs_diff(target.y)) <= 1
        }).ok_or("step=browse-walk-to missing planned route")?;
        let mut planned_cell = start;
        let mut planned = Vec::new();
        for direction in plan {
            planned_cell = destination(world, planned_cell, direction)
                .ok_or("step=browse-walk-to missing planned landing")?;
            planned.push(planned_cell);
        }
        if !landings.iter().map(|(_, cell)| *cell).eq(planned.iter().copied()) {
            return Err(format!("step=browse-walk-to route mismatch planned={planned:?} actual={landings:?}").into());
        }
        verify_walk(start, target, &landings, reply_sequence, |pos| {
            world.enterable(pos)
                && ordinary_landing(
                    world.floors().contains(pos),
                    world.floors().teleport(pos).is_some()
                        || world.facts().quest_portal_destination(pos, 0).is_some(),
                )
                && world
                    .base()
                    .tile(pos.x, pos.y, pos.floor)
                    .is_some_and(|tile| tile.walkable())
        })?
    } else if landings.is_empty()
        && start.floor == target.floor
        && start.x.abs_diff(target.x).max(start.y.abs_diff(target.y)) <= 1
    {
        start
    } else {
        return Err("step=browse-open observed=movement-on-adjacent-open".into());
    };
    if expect_walk && tile(original_map.header.origin)? != expected {
        return Err("step=browse-open missing walk-to map publication".into());
    }
    let map = client.world_map_snapshot().ok_or("missing Browse map baseline")?;
    arm_spatial_observer(observed, client)?;
    let delta = client
        .read_gated_delta(
            tree::STATE_DOMAIN_CONTAINER_VIEWS,
            tree::DELTA_TYPE_CONTAINER_VIEWS_V1,
        )
        .await?;
    unopened_view_barrier(client).await?;
    let position = tile(client.world_spatial().actor_position)?;
    verify_browse_tail_events(
        client.take_events(),
        take_spatial_positions(observed)?,
        expected,
        &map,
        capacity_before,
    )?;
    if delta.server_sequence <= reply_sequence || position != expected {
        return Err("step=browse-open observed=invalid-view-delta-order-or-position".into());
    }
    let views = selected_container_views(client.selected_capabilities(), &delta.payload)
        .map_err(|error| format!("step=browse-open observed=invalid-view-{error:?}"))?;
    exact_field(views, at)
}

fn exact_field(
    views: tree::ContainerViews,
    at: WorldTilePosition,
) -> TestResult<tree::ContainerView> {
    // Crystal derives the virtual container slot from the target tile.
    let slot = 15 - (at.x.rem_euclid(3) * 3 + at.y.rem_euclid(3));
    let mut all_views = views.views.into_iter();
    let field = all_views
        .next()
        .filter(|view| {
            view.browse.is_some_and(|page| {
                i32::from(view.view_id) == slot && page.position == at && page.index == 0
            })
        })
        .ok_or("step=browse-open observed=missing-exact-field")?;
    if all_views.next().is_some() {
        return Err("step=browse-open observed=unexpected-extra-container-view".into());
    }
    Ok(field)
}

fn assert_empty_field(view: &tree::ContainerView) -> TestResult {
    if !view.entries.is_empty() || view.browse.is_none_or(|page| page.total != 0) {
        return Err("step=browse-custody observed=field-not-empty".into());
    }
    Ok(())
}

#[cfg(test)]
fn verify_setup_step(
    disposition: StepDisposition,
    landing: Option<TilePos>,
    observed: TilePos,
    expected: TilePos,
) -> bool {
    disposition == StepDisposition::Moved && landing == Some(expected) && observed == expected
}

async fn walk_once(
    client: &mut BrowseSession,
    world: &BundleWorld,
    path: &[StepDirection],
) -> TestResult {
    for &direction in path {
        let before = tile(client.world_spatial().actor_position)?;
        let expected =
            destination(world, before, direction).ok_or("step=setup-walk missing-landing")?;
        harness_support::route_step(client, direction, ActorPosition {
            x: i32::from(expected.x),
            y: i32::from(expected.y),
            floor: -i16::from(expected.floor),
        }).await?;
    }
    Ok(())
}

fn ground(client: &BrowseSession) -> WorldTilePosition {
    let at = client.world_spatial().actor_position;
    WorldTilePosition {
        x: at.x,
        y: at.y,
        floor: at.floor,
    }
}

/// Drops the first backpack entry and verifies the entire resulting inventory.
async fn drop_first(
    client: &mut BrowseSession,
    item: ItemEntry,
    expected: &CharacterInventory,
) -> TestResult {
    let at = ground(client);
    client.take_events();
    let moved = client
        .move_item_counted(MoveRequest {
            source: item.handle,
            destination: ItemMoveDestination::Ground(at),
            count: None,
        })
        .await
        .map_err(|error| format!("step=drop exchange={error}"))?;
    if moved.outcome != ItemMoveOutcome::Moved {
        return Err(format!("step=drop observed={:?};needed=Moved", moved.outcome).into());
    }
    let result_sequence = client.last_server_sequence();
    wait_inventory(client, result_sequence, expected)
        .await
        .map_err(|error| format!("step=drop {error}").into())
}

/// Moves a browse entry into the main backpack and waits for the inventory credit.
async fn take_entry(
    clients: &SeamClients<'_>,
    client: &mut BrowseSession,
    observed: &Mutex<SpatialFrames>,
    entry: &oteryn_protocol_oteryn::item_view::ItemEntry,
    field: &tree::ContainerView,
    expected: &CharacterInventory,
) -> TestResult {
    let mut refreshed = field.clone();
    refreshed.entries.retain(|item| item.handle != entry.handle);
    refreshed
        .browse
        .as_mut()
        .ok_or("step=take missing-browse-page")?
        .total = u16::try_from(refreshed.entries.len())?;

    let target = field.browse.ok_or("step=take missing-browse-page")?.position;
    let position = tile(client.world_spatial().actor_position)?;
    let map = client.world_map_snapshot().ok_or("step=take missing map baseline")?;
    let map_position = ActorPosition { x: target.x, y: target.y, floor: target.floor };
    let mut expected_tile = map.tiles.iter().find(|tile| tile.position == map_position)
        .ok_or("step=take missing target tile in map baseline")?.clone();
    let stack_position = remove_pickup_map_item(&mut expected_tile, entry)?;
    let mut map_removed = false;
    client.take_events();
    let command = client.next_command_id();
    let moved = client
        .move_item(&ItemMoveIntent {
            source: entry.handle,
            destination: ItemMoveDestination::MainBackpack,
        })
        .await?;
    if moved.outcome != ItemMoveOutcome::Moved {
        return Err(format!("step=take observed={:?};needed=Moved", moved.outcome).into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut credited = false;
    let mut emptied = false;
    let mut capacity_checked = false;
    loop {
        for event in client.take_events() {
            match event {
                SessionEvent::GatedSnapshotReplaced(_) => {
                    return Err("step=take observed=replacement-snapshot".into());
                }
                SessionEvent::Inventory(delta) => {
                    if credited {
                        return Err("step=take observed=duplicate-inventory-credit".into());
                    }
                    let mut delta = delta;
                    // A moved item can be assigned a new backpack handle. Preserve every
                    // unaffected handle and check all properties of the newly placed stack.
                    let picked_up = delta
                        .value
                        .entries
                        .first_mut()
                        .ok_or("step=take missing-backpack-stack")?;
                    picked_up.handle = std::num::NonZeroU64::MIN;
                    verify_inventory_effect(&delta, moved.result_server_sequence, expected)?;
                    credited = true;
                }
                SessionEvent::ContainerViews(update) => {
                    if emptied {
                        return Err("step=take observed=duplicate-field-refresh".into());
                    }
                    require_after_result(update.server_sequence, moved.result_server_sequence)?;
                    verify_pickup_refresh(update.value, &refreshed)?;
                    emptied = true;
                }
                SessionEvent::WorldMap(update)
                    if update.value.tiles.iter().any(|tile| tile.position == map_position) =>
                {
                    require_after_result(update.server_sequence, moved.result_server_sequence)?;
                    let mut delta = update.value;
                    let index = delta.tiles.iter().position(|tile| tile.position == map_position)
                        .ok_or("step=take missing target update")?;
                    if map_removed || delta.tiles.remove(index) != expected_tile {
                        return Err(format!("step=take wrong map removal stack_position={stack_position} handle={}", entry.handle).into());
                    }
                    if map_changes_state(&map, &delta) {
                        return Err("step=take observed=collateral-map-update".into());
                    }
                    map_removed = true;
                }
                SessionEvent::WorldSpatialEntities(update)
                    if update.server_sequence < moved.result_server_sequence
                        && tile(update.value.actor_position)? == position =>
                {
                    // A visibility tick already on the wire cannot be caused by the pickup.
                }
                event => verify_pickup_collateral(&event, position, &map)?,
            }
        }
        if credited && emptied && map_removed {
            if capacity_checked {
                return Ok(());
            }
            check_move_capacity(clients, client, observed, command, true).await?;
            capacity_checked = true;
            continue;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "step=take observed=missing-pickup-effects credit={credited} empty-field={emptied} map-removal={map_removed}"
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(20)).await?;
    }
}

fn remove_pickup_map_item(
    tile: &mut oteryn_protocol_oteryn::world_map::MapTile,
    entry: &ItemEntry,
) -> TestResult<usize> {
    use oteryn_protocol_oteryn::world_map::{MapDefinition, MapOrigin};
    if tile.more {
        return Err("step=take target map stack is truncated".into());
    }
    let stack_position = tile.items.iter().position(|item| {
        item.origin == MapOrigin::Handle(entry.handle)
            && item.definition == MapDefinition::Item(entry.item_definition_ref)
            && item.count == entry.count.get()
            && item.sub_type == entry.sub_type
            && item.appearance_id == entry.appearance_id
    }).ok_or("step=take missing exact pickup item in target map stack")?;
    tile.items.remove(stack_position);
    Ok(stack_position)
}

#[test]
fn browse_audit_binds_pickup_map_item_and_position() -> TestResult {
    use oteryn_protocol_oteryn::world_map::{MapDefinition, MapItem, MapOrigin, MapTile};
    let entry = ItemEntry {
        handle: 7.try_into()?,
        item_definition_ref: 8.try_into()?,
        count: 2.try_into()?,
        sub_type: 0,
        appearance_id: 10,
    };
    let picked = MapItem {
        origin: MapOrigin::Handle(entry.handle),
        definition: MapDefinition::Item(entry.item_definition_ref),
        count: entry.count.get(),
        sub_type: entry.sub_type,
        appearance_id: entry.appearance_id,
    };
    let other = MapItem { origin: MapOrigin::Handle(9.try_into()?), ..picked };
    let baseline = MapTile {
        position: ActorPosition { x: 100, y: 100, floor: 7 },
        items: vec![other, picked],
        more: false,
        ground_speed: 150,
    };
    let mut wrong_count = baseline.clone();
    wrong_count.items[1].count = 1;
    assert!(remove_pickup_map_item(&mut wrong_count, &entry).is_err());
    let mut expected = baseline;
    assert_eq!(remove_pickup_map_item(&mut expected, &entry)?, 1);
    assert_eq!(expected.items, [other]);
    Ok(())
}

fn verify_pickup_collateral(
    event: &SessionEvent,
    position: TilePos,
    map: &oteryn_protocol_oteryn::world_map::WorldMapViewSnapshot,
) -> TestResult {
    let changed = match event {
        SessionEvent::WorldMap(delta) => map_changes_state(map, &delta.value),
        SessionEvent::WorldSpatialEntities(_) => refusal_changed_state(event, position),
        SessionEvent::WorldSpatial(_)
        | SessionEvent::OpenContainer(_)
        | SessionEvent::PlayerTrade(_)
        | SessionEvent::NpcTradeWindow(_)
        | SessionEvent::WorldObjectOverlay(_)
        | SessionEvent::WorldObjectOverlaySnapshot(_) => true,
        SessionEvent::WorldMapSnapshot(snapshot) => &snapshot.value != map,
        _ => false,
    };
    if changed {
        return Err(format!("step=take observed=collateral-update event={event:?}").into());
    }
    Ok(())
}

fn verify_pickup_refresh(
    views: tree::ContainerViews,
    expected: &tree::ContainerView,
) -> TestResult {
    if views.views.as_slice() != std::slice::from_ref(expected) {
        return Err("step=take observed=unexpected-container-refresh".into());
    }
    Ok(())
}

fn verify_browse_walk_map(
    baseline: &mut oteryn_protocol_oteryn::world_map::WorldMapViewSnapshot,
    delta: &oteryn_protocol_oteryn::world_map::WorldMapViewDelta,
    landing: TilePos,
    has_ground: impl Fn(TilePos) -> bool,
) -> TestResult {
    use oteryn_protocol_oteryn::world_map::in_window;
    let origin = delta.header.origin;
    if tile(origin)? != landing
        || delta.header.bundle_digest != baseline.header.bundle_digest
        || delta.header.content_generation != baseline.header.content_generation
        || delta.header.reset_epoch != baseline.header.reset_epoch
        || delta.cleared.iter().any(|at| in_window(origin, *at))
        || delta.tiles.iter().any(|entry| {
            in_window(baseline.header.origin, entry.position) && !baseline.tiles.contains(entry)
        })
    {
        return Err("step=browse-open observed=collateral-walk-map-mutation".into());
    }
    use oteryn_protocol_oteryn::world_map::{floors_in_view, VIEW_HEIGHT, VIEW_LEFT, VIEW_TOP, VIEW_WIDTH};
    for floor in floors_in_view(origin.floor).ok_or("invalid walk map floor")? {
        let shift = i32::from(origin.floor - floor);
        let left = origin.x - VIEW_LEFT + shift;
        let top = origin.y - VIEW_TOP + shift;
        for y in top..top + VIEW_HEIGHT {
            for x in left..left + VIEW_WIDTH {
                let at = ActorPosition { x, y, floor };
                if !in_window(baseline.header.origin, at)
                    && tile(at).is_ok_and(&has_ground)
                    && !delta.tiles.iter().any(|entry| entry.position == at)
                {
                    return Err(format!("step=browse-open missing newly visible authored ground at {at:?}").into());
                }
            }
        }
    }
    baseline.tiles.retain(|entry| in_window(origin, entry.position));
    baseline.tiles.extend(delta.tiles.iter().filter(|entry| {
        !in_window(baseline.header.origin, entry.position)
    }).cloned());
    baseline.header = delta.header;
    Ok(())
}

fn map_changes_state(
    baseline: &oteryn_protocol_oteryn::world_map::WorldMapViewSnapshot,
    delta: &oteryn_protocol_oteryn::world_map::WorldMapViewDelta,
) -> bool {
    delta.header != baseline.header
        || delta
            .cleared
            .iter()
            .any(|position| baseline.tiles.iter().any(|tile| tile.position == *position))
        || delta
            .tiles
            .iter()
            .any(|tile| !baseline.tiles.contains(tile))
}

fn browse_map_changed(
    event: &SessionEvent,
    map: &oteryn_protocol_oteryn::world_map::WorldMapViewSnapshot,
) -> bool {
    match event {
        SessionEvent::WorldMap(delta) => map_changes_state(map, &delta.value),
        SessionEvent::WorldMapSnapshot(snapshot) => &snapshot.value != map,
        SessionEvent::WorldObjectOverlay(_) | SessionEvent::WorldObjectOverlaySnapshot(_) => true,
        _ => false,
    }
}

fn refusal_changed_state(event: &SessionEvent, distant: TilePos) -> bool {
    match event {
        SessionEvent::WorldSpatialEntities(update) => {
            tile(update.value.actor_position).ok() != Some(distant)
                || !update.value.enter.is_empty()
                || !update.value.update.is_empty()
                || !update.value.leave.is_empty()
        }
        SessionEvent::WorldSpatial(_)
        | SessionEvent::Inventory(_)
        | SessionEvent::PartyIcons(_)
        | SessionEvent::GuildEmblems(_)
        | SessionEvent::InventoryCapacity(_)
        | SessionEvent::ContainerViews(_)
        | SessionEvent::WorldMap(_)
        | SessionEvent::WorldMapSnapshot(_)
        | SessionEvent::WorldObjectOverlay(_)
        | SessionEvent::WorldObjectOverlaySnapshot(_)
        | SessionEvent::GatedSnapshotReplaced(_) => true,
        _ => false,
    }
}

fn refusal_event_changed_state(
    event: &SessionEvent,
    positions: &mut std::collections::BTreeMap<u64, ActorPosition>,
    map: &oteryn_protocol_oteryn::world_map::WorldMapViewSnapshot,
    distant: TilePos,
    capacity_before: Option<Capacity>,
) -> TestResult<bool> {
    if let Some(sequence) = sidecar_sequence(event) {
        check_sidecar_position(positions, sequence, distant)?;
        return Ok(
            matches!(event, SessionEvent::InventoryCapacity(delta) if Some(delta.value) != capacity_before),
        );
    }
    Ok(match event {
        SessionEvent::WorldMap(delta) => map_changes_state(map, &delta.value),
        _ => refusal_changed_state(event, distant),
    })
}

fn authored_wrong_floor(
    actor: TilePos,
    exists: impl Fn(TilePos) -> bool,
) -> TestResult<WorldTilePosition> {
    use oteryn_protocol_oteryn::world_map::{BOTTOM_FLOOR, TOP_FLOOR};
    // Keep horizontal distance within browse reach so floor is the only range difference.
    for floor in TOP_FLOOR as i8..=BOTTOM_FLOOR as i8 {
        if -floor == actor.floor {
            continue;
        }
        for x in actor.x.saturating_sub(1)..=actor.x.saturating_add(1) {
            for y in actor.y.saturating_sub(1)..=actor.y.saturating_add(1) {
                if exists(TilePos {
                    x,
                    y,
                    floor: -floor,
                }) {
                    return Ok(WorldTilePosition {
                        x: i32::from(x),
                        y: i32::from(y),
                        floor: i16::from(floor),
                    });
                }
            }
        }
    }
    Err("step=browse-other-floor observed=no-authored-tile-within-horizontal-reach".into())
}

async fn unopened_view_barrier(client: &mut BrowseSession) -> TestResult<u64> {
    let (outcome, sequence) = browse_command(
        client,
        browse::BrowseFieldIntent::Seek {
            view_id: 0,
            index: 0,
        },
    )
    .await?;
    if outcome != tree::ContainerViewOutcome::Stale {
        return Err(format!("step=browse-barrier observed={outcome:?};needed=Stale").into());
    }
    Ok(sequence)
}

fn npc_motion_only(before: WorldSpatialEntity, after: WorldSpatialEntity) -> bool {
    let (
        EntityDetail::Actor {
            appearance_ref,
            health_percent,
            ..
        },
        EntityDetail::Actor { direction, .. },
        Some(motion),
    ) = (before.detail, after.detail, after.motion)
    else {
        return false;
    };
    let (dx, dy) = direction.delta();
    before.kind == EntityKind::Npc
        && !direction.is_diagonal()
        && before.position.floor == after.position.floor
        && before.position.x.checked_add(dx) == Some(after.position.x)
        && before.position.y.checked_add(dy) == Some(after.position.y)
        && motion.step_duration_ms != 0
        && motion.mount_look_type == 0
        && motion.prewalk_ms == [0; 8]
        && before
            .motion
            .map_or(0, |motion| motion.translation_revision)
            .checked_add(1)
            == Some(motion.translation_revision)
        && after
            == WorldSpatialEntity {
                position: after.position,
                motion: after.motion,
                detail: EntityDetail::Actor {
                    direction,
                    appearance_ref,
                    health_percent,
                },
                ..before
            }
}

#[test]
fn browse_audit_accepts_only_bound_npc_steps() {
    use oteryn_protocol_oteryn::{actor_motion::ActorMotion, world_spatial_entities::EntityRef};

    let motion = ActorMotion {
        translation_revision: 1,
        step_duration_ms: 750,
        ..Default::default()
    };
    let before = WorldSpatialEntity {
        motion: Some(motion),
        display_name: None,
        kind: EntityKind::Npc,
        entity: EntityRef {
            identity: [1; 16],
            generation: 1,
        },
        position: ActorPosition {
            x: 32367,
            y: 32239,
            floor: 7,
        },
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 0,
            health_percent: 100,
        },
    };
    let after = WorldSpatialEntity {
        motion: Some(ActorMotion {
            translation_revision: 2,
            ..motion
        }),
        position: ActorPosition {
            y: 32240,
            ..before.position
        },
        ..before
    };
    assert!(npc_motion_only(before, after));
    assert!(!npc_motion_only(
        before,
        WorldSpatialEntity {
            position: before.position,
            ..after
        }
    ));
    assert!(!npc_motion_only(
        before,
        WorldSpatialEntity {
            entity: EntityRef {
                generation: 2,
                ..after.entity
            },
            ..after
        }
    ));
    assert!(!npc_motion_only(
        before,
        WorldSpatialEntity {
            motion: before.motion,
            ..after
        }
    ));
}

fn write_browse_replay(
    observed: &Mutex<SpatialFrames>,
    character: &[u8; 16],
    selected: &[u32],
    open_id: u64,
    pickup_id: u64,
) -> TestResult {
    use sha2::{Digest, Sha256};
    use std::io::Write;

    let (frames, sent) = {
        let mut observed = observed
            .lock()
            .map_err(|_| "browse observer lock poisoned")?;
        observed.capture_commands = false;
        (
            observed
                .replay_frames
                .take()
                .ok_or("missing I18a replay window")?,
            std::mem::take(&mut observed.replay_sent),
        )
    };
    let directory =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("I18a requires a fresh capture directory")?;
    let path = std::path::Path::new(&directory).join("i18a-browse.bin");
    let mut capture = Vec::new();
    capture.extend_from_slice(character);
    for id in [open_id, pickup_id] {
        capture.extend_from_slice(&id.to_be_bytes());
    }
    capture.extend_from_slice(&u16::try_from(selected.len())?.to_be_bytes());
    for capability in selected {
        capture.extend_from_slice(&capability.to_be_bytes());
    }
    capture.extend_from_slice(&u32::try_from(sent.len())?.to_be_bytes());
    capture.extend_from_slice(&sent);
    for frame in frames {
        capture.extend_from_slice(&u32::try_from(frame.len())?.to_be_bytes());
        capture.extend_from_slice(&frame);
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    file.write_all(&capture)?;
    let digest = Sha256::digest(&capture)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    evidence(&format!("i18a_capture sha256={digest}"));
    Ok(())
}

async fn close_browse(
    client: &mut BrowseSession,
    observed: &Mutex<SpatialFrames>,
    view_id: u8,
) -> TestResult {
    let position = tile(client.world_spatial().actor_position)?;
    let capacity_before = observed.lock().map_err(|_| "browse observer lock poisoned")?.capacity;
    arm_spatial_observer(observed, client)?;
    let map = client.world_map_snapshot().ok_or("missing Browse map baseline")?;
    let payload = tree::encode_container_view_intent(&tree::ContainerViewIntent::Close { view_id })
        .map_err(|error| format!("step=browse-close {error:?}"))?;
    let reply = client
        .gated_command(
            tree::CAPABILITY_CONTAINER_TREE_V1,
            tree::COMMAND_TYPE_CONTAINER_VIEW_INTENT,
            &payload,
        )
        .await?;
    require_accepted(reply.status)?;
    if tree::decode_container_view_result(&reply.payload) != Ok(tree::ContainerViewOutcome::Closed)
    {
        return Err("step=browse-close observed=missing-closed-reply".into());
    }
    let delta = client
        .read_gated_delta(
            tree::STATE_DOMAIN_CONTAINER_VIEWS,
            tree::DELTA_TYPE_CONTAINER_VIEWS_V1,
        )
        .await?;
    require_after_result(delta.server_sequence, reply.server_sequence)?;
    if !selected_container_views(client.selected_capabilities(), &delta.payload)
        .map_err(|error| format!("step=browse-close {error:?}"))?
        .views
        .is_empty()
    {
        return Err("step=browse-close observed=unclosed-field".into());
    }
    unopened_view_barrier(client).await?;
    verify_browse_tail_events(
        client.take_events(),
        take_spatial_positions(observed)?,
        position,
        &map,
        capacity_before,
    )
}

fn verify_browse_tail_events(
    events: Vec<SessionEvent>,
    mut positions: std::collections::BTreeMap<u64, ActorPosition>,
    position: TilePos,
    map: &oteryn_protocol_oteryn::world_map::WorldMapViewSnapshot,
    capacity_before: Option<Capacity>,
) -> TestResult {
    for event in events {
        if let Some(sequence) = sidecar_sequence(&event) {
            check_sidecar_position(&mut positions, sequence, position)?;
            if matches!(event, SessionEvent::InventoryCapacity(delta) if Some(delta.value) != capacity_before) {
                return Err("step=browse observed=capacity-change-in-view-tail".into());
            }
        } else if browse_map_changed(&event, map) || invalid_open_event(&event)
            || refusal_changed_state(&event, position)
                && matches!(
                    event,
                    SessionEvent::WorldSpatial(_) | SessionEvent::WorldSpatialEntities(_)
                )
        {
            return Err(
                format!("step=browse-close observed=extra-view-update event={event:?}").into(),
            );
        }
    }
    if !positions.is_empty() {
        return Err("step=browse-close observed=unpaired-wire-sidecar".into());
    }
    Ok(())
}

fn verify_stack_order(view: &tree::ContainerView, expected: &[ItemEntry]) -> TestResult {
    if view
        .browse
        .is_none_or(|page| usize::from(page.total) != expected.len())
        || !view
            .entries
            .iter()
            .map(item_properties)
            .eq(expected.iter().map(item_properties))
    {
        return Err("step=browse-custody observed=wrong-stack-order-or-contents".into());
    }
    Ok(())
}

async fn durable_custody(clients: &SeamClients<'_>) -> TestResult<Vec<serde_json::Value>> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_scalar(
        "WITH RECURSIVE custody(id, location) AS (
            SELECT item_instance_id, 'backpack' FROM game_item_container_slots
             WHERE character_id=encode($1,'hex')::uuid
            UNION ALL
            SELECT item_instance_id, 'equipment:' || slot::text FROM game_character_equipment_slots
             WHERE character_id=encode($1,'hex')::uuid
            UNION ALL
            SELECT e.item_instance_id, 'inside:' || e.parent_item_instance_id::text
              FROM custody c JOIN (
                SELECT item_instance_id,parent_item_instance_id FROM game_item_container_entries
                UNION ALL
                SELECT item_instance_id,parent_item_instance_id FROM game_item_nested_entries
              ) e ON e.parent_item_instance_id=c.id
         )
         SELECT jsonb_build_array(i.item_instance_id, c.location, i.definition_family,
                i.definition_production_key, i.definition_revision_ref, i.quantity, i.lifecycle)
           FROM custody c JOIN game_item_instances i ON i.item_instance_id=c.id
          ORDER BY i.item_instance_id",
    ).bind(clients.characters[1].as_slice()).fetch_all(&mut database).await?)
}

fn durable_ground_cell(cell: WorldTilePosition) -> [u8; 10] {
    let mut position = [0; 10];
    position[..4].copy_from_slice(&cell.x.to_be_bytes());
    position[4..8].copy_from_slice(&cell.y.to_be_bytes());
    // Ground custody uses signed map floors. Live movement uses Tibia Z.
    position[8..].copy_from_slice(&(-cell.floor).to_be_bytes());
    position
}

#[test]
fn browse_audit_matches_durable_ground_coordinates() {
    let tile = WorldTilePosition { x: 32369, y: 32238, floor: 7 };
    assert_eq!(durable_ground_cell(tile), [0, 0, 0x7e, 0x71, 0, 0, 0x7d, 0xee, 0xff, 0xf9]);
}

async fn durable_ground(
    clients: &SeamClients<'_>,
    cell: WorldTilePosition,
) -> TestResult<Vec<serde_json::Value>> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let position = durable_ground_cell(cell);
    Ok(sqlx::query_scalar(
        "SELECT jsonb_build_array(i.item_instance_id, i.definition_family, i.definition_production_key,
                 i.definition_revision_ref, i.quantity, i.lifecycle)
         FROM game_item_ground_locations g JOIN game_item_instances i USING(item_instance_id)
         WHERE g.world_id=encode($1,'hex')::uuid AND g.channel_id=encode($2,'hex')::uuid
           AND g.spatial_position=$3 AND g.scope_kind=1
         ORDER BY i.item_instance_id",
    ).bind(clients.world.as_slice()).bind(clients.channel.as_slice()).bind(position.as_slice())
        .fetch_all(&mut database).await?)
}

async fn assert_durable_position(clients: &SeamClients<'_>, expected: TilePos) -> TestResult {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let actual: (i32, i32, i32) = sqlx::query_as(
        "SELECT tile_x::int, tile_y::int, tile_floor::int FROM game_character_last_positions
         WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid",
    ).bind(clients.characters[1].as_slice()).bind(clients.world.as_slice())
        .fetch_one(&mut database).await?;
    if actual != (i32::from(expected.x), i32::from(expected.y), i32::from(-expected.floor)) {
        return Err(format!("durable relog position expected={expected:?} actual={actual:?}").into());
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let world = open_world(clients).await?;
    wait_character_released(clients, 1).await?;
    let (mut client, observed) = connect_browse(clients, false).await?;
    let t0 = tile(client.world_spatial().actor_position)?;
    let at = ground(&client);
    let empty = browse_open(&mut client, &observed, world, at, t0, false).await?;
    assert_empty_field(&empty)?;
    close_browse(&mut client, &observed, empty.view_id).await?;
    let initial = inventory(&client)?.clone();
    let initial_custody = durable_custody(clients).await?;
    if !durable_ground(clients, at).await?.is_empty() {
        return Err("Browse target has unexpected initial durable ground items".into());
    }
    let initial_capacity = observed.lock().map_err(|_| "browse observer lock poisoned")?.capacity;
    let mut after_drop = initial.clone();
    if after_drop.entries.len() < 2 {
        return Err("step=drop observed=fewer-than-two-backpack-stacks".into());
    }
    let second = after_drop.entries.remove(1);
    let first = after_drop.entries[0];
    if first.item_definition_ref == second.item_definition_ref
        || after_drop.entries[1..].iter().any(|item| {
            item.item_definition_ref == first.item_definition_ref
                || item.item_definition_ref == second.item_definition_ref
        })
    {
        return Err("step=drop observed=ambiguous-pickup-stack".into());
    }
    let command = client.next_command_id();
    drop_first(&mut client, second, &after_drop).await?;
    check_move_capacity(clients, &mut client, &observed, command, false).await?;
    after_drop.entries.remove(0);
    let command = client.next_command_id();
    drop_first(&mut client, first, &after_drop).await?;
    check_move_capacity(clients, &mut client, &observed, command, false).await?;
    let after_drop_capacity = observed.lock().map_err(|_| "browse observer lock poisoned")?.capacity;
    let dropped_custody = durable_custody(clients).await?;
    if initial_custody.len() != dropped_custody.len() + 2
        || dropped_custody.iter().any(|item| !initial_custody.contains(item))
    {
        return Err("drop changed unrelated durable custody or did not debit exactly two items".into());
    }
    logout(clients, &mut client, &observed, "drop-relog").await?;
    let (mut client, observed) = connect_browse(clients, true).await?;
    if persisted_inventory(inventory(&client)?) != persisted_inventory(&after_drop) {
        return Err("step=drop-relog observed=wrong-backpack-or-equipment".into());
    }
    if observed.lock().map_err(|_| "browse observer lock poisoned")?.capacity != after_drop_capacity {
        return Err("step=drop-relog wrong capacity".into());
    }
    if durable_custody(clients).await? != dropped_custody {
        return Err("drop relog changed durable custody".into());
    }
    let expected_ground: Vec<_> = initial_custody.iter()
        .filter(|row| !dropped_custody.contains(row))
        .map(|row| {
            let mut fields = row.as_array().ok_or("expected custody row")?.clone();
            fields.remove(1);
            Ok::<_, Box<dyn std::error::Error>>(serde_json::Value::Array(fields))
        })
        .collect::<TestResult<_>>()?;
    let actual_ground = durable_ground(clients, at).await?;
    if actual_ground != expected_ground {
        return Err(format!("drop relog exact ground custody expected={expected_ground:?} actual={actual_ground:?}").into());
    }
    assert_durable_position(clients, t0).await?;
    let after_drop_relog = inventory(&client)?.clone();
    if tile(client.world_spatial().actor_position)? != t0 {
        return Err("step=drop-relog observed=actor-off-drop-tile".into());
    }
    let away = route(world, t0, |tile| {
        tile.floor == t0.floor && tile.x.abs_diff(t0.x).max(tile.y.abs_diff(t0.y)) >= 4
    })
    .ok_or("step=walk-away observed=no-route;needed:walkable-tiles-around-the-town-start")?;
    walk_once(&mut client, world, &away).await?;
    // STEP returns at its spatial delta. Its map frames are written before the
    // next command result, so finish setup before taking the refusal baseline.
    let setup_landing = tile(client.world_spatial().actor_position)?;
    unopened_view_barrier(&mut client).await?;
    if tile(client.world_spatial().actor_position)? != setup_landing
        || inventory(&client)? != &after_drop_relog
    {
        return Err("step=setup-barrier observed=unexpected-position-or-inventory".into());
    }
    let distant = tile(client.world_spatial().actor_position)?;
    if distant.floor != t0.floor || distant.x.abs_diff(t0.x).max(distant.y.abs_diff(t0.y)) < 4 {
        return Err("step=walk-away observed=actor-not-distant".into());
    }
    let other_floor = authored_wrong_floor(distant, |pos| {
        world.base().tile(pos.x, pos.y, pos.floor).is_some()
    })?;
    let map_before_refusal = client
        .world_map_snapshot()
        .ok_or("step=browse-precondition observed=no-map-snapshot")?;
    let inventory_before_refusal = client
        .inventory()
        .cloned()
        .ok_or("step=browse-precondition observed=no-inventory-snapshot")?;
    let views_before_refusal = client.container_views().cloned();
    if views_before_refusal
        .as_ref()
        .is_some_and(|views| views.views.iter().any(|view| view.browse.is_some()))
    {
        return Err("step=browse-precondition observed=already-browsing".into());
    }
    client.take_events();
    arm_spatial_observer(&observed, &client)?;
    let capacity_before = observed
        .lock()
        .map_err(|_| "browse observer lock poisoned")?
        .capacity;
    let (refused, _) = browse_command(
        &mut client,
        browse::BrowseFieldIntent::Open {
            position: other_floor,
        },
    )
    .await?;
    // Seek an unopened view as an ordered, read-only barrier. No state-changing request
    // is sent while draining the refusal's frames.
    let refusal_barrier = unopened_view_barrier(&mut client).await?;
    let entities_after_barrier = client
        .world_entities()
        .cloned()
        .ok_or("missing Browse entities")?;
    client.service_liveness(Duration::from_secs(1)).await?;
    let mut positions = take_spatial_positions(&observed)?;
    let mut npc_positions = std::collections::BTreeMap::new();
    for event in client.take_events() {
        // The periodic world feed can publish NPC steps after the ordered refusal barrier.
        // Bind each such step to its exact prior entity and reject every non-motion change.
        if let SessionEvent::WorldSpatialEntities(delta) = &event
            && delta.server_sequence > refusal_barrier
            && tile(delta.value.actor_position)? == distant
            && delta.value.enter.is_empty()
            && delta.value.leave.is_empty()
            && !delta.value.update.is_empty()
            && delta.value.update.iter().all(|after| {
                npc_positions
                    .get(&after.entity)
                    .or_else(|| entities_after_barrier.get(&after.entity))
                    .is_some_and(|before| npc_motion_only(*before, *after))
            })
        {
            for entity in &delta.value.update {
                npc_positions.insert(entity.entity, *entity);
            }
            evidence(&format!(
                "BROWSE_AMBIENT_NPC_MOTION server_sequence={} entities={:?}",
                delta.server_sequence, delta.value.update
            ));
            continue;
        }
        if refusal_event_changed_state(
            &event,
            &mut positions,
            &map_before_refusal,
            distant,
            capacity_before,
        )? {
            return Err(format!(
                "step=browse-other-floor observed=unexpected-event event={event:?}"
            )
            .into());
        }
    }
    if !positions.is_empty() {
        return Err("step=browse-other-floor observed=unpaired-wire-sidecar".into());
    }
    if refused != tree::ContainerViewOutcome::TooFar
        || tile(client.world_spatial().actor_position)? != distant
        || client.inventory() != Some(&inventory_before_refusal)
        || client.container_views() != views_before_refusal.as_ref()
        || client.world_map_snapshot().as_ref() != Some(&map_before_refusal)
    {
        return Err(format!("step=browse-other-floor observed={refused:?};needed=TooFar-with-unchanged-position-inventory-views-and-map").into());
    }
    let open_id = client.next_command_id();
    let view = browse_open(&mut client, &observed, world, at, t0, true).await?;
    let arrived = tile(client.world_spatial().actor_position)?;
    verify_stack_order(&view, &[second, first])?;
    if inventory(&client)? != &after_drop_relog {
        return Err("step=take observed=inventory-changed-before-pickup".into());
    }
    let mut expected_pickup = after_drop_relog;
    expected_pickup.entries.insert(0, item_properties(&second));
    let pickup_id = client.next_command_id();
    take_entry(clients, &mut client, &observed, &view.entries[0], &view, &expected_pickup).await?;
    write_browse_replay(
        &observed,
        &clients.characters[1],
        client.selected_capabilities(),
        open_id,
        pickup_id,
    )?;
    let single = exact_field(
        client
            .container_views()
            .cloned()
            .ok_or("step=take missing-refresh")?,
        at,
    )?;
    verify_stack_order(&single, &[first])?;
    let mut expected_pickup = inventory(&client)?.clone();
    expected_pickup.entries.insert(0, item_properties(&first));
    take_entry(clients, &mut client, &observed, &single.entries[0], &single, &expected_pickup).await?;
    if persisted_inventory(inventory(&client)?) != persisted_inventory(&initial) {
        return Err("step=restore observed=wrong-backpack-or-equipment".into());
    }
    logout(clients, &mut client, &observed, "pickup-relog").await?;
    let (mut relogged, observed) = connect_browse(clients, false).await?;
    if persisted_inventory(inventory(&relogged)?) != persisted_inventory(&initial) {
        return Err("step=pickup-relog observed=wrong-backpack-or-equipment".into());
    }
    if observed.lock().map_err(|_| "browse observer lock poisoned")?.capacity != initial_capacity {
        return Err("step=pickup-relog wrong capacity".into());
    }
    if tile(relogged.world_spatial().actor_position)? != arrived {
        return Err("step=relog observed=walk-to-position-not-restored".into());
    }
    if durable_custody(clients).await? != initial_custody {
        return Err("pickup relog did not restore exact durable custody".into());
    }
    if !durable_ground(clients, at).await?.is_empty() {
        return Err("pickup relog left items on the durable ground".into());
    }
    assert_durable_position(clients, arrived).await?;
    assert_empty_field(&browse_open(&mut relogged, &observed, world, at, t0, false).await?)?;
    logout(clients, &mut relogged, &observed, "final").await?;
    Ok(format!(
        "drop-relog=exact-inventory;wrong-floor-unchanged;walk-frames-before-open;field-empty-after-pickup-and-relog;pickup-relog=exact-inventory;position-relog={},{},{};item-entries={}",
        arrived.x,
        arrived.y,
        arrived.floor,
        view.entries.len()
    ))
}

#[test]
fn browse_audit_rejects_jump_and_late_arrival() -> TestResult {
    let start = TilePos {
        x: 10,
        y: 10,
        floor: -7,
    };
    let target = TilePos { x: 14, ..start };
    let adjacent = TilePos { x: 13, ..start };
    assert!(verify_walk(start, target, &[(4, adjacent)], 5, |_| true).is_err());
    let steps = [
        (2, TilePos { x: 11, ..start }),
        (3, TilePos { x: 12, ..start }),
        (4, adjacent),
    ];
    assert!(verify_walk(start, target, &steps, 4, |_| true).is_err());
    assert!(verify_walk(start, target, &steps, 5, |pos| pos != steps[1].1).is_err());
    for (floor_change, teleport) in [(true, false), (false, true)] {
        assert!(
            verify_walk(start, target, &steps, 5, |pos| {
                pos != steps[1].1 || ordinary_landing(floor_change, teleport)
            })
            .is_err()
        );
    }
    let backtrack = [
        (2, steps[0].1),
        (3, start),
        (4, steps[0].1),
        (5, steps[1].1),
        (6, adjacent),
    ];
    assert!(verify_walk(start, target, &backtrack, 7, |_| true).is_err());
    let overshoot = [
        (2, steps[0].1),
        (3, steps[1].1),
        (4, adjacent),
        (5, steps[1].1),
        (6, adjacent),
    ];
    assert!(verify_walk(start, target, &overshoot, 7, |_| true).is_err());
    assert_eq!(verify_walk(start, target, &steps, 5, |_| true)?, adjacent);
    Ok(())
}

#[test]
fn browse_audit_rejects_rejected_status_and_retained_stack() -> TestResult {
    use oteryn_protocol_oteryn::{CommandStatus, item_view::ItemEntry};
    use std::num::{NonZeroU32, NonZeroU64};

    assert!(require_accepted(CommandStatus::Rejected).is_err());
    require_accepted(CommandStatus::Accepted)?;
    let mut view = tree::ContainerView {
        view_id: 11,
        container_handle: NonZeroU64::MIN,
        parent_handle: None,
        capacity: 20,
        entries: vec![ItemEntry {
            appearance_id: 0,
            handle: NonZeroU64::MIN,
            item_definition_ref: NonZeroU32::MIN,
            count: NonZeroU32::MIN,
            sub_type: 0,
        }],
        browse: Some(browse::BrowseFieldPage {
            position: WorldTilePosition {
                x: 10,
                y: 10,
                floor: 7,
            },
            index: 0,
            total: 1,
        }),
    };
    let at = view.browse.ok_or("browse page")?.position;
    let mut extra = view.clone();
    extra.view_id = 1;
    extra.browse.as_mut().ok_or("extra browse page")?.position.x += 1;
    assert!(
        exact_field(
            tree::ContainerViews {
                views: vec![view.clone(), extra]
            },
            at
        )
        .is_err()
    );
    let mut wrong_slot = view.clone();
    wrong_slot.view_id = 1;
    assert!(
        exact_field(
            tree::ContainerViews {
                views: vec![wrong_slot]
            },
            at
        )
        .is_err()
    );
    let first = view.entries[0];
    let mut second = first;
    second.item_definition_ref = NonZeroU32::new(2).ok_or("second definition")?;
    view.entries.push(second);
    view.browse.as_mut().ok_or("missing page")?.total = 2;
    verify_stack_order(&view, &[first, second])?;
    assert!(verify_stack_order(&view, &[second, first]).is_err());
    assert!(assert_empty_field(&view).is_err());
    view.entries.clear();
    assert!(assert_empty_field(&view).is_err());
    view.browse.as_mut().ok_or("browse page")?.total = 0;
    assert_empty_field(&view)?;
    let mut wrong_page = view.clone();
    wrong_page.browse.as_mut().ok_or("browse page")?.index = 1;
    assert!(
        verify_pickup_refresh(
            tree::ContainerViews {
                views: vec![wrong_page]
            },
            &view
        )
        .is_err()
    );
    let mut extra = view.clone();
    extra.view_id = 1;
    assert!(
        verify_pickup_refresh(
            tree::ContainerViews {
                views: vec![view.clone(), extra]
            },
            &view
        )
        .is_err()
    );
    verify_pickup_refresh(
        tree::ContainerViews {
            views: vec![view.clone()],
        },
        &view,
    )
}

#[test]
fn browse_audit_rejects_replacement_delayed_effect_and_first_refusal() {
    use oteryn_dev_client::{AppliedDelta, native_session::GatedSnapshot};
    use oteryn_protocol_oteryn::world_spatial::WorldSpatialObservation;

    let replacement = SessionEvent::GatedSnapshotReplaced(AppliedDelta {
        server_sequence: 12,
        base_revision: 1,
        new_revision: 2,
        value: GatedSnapshot {
            domain_id: tree::STATE_DOMAIN_CONTAINER_VIEWS,
            snapshot_type: 1,
            revision: 2,
            payload: Vec::new(),
        },
    });
    assert!(invalid_open_event(&replacement));
    assert!(invalid_open_event(&SessionEvent::ContainerViews(
        AppliedDelta {
            server_sequence: 13,
            base_revision: 1,
            new_revision: 2,
            value: tree::ContainerViews { views: Vec::new() },
        }
    )));

    let distant = TilePos {
        x: 10,
        y: 10,
        floor: -7,
    };
    let delayed = SessionEvent::WorldSpatial(AppliedDelta {
        server_sequence: 13,
        base_revision: 1,
        new_revision: 2,
        value: WorldSpatialObservation {
            content_generation: [0; 32],
            actor_position: ActorPosition {
                x: 11,
                y: 10,
                floor: 7,
            },
        },
    });
    assert!(refusal_changed_state(&delayed, distant));
    for refusal in [
        StepDisposition::Rejected,
        StepDisposition::TooEarly,
        StepDisposition::Blocked,
    ] {
        assert!(!verify_setup_step(refusal, Some(distant), distant, distant));
    }
    assert!(verify_setup_step(
        StepDisposition::Moved,
        Some(distant),
        distant,
        distant
    ));
}

#[test]
fn browse_audit_rejects_absent_wrong_floor_and_unbound_inventory_effects() -> TestResult {
    use oteryn_dev_client::{AppliedDelta, CharacterInventory};

    let actor = TilePos {
        x: 10,
        y: 10,
        floor: -7,
    };
    assert!(authored_wrong_floor(actor, |pos| pos == actor).is_err());
    let authored = TilePos { floor: -8, ..actor };
    assert_eq!(authored_wrong_floor(actor, |pos| pos == authored)?.floor, 8);

    let reference = std::num::NonZeroU32::MIN;
    let bad = AppliedDelta {
        server_sequence: 12,
        base_revision: 1,
        new_revision: 2,
        value: CharacterInventory::default(),
    };
    let mut good = bad.clone();
    good.server_sequence = 13;
    good.value
        .entries
        .push(oteryn_protocol_oteryn::item_view::ItemEntry {
            appearance_id: 0,
            handle: std::num::NonZeroU64::MIN,
            item_definition_ref: reference,
            count: reference,
            sub_type: 0,
        });
    assert!(verify_inventory_effect(&bad, 11, &good.value).is_err());
    verify_inventory_effect(&good, 11, &good.value)?;
    assert!(verify_inventory_effect(&good, 13, &good.value).is_err());
    let mut expected = good.value.clone();
    let item = expected.entries[0];
    expected
        .equipment
        .push(oteryn_protocol_oteryn::item_view::EquippedItem {
            slot: oteryn_protocol_oteryn::item_view::EquipmentSlot::Head,
            item,
        });
    let mut changed_equipment = good.clone();
    changed_equipment.value = expected.clone();
    changed_equipment.value.equipment[0].item.count =
        std::num::NonZeroU32::new(2).ok_or("count")?;
    assert!(verify_inventory_effect(&changed_equipment, 11, &expected).is_err());
    assert_ne!(
        persisted_inventory(&changed_equipment.value),
        persisted_inventory(&expected)
    );
    let mut other_stack = good.clone();
    other_stack.value = expected.clone();
    other_stack.value.entries.push(ItemEntry {
        item_definition_ref: std::num::NonZeroU32::new(2).ok_or("definition")?,
        ..item
    });
    assert!(verify_inventory_effect(&other_stack, 11, &expected).is_err());
    assert_ne!(
        persisted_inventory(&other_stack.value),
        persisted_inventory(&expected)
    );
    assert_ne!(
        item_properties(&item),
        item_properties(&ItemEntry {
            sub_type: 1,
            ..item
        })
    );
    assert!(require_after_result(10, 11).is_err());
    Ok(())
}

#[test]
fn browse_audit_distinguishes_paired_advisory_frames_from_movement() -> TestResult {
    use oteryn_dev_client::AppliedDelta;
    use oteryn_protocol_oteryn::{
        inventory_capacity::InventoryCapacity,
        world_map::{MapViewHeader, WorldMapViewSnapshot},
    };

    let position = ActorPosition {
        x: 10,
        y: 10,
        floor: 7,
    };
    let distant = tile(position)?;
    let event = SessionEvent::InventoryCapacity(AppliedDelta {
        server_sequence: 12,
        base_revision: 1,
        new_revision: 2,
        value: InventoryCapacity {
            capacity: 100,
            free: 100,
        },
    });
    let map = WorldMapViewSnapshot {
        header: MapViewHeader {
            origin: position,
            content_generation: [0; 32],
            bundle_digest: [0; 32],
            reset_epoch: 0,
            first_visible_floor: 0,
        },
        tiles: Vec::new(),
    };
    let mut positions = std::collections::BTreeMap::new();
    assert!(refusal_event_changed_state(&event, &mut positions, &map, distant, None).is_err());
    positions.insert(12, ActorPosition { x: 11, ..position });
    assert!(refusal_event_changed_state(&event, &mut positions, &map, distant, None).is_err());
    positions.insert(12, position);
    assert!(!refusal_event_changed_state(
        &event,
        &mut positions,
        &map,
        distant,
        Some(InventoryCapacity {
            capacity: 100,
            free: 100
        }),
    )?);
    positions.insert(12, position);
    assert!(refusal_event_changed_state(
        &event,
        &mut positions,
        &map,
        distant,
        Some(InventoryCapacity {
            capacity: 100,
            free: 99
        })
    )?);
    assert!(verify_browse_tail_events(vec![event.clone()], [(12, position)].into(), distant, &map,
        Some(InventoryCapacity {capacity: 100, free: 99})).is_err());
    verify_browse_tail_events(vec![event], [(12, position)].into(), distant, &map,
        Some(InventoryCapacity {capacity: 100, free: 100}))?;
    assert!(
        verify_browse_tail_events(
            vec![SessionEvent::ContainerViews(AppliedDelta {
                server_sequence: 13,
                base_revision: 1,
                new_revision: 2,
                value: tree::ContainerViews { views: Vec::new() },
            })],
            Default::default(),
            distant,
            &map,
            None,
        )
        .is_err()
    );
    let neighbor = ActorPosition { x: position.x + 1, ..position };
    let mut map = map;
    map.tiles.push(oteryn_protocol_oteryn::world_map::MapTile {
        position: neighbor,
        items: Vec::new(),
        more: false,
        ground_speed: 0,
    });
    let cleared = SessionEvent::WorldMap(AppliedDelta {
        server_sequence: 14,
        base_revision: 2,
        new_revision: 3,
        value: oteryn_protocol_oteryn::world_map::WorldMapViewDelta {
            header: map.header,
            tiles: Vec::new(),
            cleared: vec![neighbor],
        },
    });
    assert!(verify_pickup_collateral(
        &cleared,
        distant,
        &map,
    ).is_err());
    if let SessionEvent::WorldMap(update) = &cleared {
        let mut moved = update.value.clone();
        moved.header.origin.x += 1;
        assert!(verify_browse_walk_map(&mut map.clone(), &moved, tile(moved.header.origin)?, |_| false).is_err());
        moved.cleared.clear();
        verify_browse_walk_map(&mut map.clone(), &moved, tile(moved.header.origin)?, |_| false)?;
        assert!(verify_browse_walk_map(&mut map.clone(), &moved, tile(moved.header.origin)?, |_| true).is_err());
    }
    assert!(verify_browse_tail_events(vec![cleared], Default::default(), distant, &map, None).is_err());
    assert!(positions.is_empty());
    Ok(())
}

#[test]
fn browse_audit_rejects_position_opaque_refusal_frames() {
    use oteryn_dev_client::AppliedDelta;
    let actor = TilePos {
        x: 10,
        y: 10,
        floor: -7,
    };
    let events = [
        SessionEvent::PartyIcons(AppliedDelta {
            server_sequence: 12,
            base_revision: 1,
            new_revision: 2,
            value: Vec::new(),
        }),
        SessionEvent::GuildEmblems(AppliedDelta {
            server_sequence: 13,
            base_revision: 2,
            new_revision: 3,
            value: Vec::new(),
        }),
        SessionEvent::InventoryCapacity(AppliedDelta {
            server_sequence: 14,
            base_revision: 3,
            new_revision: 4,
            value: oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity {
                capacity: 100,
                free: 100,
            },
        }),
    ];
    let entity = SessionEvent::WorldSpatialEntities(AppliedDelta {
        server_sequence: 15,
        base_revision: 1,
        new_revision: 2,
        value: oteryn_protocol_oteryn::world_spatial_entities::WorldSpatialEntitiesDelta {
            content_generation: [0; 32],
            actor_position: ActorPosition {
                x: 10,
                y: 10,
                floor: 7,
            },
            enter: Vec::new(),
            update: Vec::new(),
            leave: vec![oteryn_protocol_oteryn::world_spatial_entities::EntityRef {
                identity: [1; 16],
                generation: 1,
            }],
        },
    });
    assert!(refusal_changed_state(&entity, actor));
    for event in events {
        assert!(invalid_open_event(&event));
        assert!(refusal_changed_state(&event, actor));
    }
    use oteryn_protocol_oteryn::{
        world_map::{MapViewHeader, WorldMapViewDelta},
        world_object::WorldObjectOverlayEntry,
    };
    let map = SessionEvent::WorldMap(AppliedDelta {
        server_sequence: 15,
        base_revision: 1,
        new_revision: 2,
        value: WorldMapViewDelta {
            header: MapViewHeader {
                content_generation: [0; 32],
                bundle_digest: [0; 32],
                reset_epoch: 0,
                origin: ActorPosition {
                    x: 10,
                    y: 10,
                    floor: 7,
                },
                first_visible_floor: 0,
            },
            tiles: Vec::new(),
            cleared: vec![ActorPosition {
                x: 11,
                y: 10,
                floor: 7,
            }],
        },
    });
    let overlay = SessionEvent::WorldObjectOverlay(AppliedDelta {
        server_sequence: 16,
        base_revision: 1,
        new_revision: 2,
        value: WorldObjectOverlayEntry {
            content_generation: [0; 32],
            placement: vec![1],
            state: vec![2],
            revision: 2,
        },
    });
    assert!(refusal_changed_state(&map, actor));
    if let SessionEvent::WorldMap(update) = map {
        use oteryn_protocol_oteryn::world_map::{MapTile, WorldMapViewSnapshot};
        let mut delta = update.value;
        let baseline = WorldMapViewSnapshot {
            header: delta.header,
            tiles: vec![MapTile {
                position: delta.cleared[0],
                items: Vec::new(),
                more: false,
                ground_speed: 100,
            }],
        };
        assert!(map_changes_state(&baseline, &delta));
        delta.cleared.clear();
        delta.tiles = baseline.tiles.clone();
        assert!(!map_changes_state(&baseline, &delta));
        delta.tiles[0].ground_speed += 1;
        assert!(map_changes_state(&baseline, &delta));
    }
    assert!(refusal_changed_state(&overlay, actor));
}

#[test]
fn browse_audit_rejects_hidden_sidecar_excursions() -> TestResult {
    use oteryn_protocol_oteryn::{
        encode_state_delta,
        inventory_capacity::InventoryCapacity,
        world_spatial_entities::{DeltaSidecar, encode_world_spatial_entities_sidecar_delta},
    };
    let at = ActorPosition {
        x: 10,
        y: 10,
        floor: 7,
    };
    for (capability, sidecar) in [
        (134, DeltaSidecar::PartyIcons(Vec::new())),
        (
            508,
            DeltaSidecar::InventoryCapacity(InventoryCapacity {
                capacity: 100,
                free: 100,
            }),
        ),
        (509, DeltaSidecar::GuildEmblems(Vec::new())),
    ] {
        let mut observer = SpatialFrames {
            armed: true,
            fields: Some(EntityFields::selected(&[6, capability])),
            ..SpatialFrames::default()
        };
        for (sequence, position) in [(12, ActorPosition { x: 11, ..at }), (13, at)] {
            let payload = encode_world_spatial_entities_sidecar_delta([0; 32], position, &sidecar)
                .map_err(|error| format!("{error:?}"))?;
            let frame = encode_state_delta(1, sequence, 1, sequence - 1, sequence, 2, &payload)?;
            observer.observe(&frame);
        }
        assert_eq!(observer.positions.len(), 2);
        assert!(check_sidecar_position(&mut observer.positions, 12, tile(at)?).is_err());
        check_sidecar_position(&mut observer.positions, 13, tile(at)?)?;
        assert!(check_sidecar_position(&mut observer.positions, 13, tile(at)?).is_err());
    }
    Ok(())
}
