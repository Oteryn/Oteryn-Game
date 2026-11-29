//! W19c novelty items (fireworks, toys), derived from the novelty-item owner
//! (`gameplay_transport/novelty_item_owner.rs`, `items/src/novelty_items`).
//!
//! 1. Walk to the authored NPC seller (Stan) and buy one trumpet (6572, 80 gold) through the real
//!    talk and buy commands; assert the exact inventory credit.
//! 2. USE the trumpet by its server-issued handle; assert `Committed` and the source transform:
//!    the trumpet is replaced by the played trumpet (6573).
//! 3. Keep answering liveness; the server's four-second decay must restore the trumpet (6572).
//! 4. Log out, obtain a fresh admission and assert the durable quantities are unchanged.
//! 5. A purchase or use that the server refuses reports FAIL with the exact reply.
use super::*;
use oteryn_dev_client::{AppliedDelta, CharacterInventory, DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::presentation::{PresentationEventKind, PresentationSource};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::collections::{BTreeMap, BTreeSet};

// TibiaWiki: https://tibia.fandom.com/wiki/Party_Trumpet
const TRUMPET: u32 = 6572;
const PLAYED_TRUMPET: u32 = 6573;
const TRUMPET_PRICE: u64 = 80;
// https://tibia.fandom.com/wiki/Green_Notes_Effect
const GREEN_NOTES: u32 = 19;
// Crystal fallback for the interval absent from the Global Party Trumpet article:
// https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data/items/items.xml
const DECAY_MS: i64 = 4_000;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let mut capture = ReplayCapture::default();
    let result = verdict::indexed_timeout(
        Duration::from_secs(180),
        verdict::observe(journey(clients, &mut capture)),
    )
    .await;
    let result = match result {
        Ok(Ok(note)) => Ok(match capture.replay().await {
            Ok(()) => Ok(note),
            Err(error) => Err(error),
        }),
        other => other,
    };
    let (status, detail) = match result {
        Ok(Ok(note)) => ("PASS", compact(&note)),
        Ok(Err(error)) => ("FAIL", compact(&error.to_string())),
        Err(_) => ("FAIL", "step=journey-observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=W19c.client status={status} evidence={detail}"
    ));
    evidence(&format!(
        "e2e_all scenario=W19c.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

#[derive(Default)]
struct ReplayCapture {
    wire: oteryn_dev_client::QualificationWire,
    character: [u8; 16],
    session: [u8; 16],
    items: [u32; 2],
    coins: [u32; 3],
    boundaries: Vec<usize>,
}

impl ReplayCapture {
    fn mark(&mut self) {
        self.boundaries.push(self.wire.incoming_len());
    }

    async fn replay(self) -> TestResult {
        use sha2::{Digest, Sha256};
        use std::io::Write;
        let (incoming, outgoing) = self.wire.finish()?;
        let executable = std::env::var_os("OTERYN_W19C_REPLAY_EXECUTABLE")
            .ok_or("mandatory W19c native replay executable was not built")?;
        let parent = std::env::temp_dir();
        let directory = parent.join(format!(
            "w19c-{}-{:x}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        let mut private = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            private.mode(0o700);
        }
        private.create(&directory)?;
        let path = directory.join("wire.json");
        let bytes = serde_json::to_vec(&serde_json::json!({
            "incoming": incoming, "outgoing": outgoing, "boundaries": self.boundaries,
            "character": self.character, "session": self.session,
            "items": self.items, "coins": self.coins,
        }))?;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        file.write_all(&bytes)?;
        drop(file);
        let digest = Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        let session = super::uuid_text(&self.session);
        evidence(&format!(
            "W19C_CAPTURE path={} session={session} sha256={digest}",
            path.display()
        ));
        let mut command = std::process::Command::new("timeout");
        command
            .arg("20s")
            .arg(executable)
            .args([
                "play::w19c_replay::w19c_live_native_replay",
                "--exact",
                "--ignored",
                "--nocapture",
            ])
            .env("OTERYN_W19C_CAPTURE", &path)
            .env("OTERYN_W19C_CAPTURE_SHA256", digest);
        let output = tokio::task::spawn_blocking(move || command.output()).await??;
        let log = directory.join("replay.log");
        let mut file = std::fs::File::create(&log)?;
        file.write_all(&output.stdout)?;
        file.write_all(&output.stderr)?;
        evidence(&format!(
            "W19C_REPLAY_LOG path={} session={session}",
            log.display()
        ));
        let stdout = std::str::from_utf8(&output.stdout)?;
        if !output.status.success()
            || stdout
                .lines()
                .filter(|line| line.starts_with("test result: ok. 1 passed; 0 failed; 0 ignored;"))
                .count()
                != 1
            || !stdout.contains("test play::w19c_replay::w19c_live_native_replay ... ok")
        {
            return Err(format!("mandatory native replay failed: {}", log.display()).into());
        }
        Ok(())
    }
}

fn compact(value: &str) -> String {
    let token: String = value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-")
        .chars()
        .take(400)
        .collect();
    if token.is_empty() {
        "unknown".to_owned()
    } else {
        token
    }
}

fn quantities(inventory: &CharacterInventory) -> BTreeMap<u32, u64> {
    let mut values = BTreeMap::new();
    for item in &inventory.entries {
        *values.entry(item.item_definition_ref.get()).or_default() += u64::from(item.count.get());
    }
    values
}

fn inventory(client: &DevClientSession) -> TestResult<&CharacterInventory> {
    client
        .inventory()
        .ok_or_else(|| "inventory snapshot absent".into())
}

fn quantity(client: &DevClientSession, reference: std::num::NonZeroU32) -> TestResult<u64> {
    Ok(*quantities(inventory(client)?)
        .get(&reference.get())
        .unwrap_or(&0))
}

fn check_no_item_publications(events: &[SessionEvent]) -> TestResult {
    if events.iter().any(|event| {
        matches!(
            event,
            SessionEvent::Inventory(_)
                | SessionEvent::ContainerViews(_)
                | SessionEvent::OpenContainer(_)
                | SessionEvent::ItemEffects(_)
        )
    }) {
        return Err("unexpected item publication outside an asserted transition".into());
    }
    Ok(())
}

async fn next_inventory(
    client: &mut DevClientSession,
    effects: &mut Vec<(u64, PresentationEventKind)>,
) -> TestResult<AppliedDelta<CharacterInventory>> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let mut inventory = None;
        for event in client.take_events() {
            match event {
                SessionEvent::Inventory(delta) => {
                    if inventory.replace(delta).is_some() {
                        return Err(
                            "multiple inventory publications before the next asserted transition"
                                .into(),
                        );
                    }
                }
                SessionEvent::ContainerViews(_) | SessionEvent::OpenContainer(_) => {
                    return Err("unexpected container publication during trumpet transition".into());
                }
                SessionEvent::ItemEffects(delta) => {
                    effects.extend(
                        delta
                            .value
                            .into_iter()
                            .map(|event| (delta.server_sequence, event.kind)),
                    );
                }
                _ => {}
            }
        }
        if let Some(delta) = inventory {
            return Ok(delta);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("first inventory publication timed out".into());
        }
        client.service_liveness(Duration::from_millis(20)).await?;
    }
}

fn carried_gold(inventory: &CharacterInventory) -> TestResult<u64> {
    let index = provisioning::item_index()?;
    let inventory = quantities(inventory);
    let mut gold = 0;
    for (id, value) in [(3031, 1), (3035, 100), (3043, 10_000)] {
        let reference = provisioning::item_reference(&index, id)?;
        gold += inventory.get(&reference.get()).copied().unwrap_or_default() * value;
    }
    Ok(gold)
}

async fn assert_npc_ok(
    client: &mut DevClientSession,
    command: u32,
    payload: &[u8],
    step: &str,
) -> TestResult<u64> {
    use oteryn_protocol_oteryn::npc_service as wire;
    let reply = client
        .session_mut()
        .gated_command(wire::CAPABILITY_NPC_SERVICE_V1, command, payload)
        .await?;
    let disposition = wire::decode_npc_intent_result(&reply.payload);
    if reply.status != CommandStatus::Accepted
        || !matches!(disposition, Ok(wire::NpcIntentDisposition::Ok))
    {
        return Err(format!(
            "step={step} command_id={} server_sequence={} status={:?} disposition={disposition:?}",
            reply.command_id, reply.server_sequence, reply.status
        )
        .into());
    }
    Ok(reply.server_sequence)
}

async fn acquire(
    client: &mut DevClientSession,
    world: &BundleWorld,
    capture: &mut ReplayCapture,
) -> TestResult<(u64, u64)> {
    use oteryn_protocol_oteryn::npc_service as wire;
    let index = provisioning::item_index()?;
    let reference = provisioning::item_reference(&index, TRUMPET)?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let trades: serde_json::Value = serde_json::from_slice(&std::fs::read(
        root.join("content/services/trade/trade-00000-00323.json"),
    )?)?;
    let key = format!("oteryn:item.tibia.i{TRUMPET}");
    let sellers: BTreeSet<_> = trades["records"]
        .as_array()
        .ok_or("trade records absent")?
        .iter()
        .filter_map(|record| {
            let declaration = &record["declaration"];
            declaration["offers"]
                .as_array()?
                .iter()
                .any(|offer| offer["direction"] == "SellToPlayer" && offer["item"]["key"] == key)
                .then(|| declaration["identity"]["key"].as_str())
                .flatten()?
                .strip_prefix("oteryn:service.trade.")
                .map(|name| format!("oteryn:npc.{name}"))
        })
        .collect();
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let here = tile(client.world_spatial().actor_position)?;
    let npc = metadata
        .npcs
        .npcs
        .iter()
        .find(|npc| npc.key == "oteryn:npc.stan" && sellers.contains(&npc.key))
        .ok_or("Stan is missing from the live qualification bundle")?;
    let approach = TilePos { x: 32947, ..START };
    if here != START || destination(world, here, StepDirection::West) != Some(approach) {
        return Err("Stan's exact westbound approach is absent from the loaded map".into());
    }
    let step = client.session_mut().step(StepDirection::West).await?;
    if step.disposition == StepDisposition::Blocked {
        let occupants = client
            .world_entities()
            .into_iter()
            .flat_map(|entities| entities.iter())
            .filter(|entity| tile(entity.position).ok() == Some(approach))
            .map(|entity| entity.entity);
        let occupant = harness_support::route_occupant(
            tile(client.world_spatial().actor_position)? == here,
            occupants,
        );
        return Err(format!("Stan approach blocked: {step:?}, occupant={occupant:?}").into());
    }
    if step.disposition != StepDisposition::Moved
        || step.world_spatial_delta.is_none()
        || tile(client.world_spatial().actor_position)? != approach
    {
        return Err(format!("step=stan-approach expected={approach:?} observed={step:?}").into());
    }
    let stan = oteryn_protocol_oteryn::entity_names::EntityDisplayName::new("Stan")
        .map_err(|error| format!("invalid Stan display name: {error:?}"))?;
    let actor = {
        let mut matching_actors = client
            .world_entities()
            .ok_or("entity visibility missing after Stan approach")?
            .iter()
            .filter(|entity| {
                entity.kind == oteryn_dev_client::EntityKind::Npc
                    && entity.display_name == Some(stan)
                    && npc.placements.iter().any(|p| {
                        entity.position.x == i32::from(p.x)
                            && entity.position.y == i32::from(p.y)
                            && entity.position.floor == -i16::from(p.floor)
                    })
            });
        let chosen = matching_actors
            .next()
            .ok_or("Stan not visible after walk")?
            .entity;
        if matching_actors.next().is_some() {
            return Err("Stan's actor identity is ambiguous".into());
        }
        chosen
    };
    for text in ["hi", "trade"] {
        let payload = wire::encode_npc_talk_intent(&wire::NpcTalkIntent {
            npc_actor: actor,
            text: text.into(),
        })
        .map_err(|error| format!("encode Stan {text}: {error:?}"))?;
        assert_npc_ok(client, wire::COMMAND_TYPE_NPC_TALK_INTENT, &payload, text).await?;
    }
    let delta = client
        .session_mut()
        .read_gated_delta(wire::STATE_DOMAIN_NPC_TRADE_WINDOW, 1)
        .await?;
    let details_selected = client
        .selected_capabilities()
        .contains(&oteryn_protocol_oteryn::trade_details::CAPABILITY_TRADE_DETAILS_V1);
    let window = wire::decode_npc_trade_window_for(&delta.payload, details_selected)
        .map_err(|error| format!("trade window decode: {error:?}"))?;
    let (seller, catalogue_revision) = window.open.ok_or("trade window closed")?;
    if seller != actor {
        return Err(format!("trade window belongs to {seller:?}, expected Stan {actor:?}").into());
    }
    let mut matching_offers = window.offers.iter().enumerate().filter(|(_, offer)| {
        offer.side == wire::NpcTradeSide::Buy && offer.item_definition_ref == reference.get()
    });
    let (offer_index, offer) = matching_offers
        .next()
        .ok_or("Stan omitted the trumpet offer")?;
    if matching_offers.next().is_some() {
        return Err("Stan published duplicate trumpet offers".into());
    }
    if u64::from(offer.unit_price) != TRUMPET_PRICE || offer.count != 1 {
        return Err(format!(
            "Stan trumpet offer price={} count={} expected={TRUMPET_PRICE}:1",
            offer.unit_price, offer.count
        )
        .into());
    }
    let before = inventory(client)?.clone();
    let gold_before = carried_gold(&before)?;
    let expected_gold = gold_before
        .checked_sub(TRUMPET_PRICE)
        .ok_or("insufficient carried gold for the trumpet fixture")?;
    check_no_item_publications(&client.take_events())?;
    capture.mark();
    let payload = wire::encode_npc_trade_intent(&wire::NpcTradeIntent {
        npc_actor: actor,
        catalogue_revision,
        offer_index: u32::try_from(offer_index)?,
        side: offer.side,
        quantity: 1,
        expected_unit_price: offer.unit_price,
    })
    .map_err(|error| format!("encode trumpet buy: {error:?}"))?;
    let reply_sequence =
        assert_npc_ok(client, wire::COMMAND_TYPE_NPC_TRADE_INTENT, &payload, "buy").await?;
    let mut effects = Vec::new();
    let delta = next_inventory(client, &mut effects).await?;
    if !effects.is_empty() {
        return Err(format!("purchase unexpectedly published item effects: {effects:?}").into());
    }
    if delta.server_sequence <= reply_sequence {
        return Err("purchase inventory sequence did not follow its command reply".into());
    }
    let after = &delta.value;
    let gold_after = carried_gold(after)?;
    let currency = [3031, 3035, 3043]
        .map(|id| provisioning::item_reference(&index, id))
        .into_iter()
        .collect::<Result<BTreeSet<_>, _>>()?;
    let unchanged_entries = |inventory: &CharacterInventory| {
        inventory
            .entries
            .iter()
            .filter(|entry| {
                entry.item_definition_ref != reference
                    && !currency.contains(&entry.item_definition_ref)
            })
            .copied()
            .collect::<Vec<_>>()
    };
    purchased_handle(after, reference)?;
    if gold_after != expected_gold
        || unchanged_entries(&before) != unchanged_entries(after)
        || before.equipment != after.equipment
        || before.main_backpack != after.main_backpack
    {
        return Err(format!(
            "step=purchase sequence={} gold_before={gold_before} gold_after={gold_after} expected={expected_gold} or collateral changed",
            delta.server_sequence
        )
        .into());
    }
    if client.selected_capabilities().contains(&272) {
        oteryn_dev_client::client_runtime::npc_shop::balances(client.session_mut())
            .await?
            .ok_or("shop balance query had no reply")?;
    }
    capture.mark();
    Ok((delta.server_sequence, expected_gold))
}

fn purchased_handle(
    inventory: &CharacterInventory,
    reference: std::num::NonZeroU32,
) -> TestResult<oteryn_dev_client::ItemHandle> {
    let mut matches = inventory
        .entries
        .iter()
        .filter(|entry| entry.item_definition_ref == reference);
    let entry = matches
        .next()
        .ok_or("single trumpet absent from the backpack")?;
    if entry.count.get() != 1 || matches.next().is_some() {
        return Err("expected precisely one trumpet in one backpack entry".into());
    }
    Ok(entry.handle)
}

fn assert_transform(
    before: &CharacterInventory,
    after: &CharacterInventory,
    from: std::num::NonZeroU32,
    to: std::num::NonZeroU32,
) -> TestResult {
    purchased_handle(before, from)?;
    purchased_handle(after, to)?;
    let other_entries = |inventory: &CharacterInventory, item| {
        inventory
            .entries
            .iter()
            .filter(|entry| entry.item_definition_ref != item)
            .copied()
            .collect::<Vec<_>>()
    };
    if other_entries(before, from) != other_entries(after, to)
        || before.equipment != after.equipment
        || before.main_backpack != after.main_backpack
    {
        return Err(format!("transform {from} -> {to} changed unrelated inventory").into());
    }
    Ok(())
}

const START: TilePos = TilePos {
    x: 32948,
    y: 32110,
    floor: -6,
};

async fn prepare_buyer(
    clients: &SeamClients<'_>,
    wire: oteryn_dev_client::QualificationWire,
) -> TestResult<DevClientSession> {
    let mut client = connect_character(clients, 0xe6, 0).await?;
    character_prep::grant_item(&client, 3035, 1).await?;
    evidence("FIXTURE row=W19c.full character=Trumpet_Player item=3035 quantity=1");
    harness_support::asserted_logout(&mut client, clients.url).await?;
    drop(client);
    // Move only the released, dedicated fixture's saved position. Keep the
    // server-authored map, artifact and lease lineage from the real logout.
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    let updated = sqlx::query(
        "UPDATE game_character_last_positions
         SET tile_x=$3, tile_y=$4, tile_floor=$5, write_sequence=write_sequence+1
         WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid
           AND tile_x=$6 AND tile_y=$7 AND tile_floor=$8
           AND NOT EXISTS (
             SELECT 1 FROM game_durability_reconnect_sessions
             WHERE character_id=game_character_last_positions.character_id AND session_state<>3
           )",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .bind(i32::from(START.x))
    .bind(i32::from(START.y))
    .bind(-i16::from(START.floor))
    .bind(i32::from(TOWN.x))
    .bind(i32::from(TOWN.y))
    .bind(-i16::from(TOWN.floor))
    .execute(&mut connection)
    .await?;
    if updated.rows_affected() != 1 {
        return Err("W19c fixture has no persisted position from preparation logout".into());
    }
    evidence("FIXTURE_PLACEMENT row=W19c.full character=Trumpet_Player tile=(32948,32110,-6)");
    let client = connect_character_with_wire(clients, 0xe6, 0, Some(wire)).await?;
    if tile(client.world_spatial().actor_position)? != START {
        return Err("W19c fixture did not admit at the verified Venore staging tile".into());
    }
    Ok(client)
}

async fn nested_custody(
    clients: &SeamClients<'_>,
) -> TestResult<Vec<(String, String, String, String, i64)>> {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_as(
        "WITH RECURSIVE children(item_instance_id, depth) AS (
             SELECT item_instance_id, 0 FROM game_item_container_entries
              WHERE character_id = encode($1,'hex')::uuid AND world_id = encode($2,'hex')::uuid
             UNION ALL
             SELECT n.item_instance_id, c.depth + 1
               FROM children c JOIN game_item_nested_entries n ON n.parent_item_instance_id = c.item_instance_id
              WHERE n.world_id = encode($2,'hex')::uuid AND c.depth < 8
         )
         SELECT n.item_instance_id::text, n.parent_item_instance_id::text,
                n.placement_ordinal::text, i.definition_production_key, i.quantity
           FROM children c JOIN game_item_nested_entries n USING (item_instance_id)
           JOIN game_item_instances i USING (item_instance_id, world_id)
          WHERE c.depth > 0
          ORDER BY n.item_instance_id",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .fetch_all(&mut db)
    .await?)
}

/// Compare the actual ordered backpack entries to their PostgreSQL custody after relog.
async fn assert_durable_backpack(
    clients: &SeamClients<'_>,
    live: &CharacterInventory,
    session: &[u8],
    command: u64,
) -> TestResult {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let schedule = sqlx::query_as::<_, (i64, i64, i64, i64, String, String, bool)>(
        "SELECT r.occurred_at, s.expires_at_unix_ms, e.occurred_at_unix_ms,
                s.duration_millis, s.definition_production_key, i.definition_production_key,
                c.parent_item_instance_id = e.source_parent AND c.placement_ordinal = e.source_ordinal
           FROM game_item_consume_transform_records r
           JOIN game_spell_item_temporal_schedules s ON s.source_transaction_id = r.transaction_id
           JOIN game_spell_item_temporal_receipts e ON e.item_instance_id = s.item_instance_id
           JOIN game_item_instances i ON i.item_instance_id = s.item_instance_id
           JOIN game_item_container_entries c ON c.item_instance_id = i.item_instance_id
          WHERE r.game_session_id = encode($1,'hex')::uuid AND r.command_id = $2::text::numeric
            AND r.character_id = encode($3,'hex')::uuid AND r.world_id = encode($4,'hex')::uuid
            AND c.character_id = r.character_id AND c.world_id = r.world_id
            AND e.character_id = r.character_id AND e.game_session_id = r.game_session_id
            AND i.lifecycle = 1 AND i.quantity = 1
          LIMIT 2",
    )
    .bind(session)
    .bind(command.to_string())
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .fetch_all(&mut db)
    .await?;
    match schedule.as_slice() {
        [(used, due, expired, duration, from, to, true)]
            if due.checked_sub(*used) == Some(DECAY_MS)
                && expired >= due
                && *duration == DECAY_MS
                && from == "oteryn:item.tibia.i6573"
                && to == "oteryn:item.tibia.i6572" =>
        {
            evidence(&format!(
                "W19C_DECAY command_id={command} used_ms={used} due_ms={due} expired_ms={expired}"
            ));
        }
        _ => {
            return Err(format!("wrong or missing four-second decay receipt: {schedule:?}").into());
        }
    }

    let index = provisioning::item_index()?;
    let stored = sqlx::query_as::<_, (String, i64)>(
        "SELECT i.definition_production_key, i.quantity
           FROM game_item_container_entries c
           JOIN game_item_instances i USING (item_instance_id, world_id)
          WHERE c.character_id = encode($1,'hex')::uuid AND c.world_id = encode($2,'hex')::uuid
            AND i.lifecycle = 1
          ORDER BY c.placement_ordinal DESC LIMIT $3",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .bind(i64::try_from(live.entries.len())? + 1)
    .fetch_all(&mut db)
    .await?;
    let stored = stored
        .iter()
        .map(|(key, quantity)| {
            let id = character_prep::item_id(key)?;
            Ok((provisioning::item_reference(&index, id)?, *quantity))
        })
        .collect::<TestResult<Vec<_>>>()?;
    if !live
        .entries
        .iter()
        .map(|item| (item.item_definition_ref, i64::from(item.count.get())))
        .eq(stored)
    {
        return Err("fresh backpack differs from ordered PostgreSQL custody".into());
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>, capture: &mut ReplayCapture) -> TestResult<String> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let index = provisioning::item_index()?;
    let trumpet = provisioning::item_reference(&index, TRUMPET)?;
    let played = provisioning::item_reference(&index, PLAYED_TRUMPET)?;
    let buyer = character_prep::dedicated_character(clients, "NODE_BOOT_W19C_ACCOUNT").await?;
    let clients = &buyer.clients(clients);
    let mut client = prepare_buyer(clients, capture.wire.clone()).await?;
    capture.character = clients.characters[0];
    capture.session = *client.join_snapshot().game_session_id.as_bytes();
    capture.items = [trumpet.get(), played.get()];
    let index = provisioning::item_index()?;
    for (slot, id) in capture.coins.iter_mut().zip([3031, 3035, 3043]) {
        *slot = provisioning::item_reference(&index, id)?.get();
    }
    let trumpet_base = quantity(&client, trumpet)?;
    let played_base = quantity(&client, played)?;
    if trumpet_base != 0 || played_base != 0 {
        return Err("buyer already carries a trumpet before the live purchase".into());
    }
    let nested = nested_custody(clients).await?;
    let (bought, expected_gold) = acquire(&mut client, world, capture).await?;
    let bought_inventory = inventory(&client)?.clone();
    let handle = purchased_handle(&bought_inventory, trumpet)?;
    let reply = client.use_item(handle).await?;
    if reply.status != CommandStatus::Accepted || reply.disposition != UseDisposition::Committed {
        return Err(format!("step=use observed={reply:?}").into());
    }
    let mut effects = Vec::new();
    let active = next_inventory(&mut client, &mut effects).await?;
    if active.server_sequence <= reply.result_server_sequence {
        return Err("played trumpet did not follow the USE reply".into());
    }
    assert_transform(&bought_inventory, &active.value, trumpet, played)?;
    capture.mark();
    let decayed = next_inventory(&mut client, &mut effects).await?;
    capture.mark();
    let expected_effect = PresentationEventKind::MagicEffect {
        position: client.world_spatial().actor_position,
        effect_id: GREEN_NOTES,
        source: PresentationSource::Own,
    };
    match effects.as_slice() {
        [(sequence, kind)]
            if *kind == expected_effect
                && *sequence > reply.result_server_sequence
                && *sequence < decayed.server_sequence => {}
        _ => {
            return Err(format!(
                "expected exactly one own green notes effect during USE: {effects:?}"
            )
            .into());
        }
    }
    assert_transform(&active.value, &decayed.value, played, trumpet)?;
    let visible_item = |entry: &oteryn_dev_client::ItemEntry| {
        (
            entry.item_definition_ref,
            entry.count,
            entry.appearance_id,
            entry.sub_type,
        )
    };
    let durable: Vec<_> = decayed.value.entries.iter().map(visible_item).collect();
    let session = client.join_snapshot().game_session_id;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    check_no_item_publications(&client.take_events())?;
    capture.mark();
    let mut client = connect_character(clients, 0xe6, 0).await?;
    if client.join_snapshot().game_session_id == session
        || !inventory(&client)?
            .entries
            .iter()
            .map(visible_item)
            .eq(durable)
        || carried_gold(inventory(&client)?)? != expected_gold
        || quantity(&client, trumpet)? != trumpet_base + 1
        || quantity(&client, played)? != played_base
    {
        return Err("step=fresh-admission observed=durable-quantities-changed".into());
    }
    if nested_custody(clients).await? != nested {
        return Err("trumpet journey changed unrelated nested item custody".into());
    }
    assert_durable_backpack(
        clients,
        inventory(&client)?,
        session.as_bytes(),
        reply.command_id,
    )
    .await?;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    Ok(format!(
        "trumpet-bought-sequence-{bought}-played-then-decayed-durable"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_is_one_token() {
        assert_eq!(compact("a  b"), "a-b");
        assert_eq!(compact(" "), "unknown");
    }

    #[test]
    fn venore_staging_uses_the_same_cell_as_the_legacy_floor() -> TestResult {
        assert_eq!(
            tile(ActorPosition {
                x: 32948,
                y: 32110,
                floor: 6,
            })?,
            START
        );
        Ok(())
    }

    #[test]
    fn the_trumpet_ids_are_the_novelty_rule_pair() {
        assert_eq!((TRUMPET, PLAYED_TRUMPET), (6572, 6573));
    }
}
