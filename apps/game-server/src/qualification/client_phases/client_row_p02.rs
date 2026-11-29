//! P02 live request/reply capture for the production Bosstiary panel replay.
use super::*;
use full_row_p02::{
    ORDINARY_BOSS, check_slot_events, credited_death, durable_assignment, item_custody, logout,
    prepare_combat, same_inventory_after_relog,
};
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::{boss_encounter, raw_feature::FeatureCommand};
use oteryn_protocol_oteryn::bosstiary_slots::{
    BossSlotReply, BossSlotRequest, COMMAND_TYPE_BOSSTIARY_SLOTS,
};

async fn exchange(
    client: &mut DevClientSession,
    request: FeatureCommand,
    capture: Option<&str>,
) -> TestResult<Vec<u8>> {
    let reply = client
        .session_mut()
        .gated_command(request.capability, request.kind, &request.payload)
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("P02 command {} refusal={reply:?}", request.kind).into());
    }
    if request.kind == COMMAND_TYPE_BOSSTIARY_SLOTS
        && let Some(slot) = BossSlotReply::decode(&reply.payload)
        && slot.status != 0
    {
        evidence(&format!(
            "P02_CLIENT_SLOT_REFUSAL command_id={} server_sequence={} status={}",
            reply.command_id, reply.server_sequence, slot.status
        ));
    }
    if let Some(name) = capture {
        let directory = required("OTERYN_P02_CAPTURE_DIR")?;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(client.join_snapshot().game_session_id.as_bytes());
        bytes.extend_from_slice(&reply.command_id.to_be_bytes());
        bytes.extend_from_slice(&reply.server_sequence.to_be_bytes());
        bytes.extend_from_slice(&(reply.status as u32).to_be_bytes());
        bytes.extend_from_slice(&request.capability.to_be_bytes());
        bytes.extend_from_slice(&request.kind.to_be_bytes());
        bytes.extend_from_slice(&u32::try_from(request.payload.len())?.to_be_bytes());
        bytes.extend_from_slice(&request.payload);
        bytes.extend_from_slice(&reply.payload);
        use std::io::Write;
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(Path::new(&directory).join(name))?
            .write_all(&bytes)?;
    }
    Ok(reply.payload)
}

async fn progress(
    client: &mut DevClientSession,
    capture: Option<&str>,
) -> TestResult<boss_encounter::Snapshot> {
    let request = boss_encounter::query_taints("").ok_or("P02 cooldown encoder")?;
    boss_encounter::decode(&exchange(client, request, capture).await?)
        .ok_or_else(|| "P02 malformed progress reply".into())
}

async fn slots(
    client: &mut DevClientSession,
    request: BossSlotRequest,
    capture: Option<&str>,
) -> TestResult<BossSlotReply> {
    let command = FeatureCommand {
        capability: boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1,
        kind: COMMAND_TYPE_BOSSTIARY_SLOTS,
        payload: request.encode().ok_or("P02 slot encoder")?,
    };
    BossSlotReply::decode(&exchange(client, command, capture).await?)
        .ok_or_else(|| "P02 malformed slot reply".into())
}

fn earned(snapshot: &boss_encounter::Snapshot) -> bool {
    snapshot.progress == [(ORDINARY_BOSS.to_owned(), 1)]
        && snapshot.progress_next.is_none()
        && snapshot.points == 10
}

const BELOW_PROWESS: &str = "oteryn:creature.ferumbras";
const ASSIGN_COOLDOWN_MS: u64 = 490;

fn empty_slots(reply: &BossSlotReply, unlocked: u8, points: u32, bonus: u16) -> bool {
    reply.status == 0
        && reply.unlocked == unlocked
        && reply.points == points
        && reply.bonus == bonus
        && reply.remove_fee == 0
        && reply.ready_at_ms == 0
        && reply.bosses == ["", ""]
}

pub(super) fn exact_assignment_ready_at(now: u64, ready: u64) -> bool {
    now != 0 && now.checked_add(ASSIGN_COOLDOWN_MS) == Some(ready)
}

async fn catalogue_entry(
    client: &mut DevClientSession,
    search: &str,
    key: &str,
    capture: &str,
) -> TestResult<boss_encounter::catalogue::Entry> {
    let mut query = boss_encounter::catalogue::Query {
        search: search.into(),
        ..Default::default()
    };
    for index in 0..16 {
        let command = FeatureCommand {
            capability: boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1,
            kind: boss_encounter::COMMAND_TYPE_BOSS_COOLDOWNS,
            payload: query
                .encode()
                .ok_or("P02 catalogue query encoding failed")?,
        };
        let name = format!("{capture}-{index}.bin");
        let page =
            boss_encounter::catalogue::Page::decode(&exchange(client, command, Some(&name)).await?)
                .ok_or("P02 malformed catalogue page")?;
        let mut matches = page.entries.into_iter().filter(|entry| entry.key == key);
        if let Some(entry) = matches.next() {
            if matches.next().is_some() {
                return Err(format!("P02 catalogue duplicated {key}").into());
            }
            return Ok(entry);
        }
        let Some(next) = page.next.filter(|next| *next > query.after) else {
            break;
        };
        query.after = next;
    }
    Err(format!("P02 missing real boss {key} in bounded catalogue search").into())
}

pub(super) async fn gold(client: &mut DevClientSession) -> TestResult<(u64, u64)> {
    let balance = oteryn_dev_client::client_runtime::npc_shop::balances(client.session_mut())
        .await?
        .ok_or("P02 gold balances missing")?;
    Ok((balance.carried_gold, balance.bank_gold))
}

async fn refuse_assignment(
    client: &mut DevClientSession,
    key: &str,
    empty: &BossSlotReply,
    capture: &str,
) -> TestResult {
    let refused = slots(
        client,
        BossSlotRequest::Equip {
            slot: 1,
            boss: key.into(),
        },
        Some(capture),
    )
    .await?;
    let mut expected = empty.clone();
    expected.details = None;
    expected.status = 1;
    if refused != expected {
        return Err(format!("P02 expected unchanged refusal for {key}: {refused:?}").into());
    }
    expected.status = 0;
    if slots(client, BossSlotRequest::Query, None).await? != expected {
        return Err(format!("P02 refusal changed the slot for {key}").into());
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let (mut client, capacity) = prepare_combat(clients, "P02.client", 0x22).await?;
    let before = progress(&mut client, None).await?;
    let locked = slots(&mut client, BossSlotRequest::Query, Some("p02-locked.bin")).await?;
    if !before.progress.is_empty()
        || before.progress_next.is_some()
        || before.points != 0
        || !empty_slots(&locked, 0, 0, 25)
        || locked.details.is_some()
    {
        return Err(format!("P02 expected fresh locked pre-state: {before:?} {locked:?}").into());
    }

    credited_death(&mut client, clients, ORDINARY_BOSS, 1).await?;
    let empty = slots(
        &mut client,
        BossSlotRequest::Detailed(Box::new(BossSlotRequest::Query)),
        Some("p02-slots.bin"),
    )
    .await?;
    let details = empty.details.as_ref().ok_or("P02 slot details missing")?;
    if !empty_slots(&empty, 1, 10, 26)
        || details.base_bonus != 26
        || details.bonuses != [0, 0]
        || details.boosted == BELOW_PROWESS
    {
        return Err(format!("P02 expected eligible, empty and ready slot one: {empty:?}").into());
    }

    let credit = progress(&mut client, Some("p02-cooldowns.bin")).await?;
    if !earned(&credit) || credit.taints != before.taints {
        return Err(
            format!("P02 expected one Rotworm Queen kill and 10 points: {credit:?}").into(),
        );
    }

    check_slot_events(&mut client)?;
    let inventory = client
        .inventory()
        .cloned()
        .ok_or("P02 client inventory missing")?;
    let character = &clients.characters[1];
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let custody = item_custody(&mut db, character).await?;
    if custody.is_empty() {
        return Err("P02 client custody baseline is empty".into());
    }
    let balance = gold(&mut client).await?;
    if balance.0 < 20 {
        return Err(
            format!("P02 free assignment needs the funded gold precondition: {balance:?}").into(),
        );
    }
    refuse_assignment(
        &mut client,
        "oteryn:creature.rat",
        &empty,
        "p02-refused.bin",
    )
    .await?;
    let ineligible = catalogue_entry(
        &mut client,
        "Ferumbras",
        BELOW_PROWESS,
        "p02-ineligible-catalogue",
    )
    .await?;
    if ineligible.category != 3 || ineligible.kills != 0 || ineligible.thresholds[0] != 1 {
        return Err(format!("P02 expected an unearned Nemesis: {ineligible:?}").into());
    }
    refuse_assignment(&mut client, BELOW_PROWESS, &empty, "p02-ineligible.bin").await?;
    check_slot_events(&mut client)?;
    if client.inventory() != Some(&inventory)
        || gold(&mut client).await? != balance
        || item_custody(&mut db, character).await? != custody
    {
        return Err("P02 client refusals changed item custody or gold".into());
    }
    let catalogue_open = FeatureCommand {
        capability: boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1,
        kind: boss_encounter::COMMAND_TYPE_BOSS_COOLDOWNS,
        payload: boss_encounter::catalogue::Query::default()
            .encode()
            .ok_or("P02 catalogue open encoder")?,
    };
    let first_page = exchange(&mut client, catalogue_open, Some("p02-open.bin")).await?;
    if boss_encounter::catalogue::Page::decode(&first_page)
        .is_none_or(|page| page.entries.is_empty() || page.points != 10)
    {
        return Err("P02 catalogue open did not return the populated first page".into());
    }
    let eligible =
        catalogue_entry(&mut client, "Rotworm Queen", ORDINARY_BOSS, "p02-catalogue").await?;
    if eligible.category != 3 || eligible.kills != 1 || eligible.thresholds[0] != 1 {
        return Err(format!("P02 expected earned Nemesis Prowess: {eligible:?}").into());
    }

    let ready = slots(
        &mut client,
        BossSlotRequest::Detailed(Box::new(BossSlotRequest::Query)),
        Some("p02-ready.bin"),
    )
    .await?;
    let before_assign = ready
        .details
        .as_ref()
        .ok_or("P02 ready timestamp missing")?;
    if !empty_slots(&ready, 1, 10, 26)
        || before_assign.base_bonus != 26
        || before_assign.bonuses != [0, 0]
        || before_assign.boosted != details.boosted
        || before_assign.now < ready.ready_at_ms
    {
        return Err(format!("P02 invalid slot refresh before assignment: {ready:?}").into());
    }
    let mut equipped = slots(
        &mut client,
        BossSlotRequest::Detailed(Box::new(BossSlotRequest::Equip {
            slot: 1,
            boss: ORDINARY_BOSS.into(),
        })),
        Some("p02-equipped.bin"),
    )
    .await
    .map_err(|error| format!("P02 Detailed(Equip) slot=1 boss={ORDINARY_BOSS}: {error}"))?;
    let assigned = equipped
        .details
        .take()
        .ok_or("P02 assignment server timestamp missing")?;
    let expected = BossSlotReply {
        bosses: [ORDINARY_BOSS.into(), String::new()],
        ready_at_ms: equipped.ready_at_ms,
        details: None,
        ..empty.clone()
    };
    if !exact_assignment_ready_at(assigned.now, equipped.ready_at_ms)
        || assigned.now < before_assign.now
        || equipped != expected
        || assigned.base_bonus != 26
        || assigned.bonuses != [26, 0]
        || assigned.boosted != details.boosted
    {
        return Err(format!(
            "P02 exact assignment or cooldown mismatch: {equipped:?} {assigned:?}"
        )
        .into());
    }
    evidence(&format!(
        "P02_ASSIGN_CLOCK server_ms={} ready_at_ms={}",
        assigned.now, equipped.ready_at_ms
    ));
    if gold(&mut client).await? != balance {
        return Err(
            format!("P02 first assignment changed carried or bank gold from {balance:?}").into(),
        );
    }

    let session = logout(&mut client, clients.url).await?;
    check_slot_events(&mut client)?;
    drop(client);
    let mut fresh = connect_world(clients, 0x23).await?;
    harness_support::capacity_baseline(&mut fresh, capacity).await?;
    let persisted_credit = progress(&mut fresh, None).await?;
    let persisted_slot = slots(&mut fresh, BossSlotRequest::Query, None).await?;
    if fresh.join_snapshot().game_session_id == session
        || !earned(&persisted_credit)
        || persisted_slot != equipped
        || gold(&mut fresh).await? != balance
    {
        return Err(format!("P02 relog lost kill, points, assignment or balance: {persisted_credit:?} {persisted_slot:?}").into());
    }
    durable_assignment(
        &mut db,
        character,
        &[(ORDINARY_BOSS, 1, 10)],
        &equipped,
        &assigned,
        balance.1,
    )
    .await?;
    if !fresh
        .inventory()
        .is_some_and(|fresh| same_inventory_after_relog(&inventory, fresh))
        || item_custody(&mut db, character).await? != custody
    {
        return Err("P02 client inventory or nested durable custody changed".into());
    }
    logout(&mut fresh, clients.url).await?;
    check_slot_events(&mut fresh)?;
    evidence(&format!(
        "P02_CLIENT_CHECK kills=1 points=10 slot1=rotworm_queen unlocked=1 bonus=26 rat_refusal=1 below_prowess_refusal=1 cooldown_ms={ASSIGN_COOLDOWN_MS} gold_before_after={balance:?} durable=confirmed"
    ));
    Ok(uuid_text(session.as_bytes()))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(180), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(session)) => evidence(&format!(
            "e2e_all scenario=P02.client status=CAPTURED session={session}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=P02.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=P02.client status=FAIL evidence=timeout"),
    }
}

#[test]
fn p02_client_preconditions_reject_the_audited_false_positives() {
    let mut credit = boss_encounter::Snapshot {
        progress: vec![(ORDINARY_BOSS.into(), 1)],
        points: 10,
        ..Default::default()
    };
    assert!(earned(&credit));
    credit.points = 11;
    assert!(!earned(&credit));
    credit.points = 10;
    credit.progress.clear();
    assert!(!earned(&credit));

    let mut slot = BossSlotReply {
        details: None,
        status: 0,
        unlocked: 1,
        bonus: 26,
        points: 10,
        remove_fee: 0,
        ready_at_ms: 0,
        bosses: [String::new(), String::new()],
    };
    assert!(empty_slots(&slot, 1, 10, 26));
    slot.unlocked = 0;
    assert!(!empty_slots(&slot, 1, 10, 26));
    slot.unlocked = 1;
    slot.bonus = 25;
    assert!(!empty_slots(&slot, 1, 10, 26));
    slot.bonus = 26;
    slot.remove_fee = 1;
    assert!(!empty_slots(&slot, 1, 10, 26));
    slot.unlocked = 0;
    slot.bonus = 25;
    slot.remove_fee = 0;
    assert!(!empty_slots(&slot, 0, 0, 25));
}

#[test]
fn p02_client_assignment_requires_exact_operation_cooldown() {
    assert!(exact_assignment_ready_at(1005, 1495));
    assert!(!exact_assignment_ready_at(1005, 1500));
    assert!(!exact_assignment_ready_at(1005, 1494));
    assert!(!exact_assignment_ready_at(0, 490));
    assert!(!exact_assignment_ready_at(u64::MAX, u64::MAX));
}
