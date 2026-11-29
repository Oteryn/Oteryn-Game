//! P02 full-row slot lifecycle, including live Prowess, free assignment and relog.
use super::client_row_p02::{exact_assignment_ready_at, gold};
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::boss_encounter;
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellTarget};
use oteryn_protocol_oteryn::attack::{
    ActorCombatState, AttackIntentDisposition, ChaseMode, FightMode, FightModes,
};
use oteryn_protocol_oteryn::bosstiary_slots::{
    BossSlotReply, BossSlotRequest, COMMAND_TYPE_BOSSTIARY_SLOTS, SlotDetails,
};
use oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity;
use std::collections::BTreeSet;
const REQUIRED: &[&str] = &[
    "initial-query",
    "boss-kill-progress",
    "slot-equip",
    "slot-refusal",
    "boosted-slot-refusal",
    "fresh-admission",
];
struct Row {
    passed: BTreeSet<&'static str>,
    started: std::time::Instant,
}
impl Row {
    fn new() -> Self {
        Self {
            passed: BTreeSet::new(),
            started: std::time::Instant::now(),
        }
    }
    fn pass(&mut self, s: &'static str, v: impl std::fmt::Debug) {
        if REQUIRED.contains(&s) && self.passed.insert(s) {
            evidence(&format!("P02_CHECK step={s} status=PASS observed={v:?}"));
        }
    }
    fn finish(self, r: TestResult) {
        for s in REQUIRED {
            if !self.passed.contains(s) {
                evidence(&format!(
                    "P02_CHECK step={s} status=FAIL observed=not-reached"
                ));
            }
        }
        let ok = r.is_ok() && REQUIRED.iter().all(|s| self.passed.contains(s));
        match &r {
            Err(error) => evidence(&format!(
                "P02_GAP status=FAIL observed={}",
                error.to_string().replace(char::is_whitespace, "_")
            )),
            Ok(()) if !ok => {
                evidence("P02_GAP status=FAIL observed=required-lifecycle-step-missing")
            }
            Ok(()) => evidence("P02_GAP status=PASS"),
        }
        evidence(&format!(
            "e2e_all scenario=P02.full status={} seconds={:.3} evidence={}",
            if ok { "PASS" } else { "FAIL" },
            self.started.elapsed().as_secs_f64(),
            if ok {
                "observed-complete-player-lifecycle"
            } else {
                "runtime-step-failure-see-P02_GAP"
            }
        ));
    }
}
pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut row = Row::new();
    let r = verdict::indexed_timeout(
        Duration::from_secs(600),
        verdict::observe(journey(&mut row, clients)),
    )
    .await;
    row.finish(match r {
        Ok(v) => v,
        Err(_) => Err("step deadline: no server reply within 600s".into()),
    });
}
async fn snapshot(c: &mut DevClientSession) -> TestResult<boss_encounter::Snapshot> {
    let q = boss_encounter::query("").ok_or("cooldown encoder")?;
    let r = c
        .session_mut()
        .gated_command(q.capability, q.kind, &q.payload)
        .await?;
    if r.status != CommandStatus::Accepted {
        return Err(format!("step cooldown-query: reply={r:?}").into());
    }
    boss_encounter::decode(&r.payload)
        .ok_or_else(|| format!("step cooldown-query: malformed payload={:?}", r.payload).into())
}
async fn slot(c: &mut DevClientSession, q: BossSlotRequest) -> TestResult<BossSlotReply> {
    let p = q.encode().ok_or("slot encoder")?;
    let r = c
        .session_mut()
        .gated_command(
            boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1,
            COMMAND_TYPE_BOSSTIARY_SLOTS,
            &p,
        )
        .await?;
    if r.status != CommandStatus::Accepted {
        return Err(format!("step boss-slot request={q:?}: reply={r:?}").into());
    }
    let reply = BossSlotReply::decode(&r.payload)
        .ok_or_else(|| format!("step boss-slot: malformed payload={:?}", r.payload))?;
    if reply.status != 0 {
        evidence(&format!(
            "P02_SLOT_REFUSAL command_id={} server_sequence={} request={q:?} reply={reply:?}",
            r.command_id, r.server_sequence
        ));
    }
    Ok(reply)
}
fn bosses() -> TestResult<Vec<crate::domain::bosstiary::BosstiaryBoss>> {
    let l = crate::content::ProjectEvidenceLimits {
        max_documents: 5,
        max_document_bytes: 2_500_000,
        max_total_bytes: 8_000_000,
        max_json_depth: 10,
        max_decoded_fields: 65_000,
        max_string_bytes: 1_000_000,
        max_locator_bytes: 128,
        max_locator_segments: 5,
        max_reference_records: 4096,
        max_import_records: 1,
        max_reimport_states: 1,
    };
    Ok(crate::content::canonical_title_catalogue(l)?.bosstiary)
}
async fn prepare_boss_ground(c: &mut DevClientSession, w: &BundleWorld) -> TestResult {
    let open = |at: TilePos| {
        w.base()
            .tile(at.x, at.y, at.floor)
            .is_some_and(|cell| !cell.protection_zone())
    };
    let from = tile(c.world_spatial().actor_position)?;
    let path = route(w, from, |at| {
        open(at)
            && [
                StepDirection::North,
                StepDirection::East,
                StepDirection::South,
                StepDirection::West,
            ]
            .into_iter()
            .filter(|direction| destination(w, at, *direction).is_some_and(open))
            .count()
                >= 3
    })
    .ok_or("P02 no reachable open ground for fixture placement")?;
    for direction in path {
        let before = tile(c.world_spatial().actor_position)?;
        let expected = destination(w, before, direction).ok_or("boss route landing missing")?;
        let outcome = c.step(direction).await?;
        if outcome.disposition != StepDisposition::Moved {
            evidence(&format!(
                "P02_ROUTE from={before:?} expected={expected:?} reply={outcome:?}"
            ));
        }
        if outcome.disposition == StepDisposition::Blocked {
            let entities = c.world_entities().ok_or("P02 route entity view missing")?;
            let occupant = harness_support::route_occupant(
                tile(c.world_spatial().actor_position)? == before,
                entities.iter().filter_map(|entity| {
                    (tile(entity.position).ok() == Some(expected)
                        && matches!(
                            entity.kind,
                            oteryn_dev_client::EntityKind::Player
                                | oteryn_dev_client::EntityKind::Creature
                                | oteryn_dev_client::EntityKind::Npc
                        ))
                    .then_some(entity.entity)
                }),
            )?;
            return Err(
                format!("P02 planned route blocked at {expected:?} by {occupant:?}").into(),
            );
        }
        let actual = tile(c.world_spatial().actor_position)?;
        if outcome.disposition != StepDisposition::Moved
            || outcome.world_spatial_delta.is_none()
            || actual == before
            || actual != expected
        {
            return Err(format!("step boss-route: before={before:?} expected={expected:?} observed={actual:?} outcome={outcome:?}").into());
        }
        verdict::Harness::global().progress("p02-boss-route");
        if outcome.step_wait_ms != 0 {
            c.service_liveness(Duration::from_millis(u64::from(outcome.step_wait_ms)))
                .await?;
        }
    }
    Ok(())
}

async fn observe_combat(
    client: &mut DevClientSession,
    after_sequence: u64,
    matches: impl Fn(&ActorCombatState) -> bool,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    verdict::Harness::global().bounded_wait(deadline, "p02-combat-state");
    loop {
        let mut observed = false;
        for event in client.take_events() {
            check_slot_event(&event)?;
            if let oteryn_dev_client::SessionEvent::ActorCombatState(delta) = event
                && delta.server_sequence > after_sequence
                && matches(&delta.value)
            {
                observed = true;
            }
        }
        if observed {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "P02 missing combat state delta after sequence {after_sequence}: {:?}",
                client.session_mut().combat_state()
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

async fn fight(
    c: &mut DevClientSession,
    key: &str,
) -> TestResult<(oteryn_dev_client::EntityRef, tokio::time::Instant)> {
    let session = uuid_text(c.join_snapshot().game_session_id.as_bytes());
    let answer = request_spawn(session, key.to_owned())
        .await
        .map_err(|error| format!("P02 FIXTURE boss placement refused key={key}: {error}"))?;
    let target = parse_spawned_entity(&answer)?;
    evidence(&format!(
        "P02 FIXTURE_PLACEMENT input=boss key={key} receipt={answer}"
    ));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(95);
    verdict::Harness::global().bounded_wait(deadline, "p02-fixture-boss-visible");
    loop {
        if c.world_entities()
            .and_then(|entities| entities.get(&target))
            .is_some_and(|entity| entity.kind == oteryn_dev_client::EntityKind::Creature)
        {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "step boss-spawn {key}: exact placed entity {target:?} not visible"
            )
            .into());
        }
        c.service_liveness(Duration::from_millis(50)).await?;
        check_slot_events(c)?;
    }
    let r = c.session_mut().attack_target(Some(&target)).await?;
    if r.disposition != AttackIntentDisposition::Ok {
        return Err(format!("step boss-kill {key}: ATTACK reply={r:?}").into());
    }
    let until = tokio::time::Instant::now() + Duration::from_secs(90);
    observe_combat(c, r.result_server_sequence, |state| {
        state.target == Some(target)
    })
    .await?;
    verdict::Harness::global().bounded_wait(until, "bounded-observation");
    // Use the server-published cast index for Flame Strike, a native, targeted
    // action. Selecting the attack target alone does not prove any hit landed.
    let spell = c
        .session_mut()
        .spell_catalog()?
        .and_then(|catalogue| {
            catalogue.entries.into_iter().find(|spell| {
                spell.words == "exori flam" && spell.rune_item.is_none() && spell.available
            })
        })
        .and_then(|spell| std::num::NonZeroU32::new(spell.cast_index))
        .ok_or("P02 live catalogue did not admit Flame Strike")?;
    let mut last_seen = None;
    loop {
        c.service_liveness(Duration::from_millis(50)).await?;
        check_slot_events(c)?;
        if let Some(entities) = c.world_entities() {
            if let Some(entity) = entities.get(&target) {
                last_seen = Some(*entity);
            } else {
                let vitals = c.session_mut().actor_vitals().copied();
                evidence(&format!(
                    "P02_COMBAT key={key} target={target:?} visible=false last_seen={last_seen:?} player_vitals={vitals:?}"
                ));
                if vitals.is_none_or(|vitals| vitals.health == 0) {
                    return Err(format!(
                        "step boss-kill {key}: player not alive when boss left visibility"
                    )
                    .into());
                }
                return Ok((target, until));
            }
        }
        if tokio::time::Instant::now() >= until {
            return Err(format!("step boss-kill {key}: death frame timeout target={target:?} last_seen={last_seen:?}").into());
        }
        let player = c.world_spatial().actor_position;
        let Some(boss) = last_seen else { continue };
        if player.floor != boss.position.floor
            || player
                .x
                .abs_diff(boss.position.x)
                .max(player.y.abs_diff(boss.position.y))
                > 3
        {
            continue;
        }
        if c.session_mut()
            .combat_state()
            .is_none_or(|state| state.target != Some(target))
        {
            return Err(format!("P02 lost exact target before Flame Strike: {target:?}").into());
        }
        let mut mana_before = c.actor_vitals().ok_or("P02 pre-cast vitals missing")?.mana;
        let cast = c.cast_spell(spell, SpellTarget::AttackTarget, true).await?;
        evidence(&format!(
            "P02_CAST spell=flame_strike target={target:?} reply={cast:?}"
        ));
        if cast.status != CommandStatus::Accepted || cast.disposition != SpellCastDisposition::Cast
        {
            return Err(format!("P02 Flame Strike on exact boss was refused: {cast:?}").into());
        }
        for event in c.take_events() {
            check_slot_event(&event)?;
            if let oteryn_dev_client::SessionEvent::ActorVitals(delta) = event
                && delta.server_sequence < cast.result_server_sequence
            {
                mana_before = delta.value.mana;
            }
        }
        let mana_after = cast
            .actor_vitals_delta
            .as_ref()
            .ok_or("P02 cast vitals missing")?
            .value
            .mana;
        if mana_before.checked_sub(20) != Some(mana_after) {
            return Err(format!(
                "P02 expected a 20 mana debit, got {mana_before}->{mana_after} {cast:?}"
            )
            .into());
        }
        if c.world_entities()
            .is_some_and(|entities| entities.get(&target).is_some())
        {
            // Global Flame Strike has a 2 s spell and attack-group cooldown.
            // Each cast is a new attack on a live target, never a retry of a refusal.
            c.service_liveness(Duration::from_secs(2)).await?;
        }
    }
}

const BOOSTED_BOSS: &str = "oteryn:creature.ekatrix";

// The Channel reward occurrence seeds its UUID suffix from the exact death
// key, Character and millisecond carried in the UUID prefix. The statistics
// ledger records physical deaths even when the XP settlement has no receipt.
fn credit_belongs_to_death(death_key: &[u8], principal: &[u8; 16], occurrence: &[u8; 16]) -> bool {
    use sha2::{Digest, Sha256};
    let mut millis = [0; 8];
    millis[2..].copy_from_slice(&occurrence[..6]);
    let digest = Sha256::new()
        .chain_update(b"oteryn:combat-death-xp-occurrence:v1")
        .chain_update(death_key)
        .chain_update(principal)
        .chain_update(millis)
        .finalize();
    occurrence[6] == 0x70 | (digest[0] & 0x0f)
        && occurrence[7] == digest[1]
        && occurrence[8] == 0x80 | (digest[2] & 0x3f)
        && occurrence[9..] == digest[3..10]
}

pub(super) async fn credited_death(
    c: &mut DevClientSession,
    clients: &SeamClients<'_>,
    key: &str,
    credit: i32,
) -> TestResult {
    let (target, deadline) = fight(c, key).await?;
    let principal = clients.characters[1];
    let prefix = [
        clients.world.as_slice(),
        clients.channel.as_slice(),
        &clients.scope_generation.to_be_bytes(),
    ]
    .concat();
    verdict::Harness::global().bounded_wait(deadline, "p02-exact-death-proof");
    let (occurrence, received) = tokio::time::timeout_at(deadline, async {
        let mut database = sqlx::PgConnection::connect(clients.url).await?;
        loop {
            let death: Option<Vec<u8>> = sqlx::query_scalar(
                "SELECT death_key FROM game_statistics_creature_deaths
                 WHERE world_id=encode($1,'hex')::uuid AND creature_key=$2 AND boss
                   AND octet_length(death_key)=52 AND substring(death_key FROM 1 FOR 40)=$3
                   AND substring(death_key FROM 45 FOR 8)=$4
                   AND substring(sha256(convert_to('oteryn:runtime-player-placement:v1','UTF8')
                       || death_key) FROM 1 FOR 16)=$5",
            )
            .bind(clients.world.as_slice())
            .bind(key)
            .bind(&prefix)
            .bind(target.generation.to_be_bytes().as_slice())
            .bind(target.identity.as_slice())
            .fetch_optional(&mut database)
            .await?;
            if let Some(death) = death {
                let receipts: Vec<(Vec<u8>, i32)> = sqlx::query_as(
                    "SELECT uuid_send(occurrence_id), kill_credit::integer
                     FROM game_character_bosstiary_kill_receipts
                     WHERE character_id=encode($1,'hex')::uuid AND boss_key=$2 LIMIT 2",
                )
                .bind(principal.as_slice())
                .bind(key)
                .fetch_all(&mut database)
                .await?;
                if receipts.len() > 1 {
                    return Err(
                        format!("P02 duplicate credit receipts for first {key} kill").into(),
                    );
                }
                for (occurrence, received) in receipts {
                    let occurrence: [u8; 16] = occurrence.as_slice().try_into()?;
                    if credit_belongs_to_death(&death, &principal, &occurrence) {
                        return TestResult::Ok((occurrence, received));
                    }
                }
            }
            c.service_liveness(Duration::from_millis(100)).await?;
            check_slot_events(c)?;
        }
    })
    .await
    .map_err(|_| {
        format!("P02 no matching physical death and Bosstiary credit for {key} {target:?}")
    })??;
    if received != credit {
        return Err(
            format!("P02 exact death {target:?} expected credit {credit}, got {received}").into(),
        );
    }
    if c.actor_vitals().is_none_or(|vitals| vitals.health == 0) {
        return Err("P02 player died before the exact death proof committed".into());
    }
    if c.session_mut()
        .combat_state()
        .is_some_and(|state| state.target.is_some())
    {
        let clear = c.session_mut().attack_target(None).await?;
        if clear.disposition != AttackIntentDisposition::Ok {
            return Err(format!("step boss-kill {key}: target clear reply={clear:?}").into());
        }
        observe_combat(c, clear.result_server_sequence, |state| {
            state.target.is_none()
        })
        .await?;
    }
    evidence(&format!(
        "P02_DEATH entity={target:?} occurrence={} boss={key} credit={credit}",
        uuid_text(&occurrence)
    ));
    Ok(())
}

fn exact_progress(
    observed: &boss_encounter::Snapshot,
    entries: &[(&str, u64)],
    points: u64,
) -> TestResult {
    if observed.points != points
        || observed.progress_next.is_some()
        || observed.progress.len() != entries.len()
        || entries.iter().any(|(key, kills)| {
            !observed
                .progress
                .iter()
                .any(|(actual_key, actual_kills)| actual_key == key && actual_kills == kills)
        })
    {
        return Err(format!(
            "P02 progress expected {entries:?} points={points}, observed {observed:?}"
        )
        .into());
    }
    Ok(())
}

fn exact_slots(
    reply: &BossSlotReply,
    status: u8,
    unlocked: u8,
    bonus: u16,
    points: u32,
    bosses: [&str; 2],
) -> TestResult {
    if reply.status != status
        || reply.unlocked != unlocked
        || reply.bonus != bonus
        || reply.points != points
        || reply.bosses != bosses
        || reply.remove_fee != 0
    {
        return Err(format!("P02 slots expected status={status} unlocked={unlocked} bonus={bonus} points={points} bosses={bosses:?}, observed {reply:?}").into());
    }
    Ok(())
}

fn earned_empty_slot(reply: &BossSlotReply) -> TestResult<u64> {
    exact_slots(reply, 0, 1, 26, 10, ["", ""])?;
    let details = reply
        .details
        .as_ref()
        .ok_or("P02 missing detailed slot state")?;
    if details.boosted != BOOSTED_BOSS
        || details.base_bonus != 26
        || details.bonuses != [0, 0]
        || reply.ready_at_ms != 0
        || details.now == 0
    {
        return Err(format!("step=earned-empty-slot observed={reply:?}").into());
    }
    Ok(details.now)
}

// Tibia Fandom Cyclopedia/Bosstiary: first Prowess unlocks slot one; 10 points
// raise the equipment bonus to 26%; first assignment is free; daily boost triples credit.
pub(super) const ORDINARY_BOSS: &str = "oteryn:creature.rotworm_queen";
async fn committed_capacity(clients: &SeamClients<'_>) -> TestResult<InventoryCapacity> {
    use crate::content::{ReferenceItemField::Known, native_gameplay::ItemProfilesDocument};

    let character = &clients.characters[1];
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let (level, vocation): (i64, String) = sqlx::query_as(
        "SELECT p.level, b.vocation FROM game_character_progression_state p
         JOIN game_character_build_state b USING(character_id)
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_one(&mut db)
    .await?;
    if (level, vocation.as_str()) != (100, "sorcerer") {
        return Err(
            format!("P02 capacity expected level 100 sorcerer, got {level} {vocation}").into(),
        );
    }
    let pouch_items: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_item_character_inbox_locations l
         JOIN game_item_instances i USING(item_instance_id)
         JOIN game_item_nested_entries n ON n.parent_item_instance_id=i.item_instance_id
         WHERE l.character_id=encode($1,'hex')::uuid
           AND i.definition_production_key='oteryn:item.tibia.i23721')",
    )
    .bind(character.as_slice())
    .fetch_one(&mut db)
    .await?;
    if pouch_items {
        return Err("P02 funded fixture unexpectedly has gold-pouch contents".into());
    }

    let native = native_input()?;
    let bytes = &native
        .item_profiles
        .as_ref()
        .ok_or("P02 pinned item profiles missing")?
        .bytes;
    let profiles: ItemProfilesDocument = serde_json::from_slice(bytes)?;
    let custody = item_custody(&mut db, character).await?;
    if custody.is_empty() {
        return Err("P02 capacity requires committed inventory".into());
    }
    let mut carried = 0_u64;
    for row in custody {
        let item = &row[1];
        let count = item["quantity"]
            .as_u64()
            .filter(|count| *count > 0)
            .ok_or("P02 committed item quantity missing")?;
        let profile = profiles
            .records
            .iter()
            .find(|record| {
                let definition = &record.production_definition;
                item["definition_family"].as_str() == Some(&definition.family)
                    && item["definition_production_key"].as_str()
                        == Some(&definition.production_key)
                    && item["definition_revision_ref"].as_str() == Some(&definition.revision_ref)
            })
            .ok_or("P02 committed weight definition missing")?;
        let Known(physical) = &profile.semantics.physical else {
            return Err("P02 committed item has no physical definition".into());
        };
        let Known(weight) = &physical.weight else {
            return Err("P02 committed item has no weight".into());
        };
        carried = count
            .checked_mul(u64::from(*weight))
            .and_then(|stack| carried.checked_add(stack))
            .ok_or("P02 committed weight overflow")?;
    }
    // Global Newhaven starts with 600 oz. Formulae adds 10 oz per sorcerer level.
    // Custody weights are the pinned inputs for this admitted fixture.
    let free = 159_000_u64
        .checked_sub(carried)
        .ok_or("P02 fixture exceeds capacity")?;
    Ok(InventoryCapacity {
        capacity: 159_000,
        free: u32::try_from(free)?,
    })
}

async fn fund_slot_assignment(
    mut client: DevClientSession,
    clients: &SeamClients<'_>,
) -> TestResult<(DevClientSession, InventoryCapacity)> {
    let session = client.join_snapshot().game_session_id;
    request_fixture_control(
        uuid_text(session.as_bytes()),
        "--profile",
        "item-3031-20".to_owned(),
    )
    .await?;
    evidence("P02 FIXTURE input=gold item=3031 quantity=20 result=accepted");
    logout(&mut client, clients.url).await?;
    drop(client);
    let capacity = committed_capacity(clients).await?;
    let mut client = connect_world(clients, 0x71).await?;
    if client.join_snapshot().game_session_id == session {
        return Err("P02 funding did not obtain a fresh session".into());
    }
    harness_support::capacity_baseline(&mut client, capacity).await?;
    Ok((client, capacity))
}

pub(super) async fn prepare_combat(
    clients: &SeamClients<'_>,
    row: &str,
    tag: u8,
) -> TestResult<(DevClientSession, InventoryCapacity)> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    character_prep::declare_seeded(
        row,
        "level 100 sorcerer, boss placement, 20 gold",
        "combat inputs are prepared; credit and slots must come from live gameplay",
    );
    let client = connect_world(clients, tag).await?;
    let c = provisioning::provision_once(client, clients, 1, 100).await?;
    let (mut c, capacity) = fund_slot_assignment(c, clients).await?;
    prepare_boss_ground(&mut c, world).await?;
    let modes = FightModes {
        fight_mode: FightMode::Offensive,
        chase: ChaseMode::Chase,
        ..FightModes::DEFAULT
    };
    if c.session_mut()
        .combat_state()
        .is_none_or(|state| state.modes == modes)
    {
        return Err("P02 needs a different combat mode before enabling offensive chase".into());
    }
    let reply = c.session_mut().set_fight_modes(&modes).await?;
    if reply.disposition != AttackIntentDisposition::Ok {
        return Err(format!("P02 offensive chase refused: {reply:?}").into());
    }
    observe_combat(&mut c, reply.result_server_sequence, |state| {
        state.modes == modes
    })
    .await?;
    evidence("P02_COMBAT modes=offensive,chase change=confirmed");
    Ok((c, capacity))
}

pub(super) async fn item_custody(
    database: &mut sqlx::PgConnection,
    character: &[u8; 16],
) -> TestResult<Vec<serde_json::Value>> {
    Ok(sqlx::query_scalar(
        "WITH RECURSIVE owned(id, location) AS (
             SELECT item_instance_id, to_jsonb(s) FROM game_item_container_slots s
                WHERE character_id = encode($1,'hex')::uuid
             UNION
             SELECT item_instance_id, to_jsonb(e) FROM game_character_equipment_slots e
                WHERE character_id = encode($1,'hex')::uuid
             UNION
             SELECT item_instance_id, to_jsonb(e) FROM game_item_container_entries e
                WHERE character_id = encode($1,'hex')::uuid
         ), tree(id, location) AS (
             SELECT id, location FROM owned
             UNION
             SELECT n.item_instance_id, to_jsonb(n) FROM tree
                JOIN game_item_nested_entries n ON n.parent_item_instance_id = tree.id
         )
         SELECT jsonb_build_array(tree.location, to_jsonb(i)) FROM tree
         JOIN game_item_instances i ON i.item_instance_id = tree.id ORDER BY tree.id, tree.location",
    )
    .bind(character.as_slice())
    .fetch_all(database)
    .await?)
}

pub(super) fn same_inventory_after_relog(
    before: &oteryn_dev_client::CharacterInventory,
    after: &oteryn_dev_client::CharacterInventory,
) -> bool {
    let mut after = after.clone();
    if let (Some(old), Some(new)) = (before.main_backpack, &mut after.main_backpack) {
        new.handle = old.handle;
    }
    for (old, new) in before.entries.iter().zip(&mut after.entries) {
        new.handle = old.handle;
    }
    for (old, new) in before.equipment.iter().zip(&mut after.equipment) {
        new.item.handle = old.item.handle;
    }
    before == &after
}

pub(super) fn check_slot_events(client: &mut DevClientSession) -> TestResult {
    for event in client.take_events() {
        check_slot_event(&event)?;
    }
    Ok(())
}

fn check_slot_event(event: &oteryn_dev_client::SessionEvent) -> TestResult {
    if matches!(
        event,
        oteryn_dev_client::SessionEvent::Inventory(_)
            | oteryn_dev_client::SessionEvent::ContainerViews(_)
            | oteryn_dev_client::SessionEvent::OpenContainer(_)
            | oteryn_dev_client::SessionEvent::InventoryCapacity(_)
            | oteryn_dev_client::SessionEvent::AchievementEarned(_)
    ) {
        return Err(format!("P02 unexpected custody or grant event: {event:?}").into());
    }
    Ok(())
}

pub(super) async fn durable_assignment(
    db: &mut sqlx::PgConnection,
    character: &[u8; 16],
    progress: &[(&str, i64, i64)],
    equipped: &BossSlotReply,
    operation: &SlotDetails,
    bank_gold: u64,
) -> TestResult {
    let rows: Vec<(String, i64, i64)> = sqlx::query_as(
        "SELECT boss_key, kill_count, boss_points FROM game_character_bosstiary_progress
         WHERE character_id=encode($1,'hex')::uuid ORDER BY boss_key",
    )
    .bind(character.as_slice())
    .fetch_all(&mut *db)
    .await?;
    let expected = progress
        .iter()
        .map(|(key, kills, points)| ((*key).to_owned(), *kills, *points))
        .collect::<Vec<_>>();
    if rows != expected {
        return Err(format!("P02 durable progress expected {expected:?}, got {rows:?}").into());
    }

    let receipts: Vec<(i64, Vec<u8>, Vec<u8>, bool, bool)> = sqlx::query_as(
        "SELECT o.ordinal, o.request, o.reply,
                o.fee_gold=0 AND o.fee_transaction_id IS NULL AND o.state_before IS NULL,
                s.state=o.state_after AND s.state->'bosses'=to_jsonb($2::text[])
                  AND s.state->>'ready'=$3 AND s.state->>'removals'='1'
                  AND s.state->>'epoch'=a.reset_epoch::text
         FROM game_character_boss_slot_operations o
         JOIN game_character_boss_slots s USING(character_id)
         JOIN game_character_roots r USING(character_id)
         JOIN game_world_reset_active a ON a.world_id=r.world_id
         WHERE o.character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .bind(equipped.bosses.as_slice())
    .bind(equipped.ready_at_ms.to_string())
    .fetch_all(&mut *db)
    .await?;
    let [(1, request, reply, true, true)] = receipts.as_slice() else {
        return Err(format!("P02 expected one committed free assignment: {receipts:?}").into());
    };
    let command = BossSlotRequest::Equip {
        slot: 1,
        boss: ORDINARY_BOSS.into(),
    };
    let detailed = BossSlotReply {
        details: Some(operation.clone()),
        ..equipped.clone()
    };
    if BossSlotRequest::decode(request) != Some(command)
        || BossSlotReply::decode(reply) != Some(detailed)
    {
        return Err("P02 durable assignment receipt differs from the live action".into());
    }
    let stored_bank: i64 = sqlx::query_scalar(
        "SELECT COALESCE(b.balance,0)::bigint FROM game_character_roots r
         LEFT JOIN game_account_bank_balances b USING (account_id, world_id)
         WHERE r.character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_one(db)
    .await?;
    if u64::try_from(stored_bank)? != bank_gold {
        return Err(
            format!("P02 durable bank balance expected {bank_gold}, got {stored_bank}").into(),
        );
    }
    Ok(())
}

async fn journey(row: &mut Row, clients: &SeamClients<'_>) -> TestResult {
    let (mut c, capacity) = prepare_combat(clients, "P02.full", 0xb2).await?;
    let character = &clients.characters[1];
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let before = snapshot(&mut c).await?;
    exact_progress(&before, &[], 0)?;
    let initial_slot = slot(
        &mut c,
        BossSlotRequest::Detailed(Box::new(BossSlotRequest::Query)),
    )
    .await?;
    exact_slots(&initial_slot, 0, 0, 25, 0, ["", ""])?;
    let details = initial_slot
        .details
        .as_ref()
        .ok_or("initial boss slot details missing")?;
    if details.boosted != BOOSTED_BOSS
        || details.base_bonus != 25
        || details.bonuses != [0, 0]
        || initial_slot.ready_at_ms != 0
    {
        return Err(format!("initial boss slot query requires {BOOSTED_BOSS} and pristine slot details: {initial_slot:?}").into());
    }
    row.pass(
        "initial-query",
        (&before.progress, before.points, &initial_slot),
    );
    let catalog = bosses()?;
    for (key, category) in [(ORDINARY_BOSS, "nemesis"), (BOOSTED_BOSS, "archfoe")] {
        if !catalog
            .iter()
            .any(|boss| boss.key == key && boss.category.eq_ignore_ascii_case(category))
        {
            return Err(format!("P02 Global boss {key} absent from {category} catalogue").into());
        }
    }

    credited_death(&mut c, clients, ORDINARY_BOSS, 1).await?;
    let query = BossSlotRequest::Detailed(Box::new(BossSlotRequest::Query));
    let earned = slot(&mut c, query.clone()).await?;
    earned_empty_slot(&earned)?;
    let credited = snapshot(&mut c).await?;
    exact_progress(&credited, &[(ORDINARY_BOSS, 1)], 10)?;
    row.pass(
        "boss-kill-progress",
        (&credited.progress, credited.points, &earned),
    );

    // Placement is only a first-encounter fixture. Refuse to place Ekatrix
    // over any durable entry cooldown, including an expired earlier visit.
    let visited: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM game_character_boss_cooldowns
         WHERE character_id=encode($1,'hex')::uuid AND boss_key=$2)",
    )
    .bind(character.as_slice())
    .bind(BOOSTED_BOSS)
    .fetch_one(&mut database)
    .await?;
    if visited {
        return Err("P02 Ekatrix placement requires no previous entry cooldown".into());
    }
    // Fight Ekatrix once. Daily boost grants three credits, below Archfoe Prowess.
    credited_death(&mut c, clients, BOOSTED_BOSS, 3).await?;
    let final_progress = [(ORDINARY_BOSS, 1), (BOOSTED_BOSS, 3)];
    let progress = snapshot(&mut c).await?;
    exact_progress(&progress, &final_progress, 10)?;
    let ready = slot(&mut c, query.clone()).await?;
    earned_empty_slot(&ready)?;
    let inventory = c.inventory().cloned().ok_or("P02 inventory missing")?;
    let balance = gold(&mut c).await?;
    let initial_custody = item_custody(&mut database, character).await?;
    if initial_custody.is_empty() {
        return Err("P02 expected nonempty item custody before slot actions".into());
    }
    check_slot_events(&mut c)?;
    let br = slot(
        &mut c,
        BossSlotRequest::Equip {
            slot: 1,
            boss: BOOSTED_BOSS.into(),
        },
    )
    .await?;
    let plain_ready = BossSlotReply {
        details: None,
        ..ready.clone()
    };
    if br
        != (BossSlotReply {
            status: 1,
            ..plain_ready.clone()
        })
    {
        return Err(
            format!("step=below-prowess-refusal refusal or custody mismatch reply={br:?}").into(),
        );
    }
    let after_refusal = slot(&mut c, query).await?;
    let before_assign = earned_empty_slot(&after_refusal)?;
    check_slot_events(&mut c)?;
    if c.inventory() != Some(&inventory)
        || gold(&mut c).await? != balance
        || item_custody(&mut database, character).await? != initial_custody
    {
        return Err("P02 below-Prowess refusal changed item custody or gold".into());
    }
    row.pass(
        "boosted-slot-refusal",
        (&progress.progress, progress.points, &br),
    );
    let boss = ORDINARY_BOSS.to_owned();
    let mut equipped = slot(
        &mut c,
        BossSlotRequest::Detailed(Box::new(BossSlotRequest::Equip {
            slot: 1,
            boss: boss.clone(),
        })),
    )
    .await
    .map_err(|error| format!("P02 Detailed(Equip) slot=1 boss={ORDINARY_BOSS}: {error}"))?;
    exact_slots(&equipped, 0, 1, 26, 10, [ORDINARY_BOSS, ""])?;
    let equipped_details = require_equipped_details(&mut equipped)?;
    if equipped_details.now < before_assign {
        return Err(format!(
            "P02 assignment server time moved backwards: {before_assign} -> {}",
            equipped_details.now
        )
        .into());
    }
    let after_balance = gold(&mut c).await?;
    free_assignment(
        balance,
        after_balance,
        equipped_details.now,
        equipped.ready_at_ms,
    )?;
    row.pass(
        "slot-equip",
        (&equipped, &equipped_details, balance, after_balance),
    );
    let refused = slot(
        &mut c,
        BossSlotRequest::Equip {
            slot: 1,
            boss: boss.clone(),
        },
    )
    .await?;
    if refused
        != (BossSlotReply {
            status: 2,
            ..equipped.clone()
        })
    {
        return Err(format!("step slot-refusal: reply={refused:?}").into());
    }
    row.pass("slot-refusal", &refused);
    check_slot_events(&mut c)?;
    if c.inventory() != Some(&inventory) {
        return Err("P02 inventory or combat state changed before logout".into());
    }
    let session = logout(&mut c, clients.url).await?;
    check_slot_events(&mut c)?;
    drop(c);
    let mut c = connect_world(clients, 0xb3).await?;
    harness_support::capacity_baseline(&mut c, capacity).await?;
    let durable = snapshot(&mut c).await?;
    let ds = slot(&mut c, BossSlotRequest::Query).await?;
    exact_progress(&durable, &final_progress, 10)?;
    exact_slots(&ds, 0, 1, 26, 10, [ORDINARY_BOSS, ""])?;
    if c.join_snapshot().game_session_id == session || ds != equipped {
        return Err(format!("step fresh-admission: progress={durable:?}, slot={ds:?}").into());
    }
    let durable_details = detailed_equipment(&mut c, &ds).await?;
    let durable_balance = gold(&mut c).await?;
    check_slot_events(&mut c)?;
    if item_custody(&mut database, character).await? != initial_custody {
        return Err("P02 slot journey changed durable item custody".into());
    }
    if durable_balance != balance {
        return Err(format!("P02 relog changed gold: {balance:?} -> {durable_balance:?}").into());
    }
    durable_assignment(
        &mut database,
        character,
        &[(BOOSTED_BOSS, 3, 0), (ORDINARY_BOSS, 1, 10)],
        &equipped,
        &equipped_details,
        balance.1,
    )
    .await?;
    if !c
        .inventory()
        .is_some_and(|fresh| same_inventory_after_relog(&inventory, fresh))
    {
        return Err("P02 inventory changed on fresh admission".into());
    }
    logout(&mut c, clients.url).await?;
    check_slot_events(&mut c)?;
    row.pass(
        "fresh-admission",
        (
            &durable.progress,
            durable.points,
            &ds,
            &durable_details,
            durable_balance,
        ),
    );
    Ok(())
}

fn free_assignment(
    before_balance: (u64, u64),
    after_balance: (u64, u64),
    assignment_ms: u64,
    ready_at_ms: u64,
) -> TestResult {
    if before_balance.0 < 20
        || after_balance != before_balance
        || !exact_assignment_ready_at(assignment_ms, ready_at_ms)
    {
        return Err(format!(
            "P02 free assignment expected funded unchanged gold and exact cooldown: gold={before_balance:?}->{after_balance:?} server_ms={assignment_ms} ready_at_ms={ready_at_ms}"
        ).into());
    }
    Ok(())
}

fn require_equipped_details(reply: &mut BossSlotReply) -> TestResult<SlotDetails> {
    let details = reply
        .details
        .take()
        .ok_or("P02 missing equipped slot details")?;
    if details.base_bonus != 26 || details.bonuses != [26, 0] || details.boosted != BOOSTED_BOSS {
        return Err(format!("P02 equipped slot detail mismatch: {reply:?} {details:?}").into());
    }
    Ok(details)
}

async fn detailed_equipment(
    c: &mut DevClientSession,
    plain: &BossSlotReply,
) -> TestResult<SlotDetails> {
    let mut reply = slot(
        c,
        BossSlotRequest::Detailed(Box::new(BossSlotRequest::Query)),
    )
    .await?;
    let details = require_equipped_details(&mut reply)?;
    if &reply != plain {
        return Err(format!("P02 equipped slot reply mismatch: {reply:?}").into());
    }
    Ok(details)
}

pub(super) async fn logout(
    c: &mut DevClientSession,
    url: &str,
) -> TestResult<crate::foundation::GameSessionId> {
    let deadline = tokio::time::Instant::now()
        + Duration::from_millis(u64::from(
            oteryn_protocol_oteryn::logout::MAX_LOGOUT_RETRY_AFTER_MS,
        ));
    verdict::Harness::global().bounded_wait(deadline, "p02-server-combat-lock");
    loop {
        let combat = c
            .session_mut()
            .combat_state()
            .ok_or("P02 combat state missing before logout")?;
        if combat.target.is_some() {
            return Err(format!(
                "P02 logout still has an exact combat target: {:?}",
                combat.target
            )
            .into());
        }
        if !combat.in_fight {
            evidence("P02_LOGOUT server_combat_state=clear");
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("P02 combat lock did not clear within the protocol bound".into());
        }
        c.service_liveness(Duration::from_millis(50)).await?;
        check_slot_events(c)?;
    }
    let session = c.join_snapshot().game_session_id;
    harness_support::asserted_logout(c, url).await?;
    Ok(session)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn first_prowess_requires_exact_unlock_and_bonus() {
        let mut reply = BossSlotReply {
            details: Some(oteryn_protocol_oteryn::bosstiary_slots::SlotDetails {
                base_bonus: 26,
                bonuses: [0; 2],
                boosted: BOOSTED_BOSS.into(),
                now: 10,
            }),
            status: 0,
            unlocked: 1,
            bonus: 26,
            points: 10,
            remove_fee: 0,
            ready_at_ms: 0,
            bosses: [String::new(), String::new()],
        };
        assert_eq!(earned_empty_slot(&reply).ok(), Some(10));
        for (unlocked, bonus) in [(0, 26), (3, 26), (2, 26), (1, 25), (1, 27)] {
            reply.unlocked = unlocked;
            reply.bonus = bonus;
            assert!(earned_empty_slot(&reply).is_err());
        }
    }

    #[test]
    fn first_assignment_rejects_charges_and_wrong_cooldown() {
        let before = (20, 8);
        assert!(free_assignment(before, before, 1005, 1495).is_ok());
        assert!(free_assignment(before, (19, 8), 1005, 1495).is_err());
        assert!(free_assignment(before, (20, 7), 1005, 1495).is_err());
        assert!(free_assignment(before, before, 1005, 1500).is_err());
        assert!(free_assignment(before, before, 1005, 1494).is_err());
    }

    #[test]
    fn exact_credit_rejects_another_actor_generation_or_principal() {
        let actor = [7; 52];
        let principal = [8; 16];
        let occurrence = [
            0, 0, 0, 0, 0, 1, 123, 59, 128, 14, 209, 32, 138, 219, 123, 110,
        ];
        assert!(credit_belongs_to_death(&actor, &principal, &occurrence));
        let mut wrong_actor = actor;
        wrong_actor[43] ^= 1;
        assert!(!credit_belongs_to_death(
            &wrong_actor,
            &principal,
            &occurrence
        ));
        wrong_actor = actor;
        wrong_actor[51] ^= 1;
        assert!(!credit_belongs_to_death(
            &wrong_actor,
            &principal,
            &occurrence
        ));
        assert!(!credit_belongs_to_death(&actor, &[9; 16], &occurrence));
    }

    #[test]
    fn exact_progress_rejects_unrelated_entries_lost_ordinary_credit_and_wrong_points() {
        let expected = [(ORDINARY_BOSS, 1), (BOOSTED_BOSS, 3)];
        let state = boss_encounter::Snapshot {
            progress: expected
                .map(|(key, kills)| (key.to_owned(), kills))
                .to_vec(),
            points: 10,
            ..Default::default()
        };
        assert!(exact_progress(&state, &expected, 10).is_ok());
        let mut wrong = state.clone();
        wrong.progress.push(("unrelated".into(), 1));
        assert!(exact_progress(&wrong, &expected, 10).is_err());
        wrong = state.clone();
        wrong.progress[0].1 = 2;
        assert!(exact_progress(&wrong, &expected, 10).is_err());
        wrong = state.clone();
        wrong.progress[1].1 = 6;
        assert!(exact_progress(&wrong, &expected, 10).is_err());
        wrong = state;
        wrong.points = 20;
        assert!(exact_progress(&wrong, &expected, 10).is_err());
    }

    #[test]
    fn requires_whole_lifecycle() {
        assert_eq!(REQUIRED.len(), 6);
        assert!(Row::new().passed.is_empty());
    }
}

#[cfg(test)]
#[test]
fn row_02_publishes_a_gap_for_an_unproven_journey() {
    assert!(
        include_str!("full_row_p02.rs")
            .split_once("#[cfg(test)]")
            .is_some_and(|(production, _)| production.contains("P02_GAP status=PASS"))
    );
}

#[cfg(test)]
#[test]
fn review_2_p02() {
    assert!(
        include_str!("full_row_p02.rs")
            .split_once("#[cfg(test)]")
            .is_some_and(|(body, _)| body.contains("step=below-prowess-refusal"))
    );
}
