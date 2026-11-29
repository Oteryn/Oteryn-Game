//! I07 client replay capture: real quick-loot filter, Gold Pouch destination and loot-all replies.
use super::full_row_e09::{depot_search, inbox};
use super::harness_support::{CapacityAssertions, CapacityChange};
use super::*;
use oteryn_protocol_oteryn::quick_loot::{
    CAPABILITY_QUICK_LOOT_CORPSE_COUNT_V1, QuickLootAction, QuickLootCategory,
    QuickLootClickOutcome, QuickLootFilterMode, QuickLootRecipient, QuickLootRefusal,
    QuickLootRequest, decode_quick_loot_refusal, decode_quick_loot_result,
    encode_quick_loot_request,
};

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let result = verdict::observe(capture_journey(clients)).await;
    evidence(&format!(
        "e2e_all scenario=I07.client status={}",
        if result.is_ok() { "PASS" } else { "FAIL" }
    ));
    if let Err(error) = result {
        evidence(&format!("I07_CLIENT_GAP {error}"));
    }
}

// Cap verification starts after both fresh fixtures have committed on the control socket.
struct GameplayBudget {
    deadline: tokio::sync::watch::Sender<tokio::time::Instant>,
}

impl GameplayBudget {
    fn begin_phase(&self, duration: Duration) {
        self.deadline
            .send_replace(tokio::time::Instant::now() + duration);
    }
}

#[derive(Default)]
struct CaptureTiming(Option<(&'static str, tokio::time::Instant)>);

impl CaptureTiming {
    fn enter(&mut self, stage: &'static str) {
        self.record("complete");
        self.0 = Some((stage, tokio::time::Instant::now()));
    }

    fn record(&mut self, status: &str) {
        if let Some((stage, started)) = self.0.take() {
            evidence(&format!(
                "I07_CAPTURE_STAGE stage={stage} status={status} elapsed_ms={}",
                started.elapsed().as_millis(),
            ));
        }
    }
}

impl Drop for CaptureTiming {
    fn drop(&mut self) {
        self.record("interrupted");
    }
}

// Fixture work runs on the node control socket. Continue reading gameplay
// frames and acknowledging liveness while that separate exchange is pending.
async fn provision_while_serving(
    client: &mut oteryn_dev_client::DevClientSession,
    profile: String,
) -> TestResult<String> {
    let request = request_fixture_control(
        uuid_text(client.join_snapshot().game_session_id.as_bytes()),
        "--profile",
        profile,
    );
    tokio::pin!(request);
    loop {
        let servicing = client.service_liveness(Duration::from_millis(100));
        tokio::pin!(servicing);
        tokio::select! {
            result = &mut servicing => result?,
            result = &mut request => {
                // A liveness read may have consumed the first byte of a frame.
                // Finish that window before the next command reads the socket.
                servicing.await?;
                return result.map_err(Into::into);
            }
        }
    }
}

// The serial command loop finishes sending the preceding command's deltas
// before it can answer this read. Waiting out a quiet interval is unnecessary.
async fn quick_loot_reply_barrier(client: &mut oteryn_dev_client::DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::quick_loot as wire;
    let payload = wire::encode_quick_loot_request(&request(QuickLootAction::ReviewDestinations))
        .map_err(|error| format!("I07 Quick Loot barrier request: {error:?}"))?;
    let reply = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_QUICK_LOOT_DESTINATIONS_V1,
            wire::COMMAND_TYPE_QUICK_LOOT_DESTINATIONS,
            &payload,
        )
        .await?;
    if reply.status != CommandStatus::Accepted
        || wire::decode_quick_loot_destinations(&reply.payload).is_err()
    {
        return Err(format!("I07 Quick Loot barrier refused: {reply:?}").into());
    }
    Ok(())
}

fn request(action: QuickLootAction) -> QuickLootRequest {
    QuickLootRequest {
        action,
        corpse: None,
        selected_item: None,
        review_filters: false,
        category: None,
        recipient: None,
        recipient_id: None,
        fallback_to_main: false,
        filter_mode: None,
        filter_definition_ref: None,
    }
}

fn write_capture(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use sha2::{Digest, Sha256};
    use std::io::Write as _;
    std::fs::File::create_new(path)?.write_all(bytes)?;
    if let Some(name) = path.file_name().and_then(|name| name.to_str()) {
        let digest: String = Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        evidence(&format!("I07_CAPTURE_DIGEST file={name} sha256={digest}"));
    }
    Ok(())
}

fn write_session_wire(
    directory: &Path,
    label: &str,
    capture: oteryn_dev_client::WireCapture,
) -> TestResult {
    let (server, client) = capture.finish()?;
    write_capture(&directory.join(format!("i07-{label}-server.wire")), &server)?;
    write_capture(&directory.join(format!("i07-{label}-client.wire")), &client)?;
    Ok(())
}

fn capture_envelope(
    session: &[u8; 16],
    command_id: u64,
    server_sequence: u64,
    status: CommandStatus,
    payload: &[u8],
) -> TestResult<Vec<u8>> {
    if session[6] >> 4 != 7 || session[8] >> 6 != 2 {
        return Err("I07 capture session must be an RFC-variant UUIDv7".into());
    }
    Ok(serde_json::to_vec(&serde_json::json!({
        "command_id": command_id,
        "game_session_id": uuid_text(session),
        "payload": payload,
        "server_sequence": server_sequence,
        "status": status as u32,
    }))?)
}

#[test]
fn i07_writer_emits_exact_uuidv7_envelope() -> TestResult {
    #[derive(serde::Deserialize, Debug, PartialEq)]
    #[serde(deny_unknown_fields)]
    struct Envelope {
        command_id: u64,
        game_session_id: String,
        payload: Vec<u8>,
        server_sequence: u64,
        status: u32,
    }

    let mut session = [0; 16];
    session[6] = 0x70;
    for variant in [0x80, 0x90, 0xa0, 0xb0] {
        session[8] = variant;
        let wire = capture_envelope(&session, 4, 9, CommandStatus::Accepted, &[0, 255])?;
        let observed: Envelope = serde_json::from_slice(&wire)?;
        assert_eq!(
            observed,
            Envelope {
                command_id: 4,
                game_session_id: uuid_text(&session),
                payload: vec![0, 255],
                server_sequence: 9,
                status: 1,
            }
        );
        let json = std::str::from_utf8(&wire)?;
        for extra in [r#""command_id":4"#, r#""unexpected":0"#] {
            let invalid = format!("{{{extra},{}", &json[1..]);
            assert!(serde_json::from_str::<Envelope>(&invalid).is_err());
        }
    }
    for (version, variant) in [(0x40, 0x80), (0x70, 0x00), (0x70, 0xc0)] {
        session[6] = version;
        session[8] = variant;
        assert!(capture_envelope(&session, 4, 9, CommandStatus::Accepted, &[]).is_err());
    }
    Ok(())
}

async fn require_filters(
    database: &mut sqlx::PgConnection,
    character: &[u8; 16],
    expected_mode: bool,
    expected: &[(bool, &str)],
) -> TestResult {
    let mode: Option<bool> = sqlx::query_scalar(
        "SELECT accept_only FROM game_character_quick_loot_settings
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_optional(&mut *database)
    .await?;
    let filters: Vec<(bool, String)> = sqlx::query_as(
        "SELECT accepted, item_production_key FROM game_character_quick_loot_filters
         WHERE character_id=encode($1,'hex')::uuid ORDER BY accepted, item_production_key LIMIT 4",
    )
    .bind(character.as_slice())
    .fetch_all(database)
    .await?;
    if mode.unwrap_or(false) != expected_mode
        || !filters
            .iter()
            .map(|(accept, key)| (*accept, key.as_str()))
            .eq(expected.iter().copied())
    {
        return Err(format!(
            "I07 durable filters expected mode={expected_mode} entries={expected:?}; observed mode={mode:?} entries={filters:?}"
        ).into());
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Placement {
    item: Vec<u8>,
    key: String,
    quantity: i64,
    slot: i64,
}

#[derive(Debug, Clone, Copy)]
enum Storage {
    Corpse,
    Backpack,
    InboxPouch,
    Quiver,
}

async fn placements(
    database: &mut sqlx::PgConnection,
    storage: Storage,
    owner: &[u8],
    parent: &[u8],
) -> TestResult<Vec<Placement>> {
    let (table, ownership) = match storage {
        Storage::Corpse => ("game_item_corpse_container_entries", ""),
        Storage::Backpack => (
            "game_item_container_entries",
            "AND e.character_id=encode($2,'hex')::uuid",
        ),
        Storage::InboxPouch | Storage::Quiver => ("game_item_nested_entries", ""),
    };
    let query = format!(
        "SELECT uuid_send(i.item_instance_id), i.definition_production_key, i.quantity, e.placement_ordinal::bigint
         FROM {table} e JOIN game_item_instances i USING (item_instance_id, world_id)
         WHERE e.parent_item_instance_id=encode($1,'hex')::uuid AND i.lifecycle=1 {ownership}
         ORDER BY e.placement_ordinal LIMIT 501"
    );
    let mut query =
        sqlx::query_as::<_, (Vec<u8>, String, i64, i64)>(sqlx::AssertSqlSafe(query)).bind(parent);
    if matches!(storage, Storage::Backpack) {
        query = query.bind(owner);
    }
    let rows = query.fetch_all(database).await?;
    if rows.len() > 500 {
        return Err("I07 placement snapshot exceeded its bound".into());
    }
    Ok(rows
        .into_iter()
        .map(|(item, key, quantity, slot)| Placement {
            item,
            key,
            quantity,
            slot,
        })
        .collect())
}

async fn require_placements(
    database: &mut sqlx::PgConnection,
    storage: Storage,
    owner: &[u8],
    parent: &[u8],
    expected: &[Placement],
) -> TestResult {
    let actual = placements(database, storage, owner, parent).await?;
    if actual != expected {
        return Err(
            format!("I07 {storage:?} custody: expected={expected:?} observed={actual:?}").into(),
        );
    }
    Ok(())
}

async fn owned_containers(
    database: &mut sqlx::PgConnection,
    character: &[u8],
    world: &[u8],
) -> TestResult<([u8; 16], [u8; 16])> {
    let pouch: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT uuid_send(i.item_instance_id) FROM game_item_character_inbox_locations l
         JOIN game_item_instances i USING (item_instance_id, world_id)
         WHERE l.character_id=encode($1,'hex')::uuid AND l.world_id=encode($2,'hex')::uuid
           AND i.lifecycle=1 AND i.quantity=1 AND i.definition_production_key='oteryn:item.tibia.i23721' LIMIT 2",
    ).bind(character).bind(world).fetch_all(&mut *database).await?;
    let [pouch] = pouch.as_slice() else {
        return Err("I07 must own exactly one live Gold Pouch in the Inbox".into());
    };
    let backpack: Vec<u8> = sqlx::query_scalar(
        "SELECT uuid_send(i.item_instance_id) FROM game_item_container_slots s
         JOIN game_item_instances i USING (item_instance_id, world_id)
         WHERE s.character_id=encode($1,'hex')::uuid AND s.world_id=encode($2,'hex')::uuid
           AND i.lifecycle=1 AND i.quantity=1",
    )
    .bind(character)
    .bind(world)
    .fetch_one(database)
    .await?;
    Ok((
        pouch.as_slice().try_into()?,
        backpack.as_slice().try_into()?,
    ))
}

async fn require_retired_donor(database: &mut sqlx::PgConnection, item: &[u8]) -> TestResult {
    let state: (i16, i64) = sqlx::query_as(
        "SELECT lifecycle, quantity FROM game_item_instances
         WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(item)
    .fetch_one(database)
    .await?;
    if state != (2, 0) {
        return Err(format!("I07 merge donor remains live or nonempty: {state:?}").into());
    }
    Ok(())
}

async fn require_unassigned_pouch(
    database: &mut sqlx::PgConnection,
    character: &[u8],
    pouch: &[u8],
) -> TestResult {
    let actual: (bool, bool, Option<Vec<u8>>) = sqlx::query_as(
        "SELECT fallback_to_main, unassigned_gold_pouch, uuid_send(unassigned_container_id)
         FROM game_character_quick_loot_settings WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character)
    .fetch_one(database)
    .await?;
    if actual != (false, true, Some(pouch.to_vec())) {
        return Err(
            "I07 expected Unassigned to resolve to the exact Inbox pouch with fallback disabled"
                .into(),
        );
    }
    Ok(())
}

async fn require_routes(
    database: &mut sqlx::PgConnection,
    character: &[u8],
    pouch: &[u8],
    fallback: bool,
    accept_only: bool,
    full: bool,
    gold_to_pouch: bool,
) -> TestResult {
    let settings: (bool, bool, bool, Option<Vec<u8>>) = sqlx::query_as(
        "SELECT accept_only, fallback_to_main, unassigned_gold_pouch, uuid_send(unassigned_container_id)
         FROM game_character_quick_loot_settings WHERE character_id=encode($1,'hex')::uuid",
    ).bind(character).fetch_one(&mut *database).await?;
    let routes: Vec<(i16, bool, Option<Vec<u8>>)> = sqlx::query_as(
        "SELECT category, gold_pouch, uuid_send(container_id)
         FROM game_character_quick_loot_categories WHERE character_id=encode($1,'hex')::uuid ORDER BY category",
    ).bind(character).fetch_all(database).await?;
    let mut expected = vec![
        (0, gold_to_pouch, gold_to_pouch.then(|| pouch.to_vec())),
        (5, true, Some(pouch.to_vec())),
    ];
    if full && !accept_only {
        expected.push((10, false, None));
    }
    if settings != (accept_only, fallback, false, None) || routes != expected {
        return Err(format!(
            "I07 durable routing differs: settings={settings:?} routes={routes:?}"
        )
        .into());
    }
    Ok(())
}

// The level-2 and level-3 no-vocation anchors come from the Global client
// observations recorded in ITEM-LOOP-1, decision D1230l6226522623. The
// TibiaWiki Rookgaard formula describes a different starting profile.
fn i07_capacity_coefficients(level: i64, vocation: &str) -> Option<(u32, u32)> {
    // Profession curves use the pinned Global Formulae revision 1205374 with
    // the 200 oz Newhaven offset recorded in ITEM-LOOP-1.
    Some(match vocation {
        "none" => (2_000_u32, 56_000_u32),
        "sorcerer" | "druid" => (1_000, 59_000),
        "paladin" if level >= 8 => (2_000, 51_000),
        "knight" | "monk" if level >= 8 => (2_500, 47_000),
        "paladin" | "knight" | "monk" => (1_000, 59_000),
        _ => return None,
    })
}

fn i07_maximum_capacity(level: i64, vocation: &str) -> Option<u32> {
    let (gain, base) = i07_capacity_coefficients(level, vocation)?;
    let level = u32::try_from(level).ok().filter(|level| *level > 0)?;
    gain.checked_mul(level)?.checked_add(base)
}

async fn i07_committed_maximum_capacity(
    database: &mut sqlx::PgConnection,
    character: &[u8],
) -> TestResult<u32> {
    let (level, vocation): (i64, String) = sqlx::query_as(
        "SELECT p.level, COALESCE(b.vocation,'none')
         FROM game_character_progression_state p
         LEFT JOIN game_character_build_state b USING (character_id)
         WHERE p.character_id=encode($1,'hex')::uuid",
    )
    .bind(character)
    .fetch_one(database)
    .await?;
    let maximum = i07_maximum_capacity(level, &vocation)
        .ok_or_else(|| format!("I07 invalid capacity oracle level={level} vocation={vocation}"))?;
    let (gain, base) =
        i07_capacity_coefficients(level, &vocation).ok_or("I07 missing capacity coefficients")?;
    let source = if vocation == "none" {
        "Global_GUI_D1230l6226522623"
    } else {
        "Fandom_Formulae_rev1205374+Newhaven_offset_ITEM-LOOP-1"
    };
    evidence(&format!(
        "I07_CAPACITY_ORACLE source={source} vocation={vocation} level={level} formula_centi_oz={base}+{gain}*level expected_centi_oz={maximum}"
    ));
    Ok(maximum)
}

// Weights in centi-ounces from the item records in imports/canary/items-xml/items.xml.
fn i07_item_weight(id: u32) -> TestResult<i64> {
    match id {
        266 | 268 => Ok(270),
        2854 | 3003 => Ok(1_800),
        3031 | 3035 => Ok(10),
        3272 | 21348 | 21350 => Ok(1_500),
        3350 => Ok(3_100),
        3355 => Ok(2_200),
        3357 => Ok(12_000),
        3412 => Ok(4_000),
        3446 => Ok(80),
        3447 => Ok(70),
        3457 => Ok(3_500),
        3552 => Ok(900),
        3559 => Ok(1_800),
        3561 => Ok(2_400),
        3577 => Ok(1_300),
        3578 => Ok(520),
        3582 => Ok(2_000),
        3585 => Ok(150),
        21351 => Ok(210),
        21400 => Ok(1_400),
        34017 => Ok(500),
        35562 | 50166 => Ok(1_700),
        _ => Err(format!("I07 missing exact weight for item {id}").into()),
    }
}

fn i07_definition_weight(key: &str) -> TestResult<i64> {
    i07_item_weight(
        key.strip_prefix("oteryn:item.tibia.i")
            .ok_or_else(|| format!("I07 unexpected carried definition {key}"))?
            .parse()?,
    )
}

#[derive(Debug, Clone, Copy)]
enum CapacityCause {
    Command(u64),
    Fixture { item: u32, quantity: u32 },
}

struct CapacityAudit {
    maximum: u32,
    initial_weight: i64,
    changes: Vec<(u64, CapacityCause, i64)>,
}

impl CapacityAudit {
    async fn at_admission(
        database: &mut sqlx::PgConnection,
        character: &[u8],
        maximum: u32,
    ) -> TestResult<Self> {
        let items: Vec<(String, i64)> = sqlx::query_as(
            "WITH RECURSIVE carried(item_instance_id) AS (
                 (SELECT item_instance_id FROM game_item_container_slots
                   WHERE character_id=encode($1,'hex')::uuid
                  UNION
                  SELECT item_instance_id FROM game_character_equipment_slots
                   WHERE character_id=encode($1,'hex')::uuid)
                 UNION
                 SELECT e.item_instance_id FROM carried
                   JOIN (SELECT item_instance_id, parent_item_instance_id FROM game_item_container_entries
                         UNION ALL
                         SELECT item_instance_id, parent_item_instance_id FROM game_item_nested_entries) e
                     ON e.parent_item_instance_id=carried.item_instance_id
             ), pouch_contents AS (
                 SELECT n.item_instance_id FROM game_item_character_inbox_locations l
                   JOIN game_item_instances p ON p.item_instance_id=l.item_instance_id
                   JOIN game_item_nested_entries n ON n.parent_item_instance_id=p.item_instance_id
                  WHERE l.character_id=encode($1,'hex')::uuid
                    AND p.definition_production_key='oteryn:item.tibia.i23721'
             )
             SELECT i.definition_production_key, i.quantity::bigint
               FROM (SELECT item_instance_id FROM carried UNION ALL
                     SELECT item_instance_id FROM pouch_contents) custody
               JOIN game_item_instances i USING (item_instance_id)
              WHERE i.lifecycle=1",
        )
        .bind(character)
        .fetch_all(database)
        .await?;
        let mut initial_weight = 0;
        for (key, count) in items {
            initial_weight += i07_definition_weight(&key)? * count;
        }
        Ok(Self {
            maximum,
            initial_weight,
            changes: Vec::new(),
        })
    }

    fn record(&mut self, sequence: u64, cause: CapacityCause, weight: i64) -> TestResult {
        if weight == 0 {
            return Ok(());
        }
        if self
            .changes
            .last()
            .is_some_and(|change| change.0 > sequence)
        {
            return Err(format!(
                "I07 out-of-order capacity effect cause={cause:?} sequence={sequence}"
            )
            .into());
        }
        let identity = match cause {
            CapacityCause::Command(id) => format!("command={id}"),
            CapacityCause::Fixture { item, quantity } => {
                format!("fixture_item={item} quantity={quantity}")
            }
        };
        evidence(&format!(
            "I07_CAPACITY_EFFECT {identity} after_sequence={sequence} weight_delta={weight}"
        ));
        self.changes.push((sequence, cause, weight));
        Ok(())
    }

    fn record_fixture(&mut self, sequence: u64, item: u32, quantity: u32) -> TestResult {
        self.record(
            sequence,
            CapacityCause::Fixture { item, quantity },
            i07_item_weight(item)? * i64::from(quantity),
        )
    }
}

fn first_capacity_frame(
    client: &mut oteryn_dev_client::DevClientSession,
    audit: &CapacityAudit,
) -> TestResult<Option<(u64, u64, u32)>> {
    use oteryn_protocol_oteryn::inventory_capacity::CAPABILITY_INVENTORY_CAPACITY_V1;
    use oteryn_protocol_oteryn::world_spatial_entities::{
        DeltaSidecar, EntityFields, decode_world_spatial_entities_delta_with_sidecar,
    };
    let session = client.session_mut();
    let selected = session.selected_capabilities();
    if !selected.contains(&CAPABILITY_INVENTORY_CAPACITY_V1) {
        return Err("I07 admission omitted capacity capability".into());
    }
    let fields = EntityFields::selected(selected);
    let (_, snapshot_sequence, deltas) = session
        .world_entity_replay()
        .ok_or("I07 capacity audit has an incomplete entity delta chain")?;
    let mut first = None;
    let mut previous_free = None;
    let mut last_sequence = 0;
    let carried = u64::try_from(audit.initial_weight)?;
    let baseline = oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity::from_carried(
        u64::from(audit.maximum),
        carried,
    )
    .ok_or("I07 invalid committed admission capacity")?;
    let mut assertions =
        CapacityAssertions::new(selected, baseline, carried, snapshot_sequence + 1)?;
    let mut remaining = audit.changes.iter().peekable();
    for delta in deltas {
        let (_, _, sidecar) =
            decode_world_spatial_entities_delta_with_sidecar(&delta.payload, fields)
                .map_err(|error| format!("I07 capacity audit delta decode: {error:?}"))?;
        if let Some(DeltaSidecar::InventoryCapacity(capacity)) = sidecar {
            let mut pending: Option<CapacityChange> = None;
            let mut last_command_change = None;
            while let Some(&&(after, cause, weight)) = remaining.peek() {
                if after >= delta.server_sequence {
                    break;
                }
                remaining.next();
                let next = match cause {
                    CapacityCause::Command(id) => {
                        CapacityChange::asserted_command(after, id, weight)
                    }
                    CapacityCause::Fixture { item, quantity } => CapacityChange::from_fixture(
                        &format!("I07 item={item} quantity={quantity}"),
                        after,
                        weight,
                    )?,
                };
                if let Some(pending) = &mut pending {
                    if matches!(cause, CapacityCause::Command(_))
                        && last_command_change.is_some()
                    {
                        return Err(format!(
                            "I07 capacity at {} skipped command publication after {:?}",
                            delta.server_sequence, last_command_change
                        ).into());
                    }
                    pending.coalesce(next)?;
                } else {
                    pending = Some(next);
                }
                if let CapacityCause::Command(id) = cause {
                    last_command_change = Some((id, after));
                }
            }
            assertions.observe_delta(oteryn_protocol_oteryn::StateDeltaView {
                domain_id: oteryn_protocol_oteryn::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                base_revision: delta.base_revision,
                new_revision: delta.new_revision,
                delta_type: delta.delta_type,
                payload: &delta.payload,
                npc_purchase_attribution: None,
            }, delta.server_sequence, &mut pending)?;
            if pending.is_some() || previous_free.replace(capacity.free) == Some(capacity.free) {
                return Err(format!(
                    "I07 duplicate or premature capacity frame at {}",
                    delta.server_sequence
                )
                .into());
            }
            first.get_or_insert(delta.server_sequence);
            last_sequence = delta.server_sequence;
        }
    }
    Ok(first
        .zip(previous_free)
        .map(|(first, free)| (first, last_sequence, free)))
}

async fn await_maximum_capacity(
    client: &mut oteryn_dev_client::DevClientSession,
    audit: &CapacityAudit,
) -> TestResult {
    let expected = audit.maximum;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(6);
    loop {
        if let Some((first, _, _)) = first_capacity_frame(client, audit)? {
            evidence(&format!(
                "I07_MAXIMUM_CAPACITY_BASELINE session={} first_sequence={first} centi_ounces={expected}",
                uuid_text(client.join_snapshot().game_session_id.as_bytes())
            ));
            return Ok(());
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err("I07 no capacity frame within the admission observation window".into());
        }
        client
            .service_liveness(remaining.min(Duration::from_millis(250)))
            .await?;
    }
}

fn covers_last_capacity_change(audit: &CapacityAudit, sequence: u64) -> bool {
    audit
        .changes
        .last()
        .is_some_and(|change| sequence > change.0)
}

fn require_capacity_after(
    client: &mut oteryn_dev_client::DevClientSession,
    audit: &CapacityAudit,
    command: u64,
    reply: u64,
) -> TestResult<(u64, u32)> {
    let observed = first_capacity_frame(client, audit)?;
    require_capacity_coverage(command, reply, observed.map(|(_, sequence, _)| sequence))?;
    let (_, sequence, _) = observed.ok_or("I07 capacity publication missing")?;
    let carried = audit.initial_weight + audit.changes.iter().map(|change| change.2).sum::<i64>();
    let free = u32::try_from(i64::from(audit.maximum).saturating_sub(carried).max(0))?;
    Ok((sequence, free))
}

fn require_capacity_coverage(command: u64, reply: u64, observed: Option<u64>) -> TestResult {
    if !observed.is_some_and(|sequence| sequence > reply) {
        return Err(format!("I07 command {command} at {reply} lacks a capacity publication before the barrier (last={observed:?})").into());
    }
    Ok(())
}

#[test]
fn i07_stale_intermediate_capacity_cannot_be_coalesced() -> TestResult {
    assert!(require_capacity_coverage(3, 8, None).is_err());
    assert!(require_capacity_coverage(3, 8, Some(8)).is_err());
    require_capacity_coverage(3, 8, Some(10))
}

fn require_next_capacity(command: u64, reply_sequence: u64, observed_sequence: u64) -> TestResult {
    if reply_sequence.checked_add(1) != Some(observed_sequence) {
        return Err(format!(
            "I07 command {command} reply at {reply_sequence} did not publish capacity next (observed at {observed_sequence})"
        ).into());
    }
    Ok(())
}

async fn await_final_capacity(
    client: &mut oteryn_dev_client::DevClientSession,
    audit: &CapacityAudit,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(6);
    loop {
        if let Some((_, sequence, free)) = first_capacity_frame(client, audit)?
            && covers_last_capacity_change(audit, sequence)
        {
            evidence(&format!(
                "I07_FINAL_CAPACITY sequence={sequence} free={free}"
            ));
            return Ok(());
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err("I07 missing current free capacity after the final loot commit".into());
        }
        client
            .service_liveness(remaining.min(Duration::from_millis(100)))
            .await?;
    }
}

#[test]
fn i07_late_capacity_cannot_satisfy_command_publication() -> TestResult {
    require_next_capacity(25, 43, 44)?;
    assert!(require_next_capacity(25, 43, 45).is_err());
    assert!(require_next_capacity(25, 43, 43).is_err());
    Ok(())
}

#[test]
fn i07_capacity_oracle_covers_vocation_and_rookie_boundary() {
    assert_eq!(i07_maximum_capacity(1, "none"), Some(58_000));
    assert_eq!(i07_maximum_capacity(2, "none"), Some(60_000));
    assert_eq!(i07_maximum_capacity(3, "none"), Some(62_000));
    assert_eq!(i07_maximum_capacity(1, "sorcerer"), Some(60_000));
    assert_eq!(i07_maximum_capacity(8, "sorcerer"), Some(67_000));
    assert_eq!(i07_maximum_capacity(7, "paladin"), Some(66_000));
    assert_eq!(i07_maximum_capacity(8, "paladin"), Some(67_000));
    assert_eq!(i07_maximum_capacity(9, "paladin"), Some(69_000));
    assert_eq!(i07_maximum_capacity(0, "paladin"), None);
}

async fn place_released_picker_at_locker(
    database: &mut sqlx::PgConnection,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    from: ActorPosition,
) -> TestResult<TilePos> {
    let start = tile(from)?;
    let path = route(world, start, |at| near_locker(world, at))
        .ok_or("I07 no authored locker reachable from the picker fixture")?;
    let target = path.into_iter().try_fold(start, |at, direction| {
        destination(world, at, direction).ok_or("I07 invalid locker fixture route")
    })?;
    // This disposable fixture changes only the saved tile after verified terminal logout.
    let placed = sqlx::query(
        "UPDATE game_character_last_positions p
         SET tile_x=$3, tile_y=$4, tile_floor=$5, write_sequence=write_sequence+1
         WHERE p.character_id=encode($1,'hex')::uuid AND p.world_id=encode($2,'hex')::uuid
           AND (p.tile_x,p.tile_y,p.tile_floor)=($6,$7,$8)
           AND NOT EXISTS (SELECT 1 FROM game_durability_reconnect_sessions s
                           WHERE s.character_id=p.character_id AND s.session_state<>3)",
    )
    .bind(clients.characters[1].as_slice())
    .bind(clients.world.as_slice())
    .bind(i32::from(target.x))
    .bind(i32::from(target.y))
    .bind(-i16::from(target.floor))
    .bind(from.x)
    .bind(from.y)
    .bind(from.floor)
    .execute(database)
    .await?
    .rows_affected();
    if placed != 1 {
        return Err(
            format!("I07 locker placement expected one released picker, updated {placed}").into(),
        );
    }
    evidence(&format!(
        "FIXTURE_PLACEMENT I07 locker={target:?} from={start:?}"
    ));
    Ok(target)
}

fn capture_entity_wire(
    client: &mut oteryn_dev_client::DevClientSession,
) -> TestResult<serde_json::Value> {
    let session = client.session_mut();
    let (snapshot, sequence, deltas) = session
        .world_entity_replay()
        .ok_or("I07 original entity snapshot or complete delta chain missing")?;
    let revision = deltas
        .back()
        .map_or(snapshot.revision, |delta| delta.new_revision);
    let deltas: Vec<_> = deltas
        .iter()
        .map(|delta| {
            serde_json::json!({
                "server_sequence": delta.server_sequence,
                "base_revision": delta.base_revision,
                "new_revision": delta.new_revision,
                "delta_type": delta.delta_type,
                "payload": delta.payload.as_ref(),
            })
        })
        .collect();
    Ok(serde_json::json!({
        "game_session_id": uuid_text(session.join_snapshot().game_session_id.as_bytes()),
        "through": session.last_server_sequence(),
        "revision": revision,
        "selected": session.selected_capabilities(),
        "snapshot": {
            "domain_id": snapshot.domain_id,
            "snapshot_type": snapshot.snapshot_type,
            "revision": snapshot.revision,
            "server_sequence": sequence,
            "payload": snapshot.payload,
        },
        "deltas": deltas,
    }))
}

struct Capture<'a> {
    directory: &'a Path,
    full: bool,
    visible_top: Option<[u8; 16]>,
    gameplay_deadline: tokio::sync::watch::Receiver<tokio::time::Instant>,
    previous: (u64, u64),
    capacity: CapacityAudit,
    loot_capacity_publications: std::collections::BTreeMap<usize, (u64, u32)>,
}

impl Capture<'_> {
    async fn loot_all(
        &mut self,
        client: &mut oteryn_dev_client::DevClientSession,
        key: usize,
        east_stack: bool,
        expected: &[(&Placement, bool)],
    ) -> TestResult {
        use oteryn_protocol_oteryn::world_spatial_entities::EntityKind;
        let actor = client.world_spatial().actor_position;
        let x = actor
            .x
            .checked_add(if key == 27 { 2 } else { i32::from(east_stack) })
            .ok_or("I07 corpse tile overflow")?;
        let expected_corpse_count = match key {
            26 | 28 => 43,
            27 => 11,
            _ => 10,
        };
        // The control socket can finish before the gameplay socket publishes the last fixture corpses.
        let deadline = *self.gameplay_deadline.borrow();
        let nearby = loop {
            let observed: Vec<_> = client
                .world_entities()
                .ok_or("I07 live corpse view missing")?
                .others()
                .filter(|entity| {
                    entity.kind == EntityKind::Corpse
                        && (entity.position.x.abs_diff(actor.x) <= 1
                            || (key == 27
                                && entity.position.x == x
                                && entity.position.y == actor.y))
                        && entity.position.y.abs_diff(actor.y) <= 1
                        && entity.position.floor == actor.floor
                })
                .map(|entity| {
                    (
                        entity.position.x,
                        entity.position.y,
                        entity.entity.identity,
                        entity.entity.generation,
                    )
                })
                .collect();
            if key != 26
                || observed.len() >= expected_corpse_count
                || tokio::time::Instant::now() >= deadline
            {
                break observed;
            }
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            client
                .service_liveness(remaining.min(Duration::from_millis(100)))
                .await?;
        };
        let clicked: Vec<_> = nearby
            .iter()
            .filter(|(tile_x, tile_y, _, _)| *tile_x == x && *tile_y == actor.y)
            .collect();
        let east = actor.x.checked_add(1).ok_or("I07 corpse tile overflow")?;
        let south = actor.y.checked_add(1).ok_or("I07 corpse tile overflow")?;
        let stack_count = if matches!(key, 26 | 28) { 33 } else { 2 };
        let mut expected_tiles = vec![
            ((actor.x, actor.y), 1),
            ((east, actor.y), stack_count),
            ((east, south), 1),
        ];
        {
            for (dx, dy) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (-1, 1), (0, 1)] {
                let count = 1 + 2 * usize::from(matches!(key, 26 | 28) && (dx, dy) == (-1, 0));
                expected_tiles.push(((actor.x + dx, actor.y + dy), count));
            }
        }
        if key == 27 {
            expected_tiles.push(((x, actor.y), 1));
        }
        if nearby.len() != expected_tiles.iter().map(|(_, count)| count).sum::<usize>() {
            return Err(format!(
                "I07 probe {key} expected {expected_corpse_count} nearby corpses, saw {:?}",
                nearby
                    .iter()
                    .map(|(x, y, _, _)| (*x, *y))
                    .collect::<Vec<_>>()
            )
            .into());
        }
        for (position, count) in expected_tiles {
            if nearby
                .iter()
                .filter(|(x, y, _, _)| (*x, *y) == position)
                .count()
                != count
            {
                return Err(format!(
                    "I07 probe {key} live corpse tile {position:?} must contain {count} corpses"
                )
                .into());
            }
        }
        let anchor = clicked.last().ok_or("I07 missing selected corpse")?.2;
        if east_stack && !matches!(key, 26 | 27 | 28) && Some(anchor) != self.visible_top {
            return Err(
                "I07 the last published corpse must be the visible top of the east stack".into(),
            );
        }
        let entity_wire = capture_entity_wire(client)?;
        self.probe(
            client,
            key,
            QuickLootRequest {
                corpse: Some(anchor),
                ..request(QuickLootAction::LootAll)
            },
            expected,
        )
        .await?;
        write_capture(
            &self.directory.join(format!("i07-{key}-tile.json")),
            &serde_json::to_vec(&serde_json::json!({
                "game_session_id": uuid_text(client.join_snapshot().game_session_id.as_bytes()),
                "command_id": self.previous.0,
                "server_sequence": self.previous.1,
                "x": x, "wire": entity_wire,
            }))?,
        )?;
        Ok(())
    }

    async fn probe(
        &mut self,
        client: &mut oteryn_dev_client::DevClientSession,
        key: usize,
        request: QuickLootRequest,
        expected: &[(&Placement, bool)],
    ) -> TestResult {
        let payload = encode_quick_loot_request(&request)
            .map_err(|error| format!("I07 probe {key} cannot encode {request:?}: {error:?}"))?;
        let session = client.join_snapshot().game_session_id;
        let command = request.action.command_type();
        let capability = if command
            == oteryn_protocol_oteryn::quick_loot::COMMAND_TYPE_QUICK_LOOT_DESTINATIONS
        {
            oteryn_protocol_oteryn::quick_loot::CAPABILITY_QUICK_LOOT_DESTINATIONS_V1
        } else {
            oteryn_protocol_oteryn::quick_loot::CAPABILITY_QUICK_LOOT_V1
        };
        let started = tokio::time::Instant::now();
        let reply = client
            .session_mut()
            .gated_command(capability, command, &payload)
            .await?;
        evidence(&format!(
            "I07_CAPTURE_PROBE probe={key} elapsed_ms={}",
            started.elapsed().as_millis()
        ));
        let expected_status = if matches!(key, 19 | 20 | 25 | 27) {
            CommandStatus::Rejected
        } else {
            CommandStatus::Accepted
        };
        if reply.status != expected_status
            || client.join_snapshot().game_session_id != session
            || reply.command_id <= self.previous.0
            || reply.server_sequence <= self.previous.1
        {
            return Err(format!(
                "I07 first probe {key} {request:?} refused or misbound: request_frame={payload:02x?} {reply:?}"
            )
            .into());
        }
        self.previous = (reply.command_id, reply.server_sequence);
        if expected_status == CommandStatus::Rejected {
            let reason = if key == 19 {
                QuickLootRefusal::NotSupported
            } else {
                QuickLootRefusal::Stale
            };
            if decode_quick_loot_refusal(&reply.payload) != Ok(reason) {
                return Err(
                    format!("I07 probe {key} expected refusal {reason:?}: {reply:?}").into(),
                );
            }
        } else if request.selected_item.is_some() {
            if QuickLootClickOutcome::decode(&reply.payload) != Ok(QuickLootClickOutcome::Moved) {
                return Err(
                    format!("I07 selected Click probe {key} expected Moved: {reply:?}").into(),
                );
            }
        } else {
            let result =
                decode_quick_loot_result(&reply.payload).map_err(|error| format!("{error:?}"))?;
            if request.action == QuickLootAction::LootAll {
                let count = match key {
                    6 => 8,
                    10 | 16 | 22 => 0,
                    12 | 28 => 1,
                    29 => 28,
                    18 => 2,
                    26 => 30,
                    _ => return Err(format!("I07 unknown Loot All probe {key}").into()),
                };
                require_committed_corpses(key, result.committed_corpse_count, count)?;
            }
            let mut actual: Vec<_> = result
                .items
                .iter()
                .map(|item| (item.item.as_slice(), item.accepted))
                .collect();
            let mut expected: Vec<_> = expected
                .iter()
                .map(|(item, accepted)| (item.item.as_slice(), *accepted))
                .collect();
            if request.action == QuickLootAction::LootAll && request.corpse.is_none() {
                actual.sort_unstable();
                expected.sort_unstable();
            }
            if actual != expected {
                return Err(format!(
                    "I07 probe {key} outcomes differ: expected={expected:?} actual={actual:?}"
                )
                .into());
            }
        }
        let mut weight = 0;
        for (item, accepted) in expected {
            if *accepted {
                weight += i07_definition_weight(&item.key)? * item.quantity;
            }
        }
        self.capacity.record(
            reply.server_sequence,
            CapacityCause::Command(reply.command_id),
            weight,
        )?;
        if weight != 0 {
            if key == 28 {
                await_final_capacity(client, &self.capacity).await?;
            } else {
                quick_loot_reply_barrier(client).await?;
            }
            let publication = require_capacity_after(
                client,
                &self.capacity,
                reply.command_id,
                reply.server_sequence,
            )?;
            if self.loot_capacity_publications.insert(key, publication).is_some() {
                return Err(format!("I07 duplicate capacity evidence for probe {key}").into());
            }
        }
        if self.full
            && matches!(
                request.action,
                QuickLootAction::Click | QuickLootAction::LootAll
            )
        {
            evidence(&format!(
                "I07_FULL_ACTION action={:?} probe={key} status={:?} checked_item_outcomes={}",
                request.action,
                reply.status,
                expected.len()
            ));
        }
        {
            let directory = self.directory;
            write_capture(&directory.join(format!("i07-{key}-request.bin")), &payload)?;
            write_capture(
                &directory.join(format!("i07-{key}.json")),
                &capture_envelope(
                    session.as_bytes(),
                    reply.command_id,
                    reply.server_sequence,
                    reply.status,
                    &reply.payload,
                )?,
            )?;
        }
        Ok(())
    }
}

async fn capture_journey(clients: &SeamClients<'_>) -> TestResult {
    let directory = std::env::var_os("E2E_ALL_CAPTURE_DIR")
        .ok_or("I07 requires a fresh E2E_ALL_CAPTURE_DIR")?;
    journey(clients, Path::new(&directory), false).await
}

pub(super) fn replay_envelope(
    session: oteryn_protocol_oteryn::GameSessionId,
    response: &oteryn_dev_client::client_runtime::server_mechanic::ServerMechanicResponse,
) -> serde_json::Result<Vec<u8>> {
    serde_json::to_vec(&serde_json::json!({
        "command_id": response.command_id,
        "game_session_id": uuid_text(session.as_bytes()),
        "payload": response.payload,
        "server_sequence": response.server_sequence,
        "status": response.status as u32,
    }))
}

async fn capture_inbox(
    client: &mut oteryn_dev_client::DevClientSession,
    capture_dir: &std::path::Path,
    label: &str,
    fulfilment: [u8; 16],
) -> TestResult<(u64, u64)> {
    use oteryn_protocol_oteryn::store as store_wire;
    let inbox_request = store_wire::encode_inbox_query(None);
    let inbox_reply = client
        .session_mut()
        .gated_command(
            store_wire::CAPABILITY_STORE_V1,
            store_wire::COMMAND_TYPE_STORE_INBOX_CLAIM,
            &inbox_request,
        )
        .await?;
    let inbox_page = store_wire::decode_inbox_page(&inbox_reply.payload)
        .map_err(|error| format!("I07 Store Inbox page: {error:?}"))?;
    if inbox_reply.status != CommandStatus::Accepted
        || !inbox_page
            .entries
            .iter()
            .any(|entry| entry.item_id == 23721 && entry.fulfilment_unit_id == fulfilment)
    {
        return Err(
            "I07 authenticated Store Inbox omitted the fixture Gold Pouch fulfilment".into(),
        );
    }
    write_capture(
        &capture_dir.join(format!("i07-{label}-request.bin")),
        &inbox_request,
    )?;
    write_capture(
        &capture_dir.join(format!("i07-{label}.json")),
        &capture_envelope(
            client.join_snapshot().game_session_id.as_bytes(),
            inbox_reply.command_id,
            inbox_reply.server_sequence,
            inbox_reply.status,
            &inbox_reply.payload,
        )?,
    )?;
    Ok((inbox_reply.command_id, inbox_reply.server_sequence))
}

async fn capture_admission_restore(
    client: &mut oteryn_dev_client::DevClientSession,
    directory: &Path,
    tag: &str,
) -> TestResult<(u64, u64)> {
    use oteryn_protocol_oteryn::daily_reward::{CAPABILITY_DAILY_REWARD_V2, returner};
    if client
        .selected_capabilities()
        .contains(&CAPABILITY_DAILY_REWARD_V2)
    {
        // The shipped session starts with the Returner query when negotiated.
        let reply = client
            .session_mut()
            .gated_command(CAPABILITY_DAILY_REWARD_V2, returner::QUERY, &[])
            .await?;
        if reply.status != CommandStatus::Accepted {
            return Err(format!("I07 {tag} Returner query refused: {reply:?}").into());
        }
    }
    let session = client.join_snapshot().game_session_id;
    let restore_request = encode_quick_loot_request(
        &oteryn_protocol_oteryn::quick_loot::quick_loot_filter_review_request(),
    )
    .map_err(|error| format!("I07 restore request: {error:?}"))?;
    let restore_reply = client
        .session_mut()
        .gated_command(
            oteryn_protocol_oteryn::quick_loot::CAPABILITY_QUICK_LOOT_DESTINATIONS_V1,
            oteryn_protocol_oteryn::quick_loot::COMMAND_TYPE_QUICK_LOOT_DESTINATIONS,
            &restore_request,
        )
        .await?;
    if restore_reply.status != CommandStatus::Accepted {
        return Err(format!("I07 {tag} restore refused: {restore_reply:?}").into());
    }
    write_capture(
        &directory.join(format!("i07-{tag}-request.bin")),
        &restore_request,
    )?;
    write_capture(
        &directory.join(format!("i07-{tag}.json")),
        &capture_envelope(
            session.as_bytes(),
            restore_reply.command_id,
            restore_reply.server_sequence,
            restore_reply.status,
            &restore_reply.payload,
        )?,
    )?;

    Ok((restore_reply.command_id, restore_reply.server_sequence))
}

pub(super) async fn journey(
    clients: &SeamClients<'_>,
    capture_dir: &Path,
    full: bool,
) -> TestResult {
    let (deadline, mut updates) =
        tokio::sync::watch::channel(tokio::time::Instant::now() + Duration::from_secs(60));
    let budget = GameplayBudget { deadline };
    let journey = run_journey(clients, capture_dir, full, &budget);
    tokio::pin!(journey);
    loop {
        let remaining = updates
            .borrow_and_update()
            .saturating_duration_since(tokio::time::Instant::now());
        tokio::select! {
            biased;
            changed = updates.changed() => changed?,
            expired = verdict::indexed_timeout(remaining, std::future::pending::<TestResult>()) => {
                return Err(expired.expect_err("the pending journey timer cannot complete").into());
            }
            result = &mut journey => return result,
        }
    }
}

async fn run_journey(
    clients: &SeamClients<'_>,
    capture_dir: &Path,
    full: bool,
    budget: &GameplayBudget,
) -> TestResult {
    use sqlx::Connection as _;
    const FILTERS: [(bool, &str); 2] = [
        (false, "oteryn:item.tibia.i3577"),
        (true, "oteryn:item.tibia.i3357"),
    ];
    let mut timing = CaptureTiming::default();
    timing.enter("resolve_fixture");
    let index = provisioning::item_index()?;
    let skip_reference = provisioning::item_reference(&index, 3577)?.get();
    let gold_reference = provisioning::item_reference(&index, 3031)?.get();
    let accept_reference = provisioning::item_reference(&index, 3357)?.get();
    let dedicated = character_prep::dedicated_named_character(
        clients,
        "NODE_BOOT_I07_ACCOUNT",
        Some(if !full {
            "Quick Loot Tester"
        } else {
            "Quick Loot Full"
        }),
    )
    .await?;
    let (accounts, characters) = dedicated.replace_slot(clients, 1)?;
    let scoped = SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let clients = &scoped;
    let inbox_world = load_world(
        std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?,
        &serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    timing.enter("picker_admission");
    let mut client = connect_world(clients, 0x07).await?;
    client.session_mut().enable_extended_world_entity_replay();
    // First entry initializes durable progression before the capacity input is read.
    let maximum_capacity =
        i07_committed_maximum_capacity(&mut database, &clients.characters[1]).await?;
    let mut picker_capacity =
        CapacityAudit::at_admission(&mut database, &clients.characters[1], maximum_capacity)
            .await?;
    await_maximum_capacity(&mut client, &picker_capacity).await?;
    timing.enter("picker_grants");
    let initial_inventory = client
        .inventory()
        .ok_or("I07 starter inventory missing")?
        .clone();
    let missing: Vec<_> = [
        (3577, skip_reference),
        (3031, gold_reference),
        (3357, accept_reference),
    ]
    .into_iter()
    .filter(|(_, definition)| {
        !initial_inventory
            .entries
            .iter()
            .any(|item| item.item_definition_ref.get() == *definition)
    })
    .collect();
    for &(id, _) in &missing {
        let started = tokio::time::Instant::now();
        let before = client.session_mut().last_server_sequence();
        provision_while_serving(&mut client, format!("item-{id}-1")).await?;
        picker_capacity.record_fixture(before, id, 1)?;
        evidence(&format!("FIXTURE I07 picker definition={id} quantity=1"));
        evidence(&format!(
            "I07_CAPTURE_GRANT definition={id} elapsed_ms={}",
            started.elapsed().as_millis(),
        ));
    }
    timing.enter("picker_logout");
    let picker_seed_session = client.join_snapshot().game_session_id;
    let picker_seed_position = client.world_spatial().actor_position;
    // Fixture completion and its optional inventory publication arrive on different sockets.
    // Correlate both queued and late publications with the exact explicitly granted inputs.
    let mut events = client.take_events();
    events.extend(logout_events(&mut client, &mut database, &picker_capacity).await?);
    let mut published = 0;
    for event in events {
        if let oteryn_dev_client::SessionEvent::Inventory(delta) = event {
            let inventory = delta.value;
            let added = inventory
                .entries
                .len()
                .saturating_sub(initial_inventory.entries.len());
            if added <= published
                || added > missing.len()
                || inventory.main_backpack != initial_inventory.main_backpack
                || inventory.equipment != initial_inventory.equipment
                || inventory.entries[added..] != initial_inventory.entries
                || !inventory.entries[..added]
                    .iter()
                    .map(|entry| (entry.item_definition_ref.get(), entry.count.get()))
                    .eq(missing[..added]
                        .iter()
                        .rev()
                        .map(|&(_, definition)| (definition, 1)))
            {
                return Err(
                    format!("I07 unexpected picker grant publication: {inventory:?}").into(),
                );
            }
            published = added;
        } else if logout_custody_event(&event) {
            return Err(format!("I07 picker grants changed unrelated custody: {event:?}").into());
        }
    }
    drop(client);
    timing.enter("locker_placement");
    let locker =
        place_released_picker_at_locker(&mut database, clients, &inbox_world, picker_seed_position)
            .await?;
    timing.enter("loot_admission");
    let loot_wire = oteryn_dev_client::WireCapture::default();
    let mut client = connect_character_with_capture(clients, 0x07, 1, Some(&loot_wire)).await?;
    if !client
        .selected_capabilities()
        .contains(&CAPABILITY_QUICK_LOOT_CORPSE_COUNT_V1)
    {
        return Err("I07 loot admission did not negotiate capability 672".into());
    }
    client.session_mut().enable_extended_world_entity_replay();
    let loot_capacity =
        CapacityAudit::at_admission(&mut database, &clients.characters[1], maximum_capacity)
            .await?;
    await_maximum_capacity(&mut client, &loot_capacity).await?;
    if client.join_snapshot().game_session_id == picker_seed_session {
        return Err("I07 picker inventory admission reused its provisioning session".into());
    }
    let picker_inventory = client
        .inventory()
        .ok_or("I07 picker relog inventory missing")?;
    let expected_picker_entries = missing
        .iter()
        .rev()
        .map(|&(_, definition)| (definition, 1))
        .chain(
            initial_inventory
                .entries
                .iter()
                .map(|entry| (entry.item_definition_ref.get(), entry.count.get())),
        );
    if !picker_inventory
        .entries
        .iter()
        .map(|entry| (entry.item_definition_ref.get(), entry.count.get()))
        .eq(expected_picker_entries)
    {
        return Err(
            "I07 picker relog inventory differs from the exact grant and baseline entries".into(),
        );
    }
    let admitted_position = client.world_spatial().actor_position;
    if tile(admitted_position)? != locker {
        return Err("I07 loot admission did not restore the exact locker fixture tile".into());
    }
    timing.enter("inbox_baseline");
    let gold_before = inbox(&depot_search(&mut client, 3031).await?);
    let platinum_before = inbox(&depot_search(&mut client, 3035).await?);
    require_inbox_total(3031, gold_before, 0)?;
    require_inbox_total(3035, platinum_before, 0)?;
    evidence(&format!(
        "FIXTURE_PLACEMENT I07 loot_anchor={admitted_position:?} near_depot=true"
    ));
    timing.enter("loot_provisioning");
    let provisioning_log = provision_while_serving(&mut client, "i07-loot-full".into()).await?;
    if !provisioning_log.is_empty() {
        evidence(&provisioning_log);
    }
    budget.begin_phase(Duration::from_secs(if full { 45 } else { 30 }));
    timing.enter("fixture_readback");
    evidence("FIXTURE I07 premium=granted purpose=category_prerequisite");
    let character = &clients.characters[1];
    require_filters(&mut database, character, false, &[]).await?;
    let settings_exist: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM game_character_quick_loot_settings
         WHERE character_id=encode($1,'hex')::uuid)",
    )
    .bind(character.as_slice())
    .fetch_one(&mut database)
    .await?;
    if settings_exist {
        return Err("I07 dedicated character already has quick-loot settings".into());
    }
    let mut skip = request(QuickLootAction::FilterAdd);
    skip.filter_mode = Some(QuickLootFilterMode::Skip);
    skip.filter_definition_ref = Some(skip_reference);
    let mut accept = request(QuickLootAction::FilterAdd);
    accept.filter_mode = Some(QuickLootFilterMode::Accept);
    accept.filter_definition_ref = Some(accept_reference);
    let (pouch, backpack) = owned_containers(&mut database, character, &clients.world).await?;
    let deliveries: Vec<String> = sqlx::query_scalar(
        "SELECT fulfilment_unit_id FROM store_delivery_receipts
         WHERE character_id=encode($1,'hex')::uuid AND item_instance_id=encode($2,'hex')::uuid
           AND world_id=encode($3,'hex')::uuid AND result='COMMITTED' LIMIT 2",
    )
    .bind(character.as_slice())
    .bind(pouch.as_slice())
    .bind(clients.world.as_slice())
    .fetch_all(&mut database)
    .await?;
    let [delivery] = deliveries.as_slice() else {
        return Err("I07 expected one committed Store delivery for its Inbox pouch".into());
    };
    let fulfilment = *sqlx::types::Uuid::parse_str(delivery)?.as_bytes();
    if fulfilment == pouch {
        return Err("I07 fulfilment and item instance identifiers must be distinct".into());
    }
    evidence("FIXTURE I07 pouch=store_inbox fulfilment_id=distinct_from_item");

    let cell = |x: i32, y: i32| {
        [
            x.to_be_bytes().as_slice(),
            y.to_be_bytes().as_slice(),
            admitted_position.floor.to_be_bytes().as_slice(),
        ]
        .concat()
    };
    let on_tile = cell(admitted_position.x, admitted_position.y);
    let adjacent = cell(
        admitted_position
            .x
            .checked_add(1)
            .ok_or("I07 adjacent tile overflow")?,
        admitted_position.y,
    );
    let diagonal = cell(
        admitted_position
            .x
            .checked_add(1)
            .ok_or("I07 diagonal tile overflow")?,
        admitted_position
            .y
            .checked_add(1)
            .ok_or("I07 diagonal tile overflow")?,
    );
    let corpses: Vec<(Vec<u8>, Vec<u8>)> = sqlx::query_as(
        "SELECT uuid_send(r.item_instance_id), g.spatial_position FROM game_item_mint_receipts r
         JOIN game_item_ground_locations g USING (item_instance_id)
         WHERE death_world_id=encode($1,'hex')::uuid AND death_channel_id=encode($2,'hex')::uuid
           AND death_scope_ownership_generation=$3::text::numeric
           AND corpse_top_damage_character_id=encode($4,'hex')::uuid
           AND loot_table_production_key='oteryn:qualification.i07.loot'
           AND loot_purpose_key='CORPSE_MATERIALIZATION' AND draw_ordinal=0
           AND g.spatial_position=ANY($5)
         ORDER BY g.spatial_position, r.item_instance_id
         LIMIT 5",
    )
    .bind(clients.world.as_slice())
    .bind(clients.channel.as_slice())
    .bind(clients.scope_generation.to_string())
    .bind(character.as_slice())
    .bind(vec![on_tile.clone(), adjacent.clone(), diagonal.clone()])
    .fetch_all(&mut database)
    .await?;
    let [
        (corpse, primary_cell),
        (adjacent_a, cell_a),
        (adjacent_b, cell_b),
        (diagonal_corpse, diagonal_cell),
    ] = corpses.as_slice()
    else {
        return Err("I07 requires exactly four nearby fixture corpses".into());
    };
    if primary_cell != &on_tile
        || cell_a != &adjacent
        || cell_b != &adjacent
        || diagonal_cell != &diagonal
    {
        return Err("I07 requires a primary corpse, two corpses stacked one tile east, and a diagonal corpse".into());
    }
    let before = placements(&mut database, Storage::Corpse, character, corpse).await?;
    let a = placements(&mut database, Storage::Corpse, character, adjacent_a).await?;
    let b = placements(&mut database, Storage::Corpse, character, adjacent_b).await?;
    let (stacked, stacked_before, listed_corpse, listed_before) = if a
        .first()
        .is_some_and(|entry| entry.key == "oteryn:item.tibia.i3578")
    {
        (adjacent_a, a, adjacent_b, b)
    } else {
        (adjacent_b, b, adjacent_a, a)
    };
    let diagonal_before =
        placements(&mut database, Storage::Corpse, character, diagonal_corpse).await?;
    let ([coin, armor, filtered, spare], [other, bottom_food], [listed, top_food], [diagonal_coin]) = (
        before.as_slice(),
        stacked_before.as_slice(),
        listed_before.as_slice(),
        diagonal_before.as_slice(),
    ) else {
        return Err("I07 fixture corpse count differs".into());
    };
    let mut boundary = Vec::new();
    {
        let ring = (-2_i32..=2)
            .flat_map(|dx| (-2_i32..=2).map(move |dy| (dx, dy)))
            .filter(|(dx, dy)| dx.abs().max(dy.abs()) == 2);
        let neighbors = [(-1, -1), (0, -1), (1, -1), (-1, 0), (-1, 1), (0, 1)];
        for (dx, dy) in neighbors.into_iter().chain(ring) {
            let position = cell(admitted_position.x + dx, admitted_position.y + dy);
            let ids: Vec<Vec<u8>> = sqlx::query_scalar(
                "SELECT uuid_send(r.item_instance_id) FROM game_item_mint_receipts r
                 JOIN game_item_ground_locations g USING (item_instance_id)
                 WHERE death_world_id=encode($1,'hex')::uuid AND death_channel_id=encode($2,'hex')::uuid
                   AND death_scope_ownership_generation=$3::text::numeric
                   AND corpse_top_damage_character_id=encode($4,'hex')::uuid
                   AND loot_table_production_key='oteryn:qualification.i07.loot'
                   AND loot_purpose_key='CORPSE_MATERIALIZATION' AND draw_ordinal=0
                   AND g.spatial_position=$5 LIMIT 2",
            )
            .bind(clients.world.as_slice()).bind(clients.channel.as_slice())
            .bind(clients.scope_generation.to_string()).bind(character.as_slice()).bind(position)
            .fetch_all(&mut database).await?;
            let [id] = ids.as_slice() else {
                return Err("I07 expected exactly one corpse on each boundary tile".into());
            };
            let contents = placements(&mut database, Storage::Corpse, character, id).await?;
            let [item] = contents.as_slice() else {
                return Err("I07 boundary corpse must contain one gold stack".into());
            };
            if item.key != "oteryn:item.tibia.i3031" || item.quantity != 1 || item.slot != 1 {
                return Err("I07 boundary coin fixture differs".into());
            }
            boundary.push((id.clone(), item.clone(), dx.abs().max(dy.abs()) < 2));
        }
    }
    evidence(if full {
        "I07_FULL_INPUT corpses=26 east_stack=2 diagonal=1 source=qualification_fixture"
    } else {
        "FIXTURE I07.client corpses=26 east_stack=2 diagonal=1 source=qualification_fixture"
    });
    if !before
        .iter()
        .chain(&stacked_before)
        .chain(&listed_before)
        .chain(&diagonal_before)
        .map(|row| (row.key.as_str(), row.quantity, row.slot))
        .eq([
            ("oteryn:item.tibia.i3031", 7, 1),
            ("oteryn:item.tibia.i3357", 1, 2),
            ("oteryn:item.tibia.i3577", 1, 3),
            ("oteryn:item.tibia.i3577", 1, 4),
            ("oteryn:item.tibia.i3578", 1, 1),
            ("oteryn:item.tibia.i3582", 1, 2),
            ("oteryn:item.tibia.i3577", 1, 1),
            ("oteryn:item.tibia.i3585", 1, 2),
            ("oteryn:item.tibia.i3031", 3, 1),
        ])
    {
        return Err("I07 fixture item definition, count or slot differs".into());
    }
    // The fixture publishes the Skip-listed corpse after the food corpse.
    // The most recently published corpse must be traversed first.
    let east_outcomes = |moved| {
        [
            (listed, false),
            (top_food, moved),
            (other, moved),
            (bottom_food, moved),
        ]
    };
    let picker_inventory = client
        .inventory()
        .ok_or("I07 admitted picker inventory missing")?;
    let mut picker_handles = Vec::new();
    for (id, definition) in [
        (3577, skip_reference),
        (3031, gold_reference),
        (3357, accept_reference),
    ] {
        let mut entries = picker_inventory
            .entries
            .iter()
            .filter(|entry| entry.item_definition_ref.get() == definition);
        let entry = entries
            .next()
            .ok_or("I07 live backpack lacks a filter picker item")?;
        if missing.iter().any(|&(_, granted)| granted == definition) {
            if entry.count.get() != 1 || entries.next().is_some() {
                return Err(format!(
                    "I07 picker fixture produced ambiguous definition {definition}"
                )
                .into());
            }
            picker_handles.push((id, entry.handle));
        }
    }
    let picker_snapshot = client
        .session_mut()
        .admission_snapshot(oteryn_protocol_oteryn::item_view::STATE_DOMAIN_CHARACTER_INVENTORY)
        .ok_or("I07 picker inventory admission payload missing")?;
    let picker_payload = picker_snapshot.payload.to_vec();
    write_capture(
        &capture_dir.join("i07-picker-inventory.json"),
        &serde_json::to_vec(&serde_json::json!({
            "game_session_id": uuid_text(client.join_snapshot().game_session_id.as_bytes()),
            "payload": picker_payload,
        }))?,
    )?;
    let mut expected_backpack =
        placements(&mut database, Storage::Backpack, character, &backpack).await?;
    require_placements(&mut database, Storage::InboxPouch, character, &pouch, &[]).await?;
    let picker_keys: Vec<_> = missing
        .iter()
        .map(|(id, _)| format!("oteryn:item.tibia.i{id}"))
        .collect();
    let seeded_count = expected_backpack.len();
    expected_backpack.retain(|item| !picker_keys.contains(&item.key));
    if expected_backpack.len() + picker_keys.len() != seeded_count {
        return Err("I07 picker fixture custody differs from granted inputs".into());
    }
    let mut bag_armor = armor.clone();
    bag_armor.slot = expected_backpack.last().map_or(1, |item| item.slot + 1);
    let mut nearby_coins = vec![
        (corpse.as_slice(), coin),
        (diagonal_corpse.as_slice(), diagonal_coin),
    ];
    nearby_coins.extend(
        boundary
            .iter()
            .filter(|(_, _, inside)| *inside)
            .map(|(id, item, _)| (id.as_slice(), item)),
    );
    nearby_coins.sort_unstable_by_key(|(id, _)| *id);
    let mut pouch_coin = nearby_coins[0].1.clone();
    pouch_coin.quantity = nearby_coins.iter().map(|(_, item)| item.quantity).sum();
    pouch_coin.slot = 1;
    let mut expected_pouch = vec![pouch_coin];
    let expected_filters = [FILTERS[0], (true, "oteryn:item.tibia.i3031"), FILTERS[1]];
    let original_session = client.join_snapshot().game_session_id;
    let session = uuid_text(original_session.as_bytes());
    let inbox_identity = capture_inbox(&mut client, capture_dir, "inbox", fulfilment).await?;
    let mut capture = Capture {
        directory: capture_dir,
        full,
        visible_top: None,
        gameplay_deadline: budget.deadline.subscribe(),
        previous: inbox_identity,
        capacity: loot_capacity,
        loot_capacity_publications: Default::default(),
    };
    let route = |category, recipient, recipient_id, fallback_to_main| QuickLootRequest {
        category,
        recipient: Some(recipient),
        recipient_id,
        fallback_to_main,
        ..request(QuickLootAction::AssignLoot)
    };
    let armor_route = |fallback| {
        route(
            Some(QuickLootCategory::Armor),
            QuickLootRecipient::GoldPouch,
            Some(fulfilment),
            fallback,
        )
    };
    let gold_route = route(
        Some(QuickLootCategory::Gold),
        QuickLootRecipient::GoldPouch,
        Some(fulfilment),
        false,
    );
    let unassigned = route(None, QuickLootRecipient::MainContainer, None, false);

    timing.enter("initial_loot_commands");
    capture.probe(&mut client, 1, skip, &[]).await?;
    require_filters(&mut database, character, false, &FILTERS[..1]).await?;
    capture
        .probe(
            &mut client,
            2,
            QuickLootRequest {
                filter_definition_ref: Some(gold_reference),
                ..accept
            },
            &[],
        )
        .await?;
    require_filters(&mut database, character, true, &expected_filters[..2]).await?;
    let unassigned_pouch = route(None, QuickLootRecipient::GoldPouch, Some(fulfilment), false);
    capture.probe(&mut client, 3, unassigned_pouch, &[]).await?;
    let (fallback, assigned, recipient): (bool, bool, Option<Vec<u8>>) = sqlx::query_as(
        "SELECT fallback_to_main, unassigned_gold_pouch, uuid_send(unassigned_container_id)
         FROM game_character_quick_loot_settings WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_one(&mut database)
    .await?;
    if (fallback, assigned, recipient.as_deref()) != (false, true, Some(pouch.as_slice())) {
        return Err("I07 Initial Unassigned assignment did not persist the exact pouch".into());
    }
    evidence("I07_UNASSIGNED_ASSIGNMENT initial=true recipient=exact_inbox_pouch fallback=false");
    capture.probe(&mut client, 4, gold_route, &[]).await?;
    let gold_target: (bool, Option<Vec<u8>>) = sqlx::query_as(
        "SELECT gold_pouch, uuid_send(container_id) FROM game_character_quick_loot_categories
         WHERE character_id=encode($1,'hex')::uuid AND category=0",
    )
    .bind(character.as_slice())
    .fetch_one(&mut database)
    .await?;
    if gold_target != (true, Some(pouch.to_vec())) {
        return Err("I07 Gold assignment did not resolve its fulfilment to the exact pouch".into());
    }
    evidence("I07_POUCH_ASSIGNMENT wire=fulfilment_id stored=exact_item_instance");
    // Restore a distinct Unassigned route before testing Gold transfer.
    capture.probe(&mut client, 5, unassigned, &[]).await?;
    let unassigned_state: (bool, bool, Option<Vec<u8>>) = sqlx::query_as(
        "SELECT fallback_to_main, unassigned_gold_pouch, uuid_send(unassigned_container_id)
         FROM game_character_quick_loot_settings WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_one(&mut database)
    .await?;
    if unassigned_state != (false, false, None) {
        return Err(
            "I07 Gold isolation: Unassigned still points at a container before transfer".into(),
        );
    }
    evidence("I07_GOLD_ISOLATION unassigned=main fallback=off before_transfer=true");
    let nearby_outcomes = nearby_coins
        .iter()
        .map(|(_, item)| (*item, true))
        .chain([
            (armor, false),
            (filtered, false),
            (spare, false),
            (listed, false),
            (other, false),
            (top_food, false),
            (bottom_food, false),
        ])
        .collect::<Vec<_>>();
    capture
        .probe(
            &mut client,
            6,
            request(QuickLootAction::LootAll),
            &nearby_outcomes,
        )
        .await?;
    for (id, item, inside) in &boundary {
        require_placements(
            &mut database,
            Storage::Corpse,
            character,
            id,
            if *inside {
                &[]
            } else {
                std::slice::from_ref(item)
            },
        )
        .await?;
    }
    evidence("I07_NEARBY_BOUNDARY checked_tiles=9 outside_sentinel=retained");
    require_placements(
        &mut database,
        Storage::InboxPouch,
        character,
        &pouch,
        &expected_pouch,
    )
    .await?;
    for (_, donor) in &nearby_coins[1..] {
        require_retired_donor(&mut database, &donor.item).await?;
    }
    require_placements(
        &mut database,
        Storage::Corpse,
        character,
        diagonal_corpse,
        &[],
    )
    .await?;
    evidence(&format!(
        "I07_LOOT_CUSTODY category=gold exact_coins={} destination=inbox_pouch diagonal_transferred=true",
        expected_pouch[0].quantity,
    ));

    // Reset Gold to main before exercising Equipment, so misclassifying armor as Gold fails.
    let gold_main = route(
        Some(QuickLootCategory::Gold),
        QuickLootRecipient::MainContainer,
        None,
        false,
    );
    capture.probe(&mut client, 7, gold_main, &[]).await?;
    capture
        .probe(&mut client, 8, armor_route(false), &[])
        .await?;
    capture.probe(&mut client, 9, accept, &[]).await?;
    // Remove the three temporary picker inputs before the capacity-sensitive transfer.
    let discard = oteryn_protocol_oteryn::item_view::WorldTilePosition {
        x: admitted_position.x,
        y: admitted_position.y,
        floor: admitted_position.floor,
    };
    quick_loot_reply_barrier(&mut client).await?;
    require_no_logout_custody(client.take_events())?;
    let mut expected_inventory = client
        .inventory()
        .ok_or("I07 picker discard missing prior inventory")?
        .clone();
    for (id, source) in picker_handles {
        let previous_len = expected_inventory.entries.len();
        expected_inventory
            .entries
            .retain(|entry| entry.handle != source);
        if expected_inventory.entries.len() + 1 != previous_len {
            return Err(format!("I07 missing exact picker discard handle {source:?}").into());
        }
        // The counted move returns at its correlated result without another read.
        let command_id = client.session_mut().next_command_id();
        let moved = client
            .session_mut()
            .move_item_counted(oteryn_dev_client::client_runtime::inventory::MoveRequest {
                source,
                destination: oteryn_dev_client::ItemMoveDestination::Ground(discard),
                count: None,
            })
            .await?;
        if moved.outcome != oteryn_dev_client::ItemMoveOutcome::Moved {
            return Err(format!("I07 first picker fixture discard refused: {moved:?}").into());
        }
        let reply_sequence = client.session_mut().last_server_sequence();
        capture.capacity.record(
            reply_sequence,
            CapacityCause::Command(command_id),
            -i07_item_weight(id)?,
        )?;
        quick_loot_reply_barrier(&mut client).await?;
        let mut published = false;
        for event in client.take_events() {
            match event {
                oteryn_dev_client::SessionEvent::Inventory(delta)
                    if !published
                        && delta.server_sequence == reply_sequence + 1
                        && delta.value == expected_inventory =>
                {
                    published = true;
                }
                _ if logout_custody_event(&event) => {
                    return Err(format!(
                        "I07 picker discard command={command_id} reply={reply_sequence} unexpected custody: {event:?}"
                    ).into());
                }
                _ => {}
            }
        }
        if !published {
            return Err(format!(
                "I07 picker discard command={command_id} reply={reply_sequence} omitted exact inventory"
            ).into());
        }
    }
    require_placements(
        &mut database,
        Storage::Backpack,
        character,
        &backpack,
        &expected_backpack,
    )
    .await?;
    evidence("FIXTURE I07 picker inputs=discarded backpack=exact_starter_custody");
    require_filters(&mut database, character, true, &expected_filters).await?;
    require_routes(&mut database, character, &pouch, false, true, full, false).await?;
    capture
        .loot_all(
            &mut client,
            10,
            false,
            &[(armor, false), (filtered, false), (spare, false)],
        )
        .await?;
    let remaining = [armor.clone(), filtered.clone(), spare.clone()];
    require_placements(
        &mut database,
        Storage::Corpse,
        character,
        corpse,
        &remaining,
    )
    .await?;
    require_placements(
        &mut database,
        Storage::Corpse,
        character,
        stacked,
        &stacked_before,
    )
    .await?;
    require_placements(
        &mut database,
        Storage::InboxPouch,
        character,
        &pouch,
        &expected_pouch,
    )
    .await?;
    require_placements(
        &mut database,
        Storage::Backpack,
        character,
        &backpack,
        &expected_backpack,
    )
    .await?;
    evidence(
        "I07_LOOT_CUSTODY fallback=off category=equipment armor=refused unassigned=main stacked=retained",
    );

    capture
        .probe(&mut client, 11, armor_route(true), &[])
        .await?;
    require_routes(&mut database, character, &pouch, true, true, full, false).await?;
    let quiver = if full {
        Some(
            exercise_quiver(
                &mut client,
                &mut database,
                character,
                &backpack,
                &mut capture.capacity,
            )
            .await?,
        )
    } else {
        None
    };
    timing.enter("loot_logout");
    require_logout(&mut client, &mut database, &capture.capacity).await?;
    drop(client);
    write_session_wire(capture_dir, "loot", loot_wire)?;
    timing.enter("relog_admission");
    let relog_wire = oteryn_dev_client::WireCapture::default();
    let mut fresh = connect_character_with_capture(clients, 0x07, 1, Some(&relog_wire)).await?;
    if !fresh
        .selected_capabilities()
        .contains(&CAPABILITY_QUICK_LOOT_CORPSE_COUNT_V1)
    {
        return Err("I07 relog did not negotiate capability 672".into());
    }
    fresh.session_mut().enable_extended_world_entity_replay();
    capture.capacity =
        CapacityAudit::at_admission(&mut database, character, maximum_capacity).await?;
    await_maximum_capacity(&mut fresh, &capture.capacity).await?;
    timing.enter("relog_loot_commands");
    if fresh.world_spatial().actor_position != admitted_position {
        return Err("I07 relog changed the locker-side loot anchor".into());
    }
    let fresh_session = fresh.join_snapshot().game_session_id;
    if fresh_session == original_session
        || owned_containers(&mut database, character, &clients.world).await? != (pouch, backpack)
    {
        return Err("I07 relog changed the original Inbox pouch or equipped backpack custody, or reused a session".into());
    }
    if let Some((quiver, ammunition)) = &quiver {
        require_quiver(&mut database, character, quiver, ammunition).await?;
    }
    require_filters(&mut database, character, true, &expected_filters).await?;
    require_routes(&mut database, character, &pouch, true, true, full, false).await?;
    require_placements(
        &mut database,
        Storage::Corpse,
        character,
        corpse,
        &remaining,
    )
    .await?;
    require_placements(
        &mut database,
        Storage::Corpse,
        character,
        stacked,
        &stacked_before,
    )
    .await?;
    require_placements(
        &mut database,
        Storage::InboxPouch,
        character,
        &pouch,
        &expected_pouch,
    )
    .await?;
    require_placements(
        &mut database,
        Storage::Backpack,
        character,
        &backpack,
        &expected_backpack,
    )
    .await?;
    capture_admission_restore(&mut fresh, capture_dir, "relog-restore").await?;
    capture.previous = capture_inbox(&mut fresh, capture_dir, "relog-inbox", fulfilment).await?;
    require_no_logout_custody(fresh.take_events())?;
    let before_armor = fresh
        .inventory()
        .ok_or("I07 inventory before probe 12 absent")?
        .clone();
    capture
        .loot_all(
            &mut fresh,
            12,
            false,
            &[(armor, true), (filtered, false), (spare, false)],
        )
        .await?;
    expected_backpack.push(bag_armor);
    let armor_contents = expected_inventory_contents(&index, &expected_backpack)?;
    let armor_inventory_sequence = assert_probe_12_inventory(
        fresh.take_events(),
        capture.previous.1,
        &before_armor,
        &armor_contents,
    )?;
    require_placements(
        &mut database,
        Storage::Corpse,
        character,
        corpse,
        &[filtered.clone(), spare.clone()],
    )
    .await?;
    require_placements(
        &mut database,
        Storage::Corpse,
        character,
        stacked,
        &stacked_before,
    )
    .await?;
    require_placements(
        &mut database,
        Storage::InboxPouch,
        character,
        &pouch,
        &expected_pouch,
    )
    .await?;
    require_placements(
        &mut database,
        Storage::Backpack,
        character,
        &backpack,
        &expected_backpack,
    )
    .await?;
    evidence(
        "I07_LOOT_CUSTODY fallback=on relog=true armor=backpack filtered=corpse stacked=retained",
    );

    timing.enter("corpse_commands");
    fresh.session_mut().enable_open_container_replay();
    // Manual click bypasses the active Accept filter and targets only this corpse.
    let (corpse_entity, corpse_handle, selected, sibling, opened, primary_use_sequence) =
        open_primary_corpse(&mut fresh, skip_reference).await?;
    let primary_entity_wire = capture_entity_wire(&mut fresh)?;
    let click = QuickLootRequest {
        corpse: Some(corpse_entity.entity.identity),
        selected_item: Some(selected),
        ..request(QuickLootAction::Click)
    };
    capture
        .probe(&mut fresh, 13, click, &[(filtered, true)])
        .await?;
    let after_click = require_corpse_view(&mut fresh, corpse_handle, &[sibling]).await?;
    let opened_capture = captured_container(&mut fresh, &opened)?;
    let clicked_capture = captured_container(&mut fresh, &after_click)?;
    evidence("I07_HANDLE_CLICK status=moved corpse_view_delta=exact_sibling");
    let mut bag_filtered = filtered.clone();
    bag_filtered.slot = expected_backpack
        .last()
        .ok_or("I07 backpack lost armor")?
        .slot
        + 1;
    expected_backpack.push(bag_filtered);
    require_placements(
        &mut database,
        Storage::Corpse,
        character,
        corpse,
        std::slice::from_ref(spare),
    )
    .await?;
    require_placements(
        &mut database,
        Storage::Corpse,
        character,
        stacked,
        &stacked_before,
    )
    .await?;
    require_placements(
        &mut database,
        Storage::Backpack,
        character,
        &backpack,
        &expected_backpack,
    )
    .await?;
    require_placements(
        &mut database,
        Storage::InboxPouch,
        character,
        &pouch,
        &expected_pouch,
    )
    .await?;
    // Route the otherwise unclassified food to the coin-only pouch with fallback off.
    // Ignoring this assignment would silently move it to the default backpack.
    capture
        .probe(
            &mut fresh,
            14,
            QuickLootRequest {
                filter_mode: Some(QuickLootFilterMode::Skip),
                ..request(QuickLootAction::FilterSelect)
            },
            &[],
        )
        .await?;
    require_filters(&mut database, character, false, &expected_filters).await?;
    // Spatial corpse identities name actor projections, not durable item UUIDs.
    // Open exactly the native top candidate and independently identify it by the
    // fixture's unique listed item before using it as the source.
    let position = fresh.world_spatial().actor_position;
    let east_x = position.x.checked_add(1).ok_or("I07 east tile overflow")?;
    let visible_top = fresh
        .world_entities()
        .ok_or("I07 east stack unavailable")?
        .others()
        .filter(|entity| {
            entity.kind == oteryn_protocol_oteryn::world_spatial_entities::EntityKind::Corpse
                && entity.position.x == east_x
                && entity.position.y == position.y
                && entity.position.floor == position.floor
        })
        .map(|entity| entity.entity.identity)
        .last()
        .ok_or("I07 east stack has no top corpse")?;
    open_foreign_corpse(
        &mut fresh,
        visible_top,
        &[
            skip_reference,
            provisioning::item_reference(&index, 3585)?.get(),
        ],
    )
    .await?;
    capture.visible_top = Some(visible_top);
    if full {
        capture.probe(&mut fresh, 21, unassigned_pouch, &[]).await?;
        require_unassigned_pouch(&mut database, character, &pouch).await?;
        capture
            .loot_all(&mut fresh, 22, true, &east_outcomes(false))
            .await?;
        require_placements(
            &mut database,
            Storage::Corpse,
            character,
            listed_corpse,
            &listed_before,
        )
        .await?;
        require_placements(
            &mut database,
            Storage::Corpse,
            character,
            stacked,
            &stacked_before,
        )
        .await?;
        require_placements(
            &mut database,
            Storage::Backpack,
            character,
            &backpack,
            &expected_backpack,
        )
        .await?;
        capture
            .probe(
                &mut fresh,
                23,
                route(None, QuickLootRecipient::MainContainer, None, false),
                &[],
            )
            .await?;
        evidence("I07_FULL_UNASSIGNED_TRANSFER destination=exact_pouch food=retained fallback=off");
    }
    let late_pouch = if full {
        route(
            Some(QuickLootCategory::Food),
            QuickLootRecipient::GoldPouch,
            Some(fulfilment),
            false,
        )
    } else {
        unassigned_pouch
    };
    capture.probe(&mut fresh, 15, late_pouch, &[]).await?;
    if full {
        let food: (bool, Option<Vec<u8>>) = sqlx::query_as(
            "SELECT gold_pouch, uuid_send(container_id)
             FROM game_character_quick_loot_categories
             WHERE character_id=encode($1,'hex')::uuid AND category=10",
        )
        .bind(character.as_slice())
        .fetch_one(&mut database)
        .await?;
        let unassigned_to_pouch: bool = sqlx::query_scalar(
            "SELECT unassigned_gold_pouch FROM game_character_quick_loot_settings
             WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(character.as_slice())
        .fetch_one(&mut database)
        .await?;
        if food != (true, Some(pouch.to_vec())) || unassigned_to_pouch {
            return Err("I07 full expected a Food-only route to the exact Gold Pouch".into());
        }
    } else {
        require_unassigned_pouch(&mut database, character, &pouch).await?;
    }
    capture
        .loot_all(&mut fresh, 16, true, &east_outcomes(false))
        .await?;
    require_placements(
        &mut database,
        Storage::Corpse,
        character,
        listed_corpse,
        &listed_before,
    )
    .await?;
    require_placements(
        &mut database,
        Storage::Corpse,
        character,
        stacked,
        &stacked_before,
    )
    .await?;
    require_placements(
        &mut database,
        Storage::Backpack,
        character,
        &backpack,
        &expected_backpack,
    )
    .await?;
    let late_main = if full {
        route(
            Some(QuickLootCategory::Food),
            QuickLootRecipient::MainContainer,
            None,
            false,
        )
    } else {
        unassigned
    };
    capture.probe(&mut fresh, 17, late_main, &[]).await?;
    let previous_inventory = fresh
        .inventory()
        .ok_or("I07 pre-transfer inventory missing")?
        .clone();
    require_no_logout_custody(fresh.take_events())?;
    let before_food_transfer = fresh.session_mut().last_server_sequence();
    capture
        .loot_all(&mut fresh, 18, true, &east_outcomes(true))
        .await?;
    // The starter backpack already contains one of this food. The transfer merges
    // into that existing identity and slot rather than placing the corpse identity.
    let mut stacks = expected_backpack
        .iter_mut()
        .filter(|entry| entry.key == other.key);
    let stack = stacks.next().ok_or("I07 starter food stack is absent")?;
    if stacks.next().is_some() || stack.quantity != 1 {
        return Err("I07 expected one starter food stack containing exactly one item".into());
    }
    stack.quantity += other.quantity;
    // Distinct new stacks compete for the next two backpack slots. Independently
    // verify the top corpse got the first slot even if a reply sorts its results.
    let next_slot = expected_backpack.last().map_or(1, |item| item.slot + 1);
    for (item, slot) in [(top_food, next_slot), (bottom_food, next_slot + 1)] {
        expected_backpack.push(Placement {
            slot,
            ..item.clone()
        });
    }
    require_retired_donor(&mut database, &other.item).await?;
    require_placements(&mut database, Storage::Corpse, character, stacked, &[]).await?;
    require_placements(
        &mut database,
        Storage::Corpse,
        character,
        listed_corpse,
        std::slice::from_ref(listed),
    )
    .await?;
    require_placements(
        &mut database,
        Storage::Backpack,
        character,
        &backpack,
        &expected_backpack,
    )
    .await?;
    require_placements(
        &mut database,
        Storage::InboxPouch,
        character,
        &pouch,
        &expected_pouch,
    )
    .await?;
    let merged_definition = provisioning::item_reference(
        &index,
        other.key.strip_prefix("oteryn:item.tibia.i").ok_or("I07 food item key")?.parse()?,
    )?;
    let mut expected_retained = previous_inventory.entries.clone();
    let retained_stack = expected_retained.iter_mut()
        .find(|entry| entry.item_definition_ref == merged_definition)
        .ok_or("I07 starter food missing from the live backpack")?;
    retained_stack.count = retained_stack.count.get()
        .checked_add(u32::try_from(other.quantity)?)
        .and_then(std::num::NonZeroU32::new)
        .ok_or("I07 food quantity overflow")?;
    let ordered_contents = expected_inventory_contents(&index, &expected_backpack)?;
    let view_deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    let food_inventory_sequence = loop {
        let mut seen = None;
        for event in fresh.take_events() {
            if let oteryn_dev_client::SessionEvent::Inventory(delta) = &event
                && delta.server_sequence > before_food_transfer
            {
                if seen.is_some() || delta.server_sequence <= capture.previous.1 {
                    return Err(format!(
                        "I07 probe 18 unexpected inventory publication: {delta:?}"
                    )
                    .into());
                }
                require_ordered_inventory(&delta.value, &ordered_contents)?;
                if delta.value.main_backpack != previous_inventory.main_backpack
                    || delta.value.equipment != previous_inventory.equipment
                    || delta.value.entries.get(2..) != Some(expected_retained.as_slice())
                {
                    return Err("I07 probe 18 changed backpack identity, equipment, or retained entries".into());
                }
                seen = Some(delta.server_sequence);
            } else if logout_custody_event(&event) {
                return Err(format!("I07 probe 18 unexpected custody publication: {event:?}").into());
            }
        }
        if let Some(sequence) = seen {
            break sequence;
        }
        let remaining = view_deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err("I07 probe 18 omitted the live ordered backpack publication".into());
        }
        fresh
            .service_liveness(remaining.min(Duration::from_millis(50)))
            .await?;
    };
    evidence("I07_STACK_CUSTODY top_food_slot_precedes_bottom_food=true");
    evidence(if full {
        "I07_LOOT_CUSTODY food=pouch_refused_then_main_moved"
    } else {
        "I07_LOOT_CUSTODY unassigned=pouch_refused_then_main_moved"
    });
    let before_invalid_pouch = fresh.session_mut().last_server_sequence();
    capture
        .probe(
            &mut fresh,
            19,
            route(None, QuickLootRecipient::GoldPouch, Some(backpack), true),
            &[],
        )
        .await?;
    require_routes(&mut database, character, &pouch, false, false, full, false).await?;
    require_filters(&mut database, character, false, &expected_filters).await?;
    evidence("I07_INVALID_POUCH status=rejected settings=unchanged");
    capture.probe(&mut fresh, 20, click, &[]).await?;
    require_placements(
        &mut database,
        Storage::Corpse,
        character,
        corpse,
        std::slice::from_ref(spare),
    )
    .await?;
    require_placements(&mut database, Storage::Corpse, character, stacked, &[]).await?;
    require_placements(
        &mut database,
        Storage::Corpse,
        character,
        listed_corpse,
        std::slice::from_ref(listed),
    )
    .await?;
    evidence("I07_SELECTED_CLICK sibling=retained stale_handle=rejected");
    capture
        .probe(
            &mut fresh,
            24,
            route(
                Some(QuickLootCategory::Gold),
                QuickLootRecipient::GoldPouch,
                Some(fulfilment),
                false,
            ),
            &[],
        )
        .await?;
    require_routes(&mut database, character, &pouch, false, false, full, true).await?;
    // The next asserted result is the wire barrier for both preceding refusals.
    require_no_loot_custody_events(fresh.take_events(), before_invalid_pouch, capture.previous)?;
    let foreign_view = open_foreign_corpse(&mut fresh, visible_top, &[skip_reference]).await?;
    let foreign_capture = captured_container(&mut fresh, &foreign_view)?;
    let foreign = foreign_view.value.entries[0].handle;
    if foreign == selected || foreign == sibling {
        return Err("I07 foreign item aliases the primary corpse item".into());
    }
    let before_foreign_click = fresh.session_mut().last_server_sequence();
    capture
        .probe(
            &mut fresh,
            25,
            QuickLootRequest {
                selected_item: Some(foreign),
                ..click
            },
            &[],
        )
        .await?;
    require_placements(
        &mut database,
        Storage::Corpse,
        character,
        listed_corpse,
        std::slice::from_ref(listed),
    )
    .await?;
    require_placements(
        &mut database,
        Storage::Corpse,
        character,
        corpse,
        std::slice::from_ref(spare),
    )
    .await?;
    evidence("I07_FOREIGN_CLICK refusal=stale live_item=foreign_corpse custody=unchanged");
    capture.loot_all(&mut fresh, 27, false, &[]).await?;
    evidence("I07_TARGETED_REACH distance=2 refusal=stale");
    budget.begin_phase(Duration::from_secs(20));
    timing.enter("cap_provisioning");
    for profile in ["i07-loot-cap", "i07-loot-nearby"] {
        provision_while_serving(&mut fresh, profile.into()).await?;
        evidence(&format!("FIXTURE_PLACEMENT I07 profile={profile}"));
    }
    budget.begin_phase(Duration::from_secs(20));
    timing.enter("cap_verification");
    let mut context = *fresh.join_snapshot().game_session_id.as_bytes();
    context[15] ^= 0xe1;
    let ids: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT uuid_send(g.item_instance_id) FROM game_item_ground_locations g
         JOIN game_item_mint_receipts r USING (item_instance_id)
         WHERE substring(g.corpse_ref from 1 for 16)=$1 AND g.spatial_position=$2
           AND r.loot_purpose_key='CORPSE_MATERIALIZATION' AND r.draw_ordinal=0
         ORDER BY g.corpse_ref DESC LIMIT 32",
    )
    .bind(context.as_slice())
    .bind(&adjacent)
    .fetch_all(&mut database)
    .await?;
    if ids.len() != 31 {
        return Err("I07 cap fixture must contain 31 new corpses on the east tile".into());
    }
    let mut nearby_context = *fresh.join_snapshot().game_session_id.as_bytes();
    nearby_context[15] ^= 0xe4;
    let west = cell(
        admitted_position
            .x
            .checked_sub(1)
            .ok_or("I07 west tile overflow")?,
        admitted_position.y,
    );
    let nearby_ids: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT uuid_send(g.item_instance_id) FROM game_item_ground_locations g
         JOIN game_item_mint_receipts r USING (item_instance_id)
         WHERE substring(g.corpse_ref from 1 for 16)=$1 AND g.spatial_position=$2
           AND r.loot_purpose_key='CORPSE_MATERIALIZATION' AND r.draw_ordinal=0
         LIMIT 3",
    )
    .bind(nearby_context.as_slice())
    .bind(&west)
    .fetch_all(&mut database)
    .await?;
    if nearby_ids.len() != 2 {
        return Err("I07 Nearby follow-up requires two new west corpses".into());
    }
    let mut cap_items = Vec::new();
    let mut east_gold = Vec::new();
    for id in ids {
        let mut contents = placements(&mut database, Storage::Corpse, character, &id).await?;
        let gold = contents.pop().ok_or("I07 cap corpse missing gold")?;
        require_cap_gold(&gold, 3)?;
        east_gold.push((id.clone(), gold));
        if !contents
            .iter()
            .map(|item| (item.key.as_str(), item.quantity, item.slot))
            .eq([
                ("oteryn:item.tibia.i3035", 1, 1),
                ("oteryn:item.tibia.i3035", 1, 2),
            ])
        {
            return Err(
                "I07 cap corpse requires two individually eligible platinum entries".into(),
            );
        }
        cap_items.push((id, contents));
    }
    let mut west_gold = Vec::new();
    for id in &nearby_ids {
        let items = placements(&mut database, Storage::Corpse, character, id).await?;
        let [gold] = items.as_slice() else {
            return Err("I07 west corpse requires exactly one gold entry".into());
        };
        require_cap_gold(gold, 1)?;
        west_gold.push(gold.clone());
    }

    // Accept Only credits 26 east and two west corpses, preserving the platinum
    // for the independent clicked-stack cap and remainder checks.
    let filter_select = |mode| QuickLootRequest {
        filter_mode: Some(mode),
        ..request(QuickLootAction::FilterSelect)
    };
    capture
        .probe(
            &mut fresh,
            30,
            filter_select(QuickLootFilterMode::Accept),
            &[],
        )
        .await?;
    let mut east: Vec<(&[u8], &[Placement])> = cap_items
        .iter()
        .map(|(id, items)| (id.as_slice(), items.as_slice()))
        .chain([(listed_corpse.as_slice(), std::slice::from_ref(listed))])
        .collect();
    east.sort_unstable_by_key(|(id, _)| *id);
    if !east[..27].iter().any(|(id, _)| *id == listed_corpse) {
        return Err("I07 expected older filtered corpse among the 27 east selections".into());
    }
    let (selected_gold, excluded_gold): (Vec<_>, Vec<_>) = east_gold
        .iter()
        .partition(|(gold_id, _)| east[..27].iter().any(|(id, _)| *id == gold_id));
    if (selected_gold.len(), excluded_gold.len()) != (26, 5) {
        return Err(
            "I07 Nearby requires 26 eligible east corpses and five excluded gold donors".into(),
        );
    }
    let nearby_outcomes: Vec<_> = east[..27]
        .iter()
        .flat_map(|(_, items)| items.iter().map(|item| (item, false)))
        .chain([(spare, false)])
        .chain(selected_gold.iter().map(|(_, item)| (item, true)))
        .chain(west_gold.iter().map(|item| (item, true)))
        .collect();
    capture
        .probe(
            &mut fresh,
            29,
            request(QuickLootAction::LootAll),
            &nearby_outcomes,
        )
        .await?;
    let captured_nearby_outcomes: Vec<_> = nearby_outcomes
        .iter()
        .map(|(item, accepted)| (item.item.clone(), *accepted))
        .collect();
    expected_pouch[0].quantity += 28;
    require_placements(
        &mut database,
        Storage::InboxPouch,
        character,
        &pouch,
        &expected_pouch,
    )
    .await?;
    for id in &nearby_ids {
        require_placements(&mut database, Storage::Corpse, character, id, &[]).await?;
    }
    for (id, items) in &mut cap_items {
        if let Some((_, gold)) = excluded_gold.iter().find(|(gold_id, _)| gold_id == id) {
            items.push(gold.clone());
        }
        require_placements(&mut database, Storage::Corpse, character, id, items).await?;
    }
    for (id, item, inside) in &boundary {
        if !inside {
            require_placements(
                &mut database,
                Storage::Corpse,
                character,
                id,
                std::slice::from_ref(item),
            )
            .await?;
        }
    }
    evidence("I07_NEARBY_CAP east_credit=26 west_credit=2 selected=30 total_credit=28");

    capture
        .probe(
            &mut fresh,
            31,
            filter_select(QuickLootFilterMode::Skip),
            &[],
        )
        .await?;
    if cap_items[30].1.len() != 2
        || cap_items[..30]
            .iter()
            .map(|(_, items)| items.len())
            .sum::<usize>()
            != 65
    {
        return Err(
            "I07 clicked cap requires 65 eligible entries and an untouched two-entry remainder"
                .into(),
        );
    }
    let outcomes: Vec<_> = cap_items[..30]
        .iter()
        .flat_map(|(_, items)| items.iter().map(|item| (item, true)))
        .collect();
    capture.loot_all(&mut fresh, 26, true, &outcomes).await?;
    expected_pouch[0].quantity += 5;
    let mut platinum_stack = cap_items[0].1[0].clone();
    platinum_stack.quantity = 60;
    platinum_stack.slot = expected_pouch[0].slot + 1;
    expected_pouch.push(platinum_stack);
    require_placements(
        &mut database,
        Storage::InboxPouch,
        character,
        &pouch,
        &expected_pouch,
    )
    .await?;
    let (remainder, items) = &cap_items[30];
    require_placements(&mut database, Storage::Corpse, character, remainder, items).await?;
    evidence("I07_STACK_CAP accepted=30 credited_items=65 thirty_first=excluded");

    let remainder_outcomes: Vec<_> = items
        .iter()
        .map(|item| (item, true))
        .chain([(listed, false)])
        .collect();
    capture
        .loot_all(&mut fresh, 28, true, &remainder_outcomes)
        .await?;
    let (command, reply_sequence) = capture.previous;
    let (_, capacity_sequence, _) = first_capacity_frame(&mut fresh, &capture.capacity)?
        .ok_or("I07 missing capacity before the post-loot barrier")?;
    require_next_capacity(command, reply_sequence, capacity_sequence)?;
    expected_pouch[1].quantity += 2;
    require_placements(&mut database, Storage::Corpse, character, remainder, &[]).await?;
    require_placements(
        &mut database,
        Storage::InboxPouch,
        character,
        &pouch,
        &expected_pouch,
    )
    .await?;
    require_placements(
        &mut database,
        Storage::Corpse,
        character,
        listed_corpse,
        std::slice::from_ref(listed),
    )
    .await?;
    evidence("I07_STACK_CAP_REPEAT moved=2 skipped=1");
    timing.enter("corpse_logout");
    require_no_loot_custody_events(
        logout_events(&mut fresh, &mut database, &capture.capacity).await?,
        before_foreign_click,
        capture.previous,
    )?;
    drop(fresh);
    write_session_wire(capture_dir, "relog", relog_wire)?;
    write_capture(&capture_dir.join("i07-relog-character.bin"), character)?;
    timing.enter("readback_admission");
    // Asserted logout has already observed durable release and TLS close.
    // The fresh join and durable readback have their own bounded phase.
    budget.begin_phase(Duration::from_secs(20));
    let readback_wire = oteryn_dev_client::WireCapture::default();
    let mut readback =
        connect_character_with_capture(clients, 0x07, 1, Some(&readback_wire)).await?;
    readback.session_mut().enable_extended_world_entity_replay();
    let readback_capacity =
        CapacityAudit::at_admission(&mut database, character, maximum_capacity).await?;
    await_maximum_capacity(&mut readback, &readback_capacity).await?;
    timing.enter("final_readback");
    let readback_session = readback.join_snapshot().game_session_id;
    if readback_session == original_session
        || readback_session == fresh_session
        || owned_containers(&mut database, character, &clients.world).await? != (pouch, backpack)
    {
        return Err("I07 final relog changed container custody or reused a session".into());
    }
    require_placements(
        &mut database,
        Storage::InboxPouch,
        character,
        &pouch,
        &expected_pouch,
    )
    .await?;
    require_placements(
        &mut database,
        Storage::Backpack,
        character,
        &backpack,
        &expected_backpack,
    )
    .await?;
    require_placements(
        &mut database,
        Storage::Corpse,
        character,
        corpse,
        std::slice::from_ref(spare),
    )
    .await?;
    require_placements(&mut database, Storage::Corpse, character, stacked, &[]).await?;
    require_placements(
        &mut database,
        Storage::Corpse,
        character,
        diagonal_corpse,
        &[],
    )
    .await?;
    require_placements(
        &mut database,
        Storage::Corpse,
        character,
        listed_corpse,
        std::slice::from_ref(listed),
    )
    .await?;
    require_filters(&mut database, character, false, &expected_filters).await?;
    require_routes(&mut database, character, &pouch, false, false, full, true).await?;
    require_retired_donor(&mut database, &other.item).await?;
    for (_, donor) in &nearby_coins[1..] {
        require_retired_donor(&mut database, &donor.item).await?;
    }
    for (id, item, inside) in &boundary {
        require_placements(
            &mut database,
            Storage::Corpse,
            character,
            id,
            if *inside {
                &[]
            } else {
                std::slice::from_ref(item)
            },
        )
        .await?;
    }
    for (id, _) in &cap_items {
        require_placements(&mut database, Storage::Corpse, character, id, &[]).await?;
    }
    for id in &nearby_ids {
        require_placements(&mut database, Storage::Corpse, character, id, &[]).await?;
    }
    let retired: Vec<_> = cap_items
        .iter()
        .flat_map(|(_, items)| items)
        .filter(|item| item.key == "oteryn:item.tibia.i3035")
        .skip(1)
        .chain(east_gold.iter().map(|(_, item)| item))
        .chain(&west_gold)
        .map(|item| sqlx::types::Uuid::from_slice(&item.item))
        .collect::<Result<_, _>>()?;
    let retired_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_item_instances WHERE item_instance_id=ANY($1)
         AND lifecycle=2 AND quantity=0",
    )
    .bind(&retired)
    .fetch_one(&mut database)
    .await?;
    if retired_count != i64::try_from(retired.len())? {
        return Err("I07 cap merge donors were not all retired and empty".into());
    }
    evidence("I07_MERGE_DONOR lifecycle=retired quantity=0 after_relog=true donors=food,gold");
    capture_admission_restore(&mut readback, capture_dir, "restore").await?;
    let inventory = readback
        .inventory()
        .ok_or("I07 fresh client inventory snapshot absent")?;
    let backpack_entry =
        require_main_backpack(inventory, provisioning::item_reference(&index, 2854)?)?;
    let ordered_contents = expected_inventory_contents(&index, &expected_backpack)?;
    require_ordered_inventory(inventory, &ordered_contents)?;
    evidence("I07_CLIENT_INVENTORY final_relog=exact_ordered_definitions_and_quantities");
    if let Some((quiver, ammunition)) = quiver {
        require_quiver(&mut database, character, &quiver, &ammunition).await?;
        let index = provisioning::item_index()?;
        let definition = provisioning::item_reference(&index, 35562)?;
        if !inventory.equipment.iter().any(|entry| {
            entry.item.item_definition_ref == definition
                && Some(entry.slot) == oteryn_protocol_oteryn::item_view::wire_slot(6)
                && entry.item.count.get() == 1
        }) {
            return Err("I07 full relog did not expose the quiver in the shield-hand slot".into());
        }
        evidence("I07_FULL_QUIVER bolts=7 backpack_debit=7 after_relog=true");
    }
    if readback.world_spatial().actor_position != admitted_position {
        return Err("I07 final relog changed the locker-side loot anchor".into());
    }
    for (item, before, committed) in [
        (3031, gold_before, expected_pouch[0].quantity),
        (3035, platinum_before, expected_pouch[1].quantity),
    ] {
        let after = inbox(&depot_search(&mut readback, item).await?);
        require_inbox_total(item, after, u32::try_from(committed)?)?;
        evidence(&format!(
            "I07_RELOG_INBOX item={item} before={before} after={after} committed={committed}"
        ));
    }
    require_open_backpack(&mut readback, backpack_entry).await?;
    timing.enter("final_logout");
    require_logout(&mut readback, &mut database, &readback_capacity).await?;
    drop(readback);
    write_session_wire(capture_dir, "readback", readback_wire)?;
    timing.record("complete");
    evidence(
        "I07_LOOT_CUSTODY final_relog=true exact_ids_counts_slots=true pouch=inbox backpack=equipped click_sibling=retained skip_listed=retained",
    );
    let fresh_session = uuid_text(fresh_session.as_bytes());
    {
        write_capture(
            &capture_dir.join("i07-expected.txt"),
            &serde_json::to_vec(&serde_json::json!({
                "final_session": uuid_text(readback_session.as_bytes()),
                "skip": skip_reference, "gold": gold_reference, "listed": listed.item, "backpack": backpack, "accept": accept_reference, "pouch": pouch, "east_top": visible_top, "foreign_view": foreign_capture, "fulfilment": fulfilment, "selected_handle": selected.get(),
                "corpse": corpse_entity.entity.identity, "corpse_generation": corpse_entity.entity.generation,
                "corpse_wire": primary_entity_wire,
                "primary_use_sequence": primary_use_sequence,
                "nearby_extra_coins": boundary.iter().filter(|(_, _, inside)| *inside).map(|(_, item, _)| &item.item).collect::<Vec<_>>(),
                "nearby_followup_items": captured_nearby_outcomes,
                "armor_inventory": (armor_inventory_sequence, &armor_contents),
                "food_inventory": (food_inventory_sequence, expected_inventory_contents(&index, &expected_backpack)?),
                "relog_inventory": ordered_contents,
                "maximum_capacity": maximum_capacity,
                "loot_capacity": capture.loot_capacity_publications,
                "cap_coins": cap_items.iter().flat_map(|(_, items)| items.iter().map(|item| &item.item)).collect::<Vec<_>>(),
                "opened": opened_capture, "after_click": clicked_capture,
                "coin": coin.item, "diagonal_coin": diagonal_coin.item, "top_food": top_food.item, "bottom_food": bottom_food.item, "armor": armor.item, "filtered": filtered.item, "spare": spare.item, "other": other.item,
            }))?,
        )?;
        let marker = if full {
            "I07_FULL_LIVE_CAPTURE"
        } else {
            "I07_LIVE_CAPTURE"
        };
        evidence(&format!(
            "{marker} session={session} relog={fresh_session} final={}",
            uuid_text(readback_session.as_bytes())
        ));
    }
    Ok(())
}

fn logout_custody_event(event: &oteryn_dev_client::SessionEvent) -> bool {
    use oteryn_protocol_oteryn::{
        container_tree::STATE_DOMAIN_CONTAINER_VIEWS,
        item_view::{STATE_DOMAIN_CHARACTER_INVENTORY, STATE_DOMAIN_OPEN_CONTAINER},
        npc_service::{STATE_DOMAIN_NPC_CONVERSATION, STATE_DOMAIN_NPC_TRADE_WINDOW},
        quest_log::STATE_DOMAIN_QUEST_LOG,
    };
    matches!(
        event.domain_id(),
        STATE_DOMAIN_CHARACTER_INVENTORY
            | STATE_DOMAIN_CONTAINER_VIEWS
            | STATE_DOMAIN_OPEN_CONTAINER
            | STATE_DOMAIN_NPC_CONVERSATION
            | STATE_DOMAIN_NPC_TRADE_WINDOW
            | STATE_DOMAIN_QUEST_LOG
    )
}

async fn require_logout(
    client: &mut oteryn_dev_client::DevClientSession,
    database: &mut sqlx::PgConnection,
    audit: &CapacityAudit,
) -> TestResult {
    let queued = client.take_events();
    require_no_logout_custody(queued)?;
    require_no_logout_custody(logout_events(client, database, audit).await?)
}

fn require_no_logout_custody(events: Vec<oteryn_dev_client::SessionEvent>) -> TestResult {
    for event in events {
        if logout_custody_event(&event) {
            return Err(format!("I07 unexpected publication through logout: {event:?}").into());
        }
    }
    Ok(())
}

async fn logout_events(
    client: &mut oteryn_dev_client::DevClientSession,
    database: &mut sqlx::PgConnection,
    audit: &CapacityAudit,
) -> TestResult<Vec<oteryn_dev_client::SessionEvent>> {
    if audit
        .changes
        .iter()
        .any(|(_, cause, _)| matches!(cause, CapacityCause::Command(_)))
    {
        await_final_capacity(client, audit).await?;
    }
    super::harness_support::asserted_logout(client, database).await?;
    let session = client.join_snapshot().game_session_id;
    let maximum_capacity = audit.maximum;
    let (first, _, _) = first_capacity_frame(client, audit)?
        .ok_or("I07 no capacity frame through Accepted logout")?;
    evidence(&format!(
        "I07_MAXIMUM_CAPACITY session={} first_sequence={first} centi_ounces={maximum_capacity}",
        uuid_text(session.as_bytes())
    ));
    Ok(client.take_events())
}

async fn require_quiver(
    database: &mut sqlx::PgConnection,
    character: &[u8],
    quiver: &[u8],
    arrows: &[Placement],
) -> TestResult {
    let worn = worn_quiver(database, character).await?;
    if worn.as_deref() != Some(quiver) {
        return Err(format!("I07 quiver equipment custody differs: {worn:?}").into());
    }
    require_placements(database, Storage::Quiver, character, quiver, arrows).await
}

async fn worn_quiver(
    database: &mut sqlx::PgConnection,
    character: &[u8],
) -> TestResult<Option<Vec<u8>>> {
    // Storage slot 6 is the shield hand, independent of wire slot numbers.
    Ok(sqlx::query_scalar(
        "SELECT uuid_send(i.item_instance_id) FROM game_character_equipment_slots s
         JOIN game_item_instances i USING (item_instance_id, world_id)
         WHERE s.character_id=encode($1,'hex')::uuid AND s.slot=6
           AND i.lifecycle=1 AND i.quantity=1 AND i.definition_production_key='oteryn:item.tibia.i35562'",
    )
    .bind(character)
    .fetch_optional(database)
    .await?)
}

async fn exercise_quiver(
    client: &mut oteryn_dev_client::DevClientSession,
    database: &mut sqlx::PgConnection,
    character: &[u8],
    backpack: &[u8],
    capacity: &mut CapacityAudit,
) -> TestResult<(Vec<u8>, Vec<Placement>)> {
    use oteryn_dev_client::{
        ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome,
        client_runtime::hotkey_equip::equip_definition,
    };

    let quiver = worn_quiver(database, character)
        .await?
        .ok_or("I07 full Paladin starter quiver is absent from the shield hand")?;
    let mut expected = placements(database, Storage::Quiver, character, &quiver).await?;
    if !expected
        .iter()
        .map(|item| (item.key.as_str(), item.quantity, item.slot))
        .eq([
            ("oteryn:item.tibia.i3447", 100, 1),
            ("oteryn:item.tibia.i3447", 100, 2),
        ])
    {
        return Err(format!("I07 full starter quiver custody differs: {expected:?}").into());
    }
    let before = placements(database, Storage::Backpack, character, backpack).await?;
    quick_loot_reply_barrier(client).await?;
    require_no_logout_custody(client.take_events())?;
    let prior = client
        .inventory()
        .ok_or("I07 missing inventory before bolt grant")?
        .clone();
    let before_grant = client.session_mut().last_server_sequence();
    character_prep::grant_item(client, 3446, 7).await?;
    capacity.record_fixture(before_grant, 3446, 7)?;
    evidence("FIXTURE I07.full bolts=3446 count=7");
    let seeded = placements(database, Storage::Backpack, character, backpack).await?;
    let added: Vec<_> = seeded
        .iter()
        .filter(|item| !before.contains(item))
        .collect();
    let [bolts] = added.as_slice() else {
        return Err("I07 full fixture must add exactly one stack to the backpack".into());
    };
    if (bolts.key.as_str(), bolts.quantity) != ("oteryn:item.tibia.i3446", 7)
        || seeded.len() != before.len() + 1
    {
        return Err(format!("I07 full bolt fixture custody differs: {added:?}").into());
    }
    require_quiver(database, character, &quiver, &expected).await?;

    let index = provisioning::item_index()?;
    let definition = provisioning::item_reference(&index, 3446)?;
    let quiver_definition = provisioning::item_reference(&index, 35562)?;
    let shield_slot = oteryn_protocol_oteryn::item_view::wire_slot(6)
        .ok_or("I07 shield-hand slot is not defined")?;
    quick_loot_reply_barrier(client).await?;
    let mut grant_seen = false;
    for event in client.take_events() {
        match event {
            oteryn_dev_client::SessionEvent::Inventory(delta)
                if !grant_seen && delta.server_sequence > before_grant =>
            {
                let mut restored = delta.value.clone();
                restored.entries.retain(|entry| {
                    entry.item_definition_ref != definition || entry.count.get() != 7
                });
                if restored != prior || delta.value.entries.len() != prior.entries.len() + 1 {
                    return Err(format!("I07 bolt grant changed other inventory: {delta:?}").into());
                }
                require_ordered_inventory(
                    &delta.value,
                    &expected_inventory_contents(&index, &seeded)?,
                )?;
                grant_seen = true;
            }
            _ if logout_custody_event(&event) => {
                return Err(format!("I07 unexpected bolt grant publication: {event:?}").into());
            }
            _ => {}
        }
    }
    let initial_inventory = client
        .inventory()
        .ok_or("I07 missing inventory after bolt grant")?
        .clone();
    let quiver_entry = initial_inventory
        .equipment
        .iter()
        .find(|entry| {
            entry.slot == shield_slot && entry.item.item_definition_ref == quiver_definition
        })
        .ok_or("I07 missing shield-hand quiver handle")?
        .clone();
    let unequip = client
        .move_item(&ItemMoveIntent {
            source: quiver_entry.item.handle,
            destination: ItemMoveDestination::MainBackpack,
        })
        .await?;
    if unequip.outcome != ItemMoveOutcome::Moved
        || worn_quiver(database, character).await?.is_some()
    {
        return Err(
            format!("I07 quiver unequip did not clear the shield hand: {unequip:?}").into(),
        );
    }
    let unequip_sequence = unequip.result_server_sequence;
    let mut unworn = seeded.clone();
    unworn.push(Placement {
        key: "oteryn:item.tibia.i35562".into(),
        item: quiver.clone(),
        quantity: 1,
        slot: seeded.last().map_or(1, |entry| entry.slot + 1),
    });
    require_placements(database, Storage::Backpack, character, backpack, &unworn).await?;
    let mut expected_unworn = initial_inventory.clone();
    expected_unworn
        .equipment
        .retain(|entry| entry.slot != shield_slot);
    let mut expected_entries = expected_unworn.entries.clone();
    expected_entries.push(quiver_entry.item);
    quick_loot_reply_barrier(client).await?;
    let pending_grant = (!grant_seen).then_some(definition);
    let verified_unworn = check_quiver_inventory(
        client,
        "unequip",
        unequip_sequence,
        &expected_unworn,
        &expected_entries,
        &expected_inventory_contents(&index, &unworn)?,
        pending_grant,
    )?;
    let mut expected_worn = initial_inventory.clone();
    expected_worn.entries = verified_unworn.entries;
    expected_worn
        .entries
        .retain(|entry| entry.handle != quiver_entry.item.handle);

    let refused = equip_definition(client.session_mut(), definition).await?;
    if refused != ItemMoveOutcome::SlotMismatch || worn_quiver(database, character).await?.is_some()
    {
        return Err(format!(
            "I07 bolts without a worn quiver should receive SlotMismatch: {refused:?}"
        )
        .into());
    }
    require_placements(database, Storage::Backpack, character, backpack, &unworn).await?;
    require_placements(database, Storage::Quiver, character, &quiver, &expected).await?;
    quick_loot_reply_barrier(client).await?;
    require_no_logout_custody(client.take_events())?;
    let equipped = equip_definition(client.session_mut(), quiver_definition).await?;
    if equipped != ItemMoveOutcome::Moved {
        return Err(format!("I07 first quiver re-equip refused: {equipped:?}").into());
    }
    let re_equip_sequence = client.session_mut().last_server_sequence();
    require_quiver(database, character, &quiver, &expected).await?;
    require_placements(database, Storage::Backpack, character, backpack, &seeded).await?;
    quick_loot_reply_barrier(client).await?;
    check_quiver_inventory(
        client,
        "re-equip",
        re_equip_sequence,
        &expected_worn,
        &expected_worn.entries,
        &expected_inventory_contents(&index, &seeded)?,
        None,
    )?;
    evidence(
        "I07_FULL_QUIVER unequip=moved unarmed_ammo=slot_mismatch re_equip=moved slot=shield_hand",
    );

    quick_loot_reply_barrier(client).await?;
    let mut expected_inventory = client
        .inventory()
        .ok_or("I07 inventory missing before equipping bolts")?
        .clone();
    let previous_len = expected_inventory.entries.len();
    expected_inventory
        .entries
        .retain(|entry| entry.item_definition_ref != definition || entry.count.get() != 7);
    if expected_inventory.entries.len() + 1 != previous_len {
        return Err("I07 expected one exact seven-bolt stack before equip".into());
    }
    require_no_logout_custody(client.take_events())?;

    let reply = equip_definition(client.session_mut(), definition).await?;
    if reply != ItemMoveOutcome::Moved {
        return Err(format!("I07 equip bolts into the worn quiver: {reply:?}").into());
    }
    let reply_sequence = client.session_mut().last_server_sequence();
    quick_loot_reply_barrier(client).await?;
    let mut inventory_seen = false;
    for event in client.take_events() {
        use oteryn_dev_client::SessionEvent;
        match event {
            SessionEvent::Inventory(delta)
                if !inventory_seen
                    && delta.server_sequence > reply_sequence
                    && delta.value == expected_inventory =>
            {
                inventory_seen = true;
            }
            SessionEvent::Inventory(_)
            | SessionEvent::OpenContainer(_)
            | SessionEvent::ContainerViews(_) => {
                return Err(
                    format!("I07 unexpected custody update after bolt equip: {event:?}").into(),
                );
            }
            _ => {}
        }
    }
    if !inventory_seen {
        return Err("I07 bolt equip omitted the exact backpack debit publication".into());
    }
    let mut credited = (*bolts).clone();
    credited.slot = 3;
    expected.push(credited);
    require_quiver(database, character, &quiver, &expected).await?;
    require_placements(database, Storage::Backpack, character, backpack, &before).await?;
    evidence("I07_FULL_QUIVER bolts=7 backpack_debit=7 first_attempt=true");
    Ok((quiver, expected))
}

fn check_quiver_inventory(
    client: &mut oteryn_dev_client::DevClientSession,
    step: &str,
    after: u64,
    expected: &oteryn_dev_client::CharacterInventory,
    entries: &[oteryn_protocol_oteryn::item_view::ItemEntry],
    ordered: &[(u32, i64)],
    pending_grant: Option<std::num::NonZeroU32>,
) -> TestResult<oteryn_dev_client::CharacterInventory> {
    let mut seen = None;
    for event in client.take_events() {
        match event {
            oteryn_dev_client::SessionEvent::Inventory(delta)
                if seen.is_none() && delta.server_sequence > after =>
            {
                let inventory = delta.value;
                require_ordered_inventory(&inventory, ordered)?;
                let expected_len = entries.len() + usize::from(pending_grant.is_some());
                if inventory.main_backpack != expected.main_backpack
                    || inventory.equipment != expected.equipment
                    || inventory.entries.len() != expected_len
                    || entries.iter().any(|item| !inventory.entries.contains(item))
                    || pending_grant.is_some_and(|definition| {
                        !inventory.entries.iter().any(|item| {
                            item.item_definition_ref == definition
                                && item.count.get() == 7
                                && !entries.contains(item)
                        })
                    })
                {
                    return Err(
                        format!("I07 quiver {step} inventory mismatch: {inventory:?}").into(),
                    );
                }
                seen = Some(inventory);
            }
            _ if logout_custody_event(&event) => {
                return Err(format!("I07 quiver {step} unexpected publication: {event:?}").into());
            }
            _ => {}
        }
    }
    seen.ok_or_else(|| format!("I07 quiver {step} missing inventory after {after}").into())
}

type CorpseDelta = oteryn_dev_client::AppliedDelta<oteryn_dev_client::OpenContainer>;

fn captured_container(
    client: &mut oteryn_dev_client::DevClientSession,
    delta: &CorpseDelta,
) -> TestResult<serde_json::Value> {
    let raw = client
        .session_mut()
        .raw_open_container_delta(delta.server_sequence)
        .ok_or("I07 original open-container delta missing")?;
    if (raw.base_revision, raw.new_revision) != (delta.base_revision, delta.new_revision) {
        return Err("I07 raw and applied container revisions differ".into());
    }
    Ok(serde_json::json!({
        "server_sequence": raw.server_sequence,
        "base_revision": raw.base_revision,
        "new_revision": raw.new_revision,
        "payload": raw.payload.as_ref(),
    }))
}

fn matching_corpse_delta(
    client: &mut oteryn_dev_client::DevClientSession,
    corpse: oteryn_dev_client::ItemHandle,
) -> TestResult<Option<CorpseDelta>> {
    matching_corpse_events(client.take_events(), corpse)
}

fn matching_corpse_events(
    events: Vec<oteryn_dev_client::SessionEvent>,
    corpse: oteryn_dev_client::ItemHandle,
) -> TestResult<Option<CorpseDelta>> {
    let mut matching = events.into_iter().filter_map(|event| match event {
        oteryn_dev_client::SessionEvent::OpenContainer(delta) => Some(delta),
        _ => None,
    });
    let first = matching.next();
    if matching.next().is_some()
        || first
            .as_ref()
            .is_some_and(|delta| delta.value.container_handle != Some(corpse))
    {
        return Err("I07 command emitted an extra or wrong-container delta".into());
    }
    Ok(first)
}

fn observe_foreign_open(
    events: Vec<oteryn_dev_client::SessionEvent>,
    corpse: oteryn_dev_client::ItemHandle,
    use_reply: u64,
) -> TestResult<Option<CorpseDelta>> {
    let delta = matching_corpse_events(events, corpse)?;
    if let Some(delta) = &delta
        && delta.server_sequence <= use_reply
    {
        return Err(format!(
            "I07 foreign corpse opened before its explicit USE result: view={} use_reply={use_reply}",
            delta.server_sequence
        ).into());
    }
    Ok(delta)
}

#[test]
fn i07_foreign_open_requires_its_own_delta() -> TestResult {
    use oteryn_dev_client::SessionEvent;
    let corpse = oteryn_dev_client::ItemHandle::new(17).ok_or("fixture handle")?;
    let event = |server_sequence, base_revision| {
        SessionEvent::OpenContainer(CorpseDelta {
            server_sequence,
            base_revision,
            new_revision: base_revision + 1,
            value: oteryn_dev_client::OpenContainer {
                container_handle: Some(corpse),
                entries: Vec::new(),
            },
        })
    };
    assert!(observe_foreign_open(vec![event(33, 4)], corpse, 35).is_err());
    assert!(observe_foreign_open(vec![event(35, 4)], corpse, 35).is_err());
    assert!(observe_foreign_open(vec![event(33, 4), event(36, 5)], corpse, 35).is_err());
    assert!(observe_foreign_open(vec![event(36, 5), event(37, 6)], corpse, 35).is_err());
    let fresh =
        observe_foreign_open(vec![event(36, 5)], corpse, 35)?.ok_or("missing fresh USE delta")?;
    assert_eq!(fresh.server_sequence, 36);
    Ok(())
}

async fn open_foreign_corpse(
    client: &mut oteryn_dev_client::DevClientSession,
    identity: [u8; 16],
    item_definitions: &[u32],
) -> TestResult<CorpseDelta> {
    use oteryn_protocol_oteryn::world_spatial_entities::{EntityDetail, EntityKind};
    let corpse = client
        .world_entities()
        .ok_or("I07 foreign corpse view unavailable")?
        .others()
        .find(|entity| entity.kind == EntityKind::Corpse && entity.entity.identity == identity)
        .and_then(|entity| match entity.detail {
            EntityDetail::Object { item_handle, .. }
            | EntityDetail::ObjectWithAppearance { item_handle, .. } => item_handle,
            _ => None,
        })
        .ok_or("I07 foreign corpse handle unavailable")?;
    let reply = client.use_item(corpse).await?;
    if reply.status != CommandStatus::Accepted
        || reply.disposition != oteryn_protocol_oteryn::world_object::UseDisposition::Committed
    {
        return Err(format!("I07 foreign corpse open refused: {reply:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    loop {
        if let Some(delta) =
            observe_foreign_open(client.take_events(), corpse, reply.result_server_sequence)?
        {
            if !delta
                .value
                .entries
                .iter()
                .map(|entry| (entry.item_definition_ref.get(), entry.count.get()))
                .eq(item_definitions.iter().map(|definition| (*definition, 1)))
            {
                return Err(format!(
                    "I07 visible top corpse differs from last-published fixture: {delta:?}"
                )
                .into());
            }
            return Ok(delta);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("I07 foreign corpse omitted its container view".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

async fn open_primary_corpse(
    client: &mut oteryn_dev_client::DevClientSession,
    item_definition: u32,
) -> TestResult<(
    oteryn_protocol_oteryn::world_spatial_entities::WorldSpatialEntity,
    oteryn_dev_client::ItemHandle,
    oteryn_dev_client::ItemHandle,
    oteryn_dev_client::ItemHandle,
    CorpseDelta,
    u64,
)> {
    use oteryn_protocol_oteryn::world_object::UseDisposition;
    use oteryn_protocol_oteryn::world_spatial_entities::EntityDetail;
    let definition = provisioning::item_reference(&provisioning::item_index()?, 5973)?.get();
    let position = client.world_spatial().actor_position;
    let corpses: Vec<_> = client
        .world_entities()
        .ok_or("I07 corpse entities unavailable")?
        .others()
        .filter_map(|entity| match entity.detail {
            EntityDetail::Object {
                item_definition_ref,
                item_handle,
                ..
            }
            | EntityDetail::ObjectWithAppearance {
                item_definition_ref,
                item_handle,
                ..
            } if item_definition_ref == definition => item_handle.map(|handle| (*entity, handle)),
            _ => None,
        })
        .collect();
    let (primary, stack): (Vec<_>, Vec<_>) = corpses
        .into_iter()
        .partition(|(entity, _)| entity.position == position);
    let [(entity, corpse)] = primary.as_slice() else {
        return Err(
            format!("I07 expected one published corpse at the admitted tile: {primary:?}").into(),
        );
    };
    if entity.kind != oteryn_protocol_oteryn::world_spatial_entities::EntityKind::Corpse {
        return Err(format!("I07 published the loot target as {:?}", entity.kind).into());
    }

    let east = position
        .x
        .checked_add(1)
        .ok_or("I07 corpse position overflow")?;
    if stack
        .iter()
        .filter(|(entity, _)| {
            entity.kind == oteryn_protocol_oteryn::world_spatial_entities::EntityKind::Corpse
                && entity.position.x == east
                && entity.position.y == position.y
                && entity.position.floor == position.floor
        })
        .count()
        != 2
    {
        return Err("I07 world view omitted the two east-tile stacked corpses".into());
    }
    let reply = client.use_item(*corpse).await?;
    if reply.status != CommandStatus::Accepted || reply.disposition != UseDisposition::Committed {
        return Err(format!("I07 first corpse open refused: {reply:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    loop {
        if let Some(delta) = matching_corpse_delta(client, *corpse)? {
            if delta.server_sequence <= reply.result_server_sequence {
                return Err(format!(
                    "I07 primary USE delta sequence {} did not follow its reply {}",
                    delta.server_sequence, reply.result_server_sequence
                )
                .into());
            }
            let [selected, sibling] = delta.value.entries.as_slice() else {
                return Err("I07 opened corpse must contain the selected item and sibling".into());
            };
            if [selected, sibling].iter().any(|item| {
                item.item_definition_ref.get() != item_definition || item.count.get() != 1
            }) || selected.handle == sibling.handle
            {
                return Err(
                    "I07 opened corpse did not expose two distinct expected item handles".into(),
                );
            }
            evidence("I07_CORPSE_OPEN status=committed view_entries=2");
            return Ok((
                *entity,
                *corpse,
                selected.handle,
                sibling.handle,
                delta,
                reply.result_server_sequence,
            ));
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("I07 committed corpse open omitted its container delta".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

async fn require_corpse_view(
    client: &mut oteryn_dev_client::DevClientSession,
    corpse: oteryn_dev_client::ItemHandle,
    expected: &[oteryn_dev_client::ItemHandle],
) -> TestResult<CorpseDelta> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    loop {
        if let Some(delta) = matching_corpse_delta(client, corpse)? {
            if !delta
                .value
                .entries
                .iter()
                .map(|item| item.handle)
                .eq(expected.iter().copied())
            {
                return Err("I07 selected Click emitted a wrong corpse view delta".into());
            }
            return Ok(delta);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("I07 selected Click omitted its exact corpse view delta".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

fn expected_inventory_contents(
    index: &crate::content::item_ref::ItemDefinitionIndex,
    expected_backpack: &[Placement],
) -> TestResult<Vec<(u32, i64)>> {
    let mut ordered_contents = Vec::new();
    // Database custody is checked oldest first. Domain 9 displays newest first.
    for entry in expected_backpack.iter().rev() {
        let tibia_id: u32 = entry
            .key
            .strip_prefix("oteryn:item.tibia.i")
            .ok_or("I07 expected authored Tibia item")?
            .parse()?;
        ordered_contents.push((
            provisioning::item_reference(index, tibia_id)?.get(),
            entry.quantity,
        ));
    }
    Ok(ordered_contents)
}

fn require_ordered_inventory(
    inventory: &oteryn_protocol_oteryn::item_view::CharacterInventory,
    expected: &[(u32, i64)],
) -> TestResult {
    let actual: Vec<_> = inventory
        .entries
        .iter()
        .map(|entry| {
            (
                entry.item_definition_ref.get(),
                i64::from(entry.count.get()),
            )
        })
        .collect();
    if actual != expected {
        return Err(format!(
            "I07 ordered inventory differs: expected={expected:?} actual={actual:?}"
        )
        .into());
    }
    Ok(())
}

fn require_main_backpack(
    inventory: &oteryn_protocol_oteryn::item_view::CharacterInventory,
    expected_definition: std::num::NonZeroU32,
) -> TestResult<oteryn_protocol_oteryn::item_view::ItemEntry> {
    inventory
        .main_backpack
        .filter(|entry| {
            entry.item_definition_ref == expected_definition
                && entry.appearance_id == 2854
                && entry.count.get() == 1
                && entry.sub_type == 0
        })
        .ok_or_else(|| {
            format!(
                "I07 wrong main backpack on relog: {:?}",
                inventory.main_backpack
            )
            .into()
        })
}

fn assert_probe_12_inventory(
    events: Vec<oteryn_dev_client::SessionEvent>,
    reply_sequence: u64,
    before: &oteryn_dev_client::CharacterInventory,
    contents: &[(u32, i64)],
) -> TestResult<u64> {
    let mut seen = None;
    for event in events {
        match event {
            oteryn_dev_client::SessionEvent::Inventory(delta)
                if seen.is_none() && delta.server_sequence > reply_sequence =>
            {
                require_ordered_inventory(&delta.value, contents)?;
                if delta.value.main_backpack != before.main_backpack
                    || delta.value.equipment != before.equipment
                    || delta.value.entries.get(1..) != Some(before.entries.as_slice())
                {
                    return Err("I07 probe 12 changed other backpack custody".into());
                }
                seen = Some(delta.server_sequence);
            }
            _ if logout_custody_event(&event) => {
                return Err(
                    format!("I07 probe 12 unexpected custody publication: {event:?}").into(),
                );
            }
            _ => {}
        }
    }
    seen.ok_or_else(|| "I07 probe 12 omitted its live armor inventory publication".into())
}

#[test]
fn i07_omitted_armor_inventory_cannot_be_hidden_by_later_loot() {
    assert!(assert_probe_12_inventory(vec![], 8, &Default::default(), &[(1, 1)]).is_err());
}

fn require_backpack_order(
    entries: &[oteryn_protocol_oteryn::item_view::ItemEntry],
    expected: &[oteryn_protocol_oteryn::item_view::ItemEntry],
) -> TestResult {
    if entries != expected {
        return Err(format!(
            "I07 backpack display order differs: expected={expected:?} actual={entries:?}"
        )
        .into());
    }
    Ok(())
}

#[test]
fn i07_reordered_backpack_view_fails() -> TestResult {
    use oteryn_protocol_oteryn::item_view::ItemEntry;
    let entry = |id: u16| ItemEntry {
        appearance_id: id,
        handle: std::num::NonZeroU64::new(u64::from(id)).unwrap(),
        item_definition_ref: std::num::NonZeroU32::new(u32::from(id)).unwrap(),
        count: std::num::NonZeroU32::new(1).unwrap(),
        sub_type: 0,
    };
    let expected = [entry(1), entry(2)];
    require_backpack_order(&expected, &expected)?;
    assert!(require_backpack_order(&[expected[1], expected[0]], &expected).is_err());
    Ok(())
}

async fn require_open_backpack(
    client: &mut oteryn_dev_client::DevClientSession,
    backpack: oteryn_protocol_oteryn::item_view::ItemEntry,
) -> TestResult {
    use oteryn_dev_client::SessionEvent;
    use oteryn_protocol_oteryn::container_tree::{ContainerViewIntent, ContainerViewOutcome};
    let expected = client
        .inventory()
        .ok_or("I07 relog inventory absent")?
        .entries
        .clone();
    require_no_logout_custody(client.take_events())?;
    let session = client.session_mut();
    let command_id = session.next_command_id();
    let outcome = session
        .container_view(ContainerViewIntent::Open {
            handle: backpack.handle,
            replace_view: None,
        })
        .await?;
    let reply_sequence = session.last_server_sequence();
    if outcome != Some(ContainerViewOutcome::Opened) {
        return Err(format!("I07 relog backpack open command={command_id} sequence={reply_sequence} outcome={outcome:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    loop {
        let mut opened_sequence = None;
        for event in client.take_events() {
            if let SessionEvent::ContainerViews(delta) = event {
                let [view] = delta.value.views.as_slice() else {
                    return Err("I07 relog backpack open must publish exactly one view".into());
                };
                if delta.server_sequence <= reply_sequence
                    || opened_sequence.replace(delta.server_sequence).is_some()
                    || view.container_handle != backpack.handle
                    || view.parent_handle.is_some()
                    || view.browse.is_some()
                {
                    return Err(format!("I07 relog backpack view mismatch: {delta:?}").into());
                }
                require_backpack_order(&view.entries, &expected)?;
            } else if logout_custody_event(&event) {
                return Err(
                    format!("I07 relog backpack open changed other custody: {event:?}").into(),
                );
            }
        }
        if let Some(sequence) = opened_sequence {
            evidence(&format!(
                "I07_RELOG_BACKPACK_OPEN command={command_id} reply_sequence={reply_sequence} view_sequence={sequence}"
            ));
            return Ok(());
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err("I07 relog backpack open omitted the view".into());
        }
        client
            .service_liveness(remaining.min(Duration::from_millis(50)))
            .await?;
    }
}

fn require_cap_gold(item: &Placement, slot: i64) -> TestResult {
    if (item.key.as_str(), item.quantity, item.slot) != ("oteryn:item.tibia.i3031", 1, slot) {
        return Err(format!("I07 Nearby gold fixture mismatch: {item:?}").into());
    }
    Ok(())
}

fn require_committed_corpses(probe: usize, actual: Option<u32>, expected: u32) -> TestResult {
    if actual != Some(expected) {
        return Err(format!(
            "I07 probe {probe} expected {expected} committed corpses, got {actual:?}"
        )
        .into());
    }
    Ok(())
}

fn require_inbox_total(item: u32, actual: u32, expected: u32) -> TestResult {
    if actual != expected {
        return Err(format!("I07 Inbox item={item} expected={expected} actual={actual}").into());
    }
    Ok(())
}

#[test]
fn i07_audit_rejects_stale_capacity_global_cap_and_offset_inbox() -> TestResult {
    let mut audit = CapacityAudit {
        maximum: 60_000,
        initial_weight: 38_410,
        changes: Vec::new(),
    };
    audit.record(44, CapacityCause::Command(26), 600)?;
    audit.record(45, CapacityCause::Command(28), 20)?;
    assert!(!covers_last_capacity_change(&audit, 43));
    assert!(!covers_last_capacity_change(&audit, 45));
    assert!(covers_last_capacity_change(&audit, 46));
    assert!(require_committed_corpses(29, Some(31), 28).is_err());
    require_committed_corpses(29, Some(28), 28)?;
    assert!(require_inbox_total(3031, 1, 0).is_err());
    assert!(require_inbox_total(3031, 18, 17).is_err());
    require_inbox_total(3031, 0, 0)?;
    require_inbox_total(3031, 17, 17)?;
    Ok(())
}

#[test]
fn i07_live_inventory_rejects_swapped_loot_order() -> TestResult {
    use oteryn_protocol_oteryn::item_view::{CharacterInventory, ItemEntry};
    use std::num::{NonZeroU32, NonZeroU64};
    let entry = |id: u16| ItemEntry {
        appearance_id: id,
        handle: NonZeroU64::new(u64::from(id)).unwrap(),
        item_definition_ref: NonZeroU32::new(u32::from(id)).unwrap(),
        count: NonZeroU32::MIN,
        sub_type: 0,
    };
    let mut inventory = CharacterInventory {
        entries: vec![entry(3582), entry(3585)],
        ..CharacterInventory::default()
    };
    let expected = [(3582, 1), (3585, 1)];
    require_ordered_inventory(&inventory, &expected)?;
    inventory.entries.swap(0, 1);
    assert!(require_ordered_inventory(&inventory, &expected).is_err());
    Ok(())
}

#[test]
fn i07_relog_rejects_missing_or_wrong_main_backpack() -> TestResult {
    use oteryn_protocol_oteryn::item_view::{CharacterInventory, ItemEntry};
    use std::num::{NonZeroU32, NonZeroU64};
    let expected_definition = NonZeroU32::new(20).unwrap();
    let item = ItemEntry {
        appearance_id: 2854,
        handle: NonZeroU64::MIN,
        item_definition_ref: expected_definition,
        count: NonZeroU32::MIN,
        sub_type: 0,
    };
    let mut inventory = CharacterInventory {
        main_backpack: Some(item),
        entries: vec![ItemEntry {
            handle: NonZeroU64::new(2).unwrap(),
            ..item
        }],
        equipment: Vec::new(),
    };
    require_main_backpack(&inventory, expected_definition)?;
    inventory.main_backpack = None;
    assert!(require_main_backpack(&inventory, expected_definition).is_err());
    inventory.main_backpack = Some(ItemEntry {
        item_definition_ref: NonZeroU32::MIN,
        ..item
    });
    assert!(require_main_backpack(&inventory, expected_definition).is_err());
    Ok(())
}

fn require_no_loot_custody_events(
    events: Vec<oteryn_dev_client::SessionEvent>,
    before_send: u64,
    (command_id, reply_sequence): (u64, u64),
) -> TestResult {
    use oteryn_protocol_oteryn::{
        container_tree::STATE_DOMAIN_CONTAINER_VIEWS,
        item_view::{STATE_DOMAIN_CHARACTER_INVENTORY, STATE_DOMAIN_OPEN_CONTAINER},
    };
    let custody_events: Vec<_> = events
        .into_iter()
        .filter(|event| {
            matches!(
                event.domain_id(),
                STATE_DOMAIN_CHARACTER_INVENTORY
                    | STATE_DOMAIN_CONTAINER_VIEWS
                    | STATE_DOMAIN_OPEN_CONTAINER
            )
        })
        .collect();
    if !custody_events.is_empty() {
        return Err(format!(
            "I07 Quick Loot emitted unexpected custody updates: command_id={command_id} before_send={before_send} reply_sequence={reply_sequence} custody_events={custody_events:?}"
        )
        .into());
    }
    Ok(())
}

#[test]
fn i07_refusal_custody_updates_fail_in_frame_order() -> TestResult {
    use oteryn_dev_client::SessionEvent;
    require_no_loot_custody_events(Vec::new(), 34, (23, 36))?;
    let events = [35, 37]
        .into_iter()
        .map(|server_sequence| {
            SessionEvent::OpenContainer(CorpseDelta {
                server_sequence,
                base_revision: 2,
                new_revision: 3,
                value: Default::default(),
            })
        })
        .collect();
    let Err(error) = require_no_loot_custody_events(events, 34, (23, 36)) else {
        return Err("I07 accepted container events around a refusal".into());
    };
    for event in [
        SessionEvent::Inventory(oteryn_dev_client::AppliedDelta {
            server_sequence: 37,
            base_revision: 2,
            new_revision: 3,
            value: Default::default(),
        }),
        SessionEvent::ContainerViews(oteryn_dev_client::AppliedDelta {
            server_sequence: 37,
            base_revision: 2,
            new_revision: 3,
            value: Default::default(),
        }),
    ] {
        let label = format!("{event:?}");
        assert!(
            require_no_loot_custody_events(vec![event], 34, (23, 36)).is_err(),
            "I07 accepted {label} after a refusal"
        );
    }
    let message = error.to_string();
    for field in [
        "command_id=23",
        "before_send=34",
        "reply_sequence=36",
        "server_sequence: 35",
        "server_sequence: 37",
        "container_handle: None",
    ] {
        assert!(message.contains(field), "{message}");
    }
    Ok(())
}
