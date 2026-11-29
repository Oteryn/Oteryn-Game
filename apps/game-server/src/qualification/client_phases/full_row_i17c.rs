//! I17c: hotkey hand displacement and ammunition transfer into the worn quiver.
use super::*;
use oteryn_dev_client::{CharacterInventory, DevClientSession, ItemMoveOutcome, SessionEvent};
use oteryn_protocol_oteryn::container_tree::{
    ContainerViewIntent, ContainerViewOutcome, ContainerViews,
};
use oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity;
use oteryn_protocol_oteryn::item_view::{EquipmentSlot, EquippedItem, ItemHandle};
use sqlx::Connection;

const SHIELD: u32 = 3412;
const HALBERD: u32 = 3269;
const BOW: u32 = 3350;
const QUIVER: u32 = 35848;
const ARROW: u32 = 3447;
const STARTER_LEFT_HAND: u32 = 3426;
const STARTER_RIGHT_HAND: u32 = 3272;
const ARROWS: u32 = 10;
const STARTER_BACKPACK: u32 = 2854;
// Native Item profiles i2854 and i35848. The container view's advertised
// capacity bounds its display and can differ from the durable item capacity.
const BACKPACK_CAPACITY: usize = 20;
const QUIVER_CAPACITY: usize = 6;
const BACKPACK_FILLER: u32 = 3270;
const QUIVER_FILLERS: [u32; 5] = [3446, 3448, 3449, 7363, 7364];
const BLOCKED_AMMO: u32 = 7365;
const LEVEL: u32 = 100;
const VOCATION: &str = "paladin";
const TAG: u8 = 0xe3;
const INPUTS: [(u32, u32); 5] = [
    (SHIELD, 1),
    (HALBERD, 1),
    (BOW, 1),
    (QUIVER, 1),
    (ARROW, ARROWS),
];

const REPLAY_TEST: &str = "play::tests::i17c::replays_i17c_native_hotkeys_from_live_capture";
const CAPTURE_ENV: &str = "OTERYN_I17C_CAPTURE";

pub(super) async fn run_packet(clients: &SeamClients<'_>) -> Option<Vec<HotkeyReceipt>> {
    let started = std::time::Instant::now();
    let result = verdict::indexed_timeout(
        Duration::from_secs(600),
        verdict::observe(
            oteryn_dev_client::native_session::QUALIFICATION_WIRE
                .scope(std::cell::RefCell::new(Vec::new()), journey(clients)),
        ),
    )
    .await;
    let (status, detail, capture) = match result {
        Ok(Ok((detail, capture))) => ("PASS", token(&detail), Some(capture)),
        Ok(Err(error)) => ("FAIL", token(&error.to_string()), None),
        Err(_) => ("FAIL", "step=journey;observed=timeout".to_owned(), None),
    };
    evidence(&format!(
        "e2e_all scenario=I17c.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
    capture
}

pub(super) async fn run_client_replay(capture: Option<Vec<HotkeyReceipt>>) -> TestResult {
    let replay = match capture {
        Some(capture) => tokio::task::spawn_blocking(move || replay_capture(&capture))
            .await
            .map_err(|error| error.to_string())
            .and_then(|result| result),
        None => Err("live-capture-incomplete".into()),
    };
    match replay {
        Ok(()) => {
            evidence(
                "e2e_all scenario=I17c.client status=PASS evidence=live-native-hotkey-replay;tests=1",
            );
            Ok(())
        }
        Err(error) => {
            evidence(&format!(
                "e2e_all scenario=I17c.client status=FAIL evidence={}",
                token(&error)
            ));
            Err(error.into())
        }
    }
}

fn replay_capture(capture: &[HotkeyReceipt]) -> Result<(), String> {
    let id = crate::node::operator_files::uuid_v7().map_err(|error| error.to_string())?;
    let parent = std::env::var_os("E2E_ALL_CAPTURE_DIR")
        .map_or_else(std::env::temp_dir, std::path::PathBuf::from);
    let root = parent.join(format!("i17c-{}", uuid_text(&id)));
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&root)
        .map_err(|error| error.to_string())?;
    let path = root.join("hotkeys.json");
    let result = (|| {
        let encoded = serde_json::to_vec(capture).map_err(|error| error.to_string())?;
        std::fs::write(&path, encoded).map_err(|error| error.to_string())?;
        let binary = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let manifest =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../client/Cargo.toml");
        let output = std::process::Command::new(binary)
            .args(["test", "--locked", "--manifest-path"])
            .arg(manifest)
            .args([
                "--lib",
                "--features",
                "bevy-shell",
                REPLAY_TEST,
                "--",
                "--ignored",
                "--exact",
                "--nocapture",
            ])
            .env(CAPTURE_ENV, &path)
            .output()
            .map_err(|error| error.to_string())?;
        let log = root.join("replay.log");
        let mut transcript = output.stdout.clone();
        transcript.extend_from_slice(&output.stderr);
        std::fs::write(&log, transcript).map_err(|error| error.to_string())?;
        evidence(&format!(
            "I17C_REPLAY test={REPLAY_TEST} capture={} log={}",
            path.display(),
            log.display()
        ));
        let stdout = String::from_utf8_lossy(&output.stdout);
        if !output.status.success()
            || !stdout
                .lines()
                .any(|line| line.starts_with("test result: ok. 1 passed; 0 failed; 0 ignored;"))
        {
            return Err(format!(
                "named client replay failed: {stdout} {}",
                String::from_utf8_lossy(&output.stderr)
            ));
        }
        Ok(())
    })();
    result
}

fn token(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join("-")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Custody {
    carried: u64,
    worn: Option<EquipmentSlot>,
}

fn custody(client: &DevClientSession, definition: std::num::NonZeroU32) -> TestResult<Custody> {
    let inventory = client.inventory().ok_or("inventory snapshot absent")?;
    let mut matching_slots = inventory
        .equipment
        .iter()
        .filter(|entry| entry.item.item_definition_ref == definition)
        .map(|entry| entry.slot);
    let worn = matching_slots.next();
    if matching_slots.next().is_some() {
        return Err(format!("definition={definition} is worn in more than one slot").into());
    }
    Ok(Custody {
        carried: inventory
            .entries
            .iter()
            .filter(|item| item.item_definition_ref == definition)
            .map(|item| u64::from(item.count.get()))
            .sum(),
        worn,
    })
}

fn reference(id: u32) -> TestResult<std::num::NonZeroU32> {
    provisioning::item_reference(&provisioning::item_index()?, id)
}

fn require_custody(
    client: &DevClientSession,
    definition: std::num::NonZeroU32,
    expected: Custody,
) -> TestResult<()> {
    let seen = custody(client, definition)?;
    if seen != expected {
        return Err(
            format!("definition={definition} observed={seen:?}; expected={expected:?}").into(),
        );
    }
    Ok(())
}

async fn await_custody(
    client: &mut DevClientSession,
    definition: std::num::NonZeroU32,
    expected: Custody,
) -> TestResult<()> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while custody(client, definition)? != expected {
        if tokio::time::Instant::now() >= deadline {
            return require_custody(client, definition, expected);
        }
        client.service_liveness(Duration::from_millis(20)).await?;
    }
    Ok(())
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct HotkeyReceipt {
    definition: u32,
    session: String,
    wire: Vec<(bool, Vec<u8>)>,
    equipment: Vec<(u32, u32, u32)>,
    full_quiver: Option<Vec<(u32, u32)>>,
    displayed_inventory: Vec<u8>,
    displayed_containers: Option<Vec<u8>>,
    command_id: u64,
    server_sequence: u64,
    status: u32,
    outcome: String,
}

fn hotkey_panel(
    definition: u32,
    tiered: bool,
) -> oteryn_dev_client::client_ui::hotkey_equip::HotkeyEquipPanel {
    oteryn_dev_client::client_ui::hotkey_equip::HotkeyEquipPanel {
        selected: true,
        tiered,
        item_definition: definition,
        ..Default::default()
    }
}

async fn hotkey(
    client: &mut DevClientSession,
    definition: std::num::NonZeroU32,
    expected: ItemMoveOutcome,
    capture: &mut Vec<HotkeyReceipt>,
) -> TestResult<()> {
    use oteryn_dev_client::client_ui::hotkey_equip;
    use oteryn_protocol_oteryn::hotkey_equip::CAPABILITY_HOTKEY_EQUIP_UPGRADE_TIER_V1;

    let tiered = client
        .selected_capabilities()
        .contains(&CAPABILITY_HOTKEY_EQUIP_UPGRADE_TIER_V1);
    let equipment = inventory(client)?
        .equipment
        .iter()
        .map(|entry| {
            (
                entry.slot as u32,
                entry.item.item_definition_ref.get(),
                entry.item.count.get(),
            )
        })
        .collect();
    let mut panel = hotkey_panel(definition.get(), tiered);
    let command =
        hotkey_equip::control_request(&mut panel).ok_or("I17c panel produced no command")?;
    let response = client
        .session_mut()
        .gated_command(command.capability, command.command_type, &command.payload)
        .await?;
    hotkey_equip::apply_result(&mut panel, &response);
    if response.status != CommandStatus::Accepted
        || panel.outcome != Some(expected)
        || panel.pending
        || panel.feedback.is_some()
    {
        return Err(format!(
            "hotkey definition={definition} observed={response:?}/{panel:?}; expected={expected:?}"
        )
        .into());
    }
    capture.push(HotkeyReceipt {
        definition: definition.get(),
        session: uuid_text(client.join_snapshot().game_session_id.as_bytes()),
        wire: oteryn_dev_client::native_session::QUALIFICATION_WIRE
            .try_with(|trace| trace.borrow().clone())?,
        equipment,
        full_quiver: None,
        displayed_inventory: Vec::new(),
        displayed_containers: None,
        command_id: response.command_id,
        server_sequence: response.server_sequence,
        status: response.status as u32,
        outcome: format!("{expected:?}"),
    });
    Ok(())
}

struct AuditedClient {
    client: DevClientSession,
    expected_capacity: InventoryCapacity,
    observed_capacity: Option<InventoryCapacity>,
    admission_capacity_sequence: Option<u64>,
    events: Vec<SessionEvent>,
}

impl std::ops::Deref for AuditedClient {
    type Target = DevClientSession;

    fn deref(&self) -> &Self::Target {
        &self.client
    }
}

impl std::ops::DerefMut for AuditedClient {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.client
    }
}

impl AuditedClient {
    fn collect_frames(&mut self) -> TestResult<()> {
        for event in self.client.take_events() {
            if let Some(expected) = self.admission_capacity_sequence {
                let SessionEvent::InventoryCapacity(delta) = &event else {
                    return Err(format!("I17c expected capacity at first post-snapshot sequence={expected}, received domain={}", event.domain_id()).into());
                };
                require_admission_sequence(expected, delta.server_sequence)?;
                self.admission_capacity_sequence = None;
            }
            if let SessionEvent::InventoryCapacity(delta) = &event {
                require_capacity(self.expected_capacity, delta.value)
                    .map_err(|error| format!("sequence={}: {error}", delta.server_sequence))?;
                self.observed_capacity = Some(delta.value);
            }
            self.events.push(event);
        }
        Ok(())
    }

    async fn await_capacity(&mut self, stage: &str) -> TestResult<()> {
        // INVCAP-1 suppresses unavailable observations and rereads at five-second
        // intervals. Use the existing 20-second native session liveness budget;
        // never skip a wrong first frame while waiting for a later publication.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        loop {
            self.collect_frames()?;
            if self.observed_capacity == Some(self.expected_capacity) {
                evidence(&format!(
                    "I17C_CAPACITY stage={stage} capacity={} free={}",
                    self.expected_capacity.capacity, self.expected_capacity.free
                ));
                return Ok(());
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(format!("I17c missing capacity frame for {stage}").into());
            }
            self.client
                .service_liveness(Duration::from_millis(20))
                .await?;
        }
    }
}

fn require_admission_sequence(expected: u64, observed: u64) -> TestResult<()> {
    if observed != expected {
        return Err(format!("I17c expected capacity immediately after snapshot: sequence={expected}, observed={observed}").into());
    }
    Ok(())
}

fn require_drop_cell(expected: &[u8], observed: Option<&[u8]>) -> TestResult<()> {
    if observed != Some(expected) {
        return Err(
            format!("I17c filler drop cell expected={expected:?} observed={observed:?}").into(),
        );
    }
    Ok(())
}

fn require_capacity(expected: InventoryCapacity, observed: InventoryCapacity) -> TestResult<()> {
    if observed != expected {
        return Err(format!("I17c capacity expected={expected:?} observed={observed:?}").into());
    }
    Ok(())
}

// CapacityAssertions::observe_delta consumes raw spatial sidecars. This row checks
// the decoded DevClientSession events and derives committed weight independently
// from the item tree and catalogue, inputs the shared wire helper requires.
async fn expected_capacity(clients: &SeamClients<'_>) -> TestResult<InventoryCapacity> {
    use crate::content::{ReferenceItemField::Known, native_gameplay::ItemProfilesDocument};
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let mut snapshot = db.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
        .execute(&mut *snapshot)
        .await?;
    let character = uuid_text(&clients.characters[0]);
    let world = uuid_text(&clients.world);
    let (level, vocation): (i64, String) = sqlx::query_as(
        "SELECT p.level, COALESCE(b.vocation, 'none')
         FROM game_character_progression_state p
         LEFT JOIN game_character_build_state b USING (character_id)
         WHERE p.character_id=$1::uuid",
    )
    .bind(&character)
    .fetch_one(&mut *snapshot)
    .await?;
    // Global Formulae profile for Paladins (20 oz/level, 310 oz offset)
    // with D1199's 200 oz base increase. The bootstrap Sorcerer uses the
    // rookie curve (10 oz/level, 390 oz offset); D1230l covers no vocation.
    let ounces = match (vocation.as_str(), level) {
        ("paladin", 8..) => 20 * level + 510,
        ("sorcerer", 1..=7) => 10 * level + 590,
        ("none", 1..) => 20 * level + 560,
        _ => {
            return Err(
                format!("I17c unexpected capacity profile {vocation} at level {level}").into(),
            );
        }
    };
    let rows: Vec<(String, String, String, i64)> = sqlx::query_as(
        "WITH RECURSIVE carried(id) AS (
            (SELECT item_instance_id FROM game_item_container_slots WHERE character_id=$1::uuid
             UNION SELECT item_instance_id FROM game_character_equipment_slots WHERE character_id=$1::uuid)
            UNION
            SELECT child.item_instance_id FROM carried
            JOIN LATERAL (
                SELECT item_instance_id FROM game_item_container_entries
                 WHERE parent_item_instance_id=carried.id AND world_id=$2::uuid
                UNION ALL
                SELECT item_instance_id FROM game_item_nested_entries
                 WHERE parent_item_instance_id=carried.id AND world_id=$2::uuid
            ) child ON true
         )
         SELECT definition_family, definition_production_key, definition_revision_ref, quantity
         FROM carried JOIN game_item_instances ON item_instance_id=carried.id
         WHERE world_id=$2::uuid AND lifecycle=1",
    ).bind(&character).bind(&world).fetch_all(&mut *snapshot).await?;
    snapshot.commit().await?;
    let profiles = native_input()?
        .item_profiles
        .as_ref()
        .ok_or("I17c missing item catalogue")?;
    let profiles: ItemProfilesDocument = serde_json::from_slice(&profiles.bytes)?;
    let mut weight = 0_u32;
    for (family, key, revision, quantity) in rows {
        let unit = profiles
            .records
            .iter()
            .find_map(|record| {
                let definition = &record.production_definition;
                if definition.family == family
                    && definition.production_key == key
                    && definition.revision_ref == revision
                    && let Known(physical) = &record.semantics.physical
                    && let Known(unit) = physical.weight
                {
                    return Some(unit);
                }
                None
            })
            .ok_or_else(|| format!("I17c missing catalogue weight for {key}@{revision}"))?;
        let stack_weight = unit
            .checked_mul(u32::try_from(quantity)?)
            .ok_or("I17c stack weight overflow")?;
        weight = weight
            .checked_add(stack_weight)
            .ok_or("I17c carried weight overflow")?;
    }
    let capacity = u32::try_from(ounces * 100)?;
    Ok(InventoryCapacity {
        capacity,
        free: capacity.saturating_sub(weight),
    })
}

async fn audit_admission(
    mut client: DevClientSession,
    clients: &SeamClients<'_>,
) -> TestResult<AuditedClient> {
    let first_sequence = client
        .session_mut()
        .last_server_sequence()
        .checked_add(1)
        .ok_or("I17c admission sequence overflow")?;
    let mut audited = AuditedClient {
        client,
        expected_capacity: expected_capacity(clients).await?,
        observed_capacity: None,
        admission_capacity_sequence: Some(first_sequence),
        events: Vec::new(),
    };
    audited.await_capacity("admission").await?;
    Ok(audited)
}

async fn relog(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
) -> TestResult<AuditedClient> {
    let previous = client.join_snapshot().game_session_id;
    harness_support::asserted_logout(client, clients.url).await?;
    let fresh = connect_character(clients, TAG, 0).await?;
    if fresh.join_snapshot().game_session_id == previous {
        return Err("I17c relog reused the previous session".into());
    }
    audit_admission(fresh, clients).await
}

async fn assert_build(client: &mut AuditedClient) -> TestResult<()> {
    use oteryn_protocol_oteryn::{actor_spell, cyclopedia_character as general};
    let selected = general_stats::selected(client);
    let baseline = inventory(client)?;
    let vitals = client.actor_vitals().cloned();
    let spatial = *client.session_mut().world_spatial();
    let open = client.open_container().cloned();
    let views = client.session_mut().container_views().cloned();
    check_step_frames(client, &baseline, &[], None)?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let attempts = tokio::time::timeout_at(deadline, async {
        let mut attempts: Vec<oteryn_dev_client::native_session::GatedCommandResult> = Vec::new();
        for attempt in 1..=4 {
            use std::io::{Read, Seek, SeekFrom};
            let mut log = std::fs::File::open(required("NODE_BOOT_CAST_EVIDENCE_LOG")?)?;
            log.seek(SeekFrom::End(0))?;
            let response = client.session_mut().gated_command(
                general::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
                general::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
                &[1, 0, 0, 1],
            ).await?;
            if let Some(previous) = attempts.last()
                && response.command_id <= previous.command_id
            {
                return Err("I17c GeneralStats reused a command id".into());
            }
            attempts.push(response);
            let response = attempts.last().ok_or("I17c GeneralStats attempt missing")?;
            if response.status == CommandStatus::Accepted {
                if attempt > 1 {
                    check_expected_frames(client, &baseline, &[], None, Some((vitals.as_ref(), &spatial)))?;
                    if client.world_spatial() != &spatial || client.actor_vitals() != vitals.as_ref() {
                        return Err("I17c GeneralStats retry changed character state".into());
                    }
                }
                return TestResult::Ok(attempts);
            }
            evidence(&format!(
                "I17C Refusal step=GeneralStats attempt={attempt} command_id={} server_sequence={} status={:?} payload={:?}",
                response.command_id, response.server_sequence, response.status, response.payload,
            ));
            if response.status != CommandStatus::Rejected
                || response.payload != oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL
            {
                return Err(format!("I17c GeneralStats refused: {response:?}").into());
            }
            if attempt == 4 {
                return Err("I17c GeneralStats exhausted typed Busy retry budget".into());
            }
            client.service_liveness(Duration::from_millis(50)).await?;
            if client.actor_vitals() != vitals.as_ref()
                || client.session_mut().world_spatial() != &spatial
                || client.open_container() != open.as_ref()
                || client.session_mut().container_views() != views.as_ref()
            {
                return Err("I17c GeneralStats Busy changed character state".into());
            }
            check_expected_frames(client, &baseline, &[], None, Some((vitals.as_ref(), &spatial)))?;
            let mut appended = String::new();
            log.read_to_string(&mut appended)?;
            let command_id = format!("command_id={}", response.command_id);
            let mut matching = appended.lines().filter(|line| {
                let mut fields = line.split_ascii_whitespace();
                fields.clone().any(|field| field == "event=command_guard_deferred")
                    && fields.clone().any(|field| field == "command_type=388")
                    && fields.any(|field| field == command_id)
            });
            let line = matching.next().ok_or("I17c Busy missing matching server event")?;
            if matching.next().is_some() {
                return Err("I17c Busy server event is ambiguous".into());
            }
            let timestamp = line.split_ascii_whitespace()
                .find_map(|field| field.strip_prefix("ts="))
                .ok_or("I17c Busy server timestamp missing")?
                .parse::<u64>()?;
            evidence(&format!(
                "I17C Retry step=GeneralStats attempt={attempt} command_id={} server_ts={timestamp} server_sequence={}",
                response.command_id, response.server_sequence,
            ));
        }
        Err("I17c GeneralStats retry budget exhausted".into())
    }).await.map_err(|_| "I17c GeneralStats deadline")??;
    let stats = attempts
        .last()
        .ok_or("I17c GeneralStats accepted attempt missing")?;
    let vocation = general_stats::validate(&stats.payload, selected)?;
    let level = u32::from_le_bytes(stats.payload[9..13].try_into()?);
    let vitals = client.actor_vitals().ok_or("I17c actor vitals absent")?;
    let (health, mana, _) = oteryn_gameplay_characters::vitals::maxima(
        VOCATION,
        LEVEL,
        actor_spell::MAX_VITAL_POOL,
        actor_spell::MAX_SOUL,
    )
    .ok_or("I17c seeded build has no source vitals")?;
    if vocation != general::vocation_id(VOCATION)
        || level != LEVEL
        || (vitals.max_health, vitals.max_mana) != (health, mana)
    {
        return Err(format!("I17c build observed={vocation:?}/{level}/{vitals:?}").into());
    }
    evidence(&format!(
        "I17C_CHECK build={VOCATION} level={level} max_health={health} max_mana={mana}"
    ));
    Ok(())
}

async fn prepared_character(clients: &SeamClients<'_>) -> TestResult<AuditedClient> {
    character_prep::declare_seeded(
        "I17c.full",
        "Paladin build, wooden shield, two-handed Halberd, two-handed bow, blue quiver, ten arrows",
        "the worn quiver requires an eligible vocation and the row verifies equipment moves",
    );
    let client = connect_character(clients, TAG, 0).await?;
    let mut client = audit_admission(client, clients).await?.client;
    request_fixture_control(
        uuid_text(client.join_snapshot().game_session_id.as_bytes()),
        "--profile",
        VOCATION.to_owned(),
    )
    .await?;
    evidence("FIXTURE row=I17c.full profile=paladin");
    let initial = inventory(&client)?;
    let bag = initial.main_backpack.ok_or("missing starter backpack")?;
    if bag.item_definition_ref != reference(STARTER_BACKPACK)? {
        return Err("I17c requires the native 20-slot starter backpack".into());
    }
    for id in
        QUIVER_FILLERS
            .into_iter()
            .chain([BLOCKED_AMMO, STARTER_LEFT_HAND, STARTER_RIGHT_HAND])
    {
        character_prep::grant_item(&client, id, 1).await?;
        evidence(&format!("FIXTURE row=I17c.full item={id} count=1"));
    }
    for (id, count) in INPUTS {
        character_prep::grant_item(&client, id, count).await?;
        evidence(&format!("FIXTURE row=I17c.full item={id} count={count}"));
    }
    // Setup grants install inventory on the next admission. Count their durable
    // entries, including the profile's starter gear, before filling the last slots.
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    let occupied: i64 = sqlx::query_scalar(
        "SELECT count(*)
         FROM game_item_container_slots s
         JOIN game_item_container_entries e
           ON e.parent_item_instance_id = s.item_instance_id AND e.world_id = s.world_id
         JOIN game_item_instances i ON i.item_instance_id = e.item_instance_id AND i.world_id = e.world_id
         WHERE s.character_id = $1::uuid AND i.lifecycle = 1",
    )
    .bind(uuid_text(&clients.characters[0]))
    .fetch_one(&mut connection)
    .await?;
    let filler_count = BACKPACK_CAPACITY
        .checked_sub(usize::try_from(occupied)?)
        .filter(|count| *count > 0)
        .ok_or("starter backpack has no fixture filler space")?;
    character_prep::grant_item(&client, BACKPACK_FILLER, u32::try_from(filler_count)?).await?;
    evidence(&format!(
        "FIXTURE row=I17c.full item={BACKPACK_FILLER} count={filler_count}"
    ));
    let mut client = relog(&mut client, clients).await?;
    assert_build(&mut client).await?;
    for (id, slot) in [
        (STARTER_LEFT_HAND, EquipmentSlot::LeftHand),
        (STARTER_RIGHT_HAND, EquipmentSlot::RightHand),
    ] {
        let definition = reference(id)?;
        let before = inventory(&client)?;
        let source = before
            .entries
            .iter()
            .find(|entry| entry.item_definition_ref == definition)
            .ok_or("I17c legal opening equipment absent from the backpack")?;
        move_item(
            &mut client,
            source.handle,
            oteryn_dev_client::ItemMoveDestination::Equipment(slot),
        )
        .await?;
        await_custody(
            &mut client,
            definition,
            Custody {
                carried: 0,
                worn: Some(slot),
            },
        )
        .await?;
        let displaced = before
            .equipment
            .iter()
            .find(|entry| entry.slot == slot)
            .ok_or("I17c original opening equipment absent")?;
        check_step_frames(
            &mut client,
            &before,
            &[
                (definition, Destination::Hand(slot)),
                (displaced.item.item_definition_ref, Destination::Backpack),
            ],
            None,
        )?;
    }
    for (id, count) in INPUTS {
        require_custody(
            &client,
            reference(id)?,
            Custody {
                carried: u64::from(count),
                worn: None,
            },
        )?;
    }
    Ok(client)
}

fn check_quiver_view(
    views: Option<&ContainerViews>,
    handle: ItemHandle,
    arrow: std::num::NonZeroU32,
    expected: u32,
) -> TestResult {
    let view = views
        .and_then(|views| {
            views
                .views
                .iter()
                .find(|view| view.container_handle == handle)
        })
        .ok_or("I17c equipped quiver view absent")?;
    check_quiver_slots(view, handle)?;
    match view.entries.as_slice() {
        [] if expected == 0 => Ok(()),
        [entry] if entry.item_definition_ref == arrow && entry.count.get() == expected => Ok(()),
        entries => Err(format!(
            "I17c quiver view entries={entries:?}; expected {expected} of {arrow}"
        )
        .into()),
    }
}

fn check_quiver_slots(
    view: &oteryn_protocol_oteryn::container_tree::ContainerView,
    handle: ItemHandle,
) -> TestResult {
    if view.container_handle != handle
        || view.parent_handle.is_some()
        || view.browse.is_some()
        || usize::from(view.capacity) != QUIVER_CAPACITY
    {
        return Err(
            format!("I17c expected a root quiver with {QUIVER_CAPACITY} slots: {view:?}").into(),
        );
    }
    Ok(())
}

async fn open_item_view(
    client: &mut DevClientSession,
    handle: ItemHandle,
) -> TestResult<oteryn_protocol_oteryn::container_tree::ContainerView> {
    let outcome = client
        .session_mut()
        .container_view(ContainerViewIntent::Open {
            handle,
            replace_view: None,
        })
        .await?;
    if outcome != Some(ContainerViewOutcome::Opened) {
        return Err(format!("I17c container open refused: {outcome:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(view) = client.session_mut().container_views().and_then(|views| {
            views
                .views
                .iter()
                .find(|view| view.container_handle == handle)
        }) {
            return Ok(view.clone());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("I17c opened container view absent".into());
        }
        client.service_liveness(Duration::from_millis(20)).await?;
    }
}

async fn open_quiver(
    client: &mut DevClientSession,
    definition: std::num::NonZeroU32,
) -> TestResult<ItemHandle> {
    let handle = client
        .inventory()
        .and_then(|inventory| {
            inventory.equipment.iter().find(|entry| {
                entry.slot == EquipmentSlot::LeftHand
                    && entry.item.item_definition_ref == definition
            })
        })
        .ok_or("I17c quiver absent from left hand")?
        .item
        .handle;
    open_item_view(client, handle).await?;
    Ok(handle)
}

async fn await_quiver_view(
    client: &mut DevClientSession,
    handle: ItemHandle,
    arrow: std::num::NonZeroU32,
    expected: u32,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let result = check_quiver_view(
            client.session_mut().container_views(),
            handle,
            arrow,
            expected,
        );
        if result.is_ok() || tokio::time::Instant::now() >= deadline {
            return result;
        }
        client.service_liveness(Duration::from_millis(20)).await?;
    }
}

// Predict each move from the inventory before the command.
#[derive(Clone, Copy)]
enum Destination {
    Backpack,
    Hand(EquipmentSlot),
    Quiver,
}

fn expected_inventory(
    before: &CharacterInventory,
    moves: &[(std::num::NonZeroU32, Destination)],
) -> TestResult<CharacterInventory> {
    let mut expected = before.clone();
    for &(definition, destination) in moves {
        let item = if let Some(index) = expected
            .entries
            .iter()
            .position(|item| item.item_definition_ref == definition)
        {
            expected.entries.remove(index)
        } else if let Some(index) = expected
            .equipment
            .iter()
            .position(|entry| entry.item.item_definition_ref == definition)
        {
            expected.equipment.remove(index).item
        } else {
            return Err(format!("I17c move input absent: {definition}").into());
        };
        match destination {
            Destination::Backpack => expected.entries.push(item),
            Destination::Hand(slot) => expected.equipment.push(EquippedItem { slot, item }),
            Destination::Quiver => {}
        }
    }
    expected.equipment.sort_by_key(|entry| entry.slot);
    Ok(expected)
}

fn check_inventory_frame(
    expected: &CharacterInventory,
    observed: &CharacterInventory,
    moves: &[(std::num::NonZeroU32, Destination)],
) -> TestResult {
    let mut observed = observed.clone();
    // Displaced items may fill free positions among the existing backpack entries.
    // Compare those items separately while retaining the order of existing entries.
    for &(definition, destination) in moves {
        if matches!(destination, Destination::Backpack)
            && let Some(index) = observed
                .entries
                .iter()
                .position(|item| item.item_definition_ref == definition)
        {
            let item = observed.entries.remove(index);
            observed.entries.push(item);
        }
    }
    if &observed != expected {
        return Err(format!(
            "I17c inventory custody mismatch: expected={expected:?}; observed={observed:?}"
        )
        .into());
    }
    Ok(())
}

enum QuiverFrames<'a> {
    Arrow(ItemHandle, std::num::NonZeroU32, &'a [u32]),
    Unchanged(&'a ContainerViews),
}

// Consume all sequenced inventory and container frames received during this step.
fn check_step_frames(
    client: &mut AuditedClient,
    before: &CharacterInventory,
    moves: &[(std::num::NonZeroU32, Destination)],
    quiver: Option<QuiverFrames<'_>>,
) -> TestResult {
    let expected = expected_inventory(before, moves)?;
    check_expected_frames(client, &expected, moves, quiver, None)
}

fn check_busy_frames(
    events: &[SessionEvent],
    before: Option<&oteryn_protocol_oteryn::actor_spell::ActorVitals>,
    spatial: &oteryn_dev_client::native_session::WorldSpatialObservation,
) -> TestResult {
    for event in events {
        let observed = match event {
            SessionEvent::WorldSpatial(delta) => Some((
                delta.server_sequence,
                delta.value.actor_position,
                delta.value.content_generation,
            )),
            SessionEvent::WorldSpatialEntities(delta) => Some((
                delta.server_sequence,
                delta.value.actor_position,
                delta.value.content_generation,
            )),
            _ => None,
        };
        if let Some((sequence, position, generation)) = observed
            && (position != spatial.actor_position || generation != spatial.content_generation)
        {
            return Err(format!(
                "I17c GeneralStats Busy changed spatial state at sequence={sequence}"
            )
            .into());
        }
    }
    for delta in events.iter().filter_map(SessionEvent::actor_vitals) {
        if Some(&delta.value) != before {
            return Err(format!(
                "I17c GeneralStats Busy changed actor vitals at sequence={}",
                delta.server_sequence
            )
            .into());
        }
    }
    Ok(())
}

fn check_expected_frames(
    client: &mut AuditedClient,
    expected: &CharacterInventory,
    moves: &[(std::num::NonZeroU32, Destination)],
    quiver: Option<QuiverFrames<'_>>,
    busy_baseline: Option<(
        Option<&oteryn_protocol_oteryn::actor_spell::ActorVitals>,
        &oteryn_dev_client::native_session::WorldSpatialObservation,
    )>,
) -> TestResult {
    let mut quiver_progress = 0;
    if !client.take_duplicate_outcomes().is_empty() {
        return Err("I17c received a duplicate command outcome".into());
    }
    client.collect_frames()?;
    let events = std::mem::take(&mut client.events);
    if let Some((vitals, spatial)) = busy_baseline {
        check_busy_frames(&events, vitals, spatial)?;
    }
    for event in events {
        match event {
            SessionEvent::Inventory(delta) => {
                check_inventory_frame(expected, &delta.value, moves)
                    .map_err(|error| format!("sequence={}: {error}", delta.server_sequence))?;
            }
            SessionEvent::ContainerViews(delta) => {
                let allowed =
                    match quiver {
                        None => delta.value.views.is_empty(),
                        Some(QuiverFrames::Unchanged(expected)) => &delta.value == expected,
                        Some(QuiverFrames::Arrow(handle, arrow, counts)) => {
                            let next = counts.iter().enumerate().skip(quiver_progress).find(
                                |(_, count)| {
                                    check_quiver_view(Some(&delta.value), handle, arrow, **count)
                                        .is_ok()
                                },
                            );
                            if let Some((index, _)) = next {
                                quiver_progress = index;
                            }
                            delta.value.views.len() == 1 && next.is_some()
                        }
                    };
                if !allowed {
                    return Err("I17c unexpected container frame".into());
                }
            }
            SessionEvent::OpenContainer(delta)
                if delta.value.container_handle.is_some() || !delta.value.entries.is_empty() =>
            {
                return Err("I17c unexpected corpse container frame".into());
            }
            _ => {}
        }
    }
    if let Some(QuiverFrames::Unchanged(before)) = quiver
        && client.session_mut().container_views() != Some(before)
    {
        return Err("I17c refused command changed container state".into());
    }
    check_inventory_frame(
        expected,
        client.inventory().ok_or("I17c inventory absent")?,
        moves,
    )
}

fn inventory(client: &DevClientSession) -> TestResult<CharacterInventory> {
    client
        .inventory()
        .cloned()
        .ok_or_else(|| "I17c inventory absent".into())
}

fn session_independent_inventory(mut inventory: CharacterInventory) -> CharacterInventory {
    for item in inventory
        .main_backpack
        .iter_mut()
        .chain(&mut inventory.entries)
        .chain(inventory.equipment.iter_mut().map(|entry| &mut entry.item))
    {
        item.handle = ItemHandle::MIN;
    }
    inventory
}

// Independently verify durable custody for the tested character's equipped quiver.
async fn quiver_arrows(clients: &SeamClients<'_>) -> TestResult<i64> {
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    let count = sqlx::query_scalar(
        "SELECT COALESCE(sum(a.quantity), 0)::bigint
         FROM game_character_equipment_slots s
         JOIN game_item_instances q ON q.item_instance_id = s.item_instance_id
         JOIN game_item_nested_entries e ON e.parent_item_instance_id = q.item_instance_id
         JOIN game_item_instances a ON a.item_instance_id = e.item_instance_id
         WHERE s.character_id = $1::uuid
           AND q.definition_production_key = $2 AND q.lifecycle = 1
           AND a.definition_production_key = $3 AND a.lifecycle = 1",
    )
    .bind(uuid_text(&clients.characters[0]))
    .bind(format!("oteryn:item.tibia.i{QUIVER}"))
    .bind(format!("oteryn:item.tibia.i{ARROW}"))
    .fetch_one(&mut connection)
    .await?;
    Ok(count)
}

async fn move_item(
    client: &mut DevClientSession,
    source: ItemHandle,
    destination: oteryn_dev_client::ItemMoveDestination,
) -> TestResult {
    use oteryn_dev_client::client_runtime::inventory::MoveRequest;
    let result = client
        .session_mut()
        .move_item_counted(MoveRequest {
            source,
            destination,
            count: None,
        })
        .await
        .map_err(|error| {
            format!("I17c capacity setup MOVE {source} to {destination:?}: {error}")
        })?;
    if result.outcome != ItemMoveOutcome::Moved {
        return Err(format!("I17c capacity setup MOVE failed: {result:?}").into());
    }
    Ok(())
}

async fn verify_full_quiver_refusal(
    client: &mut AuditedClient,
    handle: ItemHandle,
    arrow: std::num::NonZeroU32,
    capture: &mut Vec<HotkeyReceipt>,
) -> TestResult {
    let mut fillers = Vec::new();
    for id in QUIVER_FILLERS {
        let definition = reference(id)?;
        fillers.push(definition);
        move_quiver_filler(client, handle, definition, true).await?;
    }
    let views = client
        .session_mut()
        .container_views()
        .cloned()
        .ok_or("quiver not open")?;
    let [view] = views.views.as_slice() else {
        return Err("expected only the quiver view".into());
    };
    check_quiver_slots(view, handle)?;
    if view.entries.len() != QUIVER_CAPACITY
        || view.entries.len() != fillers.len() + 1
        || fillers.iter().any(|definition| {
            view.entries
                .iter()
                .filter(|entry| entry.item_definition_ref == *definition && entry.count.get() == 1)
                .count()
                != 1
        })
        || !view
            .entries
            .iter()
            .any(|entry| entry.item_definition_ref == arrow && entry.count.get() == ARROWS)
    {
        return Err(format!("I17c expected exact full quiver: {view:?}").into());
    }
    let before = inventory(client)?;
    hotkey(
        client,
        reference(BLOCKED_AMMO)?,
        ItemMoveOutcome::NoRoom,
        capture,
    )
    .await?;
    capture
        .last_mut()
        .ok_or("missing quiver refusal receipt")?
        .full_quiver = Some(
        fillers
            .iter()
            .map(|item| (item.get(), 1))
            .chain([(arrow.get(), ARROWS)])
            .collect(),
    );
    client.service_liveness(Duration::from_millis(50)).await?;
    check_step_frames(client, &before, &[], Some(QuiverFrames::Unchanged(&views)))?;
    capture_displayed_custody(client, capture)?;

    for definition in fillers {
        move_quiver_filler(client, handle, definition, false).await?;
    }
    await_quiver_view(client, handle, arrow, ARROWS).await
}

async fn move_quiver_filler(
    client: &mut AuditedClient,
    handle: ItemHandle,
    definition: std::num::NonZeroU32,
    into_quiver: bool,
) -> TestResult {
    use oteryn_dev_client::ItemMoveDestination;
    let before = inventory(client)?;
    let mut views = client
        .session_mut()
        .container_views()
        .cloned()
        .ok_or("quiver not open")?;
    let [view] = views.views.as_mut_slice() else {
        return Err("expected only the quiver view".into());
    };
    if view.container_handle != handle {
        return Err("I17c wrong quiver view".into());
    }
    let (entry, expected_inventory, moves, destination) = if into_quiver {
        let entry = *before
            .entries
            .iter()
            .find(|item| item.item_definition_ref == definition)
            .ok_or("missing carried quiver filler")?;
        view.entries.insert(0, entry);
        let moves = [(definition, Destination::Quiver)];
        let expected = expected_inventory(&before, &moves)?;
        (
            entry,
            expected,
            moves,
            ItemMoveDestination::Container(handle, None),
        )
    } else {
        let index = view
            .entries
            .iter()
            .position(|entry| entry.item_definition_ref == definition)
            .ok_or("missing nested quiver filler")?;
        let entry = view.entries.remove(index);
        let mut expected = before.clone();
        expected.entries.push(entry);
        (
            entry,
            expected,
            [(definition, Destination::Backpack)],
            ItemMoveDestination::MainBackpack,
        )
    };
    move_item(client, entry.handle, destination).await?;
    await_custody(
        client,
        definition,
        Custody {
            carried: if into_quiver {
                0
            } else {
                u64::from(entry.count.get())
            },
            worn: None,
        },
    )
    .await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let observed = client.session_mut().container_views();
        // The source can leave the inventory projection before the new quiver
        // projection is published. Bind only that filler to its new view handle.
        if into_quiver
            && let Some(actual) = observed.and_then(|views| views.views.first())
            && let Some(moved) = actual.entries.first()
            && moved.item_definition_ref == definition
            && actual
                .entries
                .iter()
                .filter(|entry| entry.handle == moved.handle)
                .count()
                == 1
        {
            views.views[0].entries[0].handle = moved.handle;
        }
        if observed == Some(&views) {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "I17c filler MOVE view mismatch: expected={views:?}; observed={observed:?}"
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(20)).await?;
    }
    check_expected_frames(
        client,
        &expected_inventory,
        &moves,
        Some(QuiverFrames::Unchanged(&views)),
        None,
    )
}

fn capture_displayed_custody(
    client: &mut DevClientSession,
    capture: &mut [HotkeyReceipt],
) -> TestResult {
    let receipt = capture.last_mut().ok_or("missing hotkey receipt")?;
    receipt.displayed_inventory =
        oteryn_protocol_oteryn::item_view::encode_character_inventory_with_appearances(
            &inventory(client)?,
            true,
            true,
        )
        .map_err(oteryn_dev_client::SessionError::ItemView)?;
    receipt.displayed_containers = client
        .session_mut()
        .container_views()
        .map(|views| {
            oteryn_protocol_oteryn::container_tree::encode_container_views_with_appearances(
                views, true, true, true,
            )
        })
        .transpose()
        .map_err(oteryn_dev_client::SessionError::ItemView)?;
    receipt.wire = oteryn_dev_client::native_session::QUALIFICATION_WIRE
        .try_with(|trace| trace.borrow().clone())?;
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<(String, Vec<HotkeyReceipt>)> {
    use Destination::{Backpack, Hand, Quiver};
    use EquipmentSlot::{LeftHand, RightHand};
    use ItemMoveOutcome::{Moved, SlotMismatch};

    let identity = character_prep::dedicated_character(clients, "NODE_BOOT_I17C_ACCOUNT").await?;
    let clients = &identity.clients(clients);
    let [shield, halberd, bow, quiver, arrow] = [
        reference(SHIELD)?,
        reference(HALBERD)?,
        reference(BOW)?,
        reference(QUIVER)?,
        reference(ARROW)?,
    ];
    let starter_left = reference(STARTER_LEFT_HAND)?;
    let starter_right = reference(STARTER_RIGHT_HAND)?;
    let mut client = prepared_character(clients).await?;
    let mut capture = Vec::new();
    let mut baseline = inventory(&client)?;
    check_step_frames(&mut client, &baseline, &[], None)?;

    let shield_carried = Custody {
        carried: 1,
        worn: None,
    };
    let off_hand = Custody {
        carried: 0,
        worn: Some(LeftHand),
    };
    let weapon_hand = Custody {
        carried: 0,
        worn: Some(RightHand),
    };
    let arrows_carried = Custody {
        carried: u64::from(ARROWS),
        worn: None,
    };
    let arrows_nested = Custody {
        carried: 0,
        worn: None,
    };

    require_custody(&client, starter_left, off_hand)?;
    require_custody(&client, starter_right, weapon_hand)?;
    hotkey(&mut client, shield, Moved, &mut capture).await?;
    await_custody(&mut client, shield, off_hand).await?;
    await_custody(&mut client, starter_left, shield_carried).await?;
    check_step_frames(
        &mut client,
        &baseline,
        &[(shield, Hand(LeftHand)), (starter_left, Backpack)],
        None,
    )?;
    capture_displayed_custody(&mut client, &mut capture)?;
    baseline = inventory(&client)?;
    require_custody(&client, starter_right, weapon_hand)?;
    if baseline.entries.len() != BACKPACK_CAPACITY {
        return Err("I17c needs an exactly full backpack for Halberd refusal".into());
    }
    hotkey(&mut client, halberd, ItemMoveOutcome::NoRoom, &mut capture).await?;
    client.service_liveness(Duration::from_millis(50)).await?;
    check_step_frames(&mut client, &baseline, &[], None)?;
    capture_displayed_custody(&mut client, &mut capture)?;
    let filler = reference(BACKPACK_FILLER)?;
    let filler_handle = baseline
        .entries
        .iter()
        .find(|item| item.item_definition_ref == filler)
        .ok_or("missing backpack filler")?
        .handle;
    let spot = client.world_spatial().actor_position;
    let mut drop_db = sqlx::PgConnection::connect(clients.url).await?;
    let filler_ids: Vec<String> = sqlx::query_scalar(
        "SELECT i.item_instance_id::text FROM game_item_container_entries e
         JOIN game_item_instances i USING (item_instance_id, world_id)
         WHERE e.character_id=$1::uuid AND e.world_id=$2::uuid AND i.lifecycle=1
           AND i.definition_production_key=$3 AND i.quantity=1",
    )
    .bind(uuid_text(&clients.characters[0]))
    .bind(uuid_text(&clients.world))
    .bind(format!("oteryn:item.tibia.i{BACKPACK_FILLER}"))
    .fetch_all(&mut drop_db)
    .await?;
    let [filler_id] = filler_ids.as_slice() else {
        return Err("I17c requires exactly one durable carried filler instance".into());
    };
    let mut after_drop = baseline.clone();
    after_drop
        .entries
        .retain(|item| item.handle != filler_handle);
    move_item(
        &mut client,
        filler_handle,
        oteryn_dev_client::ItemMoveDestination::Ground(
            oteryn_protocol_oteryn::item_view::WorldTilePosition {
                x: spot.x,
                y: spot.y,
                floor: spot.floor,
            },
        ),
    )
    .await?;
    let cell = [
        spot.x.to_be_bytes().as_slice(),
        spot.y.to_be_bytes().as_slice(),
        oteryn_protocol_oteryn::world_spatial::native_floor(spot.floor)
            .to_be_bytes()
            .as_slice(),
    ]
    .concat();
    let actual_cell: Option<Vec<u8>> = sqlx::query_scalar(
        "SELECT spatial_position FROM game_item_ground_locations
         WHERE item_instance_id=$1::uuid AND world_id=$2::uuid AND channel_id=$3::uuid
           AND runtime_scope_ownership_generation=$4::text::numeric",
    )
    .bind(filler_id)
    .bind(uuid_text(&clients.world))
    .bind(uuid_text(&clients.channel))
    .bind(clients.scope_generation.to_string())
    .fetch_optional(&mut drop_db)
    .await?;
    require_drop_cell(&cell, actual_cell.as_deref())?;
    let after_drop_capacity = expected_capacity(clients).await?;
    if after_drop_capacity.capacity != client.expected_capacity.capacity
        || after_drop_capacity.free <= client.expected_capacity.free
    {
        return Err("I17c dropped filler did not reduce committed carried weight".into());
    }
    client.expected_capacity = after_drop_capacity;
    client.await_capacity("filler-drop").await?;
    evidence(&format!(
        "I17C_CAPACITY_EXPECTED stage=filler-drop capacity={} free={}",
        after_drop_capacity.capacity, after_drop_capacity.free
    ));
    let remaining_fillers = after_drop
        .entries
        .iter()
        .filter(|item| item.item_definition_ref == filler)
        .count();
    await_custody(
        &mut client,
        filler,
        Custody {
            carried: u64::try_from(remaining_fillers)?,
            worn: None,
        },
    )
    .await?;
    check_step_frames(&mut client, &after_drop, &[], None)?;
    baseline = after_drop;
    hotkey(&mut client, halberd, Moved, &mut capture).await?;
    await_custody(&mut client, halberd, weapon_hand).await?;
    await_custody(&mut client, shield, shield_carried).await?;
    await_custody(&mut client, starter_right, shield_carried).await?;
    let halberd_moves = [
        (halberd, Hand(RightHand)),
        (shield, Backpack),
        (starter_right, Backpack),
    ];
    check_step_frames(&mut client, &baseline, &halberd_moves, None)?;
    capture_displayed_custody(&mut client, &mut capture)?;

    baseline = inventory(&client)?;
    let armed = relog(&mut client, clients).await?;
    check_step_frames(&mut client, &baseline, &[], None)?;
    require_capacity(client.expected_capacity, armed.expected_capacity)?;
    require_custody(&armed, halberd, weapon_hand)?;
    require_custody(&armed, shield, shield_carried)?;
    require_custody(&armed, starter_right, shield_carried)?;
    let reloaded = inventory(&armed)?;
    if session_independent_inventory(reloaded.clone()) != session_independent_inventory(baseline) {
        return Err("I17c worn Halberd custody changed across relog".into());
    }
    client = armed;
    baseline = reloaded;
    hotkey(&mut client, shield, Moved, &mut capture).await?;
    await_custody(&mut client, shield, off_hand).await?;
    await_custody(&mut client, halberd, shield_carried).await?;
    check_step_frames(
        &mut client,
        &baseline,
        &[(shield, Hand(LeftHand)), (halberd, Backpack)],
        None,
    )?;
    capture_displayed_custody(&mut client, &mut capture)?;

    baseline = inventory(&client)?;
    hotkey(&mut client, bow, Moved, &mut capture).await?;
    await_custody(&mut client, bow, weapon_hand).await?;
    await_custody(&mut client, shield, shield_carried).await?;
    let bow_moves = [(bow, Hand(RightHand)), (shield, Backpack)];
    check_step_frames(&mut client, &baseline, &bow_moves, None)?;
    capture_displayed_custody(&mut client, &mut capture)?;

    let before = client
        .inventory()
        .ok_or("I17c pre-refusal inventory absent")?
        .clone();
    hotkey(&mut client, arrow, SlotMismatch, &mut capture).await?;
    if client.inventory() != Some(&before) {
        return Err("I17c ammo refusal changed inventory or equipment".into());
    }
    check_step_frames(&mut client, &before, &[], None)?;
    capture_displayed_custody(&mut client, &mut capture)?;
    require_custody(&client, quiver, shield_carried)?;
    hotkey(&mut client, quiver, Moved, &mut capture).await?;
    await_custody(&mut client, quiver, off_hand).await?;
    require_custody(&client, bow, weapon_hand)?;
    require_custody(&client, arrow, arrows_carried)?;
    check_step_frames(&mut client, &before, &[(quiver, Hand(LeftHand))], None)?;
    capture_displayed_custody(&mut client, &mut capture)?;
    let quiver_handle = open_quiver(&mut client, quiver).await?;
    await_quiver_view(&mut client, quiver_handle, arrow, 0).await?;
    check_step_frames(
        &mut client,
        &before,
        &[(quiver, Hand(LeftHand))],
        Some(QuiverFrames::Arrow(quiver_handle, arrow, &[0])),
    )?;
    if quiver_arrows(clients).await? != 0 {
        return Err("I17c quiver already contained arrows".into());
    }

    baseline = inventory(&client)?;
    let views = client
        .session_mut()
        .container_views()
        .cloned()
        .ok_or("quiver not open")?;
    let worn_bow = baseline
        .equipment
        .iter()
        .find(|entry| entry.slot == RightHand && entry.item.item_definition_ref == bow)
        .ok_or("bow missing before reverse equip")?
        .item;
    move_item(
        &mut client,
        worn_bow.handle,
        oteryn_dev_client::ItemMoveDestination::MainBackpack,
    )
    .await?;
    await_custody(&mut client, bow, shield_carried).await?;
    check_step_frames(
        &mut client,
        &baseline,
        &[(bow, Backpack)],
        Some(QuiverFrames::Unchanged(&views)),
    )?;
    baseline = inventory(&client)?;
    hotkey(&mut client, bow, Moved, &mut capture).await?;
    await_custody(&mut client, bow, weapon_hand).await?;
    let bow_moves = [(bow, Hand(RightHand))];
    check_step_frames(
        &mut client,
        &baseline,
        &bow_moves,
        Some(QuiverFrames::Unchanged(&views)),
    )?;
    capture_displayed_custody(&mut client, &mut capture)?;

    baseline = inventory(&client)?;
    hotkey(&mut client, arrow, Moved, &mut capture).await?;
    await_custody(&mut client, arrow, arrows_nested).await?;
    await_quiver_view(&mut client, quiver_handle, arrow, ARROWS).await?;
    check_step_frames(
        &mut client,
        &baseline,
        &[(arrow, Quiver)],
        Some(QuiverFrames::Arrow(quiver_handle, arrow, &[0, ARROWS])),
    )?;
    // The captured arrow handle is the source of the next live move on this session.
    capture_displayed_custody(&mut client, &mut capture)?;
    move_quiver_filler(&mut client, quiver_handle, arrow, false).await?;
    if quiver_arrows(clients).await? != 0 {
        return Err("I17c pre-relog arrow handle did not remove the durable stack".into());
    }
    move_quiver_filler(&mut client, quiver_handle, arrow, true).await?;
    await_quiver_view(&mut client, quiver_handle, arrow, ARROWS).await?;
    verify_full_quiver_refusal(&mut client, quiver_handle, arrow, &mut capture).await?;
    let credited = quiver_arrows(clients).await?;
    if credited != i64::from(ARROWS) {
        return Err(format!("I17c quiver credit observed={credited}; expected={ARROWS}").into());
    }

    baseline = inventory(&client)?;
    let mut fresh = relog(&mut client, clients).await?;
    require_capacity(client.expected_capacity, fresh.expected_capacity)?;
    check_step_frames(
        &mut client,
        &baseline,
        &[],
        Some(QuiverFrames::Arrow(quiver_handle, arrow, &[ARROWS])),
    )?;
    for (item, expected) in [
        (shield, shield_carried),
        (halberd, shield_carried),
        (bow, weapon_hand),
        (quiver, off_hand),
        (arrow, arrows_nested),
        (starter_left, shield_carried),
        (starter_right, shield_carried),
    ] {
        require_custody(&fresh, item, expected)?;
    }
    let fresh_inventory = inventory(&fresh)?;
    if session_independent_inventory(fresh_inventory.clone())
        != session_independent_inventory(baseline)
    {
        return Err("I17c inventory changed across relog".into());
    }
    let quiver_handle = open_quiver(&mut fresh, quiver).await?;
    await_quiver_view(&mut fresh, quiver_handle, arrow, ARROWS).await?;
    let reloaded = quiver_arrows(clients).await?;
    if reloaded != credited {
        return Err(
            format!("I17c reloaded quiver observed={reloaded}; expected={credited}").into(),
        );
    }
    check_step_frames(
        &mut fresh,
        &fresh_inventory,
        &[],
        Some(QuiverFrames::Arrow(quiver_handle, arrow, &[ARROWS])),
    )?;
    move_quiver_filler(&mut fresh, quiver_handle, arrow, false).await?;
    if quiver_arrows(clients).await? != 0 {
        return Err("I17c arrow handle did not remove the durable stack".into());
    }
    move_quiver_filler(&mut fresh, quiver_handle, arrow, true).await?;
    await_quiver_view(&mut fresh, quiver_handle, arrow, ARROWS).await?;
    if quiver_arrows(clients).await? != credited {
        return Err("I17c arrow handle round trip changed durable quantity".into());
    }
    let fresh_inventory = inventory(&fresh)?;
    harness_support::asserted_logout(&mut fresh, clients.url).await?;
    check_step_frames(
        &mut fresh,
        &fresh_inventory,
        &[],
        Some(QuiverFrames::Arrow(quiver_handle, arrow, &[ARROWS])),
    )?;
    let expected = [
        (shield, Moved),
        (halberd, ItemMoveOutcome::NoRoom),
        (halberd, Moved),
        (shield, Moved),
        (bow, Moved),
        (arrow, SlotMismatch),
        (quiver, Moved),
        (bow, Moved),
        (arrow, Moved),
        (reference(BLOCKED_AMMO)?, ItemMoveOutcome::NoRoom),
    ];
    if capture.len() != expected.len()
        || capture
            .iter()
            .zip(expected)
            .any(|(receipt, (definition, outcome))| {
                receipt.definition != definition.get() || receipt.outcome != format!("{outcome:?}")
            })
    {
        return Err("I17c incomplete native replay sequence".into());
    }
    Ok((
        format!(
            "halberd-displaced-shield-and-weapon;shield-displaced-halberd;bow-retained-quiver;backpack-and-quiver=NoRoom;missing-quiver=SlotMismatch;quiver-wire-arrows={ARROWS};quiver-pg-arrows={reloaded};relog=verified"
        ),
        capture,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_protocol_oteryn::{container_tree::ContainerView, item_view::ItemEntry};

    #[test]
    fn rejects_wrong_custody_even_when_the_next_frame_repairs_it() -> TestResult {
        use Destination::{Backpack, Hand};
        use EquipmentSlot::{LeftHand, RightHand};

        let item = |id| -> TestResult<ItemEntry> {
            Ok(ItemEntry {
                appearance_id: 0,
                handle: ItemHandle::new(u64::from(id)).ok_or("zero handle")?,
                item_definition_ref: std::num::NonZeroU32::new(id).ok_or("zero definition")?,
                count: std::num::NonZeroU32::MIN,
                sub_type: 0,
            })
        };
        let [shield, starter, halberd, bow] = [
            item(SHIELD)?,
            item(STARTER_RIGHT_HAND)?,
            item(HALBERD)?,
            item(BOW)?,
        ];
        let before = CharacterInventory {
            entries: vec![halberd, bow],
            equipment: vec![
                EquippedItem {
                    slot: LeftHand,
                    item: shield,
                },
                EquippedItem {
                    slot: RightHand,
                    item: starter,
                },
            ],
            ..Default::default()
        };

        let melee = [
            (halberd.item_definition_ref, Hand(RightHand)),
            (shield.item_definition_ref, Backpack),
            (starter.item_definition_ref, Backpack),
        ];
        let after_melee = expected_inventory(&before, &melee)?;
        let shield_still_worn = expected_inventory(&before, &[melee[0], melee[2]])?;

        let distance = [
            (bow.item_definition_ref, Hand(RightHand)),
            (halberd.item_definition_ref, Backpack),
        ];
        let after_distance = expected_inventory(&after_melee, &distance)?;
        let bow_still_carried = expected_inventory(&after_melee, &[distance[1]])?;

        let distance_with_shield = [
            (bow.item_definition_ref, Hand(RightHand)),
            (shield.item_definition_ref, Backpack),
            (starter.item_definition_ref, Backpack),
        ];
        let after_distance_with_shield = expected_inventory(&before, &distance_with_shield)?;
        let bow_and_shield_worn =
            expected_inventory(&before, &[distance_with_shield[0], distance_with_shield[2]])?;
        // A partial displacement during a NoRoom reply must fail even if it rolls back on the wire.
        assert!(check_inventory_frame(&before, &shield_still_worn, &[]).is_err());

        for (moves, wrong, repaired) in [
            (&melee[..], shield_still_worn, after_melee),
            (&distance[..], bow_still_carried, after_distance),
            (
                &distance_with_shield[..],
                bow_and_shield_worn,
                after_distance_with_shield,
            ),
        ] {
            check_inventory_frame(&repaired, &repaired, moves)?;
            assert!(
                [&wrong, &repaired]
                    .into_iter()
                    .try_for_each(|frame| { check_inventory_frame(&repaired, frame, moves) })
                    .is_err(),
                "a repaired frame must not excuse an earlier custody error"
            );
        }
        Ok(())
    }

    #[test]
    fn busy_rejects_vitals_change_even_when_the_next_frame_restores_it() -> TestResult {
        use oteryn_dev_client::native_session::AppliedDelta;
        use oteryn_protocol_oteryn::actor_spell::ActorVitals;
        let before = ActorVitals {
            mana: 100,
            max_mana: 100,
            ..Default::default()
        };
        let frame = |sequence, value| {
            SessionEvent::ActorVitals(AppliedDelta {
                server_sequence: sequence,
                base_revision: sequence - 1,
                new_revision: sequence,
                value,
            })
        };
        let spatial = oteryn_dev_client::native_session::WorldSpatialObservation {
            content_generation: [1; 32],
            actor_position: oteryn_dev_client::native_session::ActorPosition {
                x: 1,
                y: 1,
                floor: 7,
            },
        };
        check_busy_frames(&[frame(2, before)], Some(&before), &spatial)?;
        let changed = ActorVitals { mana: 99, ..before };
        let error = check_busy_frames(
            &[frame(1, changed), frame(2, before)],
            Some(&before),
            &spatial,
        )
        .err()
        .ok_or("Busy retry accepted a mana decrease followed by restoration")?;
        assert!(error.to_string().contains("sequence=1"));
        Ok(())
    }

    #[test]
    fn busy_rejects_movement_even_when_the_next_frame_restores_position() -> TestResult {
        use oteryn_dev_client::native_session::{
            ActorPosition, AppliedDelta, WorldSpatialObservation,
        };
        let before = WorldSpatialObservation {
            content_generation: [1; 32],
            actor_position: ActorPosition {
                x: 1,
                y: 1,
                floor: 7,
            },
        };
        let moved = WorldSpatialObservation {
            actor_position: ActorPosition {
                x: 2,
                ..before.actor_position
            },
            ..before
        };
        let frame = |sequence, value| {
            SessionEvent::WorldSpatial(AppliedDelta {
                server_sequence: sequence,
                base_revision: sequence - 1,
                new_revision: sequence,
                value,
            })
        };
        check_busy_frames(&[frame(2, before)], None, &before)?;
        let error = check_busy_frames(&[frame(1, moved), frame(2, before)], None, &before)
            .err()
            .ok_or("Busy retry accepted movement followed by return")?;
        assert!(error.to_string().contains("sequence=1"));
        let late = SessionEvent::WorldSpatialEntities(AppliedDelta {
            server_sequence: 3,
            base_revision: 2,
            new_revision: 3,
            value: oteryn_protocol_oteryn::world_spatial_entities::WorldSpatialEntitiesDelta {
                content_generation: moved.content_generation,
                actor_position: moved.actor_position,
                enter: vec![],
                update: vec![],
                leave: vec![],
            },
        });
        check_busy_frames(&[frame(2, before)], None, &before)?;
        assert!(check_busy_frames(&[late, frame(4, before)], None, &before).is_err());
        Ok(())
    }

    #[test]
    fn admission_capacity_must_be_the_next_sequence() -> TestResult {
        require_admission_sequence(8, 8)?;
        assert!(require_admission_sequence(8, 9).is_err());
        Ok(())
    }

    #[test]
    fn filler_drop_requires_exact_ground_cell() -> TestResult {
        require_drop_cell(&[1, 2, 3], Some(&[1, 2, 3]))?;
        assert!(require_drop_cell(&[1, 2, 3], None).is_err());
        assert!(require_drop_cell(&[1, 2, 3], Some(&[1, 2, 4])).is_err());
        Ok(())
    }

    #[test]
    fn capacity_rejects_wrong_total_and_free_independently() -> TestResult {
        let expected = InventoryCapacity {
            capacity: 251_000,
            free: 220_950,
        };
        require_capacity(expected, expected)?;
        assert!(
            require_capacity(
                expected,
                InventoryCapacity {
                    capacity: 251_001,
                    ..expected
                }
            )
            .is_err()
        );
        assert!(
            require_capacity(
                expected,
                InventoryCapacity {
                    free: 220_951,
                    ..expected
                }
            )
            .is_err()
        );
        Ok(())
    }

    #[test]
    fn quiver_proof_rejects_missing_stale_and_wrong_client_contents() -> TestResult {
        let handle = ItemHandle::new(1).ok_or("test quiver handle")?;
        let other = ItemHandle::new(2).ok_or("test other handle")?;
        let arrow = std::num::NonZeroU32::new(ARROW).ok_or("test arrow definition")?;
        let count = std::num::NonZeroU32::new(ARROWS).ok_or("test stack count")?;
        let entry = ItemEntry {
            appearance_id: 0,
            handle: other,
            item_definition_ref: arrow,
            count,
            sub_type: 0,
        };
        let mut views = ContainerViews {
            views: vec![ContainerView {
                view_id: 0,
                container_handle: handle,
                parent_handle: None,
                capacity: 6,
                entries: vec![],
                browse: None,
            }],
        };
        assert!(check_quiver_view(None, handle, arrow, ARROWS).is_err());
        check_quiver_view(Some(&views), handle, arrow, 0)?;
        assert!(check_quiver_view(Some(&views), handle, arrow, ARROWS).is_err());
        views.views[0].entries.push(entry);
        assert!(check_quiver_view(Some(&views), other, arrow, ARROWS).is_err());
        assert!(check_quiver_view(Some(&views), handle, arrow, ARROWS - 1).is_err());
        let wrong = std::num::NonZeroU32::new(SHIELD).ok_or("test wrong definition")?;
        assert!(check_quiver_view(Some(&views), handle, wrong, ARROWS).is_err());
        check_quiver_view(Some(&views), handle, arrow, ARROWS)?;
        views.views[0].capacity = 7;
        assert!(check_quiver_view(Some(&views), handle, arrow, ARROWS).is_err());
        let entry = views.views[0].entries[0].clone();
        views.views[0].entries.resize(QUIVER_CAPACITY, entry);
        assert!(check_quiver_slots(&views.views[0], handle).is_err());
        views.views[0].capacity = 6;
        check_quiver_slots(&views.views[0], handle)?;
        Ok(())
    }
}
