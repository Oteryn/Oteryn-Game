//! C03 client replay capture: request the real native Offence and Defence combat-stat pages and
//! preserve the command-result payloads consumed by the Cyclopedia character panel.

use super::*;
use oteryn_dev_client::client_ui::cyclopedia_character::{
    CyclopediaCharacterPanel, Intent, apply_result, combat_rows, request,
};
use oteryn_dev_client::native_session::{Admission, Session, SessionStream};
use oteryn_protocol_oteryn::cyclopedia_character as wire;

fn evidence_token(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || "._:-".contains(character) {
                character
            } else {
                '-'
            }
        })
        .collect()
}

async fn combat_page(
    session: &mut Session<impl SessionStream>,
    tab: wire::CharacterTab,
    armor: i64,
) -> TestResult<(u64, u64, CombatStats)> {
    let mut panel = CyclopediaCharacterPanel {
        selected: true,
        tab,
        ..Default::default()
    };
    let command = request(&mut panel, Intent::Tab).ok_or("C03 client request was not built")?;
    let result = oteryn_dev_client::client_runtime::raw_feature::send(session, &command).await?;
    if result.status != CommandStatus::Accepted {
        return Err(format!("C03 {tab:?} combat page refused: {result:?}").into());
    }
    let stats = CombatStats::decode(&result.payload)
        .map_err(|error| format!("C03 server {tab:?} payload undecodable: {error:?}"))?;
    if stats.tab() != tab || !apply_result(&mut panel, &result) {
        return Err(format!("C03 panel did not accept {tab:?}").into());
    }
    check_stats(&stats, armor)?;
    let rendered = combat_rows(&panel);
    let keys = Stat::for_tab(tab);
    if !rendered.iter().map(|row| row.key).eq(keys.iter().copied()) {
        return Err(format!("C03 {tab:?} rendered combat row order or count differs").into());
    }
    for (row, &key) in rendered.iter().zip(keys) {
        use wire::combat::CombatStatUnit;
        let value = match (expected(key, armor), key.unit()) {
            (None, _) => "Unavailable".to_owned(),
            (Some(value), CombatStatUnit::PartsPerMillion) => {
                let magnitude = value.unsigned_abs();
                let sign = if value < 0 { "-" } else { "" };
                format!("{sign}{}.{:04}%", magnitude / 10_000, magnitude % 10_000)
            }
            (Some(value), CombatStatUnit::Seconds) => format!("{value} seconds"),
            (Some(value), _) => value.to_string(),
        };
        let label = match key {
            Stat::CriticalChanceBase => "Critical Chance Base",
            Stat::CriticalDamageBase => "Critical Damage Base",
            Stat::Armor => "Armor",
            Stat::LifeLeech => "Life Leech",
            Stat::ManaLeech => "Mana Leech",
            Stat::PhysicalReflection => "Physical Reflection",
            Stat::Cleave => "Cleave",
            Stat::PerfectShot1 => "Perfect Shot1",
            Stat::Onslaught => "Onslaught",
            _ => &row.label,
        };
        if row.label != label || row.value != value {
            return Err(format!(
                "C03 {tab:?} rendered {key:?}: expected {label}: {value}, observed {row:?}"
            )
            .into());
        }
    }
    Ok((result.command_id, result.server_sequence, stats))
}

fn digest(bytes: &[u8]) -> [u8; 32] {
    use sha2::Digest as _;
    sha2::Sha256::digest(bytes).into()
}

async fn save_capture(
    dir: &Path,
    capture: oteryn_dev_client::WireCapture,
) -> TestResult<[[u8; 32]; 2]> {
    use std::io::Write as _;
    let oteryn_dev_client::WireBytes {
        server,
        client: commands,
    } = capture.take().await?;
    let mut hashes = [[0; 32]; 2];
    for (index, (name, bytes)) in [("server.wire", server), ("commands.wire", commands)]
        .into_iter()
        .enumerate()
    {
        if bytes.is_empty() {
            return Err(format!("C03 capture {name} is empty").into());
        }
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dir.join(name))?
            .write_all(&bytes)?;
        hashes[index] = digest(&bytes);
    }
    Ok(hashes)
}

const REPLAY_TEST: &str = concat!(module_path!(), "::c03_replays_live_session_and_drag");

async fn named_replay(
    directory: &Path,
    character: [u8; 16],
    sessions: [String; 2],
    hashes: [[[u8; 32]; 2]; 2],
) -> TestResult {
    let executable = std::env::current_exe()?;
    let replay_dir = directory.to_owned();
    let witness = serde_json::to_string(&(character, sessions, hashes))?;
    let output = tokio::task::spawn_blocking(move || {
        std::process::Command::new("timeout")
            .args(["--kill-after=1s", "15s"])
            .arg(executable)
            .env("OTERYN_C03_REPLAY_DIR", replay_dir)
            .env("OTERYN_C03_CAPTURE_WITNESS", witness)
            .args([
                "--exact",
                "--ignored",
                "--nocapture",
                REPLAY_TEST
                    .strip_prefix(concat!(env!("CARGO_CRATE_NAME"), "::"))
                    .unwrap_or(REPLAY_TEST),
            ])
            .output()
    })
    .await??;
    let stdout = String::from_utf8(output.stdout)?;
    let session = directory
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("C03 session directory")?;
    let marker = format!("C03_LIVE_REPLAY {session}");
    if !output.status.success()
        || stdout.lines().filter(|line| *line == marker).count() != 1
        || stdout
            .lines()
            .filter(|line| *line == "running 1 test")
            .count()
            != 1
        || stdout
            .lines()
            .filter(|line| {
                line.starts_with("test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured;")
            })
            .count()
            != 1
    {
        return Err(format!(
            "C03 named replay failed: {stdout} {}",
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    let log = directory.with_extension("replay.log");
    std::fs::write(&log, &stdout)?;
    evidence(&format!(
        "C03_NAMED_REPLAY passed=1 capture={} replay_log={}",
        directory.display(),
        log.display()
    ));
    Ok(())
}

use oteryn_protocol_oteryn::item_view as items;
use wire::combat::{CombatStat as Stat, CombatStats};

/// Global critical baselines, the untiered/unimbued Newhaven sorcerer kit and the
/// qualified build's unsupported fields. Every defined key must match, including None.
fn expected(key: Stat, armor: i64) -> Option<i64> {
    use Stat::*;
    let value = match key {
        CriticalChance | CriticalChanceBase => 50_000,
        CriticalDamage | CriticalDamageBase => 100_000,
        AttackElement => 1,
        Armor => armor,
        DefenceTotal => 4,
        DefenceEquipment => 13,
        DefenceSkillId => 6,
        ShieldingSkill => 10,
        Mitigation => 4_699,
        CriticalChanceEquipment
        | CriticalChanceImbuement
        | CriticalDamageEquipment
        | CriticalDamageImbuement
        | LifeLeech
        | LifeLeechEquipment
        | LifeLeechImbuement
        | LifeLeechWheel
        | ManaLeech
        | ManaLeechEquipment
        | ManaLeechImbuement
        | ManaLeechWheel
        | Onslaught
        | OnslaughtEquipment
        | OnslaughtAmplification
        | Cleave
        | PerfectShot1
        | PerfectShot2
        | PerfectShot3
        | PerfectShot4
        | PerfectShot5
        | PerfectShot6
        | PerfectShot7
        | FlatDamageHealing
        | Dodge
        | DodgeWheel
        | PhysicalReflection
        | Mantra
        | MitigationWheel
        | AbsorbPhysical
        | AbsorbFire
        | AbsorbEarth
        | AbsorbEnergy
        | AbsorbIce
        | AbsorbHoly
        | AbsorbDeath => 0,
        CriticalChanceWheel
        | CriticalChanceConcoction
        | CriticalDamageWheel
        | AttackTotal
        | AttackEquipment
        | AttackSkillId
        | AttackSkill
        | AttackFightMode
        | ConvertedDamage
        | ConvertedElement
        | Accuracy1
        | Accuracy2
        | Accuracy3
        | Accuracy4
        | Accuracy5
        | Accuracy6
        | Accuracy7
        | DodgeEquipment
        | DodgeAmplification
        | MagicShieldCapacity
        | MagicShieldCapacityFlat
        | MagicShieldCapacityBonus
        | DefenceWheel
        | MitigationEquipment
        | MitigationSkill
        | Momentum
        | MomentumEquipment
        | MomentumAmplification
        | MomentumWheel
        | Transcendence
        | TranscendenceEquipment
        | TranscendenceAmplification
        | Amplification
        | Blessings
        | MaximumBlessings
        | WealthDuplexSeconds
        | OtherConcoctions => return None,
    };
    Some(value)
}

fn check_stats(stats: &CombatStats, armor: i64) -> TestResult {
    for &key in Stat::for_tab(stats.tab()) {
        let value = expected(key, armor);
        let actual = stats.get(key);
        if actual != value {
            return Err(format!(
                "C03 {:?} {key:?} expected {value:?}, observed {actual:?}",
                stats.tab()
            )
            .into());
        }
    }
    Ok(())
}

async fn read_pages(
    session: &mut Session<impl SessionStream>,
    armor: i64,
    after_sequence: u64,
) -> TestResult<(CombatStats, CombatStats)> {
    let (off_id, off_sequence, off) =
        combat_page(session, wire::CharacterTab::Offence, armor).await?;
    let (def_id, def_sequence, def) =
        combat_page(session, wire::CharacterTab::Defence, armor).await?;
    if off_sequence <= after_sequence
        || def_sequence <= off_sequence
        || def_id <= off_id
        || def.observed_at_unix_ms < off.observed_at_unix_ms
        || def.character_revision != off.character_revision
        || def.equipment_revision != off.equipment_revision
    {
        return Err("C03 inconsistent page revisions, timestamps or frame order".into());
    }
    Ok((off, def))
}

async fn drag_jacket(
    session: &mut Session<impl SessionStream>,
    chest: items::ItemEntry,
) -> TestResult {
    use oteryn_dev_client::client_ui::{equipment, inventory::movement::Movement};
    let slots = equipment::rows(
        session.inventory(),
        session
            .selected_capabilities()
            .contains(&items::CAPABILITY_ITEM_EQUIP_DROP_V1),
    );
    let drag = slots
        .iter()
        .find(|slot| {
            slot.destination == items::ItemMoveDestination::Equipment(items::EquipmentSlot::Armor)
        })
        .filter(|slot| slot.item == Some(chest))
        .and_then(|slot| slot.drag_item())
        .ok_or("C03 armor slot did not expose the jacket drag handle")?;
    let backpack = slots
        .iter()
        .find(|slot| slot.available && slot.destination == items::ItemMoveDestination::MainBackpack)
        .ok_or("C03 backpack drop destination absent")?;
    let mut movement = Movement::default();
    if !movement.begin(drag) {
        return Err("C03 jacket drag refused".into());
    }
    let request = movement
        .drop_on(
            Some(backpack.destination),
            session
                .selected_capabilities()
                .contains(&items::CAPABILITY_ITEM_STACK_COUNT_V1),
        )
        .ok_or("C03 jacket drop produced no command")?;
    let moved = oteryn_dev_client::client_runtime::inventory::send(session, request)
        .await?
        .ok_or("C03 shipped movement adapter refused the drop")?;
    if moved.outcome != items::ItemMoveOutcome::Moved {
        return Err(format!("C03 first unequip refused: {moved:?}").into());
    }
    Ok(())
}

fn worn_jacket(session: &Session<impl SessionStream>) -> TestResult<items::ItemEntry> {
    session
        .inventory()
        .and_then(|inventory| {
            inventory
                .equipment
                .iter()
                .find(|entry| entry.slot == items::EquipmentSlot::Armor)
        })
        .map(|entry| entry.item)
        .ok_or_else(|| "C03 starter armour absent".into())
}

#[tokio::test]
#[ignore = "requires both fresh C03 wire captures"]
async fn c03_replays_live_session_and_drag() -> TestResult {
    let root = std::path::PathBuf::from(required("OTERYN_C03_REPLAY_DIR")?);
    let (character, sessions, hashes): ([u8; 16], [String; 2], [[[u8; 32]; 2]; 2]) =
        serde_json::from_str(&required("OTERYN_C03_CAPTURE_WITNESS")?)?;
    if sessions[0] == sessions[1]
        || root.file_name().and_then(|name| name.to_str()) != Some(&sessions[0])
    {
        return Err("C03 replay session witness invalid".into());
    }
    let mut previous = None;
    let mut original_jacket = None;
    for (phase, session_name) in sessions.iter().enumerate() {
        let directory = if phase == 0 {
            root.clone()
        } else {
            root.join(session_name)
        };
        let server = std::fs::read(directory.join("server.wire"))?;
        let commands = std::fs::read(directory.join("commands.wire"))?;
        if [digest(&server), digest(&commands)] != hashes[phase] {
            return Err("C03 capture differs from this run's wire witness".into());
        }
        let admission = Admission {
            schema_revision: 1,
            character_id: crate::foundation::CharacterId::decode(&character)?,
            appearance_items: None,
            admission_material: b"offline replay bootstrap",
            client_build_id: "oteryn-dev-client/world-qualification",
            supported_capabilities: oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES,
            deadline: Duration::from_secs(5),
        };
        let stats = harness_support::replay_production_path(
            &server,
            &commands,
            admission,
            async |session| {
                let actual = format!(
                    "c03-{}",
                    session
                        .join_snapshot()
                        .game_session_id
                        .as_bytes()
                        .iter()
                        .map(|byte| format!("{byte:02x}"))
                        .collect::<String>()
                );
                if &actual != session_name {
                    return Err("C03 wire capture has the wrong session identity".into());
                }
                if phase == 1 {
                    let inventory = session
                        .inventory()
                        .ok_or("C03 replay relog inventory absent")?;
                    check_relog_jacket(
                        inventory,
                        original_jacket.ok_or("C03 replay missing original jacket")?,
                    )?;
                    return Ok(read_pages(session, 3, 0).await?.0);
                }
                let (_, before) = read_pages(session, 4, 0).await?;
                let jacket = worn_jacket(session)?;
                original_jacket = Some(jacket);
                drag_jacket(session, jacket).await?;
                let sequence = session.last_server_sequence();
                let (off, after) = read_pages(session, 3, sequence).await?;
                validate_transition(&before, &off, 1)?;
                let inventory = session
                    .inventory()
                    .ok_or("C03 replay inventory missing after move")?;
                check_original_jacket(&inventory.entries, jacket)?;
                let mut panel = oteryn_dev_client::client_ui::inventory::InventoryPanel::default();
                panel.apply(Some(inventory.clone()));
                if !panel.select(jacket.handle) || panel.selected_item() != Some(jacket) {
                    return Err(
                        "C03 rendered backpack lost the original jacket appearance or handle"
                            .into(),
                    );
                }
                let expected_label = format!(
                    "Selected: {} ×{} (handle {}, subtype {})",
                    jacket.item_definition_ref, jacket.count, jacket.handle, jacket.sub_type
                );
                if panel.text() != expected_label {
                    return Err("C03 backpack label differs for the moved jacket".into());
                }
                if inventory
                    .equipment
                    .iter()
                    .any(|entry| entry.slot == items::EquipmentSlot::Armor)
                {
                    return Err("C03 replay armor slot remains occupied after move".into());
                }
                Ok(after)
            },
        )
        .await?;
        if let Some(before) = previous {
            validate_transition(&before, &stats, 0)?;
        }
        previous = Some(stats);
    }
    println!("C03_LIVE_REPLAY {}", sessions[0]);
    Ok(())
}

fn check_events(
    events: Vec<oteryn_dev_client::SessionEvent>,
    capacity: &mut harness_support::CapacityAssertions,
    expected_move: Option<(u64, items::ItemEntry)>,
) -> TestResult<bool> {
    use oteryn_dev_client::SessionEvent;
    let mut moved = false;
    for event in events {
        match event {
            SessionEvent::Inventory(delta)
                if !moved
                    && expected_move
                        .is_some_and(|(sequence, _)| delta.server_sequence == sequence) =>
            {
                let (_, jacket) = expected_move.ok_or("C03 move witness missing")?;
                check_original_jacket(&delta.value.entries, jacket)?;
                if delta
                    .value
                    .equipment
                    .iter()
                    .any(|entry| entry.slot == items::EquipmentSlot::Armor)
                {
                    return Err("C03 inventory publication kept the armor slot occupied".into());
                }
                moved = true;
            }
            SessionEvent::InventoryCapacity(delta) => {
                capacity.observe_capacity(delta.value, delta.server_sequence, &mut None)?;
            }
            SessionEvent::Inventory(_)
            | SessionEvent::ContainerViews(_)
            | SessionEvent::OpenContainer(_)
            | SessionEvent::QuestLog(_)
            | SessionEvent::PlayerTrade(_)
            | SessionEvent::NpcTradeWindow(_)
            | SessionEvent::AchievementEarned(_) => {
                return Err(format!("C03 unexpected side effect: {event:?}").into());
            }
            _ => {}
        }
    }
    Ok(moved)
}

async fn await_move_publication(
    client: &mut oteryn_dev_client::DevClientSession,
    capacity: &mut harness_support::CapacityAssertions,
    sequence: u64,
    jacket: items::ItemEntry,
) -> TestResult<()> {
    let expected = sequence
        .checked_add(1)
        .ok_or("C03 move sequence overflow")?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err(format!(
                "C03 inventory publication missing at sequence {expected}, last sequence {}",
                client.last_server_sequence()
            )
            .into());
        }
        let events = client.wait_for_events(remaining).await?;
        if check_events(events, capacity, Some((expected, jacket)))? {
            return Ok(());
        }
        if client.last_server_sequence() >= expected {
            return Err(format!(
                "C03 expected inventory at sequence {expected}, consumed through {}",
                client.last_server_sequence()
            )
            .into());
        }
    }
}

async fn release(
    client: &mut oteryn_dev_client::DevClientSession,
    url: &str,
    capacity: &mut harness_support::CapacityAssertions,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    while client
        .session_mut()
        .combat_state()
        .is_none_or(|state| state.in_fight)
    {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err("C03 client combat lock did not clear before logout".into());
        }
        let events = client.wait_for_events(remaining).await?;
        check_events(events, capacity, None)?;
    }
    harness_support::asserted_logout(client, url).await?;
    check_events(client.take_events(), capacity, None)?;
    Ok(())
}

fn validate_transition(
    previous: &CombatStats,
    next: &CombatStats,
    equipment_steps: u64,
) -> TestResult {
    if next.observed_at_unix_ms <= previous.observed_at_unix_ms
        || next.character_revision < previous.character_revision
        || previous.equipment_revision.checked_add(equipment_steps) != Some(next.equipment_revision)
    {
        return Err("C03 stale or unexpected combat snapshot revision".into());
    }
    Ok(())
}

fn check_relog_jacket(
    inventory: &items::CharacterInventory,
    original: items::ItemEntry,
) -> TestResult {
    use oteryn_dev_client::client_ui::inventory::InventoryPanel;

    let mut panel = InventoryPanel::default();
    panel.apply(Some(inventory.clone()));
    let rows = panel.rows();
    let mut jackets = rows
        .iter()
        .filter(|row| row.item_definition_ref == original.item_definition_ref);
    let jacket = jackets
        .next()
        .ok_or("C03 relog jacket absent from backpack panel")?;
    if jackets.next().is_some()
        || original.appearance_id == 0
        || *jacket
            != (items::ItemEntry {
                handle: jacket.handle,
                ..original
            })
        || !panel.select(jacket.handle)
        || panel.selected_item() != Some(*jacket)
        || inventory
            .equipment
            .iter()
            .any(|entry| entry.slot == items::EquipmentSlot::Armor)
    {
        return Err("C03 relog jacket appearance, quantity, or backpack custody differs".into());
    }
    Ok(())
}

fn check_original_jacket(entries: &[items::ItemEntry], chest: items::ItemEntry) -> TestResult {
    if !entries
        .iter()
        .filter(|item| item.handle == chest.handle)
        .eq([&chest])
    {
        return Err("C03 original jacket is absent from the same-session backpack".into());
    }
    Ok(())
}

#[test]
fn c03_rejects_an_identical_jacket_with_a_different_handle() -> TestResult {
    let chest = items::ItemEntry {
        appearance_id: 0,
        handle: std::num::NonZeroU64::MIN,
        item_definition_ref: std::num::NonZeroU32::MIN,
        count: std::num::NonZeroU32::MIN,
        sub_type: 0,
    };
    let replacement = items::ItemEntry {
        handle: std::num::NonZeroU64::new(2).ok_or("replacement handle")?,
        ..chest
    };
    check_original_jacket(&[chest], chest)?;
    assert!(check_original_jacket(&[replacement], chest).is_err());
    Ok(())
}

pub(super) type StoredItem = (String, Option<i16>, Option<String>, String, i64);

pub(super) async fn stored_custody(clients: &SeamClients<'_>) -> TestResult<Vec<StoredItem>> {
    use sqlx::Connection as _;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_as(
        "WITH RECURSIVE carried(id, slot, parent) AS (
             (SELECT item_instance_id, slot, NULL::uuid
             FROM game_character_equipment_slots WHERE character_id=encode($1,'hex')::uuid
             UNION ALL
             SELECT item_instance_id, NULL::smallint, parent_item_instance_id
             FROM game_item_container_entries WHERE character_id=encode($1,'hex')::uuid)
             UNION ALL
             SELECT e.item_instance_id, NULL::smallint, e.parent_item_instance_id
             FROM game_item_nested_entries e JOIN carried p ON p.id=e.parent_item_instance_id
         )
         SELECT id::text, slot, parent::text, definition_production_key, quantity
         FROM carried JOIN game_item_instances ON item_instance_id=id
         ORDER BY carried.id",
    )
    .bind(clients.characters[1].as_slice())
    .fetch_all(&mut database)
    .await?)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    // Untouched Characters: what earlier rows walked, looted or built cannot change this row.
    let (accounts, characters) =
        super::character_prep::dedicated_slots(clients, &[(1, "NODE_BOOT_C03_CLIENT_ACCOUNT")])
            .await?;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let parent =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("C03 live capture directory absent")?;
    let index = provisioning::item_index()?;
    let mut expected = starter_inventory::newhaven_loadout("sorcerer", |id| {
        provisioning::item_reference(&index, id)
    })?;
    let first_capture = oteryn_dev_client::WireCapture::default();
    let mut client =
        connect_character_observed(clients, 0xc3, 1, Some(first_capture.clone())).await?;
    let session = client.join_snapshot().game_session_id;
    let session_hex: String = session
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let directory = Path::new(&parent)
        .canonicalize()?
        .join(format!("c03-{session_hex}"));
    std::fs::create_dir(&directory)?;
    let inventory = client.inventory().ok_or("C03 initial inventory absent")?;
    starter_inventory::check_starter(inventory, &expected)?;
    let chest = inventory
        .equipment
        .iter()
        .find(|entry| entry.slot == items::EquipmentSlot::Armor)
        .ok_or("C03 starter armour absent")?
        .item;
    if chest.item_definition_ref != provisioning::item_reference(&index, 3561)?
        || inventory
            .entries
            .iter()
            .any(|entry| entry.item_definition_ref == chest.item_definition_ref)
    {
        return Err("C03 missing discriminating starter armour pre-state".into());
    }

    let mut expected_entries = inventory.entries.clone();
    expected_entries.push(chest);
    let expected_equipment = inventory
        .equipment
        .iter()
        .filter(|entry| entry.slot != items::EquipmentSlot::Armor)
        .copied()
        .collect::<Vec<_>>();
    let expected_backpack = inventory.main_backpack;
    let mut expected_custody = stored_custody(clients).await?;
    use sqlx::Connection as _;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let backpack: String = sqlx::query_scalar(
        "SELECT item_instance_id::text FROM game_item_container_slots
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(clients.characters[1].as_slice())
    .fetch_one(&mut db)
    .await?;
    db.close().await?;
    // The durable equipment slot number differs from the wire discriminant.
    const STORED_TORSO_SLOT: i16 = 2;
    let jacket = expected_custody
        .iter_mut()
        .find(|item| item.1 == Some(STORED_TORSO_SLOT))
        .ok_or("C03 stored armour absent")?;
    if jacket.3 != "oteryn:item.tibia.i3561" || jacket.4 != 1 {
        return Err(format!(
            "C03 stored jacket expected slot={STORED_TORSO_SLOT} definition=oteryn:item.tibia.i3561 quantity=1, observed {jacket:?}"
        ).into());
    }
    jacket.1 = None;
    jacket.2 = Some(backpack);
    let mut capacity = super::full_row_c03::capacity_baseline(clients, &mut client).await?;
    let (_, before) = read_pages(client.session_mut(), 4, 0).await?;
    check_events(client.take_events(), &mut capacity, None)?;
    drag_jacket(client.session_mut(), chest).await?;
    let move_sequence = client.session_mut().last_server_sequence();
    await_move_publication(&mut client, &mut capacity, move_sequence, chest).await?;
    expected
        .equipment
        .retain(|entry| entry.0 != items::EquipmentSlot::Armor);
    expected.entries.push((chest.item_definition_ref, 1));

    let (off, after) = read_pages(client.session_mut(), 3, move_sequence).await?;
    validate_transition(&before, &off, 1)?;
    check_events(client.take_events(), &mut capacity, None)?;
    let inventory = client.inventory().ok_or("C03 post-move inventory absent")?;
    starter_inventory::check_starter(inventory, &expected)?;
    check_original_jacket(&inventory.entries, chest)?;
    if inventory.entries.len() != expected_entries.len()
        || expected_entries
            .iter()
            .any(|item| !inventory.entries.contains(item))
        || inventory.equipment != expected_equipment
        || inventory.main_backpack != expected_backpack
    {
        return Err("C03 move changed unrelated same-session custody".into());
    }
    let first_hashes = save_capture(&directory, first_capture).await?;
    release(&mut client, clients.url, &mut capacity).await?;
    drop(client);

    let relog_capture = oteryn_dev_client::WireCapture::default();
    let mut fresh =
        connect_character_observed(clients, 0xc4, 1, Some(relog_capture.clone())).await?;
    let fresh_session = fresh.join_snapshot().game_session_id;
    if fresh_session == session {
        return Err("C03 relog reused the original session".into());
    }
    let fresh_hex: String = fresh_session
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let fresh_directory = directory.join(format!("c03-{fresh_hex}"));
    std::fs::create_dir(&fresh_directory)?;
    let relog_inventory = fresh.inventory().ok_or("C03 relog inventory absent")?;
    starter_inventory::check_starter(relog_inventory, &expected)?;
    check_relog_jacket(relog_inventory, chest)?;
    let mut capacity = super::full_row_c03::capacity_baseline(clients, &mut fresh).await?;
    let (relog, _) = read_pages(fresh.session_mut(), 3, 0).await?;
    validate_transition(&after, &relog, 0)?;
    if stored_custody(clients).await? != expected_custody {
        return Err("C03 relog PostgreSQL custody differs from the original jacket move".into());
    }
    let relog_hashes = save_capture(&fresh_directory, relog_capture).await?;
    release(&mut fresh, clients.url, &mut capacity).await?;
    verdict::indexed_timeout(
        Duration::from_secs(20),
        named_replay(
            &directory,
            clients.characters[1],
            [format!("c03-{session_hex}"), format!("c03-{fresh_hex}")],
            [first_hashes, relog_hashes],
        ),
    )
    .await
    .map_err(|_| "C03 named replay timed out")??;
    Ok(())
}

#[test]
fn c03_oracle_rejects_wrong_missing_and_stale_stats() -> TestResult {
    let mut offence =
        CombatStats::new(wire::CharacterTab::Offence, 100, 3, 2).map_err(|_| "offence fixture")?;
    for &key in Stat::for_tab(offence.tab()) {
        if let Some(value) = expected(key, 4)
            && key != Stat::LifeLeech
        {
            offence.set(key, value).map_err(|_| "stat fixture")?;
        }
    }
    assert!(check_stats(&offence, 4).is_err());
    offence
        .set(Stat::LifeLeech, 0)
        .map_err(|_| "leech fixture")?;
    check_stats(&offence, 4)?;
    offence
        .set(Stat::CriticalChance, 50_001)
        .map_err(|_| "critical fixture")?;
    assert!(check_stats(&offence, 4).is_err());
    let stale =
        CombatStats::new(wire::CharacterTab::Offence, 100, 4, 3).map_err(|_| "stale fixture")?;
    assert!(validate_transition(&offence, &stale, 1).is_err());
    let unchanged = CombatStats::new(wire::CharacterTab::Offence, 101, 4, 2)
        .map_err(|_| "unchanged fixture")?;
    assert!(validate_transition(&offence, &unchanged, 1).is_err());
    Ok(())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let result = verdict::observe(journey(clients)).await;
    if result.is_ok() {
        evidence("e2e_all scenario=C03.client status=PASS payload=cyclopedia-combat-pages");
    }
    if let Err(error) = result {
        evidence(&format!(
            "e2e_all scenario=C03.client status=FAIL evidence={}",
            evidence_token(&error.to_string())
        ));
    }
}
