//! C03 client replay capture: request the real native Offence and Defence combat-stat pages and
//! preserve the command-result payloads consumed by the Cyclopedia character panel.

use super::*;
use oteryn_dev_client::client_runtime::raw_feature::GatedCommandResult;
use oteryn_dev_client::client_ui::cyclopedia_character::{
    CyclopediaCharacterPanel, Intent, request,
};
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
    client: &mut oteryn_dev_client::DevClientSession,
    tab: wire::CharacterTab,
) -> TestResult<(GatedCommandResult, wire::combat::CombatStats)> {
    let mut panel = CyclopediaCharacterPanel {
        selected: true,
        tab,
        ..Default::default()
    };
    let command = request(&mut panel, Intent::Tab).ok_or("C03 client request was not built")?;
    let result = client
        .session_mut()
        .gated_command(command.capability, command.kind, &command.payload)
        .await?;
    if result.status != CommandStatus::Accepted {
        return Err(format!("C03 {tab:?} combat page refused: {:?}", result.status).into());
    }
    let stats = wire::combat::CombatStats::decode(&result.payload)
        .map_err(|error| format!("C03 server {tab:?} payload undecodable: {error:?}"))?;
    if stats.tab() != tab {
        return Err(format!("C03 server answered {:?} for {tab:?}", stats.tab()).into());
    }
    Ok((result, stats))
}

type LiveReplies = std::collections::BTreeMap<String, serde_json::Value>;

fn capture(
    directory: &Path,
    tab: &str,
    reply: &GatedCommandResult,
    live: &mut LiveReplies,
) -> TestResult {
    use std::io::Write as _;
    let session = directory
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("C03 capture session")?;
    let value = serde_json::json!({
        "session": session,
        "command_id": reply.command_id,
        "status": reply.status as u8,
        "server_sequence": reply.server_sequence,
        "payload": reply.payload,
    });
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(directory.join(format!("{tab}.json")))?
        .write_all(&serde_json::to_vec(&value)?)?;
    if live.insert(tab.to_owned(), value).is_some() {
        return Err("C03 duplicate live reply".into());
    }
    Ok(())
}

async fn named_replay(directory: &Path, live: LiveReplies) -> TestResult {
    let executable =
        std::env::var_os("OTERYN_C03_REPLAY_BIN").ok_or("C03 named replay binary absent")?;
    let replay_dir = directory.to_owned();
    let live_replies = serde_json::to_string(&live)?;
    let output = tokio::task::spawn_blocking(move || {
        std::process::Command::new("timeout")
            .args(["--kill-after=1s", "15s"])
            .arg(executable)
            .env("OTERYN_C03_REPLAY_DIR", replay_dir)
            .env("OTERYN_C03_LIVE_REPLIES", live_replies)
            .args([
                "--exact",
                "--ignored",
                "--nocapture",
                "cyclopedia_character::e2e_c03::e2e_c03_replays_combat_pages_with_server_observed_numbers",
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

async fn record_pages(
    client: &mut oteryn_dev_client::DevClientSession,
    directory: &Path,
    phase: &str,
    armor: i64,
    after_sequence: u64,
    live: &mut LiveReplies,
) -> TestResult<(CombatStats, CombatStats)> {
    let (offence, off) = combat_page(client, wire::CharacterTab::Offence).await?;
    let (defence, def) = combat_page(client, wire::CharacterTab::Defence).await?;
    check_stats(&off, armor)?;
    check_stats(&def, armor)?;
    if offence.server_sequence <= after_sequence
        || defence.server_sequence <= offence.server_sequence
        || defence.command_id <= offence.command_id
        || def.observed_at_unix_ms < off.observed_at_unix_ms
        || def.character_revision != off.character_revision
        || def.equipment_revision != off.equipment_revision
    {
        return Err(
            format!("C03 {phase} inconsistent page revisions, timestamps or frame order").into(),
        );
    }
    capture(directory, &format!("{phase}-offence"), &offence, live)?;
    capture(directory, &format!("{phase}-defence"), &defence, live)?;
    evidence(&format!(
        "C03_CLIENT_STATS phase={phase} armor={armor} equipment_revision={} observed_ms={}",
        def.equipment_revision, def.observed_at_unix_ms
    ));
    Ok((off, def))
}

fn no_collateral(
    client: &mut oteryn_dev_client::DevClientSession,
    expected_move: Option<u64>,
) -> TestResult {
    use oteryn_dev_client::SessionEvent;
    let mut inventory_deltas = 0;
    for event in client.take_events() {
        match event {
            SessionEvent::Inventory(delta)
                if expected_move.is_some_and(|sequence| delta.server_sequence > sequence) =>
            {
                inventory_deltas += 1;
            }
            SessionEvent::Inventory(_)
            | SessionEvent::ContainerViews(_)
            | SessionEvent::OpenContainer(_)
            | SessionEvent::AchievementEarned(_) => {
                return Err(format!("C03 unexpected side effect: {event:?}").into());
            }
            _ => {}
        }
    }
    if inventory_deltas != usize::from(expected_move.is_some()) {
        return Err(
            format!("C03 expected one inventory delta per move, saw {inventory_deltas}").into(),
        );
    }
    Ok(())
}

async fn release(client: &mut oteryn_dev_client::DevClientSession, url: &str) -> TestResult {
    harness_support::asserted_logout(client, url).await?;
    no_collateral(client, None)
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

type StoredItem = (String, Option<i16>, Option<String>, String, i64);

async fn stored_custody(clients: &SeamClients<'_>) -> TestResult<Vec<StoredItem>> {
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
         ORDER BY id",
    )
    .bind(clients.characters[1].as_slice())
    .fetch_all(&mut database)
    .await?)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    use oteryn_dev_client::client_runtime::inventory::MoveRequest;
    let parent =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("C03 live capture directory absent")?;
    let index = provisioning::item_index()?;
    let mut expected = starter_inventory::newhaven_loadout("sorcerer", |id| {
        provisioning::item_reference(&index, id)
    })?;
    let mut client = connect_world(clients, 0xc3).await?;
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
    let jacket = expected_custody
        .iter_mut()
        .find(|item| item.1 == Some(items::EquipmentSlot::Armor as i16))
        .ok_or("C03 stored armour absent")?;
    if jacket.3 != "oteryn:item.tibia.i3561" || jacket.4 != 1 {
        return Err("C03 stored starter armour definition or count mismatch".into());
    }
    jacket.1 = None;
    jacket.2 = Some(backpack);
    let mut live = LiveReplies::new();
    let (_, before) = record_pages(&mut client, &directory, "before", 4, 0, &mut live).await?;
    no_collateral(&mut client, None)?;
    let moved = client
        .session_mut()
        .move_item_counted(MoveRequest {
            source: chest.handle,
            destination: items::ItemMoveDestination::MainBackpack,
            count: None,
        })
        .await?;
    if moved.outcome != items::ItemMoveOutcome::Moved {
        return Err(format!("C03 first unequip refused: {moved:?}").into());
    }
    let move_sequence = client.session_mut().last_server_sequence();
    expected
        .equipment
        .retain(|entry| entry.0 != items::EquipmentSlot::Armor);
    expected.entries.push((chest.item_definition_ref, 1));

    let (off, after) = record_pages(
        &mut client,
        &directory,
        "after",
        3,
        move_sequence,
        &mut live,
    )
    .await?;
    validate_transition(&before, &off, 1)?;
    no_collateral(&mut client, Some(move_sequence))?;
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
    release(&mut client, clients.url).await?;
    drop(client);

    let mut fresh = connect_world(clients, 0xc4).await?;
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
    starter_inventory::check_starter(
        fresh.inventory().ok_or("C03 relog inventory absent")?,
        &expected,
    )?;
    let (relog, _) = record_pages(&mut fresh, &fresh_directory, "relog", 3, 0, &mut live).await?;
    validate_transition(&after, &relog, 0)?;
    if stored_custody(clients).await? != expected_custody {
        return Err("C03 relog PostgreSQL custody differs from the original jacket move".into());
    }
    release(&mut fresh, clients.url).await?;
    verdict::indexed_timeout(Duration::from_secs(20), named_replay(&directory, live))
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
