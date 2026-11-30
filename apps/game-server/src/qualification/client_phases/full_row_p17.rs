//! P17: Exiva permission and player allow-list journey.
//!
//! Concrete player scenario derived from the P17 matrix/re-audit row and the
//! target-owned settings owner in `spell_privacy.rs`:
//! 1. The target sends Exiva SetModes(0); the server accepts the command and a
//!    List command reports no public/relationship permission.
//! 2. The caster says `exiva "<target>"`; the server rejects the spell and
//!    sends the protected-character reply, without changing caster vitals.
//! 3. The target enables player-list mode and sends AddName(`<caster>`); List
//!    returns mode 2 plus the caster's resolved character id and name.
//! 4. The caster repeats `exiva "<target>"`; the server accepts the spell,
//!    debits mana, and sends the directional Find Person reply.
//! 5. The target sends malformed SetModes(32); the server rejects it and a
//!    subsequent List proves that the allow-list state did not change.
//! 6. The target logs out and makes a fresh admission; List must return the
//!    same durable mode and player entry under a new game-session id.
//! 7. The target sends RemovePlayer(`<caster id>`); the server accepts it and
//!    List reports an empty player list while retaining mode 2.
//! 8. The caster drinks one starter Mana Potion to restore the refusal baseline,
//!    then repeats the Exiva command after the cooldown; the
//!    server again rejects it with the protected-character reply and no
//!    vitals delta, proving the removal controls the live permission check.

use super::*;
use oteryn_dev_client::client_runtime::raw_feature::GatedCommandResult;
use oteryn_dev_client::{ChatDisposition, ChatIntent, ChatLine, ChatSpeechMode, DevClientSession};
use oteryn_protocol_oteryn::exiva::{CAPABILITY_EXIVA_SETTINGS_V1, PlayerList};
use std::collections::BTreeSet;

const ACTIONS: &[&str] = &[
    "deny-modes",
    "denied-cast",
    "add-name",
    "allowed-cast",
    "malformed-refusal",
    "fresh-admission-state",
    "remove-player",
    "removed-cast-refusal",
];

const PROTECTED_REPLY: &str =
    "The character you are trying to find with Exiva is currently protected from your spell.";

struct Row {
    passed: BTreeSet<&'static str>,
    started: std::time::Instant,
    invalid: bool,
}

impl Row {
    fn new() -> Self {
        Self {
            passed: BTreeSet::new(),
            started: std::time::Instant::now(),
            invalid: false,
        }
    }

    fn pass(&mut self, action: &'static str, observed: impl std::fmt::Debug) {
        if !ACTIONS.contains(&action) || !self.passed.insert(action) {
            self.invalid = true;
            return;
        }
        evidence(&format!(
            "E2E_P17_CHECK {action} PASS observed={observed:?}"
        ));
    }

    fn finish(self, result: TestResult<String>) {
        for action in ACTIONS {
            if !self.passed.contains(action) {
                evidence(&format!(
                    "E2E_P17_CHECK {action} FAIL assertion-not-completed"
                ));
            }
        }
        let complete = !self.invalid && ACTIONS.iter().all(|action| self.passed.contains(action));
        if complete {
            match &result {
                Ok(binding) => {
                    evidence(&format!(
                        "e2e_all scenario=P17.full status=CAPTURED evidence={binding}"
                    ));
                    return;
                }
                Err(_) => {}
            }
        }
        if let Err(error) = result {
            evidence(&format!("E2E_P17_GAP step-failed observed={error}"));
        }
        evidence(&format!(
            "e2e_all scenario=P17.full status=FAIL seconds={:.3} evidence=runtime-step-failure-see-E2E_P17_GAP",
            self.started.elapsed().as_secs_f64(),
        ));
    }
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut row = Row::new();
    let result = verdict::indexed_timeout(Duration::from_secs(120), journey(&mut row, clients))
        .await
        .unwrap_or_else(|_| Err("step deadline: P17 journey timed out".into()));
    row.finish(result);
}

async fn with_peer_liveness<T>(
    client: &mut DevClientSession,
    work: impl std::future::Future<Output = TestResult<T>>,
) -> TestResult<T> {
    mp::observations::while_servicing_liveness(work, async || {
        client.service_liveness(Duration::from_millis(25)).await?;
        Ok(())
    })
    .await?
}

async fn accepted_settings(
    client: &mut DevClientSession,
    payload: &[u8],
) -> TestResult<GatedCommandResult> {
    let reply = client_row_p17::settings(client, payload).await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "settings command payload={payload:?}: status={:?} payload={:?}",
            reply.status, reply.payload
        )
        .into());
    }
    Ok(reply)
}

async fn settings(client: &mut DevClientSession, payload: &[u8]) -> TestResult<Vec<u8>> {
    Ok(accepted_settings(client, payload).await?.payload)
}

async fn captured_list(
    client: &mut DevClientSession,
) -> TestResult<(PlayerList, GatedCommandResult)> {
    let reply = accepted_settings(client, &[5]).await?;
    let decoded = PlayerList::decode(&reply.payload)
        .ok_or_else(|| format!("List reply was not a PlayerList: {:?}", reply.payload))?;
    Ok((decoded, reply))
}

async fn list(client: &mut DevClientSession) -> TestResult<PlayerList> {
    Ok(captured_list(client).await?.0)
}

async fn malformed_refused(client: &mut DevClientSession) -> TestResult<GatedCommandResult> {
    let reply = client_row_p17::settings(client, &[0, 32]).await?;
    if reply.status != CommandStatus::Rejected || reply.payload != [0] {
        return Err(format!(
            "step 5 malformed SetModes was not refused: status={:?} payload={:?}",
            reply.status, reply.payload
        )
        .into());
    }
    Ok(reply)
}

struct ReplayCapture {
    target_session: String,
    retained_session: String,
    denied: GatedCommandResult,
    allowed: GatedCommandResult,
    refused: GatedCommandResult,
    retained: GatedCommandResult,
    removed: GatedCommandResult,
    remove_receipt: GatedCommandResult,
    mode_receipt: GatedCommandResult,
    empty_list: GatedCommandResult,
    add_receipt: GatedCommandResult,
}

impl ReplayCapture {
    fn write(self, root: &Path, player_id: &[u8; 16], player_name: &str) -> TestResult<String> {
        use std::io::Write;

        let [deny, allow, refuse, retain, remove] = [
            &self.denied,
            &self.allowed,
            &self.refused,
            &self.retained,
            &self.removed,
        ]
        .map(|reply| reply.server_sequence);
        if self.target_session == self.retained_session
            || !(0 < deny && deny < allow && allow < refuse && 0 < retain && retain < remove)
        {
            return Err("P17 full capture has invalid session or frame ordering".into());
        }
        let binding = format!(
            "{}:{deny}:{allow}:{refuse}:{}:{retain}:{remove}",
            self.target_session, self.retained_session
        );
        let id_hex: String = player_id.iter().map(|byte| format!("{byte:02x}")).collect();
        let mut expected = format!(
            "binding={binding}\nplayer={id_hex} {player_name}\nrefused_status={:?}\n",
            self.refused.status
        );
        for (name, reply) in [
            ("denied", &self.denied),
            ("allowed", &self.allowed),
            ("refused", &self.refused),
            ("retained", &self.retained),
            ("removed", &self.removed),
        ] {
            std::fs::File::create_new(root.join(format!("p17-{name}.bin")))?
                .write_all(&reply.payload)?;
            expected.push_str(&format!("{name}_command={}\n", reply.command_id));
        }
        expected.push_str(&format!("remove_receipt={}:{}:{}\n",
            self.remove_receipt.command_id, self.remove_receipt.server_sequence, self.remove_receipt.payload[0]));
        for (name, reply) in [("mode_receipt", &self.mode_receipt), ("empty_list", &self.empty_list), ("add_receipt", &self.add_receipt)] {
            client_row_p17::append_edit_frame(&mut expected, name, reply.command_id, reply.server_sequence, &reply.payload);
        }
        std::fs::File::create_new(root.join("p17-expected.txt"))?.write_all(expected.as_bytes())?;
        let fingerprint = client_row_p17::capture_digest([
            &self.allowed.payload,
            &self.denied.payload,
            expected.as_bytes(),
            &self.refused.payload,
            &self.removed.payload,
            &self.retained.payload,
        ]);
        Ok(format!("{binding}:{fingerprint}"))
    }
}

fn own_name(client: &DevClientSession) -> TestResult<String> {
    let entities = client.world_entities().ok_or("own-name entities absent")?;
    entities
        .iter()
        .find(|entry| entry.entity.identity == *entities.own_identity())
        .and_then(|entry| entry.display_name)
        .ok_or("own-name display name absent")?
        .as_str()
        .map(str::to_owned)
        .map_err(|error| format!("own-name invalid: {error:?}").into())
}

fn private_messages(
    client: &mut DevClientSession,
    inventory: Option<&oteryn_dev_client::CharacterInventory>,
    cooldowns: &mut Vec<u64>,
) -> TestResult<Vec<String>> {
    let mut messages = Vec::new();
    for event in client.take_events() {
        client_row_p17::check_custody_event(&event, inventory)?;
        if let oteryn_dev_client::SessionEvent::ActorCooldowns(delta) = &event {
            cooldowns.extend(delta.value.entries.iter().filter_map(|entry| {
                entry.expires_at_ms.checked_sub(delta.value.server_now_ms).filter(|remaining| *remaining > 0)
            }));
        }
        if let oteryn_dev_client::SessionEvent::ChatLine(delta) = event
            && let ChatLine::Private { speaker_name, text } = delta.value
            && speaker_name == "Game"
        {
            messages.push(text);
        }
    }
    Ok(messages)
}

const MANA_POTION: u32 = 268;
const SMALL_EMPTY_FLASK: u32 = 285;
const SMALL_EMPTY_FLASK_KEY: &str = "oteryn:item.tibia.i285";

fn require_full_vitals(caster: &DevClientSession) -> TestResult {
    let vitals = caster.actor_vitals().ok_or("Exiva caster vitals absent")?;
    if vitals.mana != vitals.max_mana || vitals.health != vitals.max_health {
        return Err(format!("Exiva refusal requires full caster vitals: {vitals:?}").into());
    }
    evidence(&format!("E2E_P17_VITALS_BASELINE {vitals:?}"));
    Ok(())
}

type CarriedItems = BTreeMap<String, (String, i64, String)>;

async fn carried_items(clients: &SeamClients<'_>) -> TestResult<CarriedItems> {
    use sqlx::Connection;

    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let rows: Vec<(String, String, i64, String)> = sqlx::query_as(
        "WITH RECURSIVE carried(id, depth, position) AS (
           SELECT item_instance_id, 0, position FROM (
             SELECT item_instance_id, 'backpack' AS position FROM game_item_container_slots WHERE character_id=encode($1,'hex')::uuid
             UNION ALL
             SELECT item_instance_id, concat('equipment:', slot) FROM game_character_equipment_slots WHERE character_id=encode($1,'hex')::uuid
           ) roots
           UNION ALL
           SELECT child.item_instance_id, carried.depth + 1,
                  concat(child.parent_item_instance_id, ':', child.placement_ordinal)
           FROM carried JOIN (
             SELECT item_instance_id, parent_item_instance_id, placement_ordinal FROM game_item_container_entries
             UNION ALL
             SELECT item_instance_id, parent_item_instance_id, placement_ordinal FROM game_item_nested_entries
           ) child ON child.parent_item_instance_id=carried.id WHERE carried.depth < 8
         )
         SELECT i.item_instance_id::text, i.definition_production_key, i.quantity, carried.position
         FROM carried JOIN game_item_instances i ON i.item_instance_id=carried.id WHERE i.lifecycle=1",
    )
    .bind(clients.characters[0].as_slice())
    .fetch_all(&mut database)
    .await?;
    let mut items = BTreeMap::new();
    for (id, definition, count, position) in rows {
        if items.insert(id, (definition, count, position)).is_some() {
            return Err("P17 duplicate durable carried item".into());
        }
    }
    Ok(items)
}

fn carried_wire(client: &DevClientSession) -> TestResult<oteryn_dev_client::CharacterInventory> {
    let mut inventory = client.inventory().ok_or("P17 inventory absent")?.clone();
    for item in inventory
        .main_backpack
        .iter_mut()
        .chain(&mut inventory.entries)
        .chain(inventory.equipment.iter_mut().map(|slot| &mut slot.item))
    {
        item.handle = std::num::NonZeroU64::MIN;
    }
    Ok(inventory)
}

async fn drink_mana_potion(
    caster: &mut DevClientSession,
    definition: std::num::NonZeroU32,
    flask_definition: std::num::NonZeroU32,
) -> TestResult<u64> {
    use oteryn_protocol_oteryn::world_object::UseDisposition;

    let before = caster
        .actor_vitals()
        .copied()
        .ok_or("Exiva caster vitals absent")?;
    if before.mana >= before.max_mana {
        return Err(format!("Mana Potion pre-state was already full: {before:?}").into());
    }
    let mut expected_inventory = caster
        .inventory()
        .ok_or("P17 caster inventory absent")?
        .clone();
    let mut matches = expected_inventory
        .entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.item_definition_ref == definition);
    let (index, potion) = matches.next().ok_or("P17 starter Mana Potion is absent")?;
    if matches.next().is_some() {
        return Err("P17 expected precisely one Mana Potion stack".into());
    }
    let handle = potion.handle;
    let potions_before = potion.count.get();
    let potions_after = potions_before - 1;
    if let Some(count) = std::num::NonZeroU32::new(potions_after) {
        expected_inventory.entries[index].count = count;
    } else {
        expected_inventory.entries.remove(index);
    }
    if expected_inventory
        .entries
        .iter()
        .any(|item| item.item_definition_ref == flask_definition)
    {
        return Err("P17 expected no empty potion flasks before use".into());
    }
    let expected_open_container = caster.open_container().cloned();
    let inventory_before = caster.inventory().cloned();
    for event in caster.take_events() {
        client_row_p17::check_custody_event(&event, inventory_before.as_ref())?;
    }
    let result = caster.use_item(handle).await?;
    if result.status != CommandStatus::Accepted || result.disposition != UseDisposition::Committed {
        return Err(format!("P17 Mana Potion USE refused: {result:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    use oteryn_dev_client::SessionEvent;
    let mut inventory_seen = false;
    let mut vitals_seen = false;
    let mut expected_vitals = before;
    expected_vitals.mana = before.max_mana;
    let matches_inventory = |inventory: &oteryn_dev_client::CharacterInventory| {
        let mut flasks = inventory
            .entries
            .iter()
            .filter(|item| item.item_definition_ref == flask_definition);
        let flask = flasks.next();
        flask.is_some_and(|item| {
            item.count.get() == 1 && item.sub_type == 0 && item.handle != handle
        }) && flasks.next().is_none()
            && inventory
                .entries
                .iter()
                .filter(|item| item.item_definition_ref != flask_definition)
                .eq(&expected_inventory.entries)
            && inventory.main_backpack == expected_inventory.main_backpack
            && inventory.equipment == expected_inventory.equipment
    };
    loop {
        for event in caster.take_events() {
            match &event {
                SessionEvent::Inventory(delta) => {
                    if inventory_seen || !matches_inventory(&delta.value) {
                        return Err(format!("P17 unexpected potion inventory publication: {delta:?}").into());
                    }
                    inventory_seen = true;
                }
                SessionEvent::ActorVitals(delta) => {
                    if vitals_seen || delta.value != expected_vitals {
                        return Err(format!("P17 unexpected potion vitals publication: {delta:?}").into());
                    }
                    vitals_seen = true;
                }
                _ => client_row_p17::check_custody_event(&event, None)?,
            }
        }
        if inventory_seen && vitals_seen {
            if caster.open_container() != expected_open_container.as_ref() {
                return Err("P17 potion changed the open container".into());
            }
            evidence(&format!(
                "E2E_P17_MANA_POTION count={potions_before}->{potions_after} mana={}->{}",
                before.mana, before.max_mana
            ));
            return Ok(result.command_id);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "P17 Mana Potion outcome: expected inventory {expected_inventory:?}, got {:?}, vitals={:?}",
                caster.inventory(), caster.actor_vitals()
            ).into());
        }
        caster.service_liveness(Duration::from_millis(50)).await?;
    }
}

async fn potion_flask_receipt(
    clients: &SeamClients<'_>,
    session: &[u8; 16],
    command: u64,
    potion: &str,
    before: i64,
) -> TestResult<String> {
    use sqlx::Connection;

    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let flask = sqlx::query_scalar(
        "SELECT flask_item_instance_id::text FROM game_item_use_records
         WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric
           AND character_id=encode($3,'hex')::uuid AND source_item_instance_id=$4::text::uuid
           AND source_definition_production_key='oteryn:item.tibia.i268'
           AND source_quantity_before=$5 AND source_quantity_after=$5 - 1
           AND cause_kind=2 AND shape=4 AND flask_definition_production_key=$6
           AND flask_quantity_before IS NULL AND flask_quantity_after=1",
    )
    .bind(session.as_slice())
    .bind(command.to_string())
    .bind(clients.characters[0].as_slice())
    .bind(potion)
    .bind(before)
    .bind(SMALL_EMPTY_FLASK_KEY)
    .fetch_one(&mut database)
    .await?;
    Ok(flask)
}

async fn cast(
    caster: &mut DevClientSession,
    target: &str,
    expected: ChatDisposition,
) -> TestResult<(u64, Vec<String>)> {
    let before = caster
        .actor_vitals()
        .copied()
        .ok_or("Exiva caster vitals absent")?;
    let before_inventory = caster.inventory().cloned();
    let before_container = caster.open_container().cloned();
    let outcome = caster
        .chat(&ChatIntent::Say {
            mode: ChatSpeechMode::Say,
            text: format!("exiva \"{target}\""),
        })
        .await?;
    let expected_status = if expected == ChatDisposition::Rejected {
        CommandStatus::Rejected
    } else {
        CommandStatus::Accepted
    };
    if outcome.status != CommandStatus::Accepted {
        evidence(&format!("E2E_P17_REFUSAL {outcome:?}"));
    }
    if outcome.status != expected_status || outcome.disposition != expected {
        return Err(format!(
            "Exiva reply: status={:?} disposition={:?} expected={expected_status:?}/{expected:?}",
            outcome.status, outcome.disposition
        )
        .into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    // TibiaData /v4/spell/findperson lists 2 seconds for both cooldowns.
    let expected_cooldowns: &[u64] = if expected == ChatDisposition::Ok { &[2000, 2000] } else { &[] };
    let mut cooldowns = Vec::new();
    let mut messages = private_messages(caster, before_inventory.as_ref(), &mut cooldowns)?;
    while (messages.is_empty() || cooldowns.len() < expected_cooldowns.len())
        && tokio::time::Instant::now() < deadline
    {
        caster.service_liveness(Duration::from_millis(50)).await?;
        messages.extend(private_messages(caster, before_inventory.as_ref(), &mut cooldowns)?);
    }
    if cooldowns != expected_cooldowns {
        return Err(format!("Exiva {expected:?} cooldowns: expected {expected_cooldowns:?}, observed {cooldowns:?}").into());
    }
    if messages.is_empty() {
        return Err(format!("Exiva {expected:?} reply had no Game feedback frame").into());
    }
    let after = caster
        .actor_vitals()
        .copied()
        .ok_or("Exiva caster post-cast vitals absent")?;
    if caster.inventory() != before_inventory.as_ref()
        || caster.open_container() != before_container.as_ref()
    {
        return Err("Exiva changed inventory or open container".into());
    }
    if expected == ChatDisposition::Rejected && after != before {
        return Err(format!("refused Exiva changed vitals: {before:?} -> {after:?}").into());
    }
    if expected == ChatDisposition::Ok && before.mana.checked_sub(20) != Some(after.mana) {
        return Err(format!("allowed Exiva did not debit mana: {before:?} -> {after:?}").into());
    }
    Ok((outcome.result_server_sequence, messages))
}

async fn journey(row: &mut Row, clients: &SeamClients<'_>) -> TestResult<String> {
    let capture_root = client_row_p17::fresh_capture_root("E2E_P17_FULL_CAPTURE_DIR")?;
    // Decode the item index before opening either live session.
    let item_index = provisioning::item_index()?;
    let potion = provisioning::item_reference(&item_index, MANA_POTION)?;
    let flask = provisioning::item_reference(&item_index, SMALL_EMPTY_FLASK)?;
    let identity = character_prep::dedicated_character(clients, "NODE_BOOT_Q_P17_ACCOUNT").await?;
    let caster_clients = identity.clients(clients);
    evidence(&format!(
        "FIXTURE P17 caster={} account=dedicated vocation=sorcerer",
        uuid_text(&caster_clients.characters[0])
    ));
    character_prep::declare_seeded("P17", "level-8-sorcerer", "Find Person requires level 8");
    let mut caster = connect_character(&caster_clients, 0xd5, 0).await?;
    let preparation_session = caster.join_snapshot().game_session_id;
    request_fixture_control(
        uuid_text(preparation_session.as_bytes()),
        "--profile",
        Some("c05-exiva".to_owned()),
    )
    .await?;
    evidence(&format!(
        "FIXTURE P17 profile=c05-exiva level=8 session={preparation_session:?}"
    ));
    client_row_p17::logout_with_custody(&mut caster, clients.url).await?;
    drop(caster);
    let mut caster = connect_character(&caster_clients, 0xd7, 0).await?;
    // Level 8 starts at 185 HP and 90 mana (TibiaWiki, Formulae).
    let (max_health, max_mana) = (185, 90);
    if caster.join_snapshot().game_session_id == preparation_session
        || full_e2ef7::player_level(&mut caster).await? != 8
        || !caster.actor_vitals().is_some_and(|vitals| {
            vitals.max_health == max_health && vitals.max_mana == max_mana && vitals.mana >= 20
        })
    {
        return Err(format!(
            "P17 prepared caster readmission mismatch: {:?}",
            caster.actor_vitals()
        )
        .into());
    }
    evidence(&format!(
        "E2E_P17_CHECK caster-preparation PASS level=8 max_health={max_health} max_mana={max_mana}"
    ));
    let mut target = with_peer_liveness(&mut caster, connect_character(clients, 0xd4, 0)).await?;
    if !target
        .selected_capabilities()
        .contains(&CAPABILITY_EXIVA_SETTINGS_V1)
    {
        return Err("step 1 observed admission without Exiva settings capability 147; need server registration".into());
    }
    let target_name = own_name(&target)?;
    let caster_name = own_name(&caster)?;

    let target_session = uuid_text(target.join_snapshot().game_session_id.as_bytes());
    let initial_revision =
        with_peer_liveness(&mut caster, client_row_p17::privacy_revision(clients)).await?;
    let (initial, denied_reply) = with_peer_liveness(&mut caster, async {
        let initial = list(&mut target).await?;
        if matches!(initial.modes, 0 | 2) || !initial.players.is_empty() {
            return Err(format!(
                "step 1 expected a distinct enabled mode and no explicit entries: {initial:?}"
            )
            .into());
        }
        if settings(&mut target, &[0, 0]).await? != [1] {
            return Err("step 1 SetModes(0) lacked accepted receipt".into());
        }
        let (denied, reply) = captured_list(&mut target).await?;
        if denied.modes != 0 || !denied.players.is_empty() {
            return Err(format!("step 1 deny-all list mismatch: {denied:?}").into());
        }
        row.pass("deny-modes", 0_u8);
        Ok((initial, reply))
    })
    .await?;

    require_full_vitals(&caster)?;
    let (_, denied) = with_peer_liveness(
        &mut target,
        cast(&mut caster, &target_name, ChatDisposition::Rejected),
    )
    .await?;
    if denied != [PROTECTED_REPLY] {
        return Err(format!("step 2 denial lacked protected reply: {denied:?}").into());
    }
    row.pass("denied-cast", denied);

    let (allowed, allowed_reply, mode_receipt, empty_list, add_receipt) = with_peer_liveness(&mut caster, async {
        let mode_receipt = accepted_settings(&mut target, &[0, 2]).await?;
        let (empty, empty_list) = captured_list(&mut target).await?;
        if mode_receipt.payload != [1] || empty
                != (PlayerList {
                    modes: 2,
                    players: Vec::new(),
                })
        {
            return Err("step 3 SetModes(2) did not enable the empty explicit list".into());
        }
        let mut add = vec![6];
        add.extend(caster_name.as_bytes());
        let add_receipt = accepted_settings(&mut target, &add).await?;
        if add_receipt.payload != [1] {
            return Err("step 3 AddName lacked accepted receipt".into());
        }
        let (allowed, reply) = captured_list(&mut target).await?;
        Ok((allowed, reply, mode_receipt, empty_list, add_receipt))
    })
    .await?;
    let (caster_id, listed_name) = allowed
        .players
        .first()
        .ok_or("step 3 List lacked added player delta")?;
    if allowed.modes != 2
        || allowed.players.len() != 1
        || *caster_id != caster_clients.characters[0]
        || listed_name != &caster_name
    {
        return Err(format!("step 3 unexpected List delta: {allowed:?}").into());
    }
    row.pass("add-name", &allowed);

    let caster_tile = tile(caster.world_spatial().actor_position)?;
    let target_tile = tile(target.world_spatial().actor_position)?;
    if caster_tile.floor != target_tile.floor
        || caster_tile
            .x
            .abs_diff(target_tile.x)
            .max(caster_tile.y.abs_diff(target_tile.y))
            >= 5
    {
        return Err(format!(
            "Find Person near-target fixture mismatch: {caster_tile:?} -> {target_tile:?}"
        )
        .into());
    }
    let (_, located) = with_peer_liveness(
        &mut target,
        cast(&mut caster, &target_name, ChatDisposition::Ok),
    )
    .await?;
    if located != [format!("{target_name} is standing next to you.")] {
        return Err(format!("step 4 allowed cast lacked Find Person reply: {located:?}").into());
    }
    row.pass("allowed-cast", located);

    let (mut target, replay) = with_peer_liveness(&mut caster, async {
        let refused = malformed_refused(&mut target).await?;
        if list(&mut target).await? != allowed {
            return Err("step 5 malformed refusal changed the allow-list".into());
        }
        client_row_p17::assert_persisted(clients, 2, &[*caster_id], initial_revision + 3).await?;
        row.pass("malformed-refusal", CommandStatus::Rejected);

        let previous_session = target.join_snapshot().game_session_id;
        evidence(&format!(
            "E2E_P17_TARGET_LOGOUT phase=after-malformed-refusal session={}",
            uuid_text(previous_session.as_bytes())
        ));
        client_row_p17::logout_with_custody(&mut target, clients.url).await?;
        drop(target);
        let mut target = connect_character(clients, 0xd6, 0).await?;
        let retained_session = target.join_snapshot().game_session_id;
        let (retained_list, retained) = captured_list(&mut target).await?;
        if retained_session == previous_session || retained_list != allowed {
            return Err("step 6 fresh admission did not retain the durable allow-list".into());
        }
        client_row_p17::assert_persisted(clients, 2, &[*caster_id], initial_revision + 3).await?;
        row.pass(
            "fresh-admission-state",
            target.join_snapshot().game_session_id,
        );

        let mut remove = vec![2];
        remove.extend(caster_id);
        let remove_receipt = accepted_settings(&mut target, &remove).await?;
        if remove_receipt.payload != [1] {
            return Err("step 7 RemovePlayer lacked accepted receipt".into());
        }
        let (removed, removed_reply) = captured_list(&mut target).await?;
        if removed.modes != 2 || !removed.players.is_empty() {
            return Err(format!("step 7 removal delta mismatch: {removed:?}").into());
        }
        row.pass("remove-player", &removed);

        let removal_session = target.join_snapshot().game_session_id;
        client_row_p17::logout_with_custody(&mut target, clients.url).await?;
        drop(target);
        let mut target = connect_character(clients, 0xd8, 0).await?;
        let fresh_list = list(&mut target).await?;
        if target.join_snapshot().game_session_id == removal_session || fresh_list != removed {
            return Err("step 8 fresh admission did not retain the removed entry and mode".into());
        }
        client_row_p17::assert_persisted(clients, 2, &[], initial_revision + 4).await?;
        Ok((
            target,
            ReplayCapture {
                target_session,
                retained_session: uuid_text(retained_session.as_bytes()),
                denied: denied_reply,
                allowed: allowed_reply,
                refused,
                retained,
                removed: removed_reply,
                remove_receipt,
                mode_receipt,
                empty_list,
                add_receipt,
            },
        ))
    })
    .await?;
    let mut expected_carried = with_peer_liveness(
        &mut target,
        with_peer_liveness(&mut caster, carried_items(&caster_clients)),
    )
    .await?;
    let mut potions = expected_carried
        .iter_mut()
        .filter(|(_, (key, _, _))| key == "oteryn:item.tibia.i268");
    let (potion_id, (_, quantity, _)) = potions.next().ok_or("P17 durable potion missing")?;
    let potion_id = potion_id.clone();
    let quantity_before = *quantity;
    *quantity -= 1;
    let remove = *quantity == 0;
    if potions.next().is_some() {
        return Err("P17 durable inventory includes more than one potion stack".into());
    }
    if remove {
        expected_carried.remove(&potion_id);
    }
    let potion_session = caster.join_snapshot().game_session_id;
    let use_command =
        with_peer_liveness(&mut target, drink_mana_potion(&mut caster, potion, flask)).await?;
    let flask_id = with_peer_liveness(
        &mut target,
        with_peer_liveness(
            &mut caster,
            potion_flask_receipt(
                &caster_clients,
                potion_session.as_bytes(),
                use_command,
                &potion_id,
                quantity_before,
            ),
        ),
    )
    .await?;
    let committed = with_peer_liveness(
        &mut target,
        with_peer_liveness(&mut caster, carried_items(&caster_clients)),
    ).await?;
    let (_, _, flask_position) = committed.get(&flask_id).ok_or("P17 durable flask missing")?;
    if expected_carried
        .insert(flask_id, (SMALL_EMPTY_FLASK_KEY.to_owned(), 1, flask_position.clone()))
        .is_some()
    {
        return Err("P17 flask receipt reused a carried identity".into());
    }
    require_full_vitals(&caster)?;
    let (_, denied) = with_peer_liveness(
        &mut target,
        cast(&mut caster, &target_name, ChatDisposition::Rejected),
    )
    .await?;
    if denied != [PROTECTED_REPLY] {
        return Err(format!("step 8 denial lacked protected reply: {denied:?}").into());
    }
    row.pass("removed-cast-refusal", denied);
    with_peer_liveness(&mut caster, async {
        // The client row uses this same target when both selectors share a world.
        if settings(&mut target, &[0, initial.modes]).await? != [1]
            || list(&mut target).await? != initial
        {
            return Err("P17 target privacy settings were not restored".into());
        }
        client_row_p17::assert_persisted(clients, initial.modes, &[], initial_revision + 5).await?;
        client_row_p17::logout_with_custody(&mut target, clients.url).await?;
        Ok(())
    })
    .await?;
    let expected_wire = carried_wire(&caster)?;
    client_row_p17::logout_with_custody(&mut caster, clients.url).await?;
    drop(caster);
    let mut caster = connect_character(&caster_clients, 0xd9, 0).await?;
    if caster.join_snapshot().game_session_id == potion_session
        || carried_wire(&caster)? != expected_wire
        || with_peer_liveness(&mut caster, carried_items(&caster_clients)).await?
            != expected_carried
    {
        return Err("P17 potion custody differs after fresh admission".into());
    }
    require_full_vitals(&caster)?;
    evidence(&format!(
        "E2E_P17_POSTGRES consumed_potion={potion_id} inventory=exact"
    ));
    client_row_p17::logout_with_custody(&mut caster, clients.url).await?;
    release_row_characters(&caster_clients).await?;
    replay.write(&capture_root, caster_id, &caster_name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_requires_every_lifecycle_action() {
        let mut row = Row::new();
        for action in ACTIONS {
            row.pass(action, "unit");
        }
        assert!(!row.invalid);
        assert_eq!(row.passed.len(), ACTIONS.len());
    }
}
