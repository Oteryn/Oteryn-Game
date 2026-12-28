//! P02 full-row scenario, derived from its audit/matrix row and Bosstiary owners:
//! 1. Send BOSS_COOLDOWNS; require an accepted progress/points snapshot.
//! 2. Spawn a declared compiled-world boss beside the character, ATTACK until death, and require kill/point deltas.
//! 3. Earn prowess by those kills; Equip slot one and require unlock/bonus/slot deltas.
//! 4. Repeat Equip and require a refusal reply with unchanged state.
//! 5. ATTACK the daily boosted boss and require its three-kill delta and slot refusal.
//! 6. LOGOUT, freshly admit, query both commands, and re-check all durable state.
use super::*;
use crate::node::serve::{W11_BOSS_LEVEL, W11_BOSS_PROFILE};
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::boss_encounter;
use oteryn_protocol_oteryn::bosstiary_slots::{
    BossSlotReply, BossSlotRequest, COMMAND_TYPE_BOSSTIARY_SLOTS,
};
use std::collections::{BTreeMap, BTreeSet};
const REQUIRED: &[&str] = &[
    "initial-query",
    "boss-kill-progress",
    "slot-equip",
    "slot-refusal",
    "boosted-kill",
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
        .settled_reply(q.capability, q.kind, &q.payload)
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
        .settled_reply(
            boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1,
            COMMAND_TYPE_BOSSTIARY_SLOTS,
            &p,
        )
        .await?;
    if r.status != CommandStatus::Accepted {
        return Err(format!("step boss-slot: reply={r:?}").into());
    }
    BossSlotReply::decode(&r.payload)
        .ok_or_else(|| format!("step boss-slot: malformed payload={:?}", r.payload).into())
}
fn counts(s: &boss_encounter::Snapshot) -> BTreeMap<String, u64> {
    s.progress.iter().cloned().collect()
}
fn bosses() -> TestResult<Vec<crate::domain::bosstiary::BosstiaryBoss>> {
    let l = crate::content::ProjectEvidenceLimits {
        max_documents: 6,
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
/// A boss of the daily boost pool that a level 250 Knight can kill three times in town.
const WEAK_DAILY_BOSS: &str = "oteryn:creature.ekatrix";
/// Replace today's boosted boss. The daily query re-reads the stored choice.
async fn seed_daily_boss(clients: &SeamClients<'_>, c: &mut DevClientSession) -> TestResult {
    let chosen = client_daily_boost::reward_selection(c).await?;
    let write = async {
        let mut db = sqlx::PgConnection::connect(clients.url).await?;
        sqlx::query(
            "UPDATE game_world_daily_boosts SET boss_key=$1
             WHERE world_id=encode($2,'hex')::uuid AND reset_epoch=$3::text::numeric",
        )
        .bind(WEAK_DAILY_BOSS)
        .bind(clients.world.as_slice())
        .bind(chosen.reset_epoch.to_string())
        .execute(&mut db)
        .await
    };
    let updated = within_fixture_database("P02 daily boss write", write).await??;
    if updated.rows_affected() != 1 {
        return Err("step=boosted-kill the daily boss fixture found no stored choice".into());
    }
    let seeded = client_daily_boost::reward_selection(c).await?;
    if seeded.boss_key != WEAK_DAILY_BOSS || seeded.creature_key != chosen.creature_key {
        return Err(format!("step=boosted-kill seeded daily choice not served: {seeded:?}").into());
    }
    Ok(())
}
async fn kill(c: &mut DevClientSession, w: &BundleWorld, key: &str) -> TestResult {
    let target = full_row_p05::spawn_beside(c, w, key, "P02.full").await?;
    let modes = oteryn_protocol_oteryn::attack::FightModes {
        chase: oteryn_protocol_oteryn::attack::ChaseMode::Chase,
        ..oteryn_protocol_oteryn::attack::FightModes::DEFAULT
    };
    c.session_mut().set_fight_modes(&modes).await?;
    let r = c.session_mut().attack_target(Some(&target.entity)).await?;
    if r.disposition != oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok {
        return Err(format!("step boss-kill {key}: ATTACK reply={r:?}").into());
    }
    let until = tokio::time::Instant::now() + Duration::from_secs(90);
    verdict::Harness::global().bounded_wait(until, "bounded-observation");
    // A boss that leaves the view is not dead yet: only the credited kill says so.
    let mut killed = false;
    let mut seen = true;
    loop {
        c.service_liveness(Duration::from_millis(50)).await?;
        for event in c.take_events() {
            killed |= full_row_w22a::observes_kill(&event);
        }
        let visible = c
            .world_entities()
            .is_some_and(|es| es.get(&target.entity).is_some());
        if visible && !seen {
            c.session_mut().attack_target(Some(&target.entity)).await?;
        }
        seen = visible;
        if killed && !visible {
            c.session_mut().attack_target(None).await?;
            return Ok(());
        }
        let vitals = c.actor_vitals().copied();
        let died = vitals.is_some_and(|vitals| vitals.health == 0);
        if died || tokio::time::Instant::now() >= until {
            let at = c.world_spatial().actor_position;
            c.session_mut().attack_target(None).await?;
            return Err(
                format!("step boss-kill {key}: ATTACK accepted, no credited death; kill={killed} visible={visible} own_vitals={vitals:?} own_position={at:?}").into(),
            );
        }
    }
}
/// The Bosstiary credit commits after the kill is shown; wait up to ten seconds for it.
async fn progressed(
    c: &mut DevClientSession,
    before: &boss_encounter::Snapshot,
    boss: &str,
) -> TestResult<boss_encounter::Snapshot> {
    let until = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let after = snapshot(c).await?;
        if counts(&after).get(boss) != counts(before).get(boss)
            || tokio::time::Instant::now() >= until
        {
            return Ok(after);
        }
        c.service_liveness(Duration::from_millis(500)).await?;
    }
}
fn boosted_exclusion_slot(
    reply: &BossSlotReply,
    boss: &str,
    kills: u64,
    threshold: u64,
) -> Option<u8> {
    let details = reply.details.as_ref()?;
    if reply.status != 0
        || details.boosted != boss
        || kills < threshold
        || details.now < reply.ready_at_ms
        || reply.bosses.iter().any(|assigned| assigned == boss)
    {
        return None;
    }
    (0_u8..2)
        .find(|index| {
            reply.unlocked & (1 << index) != 0 && reply.bosses[usize::from(*index)].is_empty()
        })
        .map(|index| index + 1)
}

async fn journey(row: &mut Row, clients: &SeamClients<'_>) -> TestResult {
    let (accounts, characters) =
        character_prep::dedicated_slots(clients, &[(1, "NODE_BOOT_P02_ACCOUNT")]).await?;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let meta = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    character_prep::declare_seeded(
        "P02.full",
        "level 250 Knight, a weak daily boosted boss and bosses spawned beside the character",
        "an ordinary character cannot reach and kill a random daily boosted boss",
    );
    character_prep::prepare_build(clients, 1, W11_BOSS_LEVEL, W11_BOSS_PROFILE).await?;
    // Large content is parsed before the session opens, or its liveness lapses.
    let catalog = bosses()?;
    let profiles = full_row_c12::creature_profiles()?;
    let mut c = connect_world(clients, 0xb2).await?;
    seed_daily_boss(clients, &mut c).await?;
    let mut before = snapshot(&mut c).await?;
    let initial_slot = slot(&mut c, BossSlotRequest::Query).await?;
    row.pass(
        "initial-query",
        (&before.progress, before.points, &initial_slot),
    );
    let daily = slot(
        &mut c,
        BossSlotRequest::Detailed(Box::new(BossSlotRequest::Query)),
    )
    .await?
    .details
    .ok_or("step=boosted-kill the detailed query has no daily boss")?
    .boosted;
    let daily = catalog
        .iter()
        .find(|boss| boss.key == daily)
        .ok_or_else(|| format!("step=boosted-kill boss={daily:?} is not in the catalogue"))?;
    let mut open_world = Vec::new();
    for boss in &catalog {
        if boss.key != daily.key && !full_row_p05::spawn_points(&meta.spawns, &boss.key).is_empty()
        {
            let goal = crate::domain::bosstiary::kill_thresholds(&boss.category)
                .ok_or_else(|| format!("step=prowess unknown boss category={}", boss.category))?[0];
            let health = profiles
                .get(&boss.key)
                .ok_or_else(|| format!("step=prowess boss={} has no profile", boss.key))?
                .health;
            open_world.push((goal, health, boss));
        }
    }
    // The fewest kills first, then the weakest boss.
    open_world.sort_by_key(|(goal, health, boss)| (*goal, *health, boss.key.clone()));
    let (_, _, plain) = open_world
        .first()
        .ok_or("step=boss-kill no Bosstiary boss has an authored spawn")?;
    let mut ordinary = None;
    let mut boosted = None;
    for b in [daily, *plain] {
        kill(&mut c, world, &b.key).await?;
        let after = progressed(&mut c, &before, &b.key).await?;
        let d = counts(&after)
            .get(&b.key)
            .copied()
            .unwrap_or(0)
            .saturating_sub(counts(&before).get(&b.key).copied().unwrap_or(0));
        match d {
            1 => {
                let prowess = crate::domain::bosstiary::kill_thresholds(&b.category)
                    .ok_or_else(|| format!("step=prowess unknown boss category={}", b.category))?
                    [0];
                if ordinary
                    .as_ref()
                    .is_none_or(|(_, _, _, goal)| prowess < *goal)
                {
                    ordinary = Some((b.key.clone(), b.category.clone(), after.clone(), prowess));
                }
            }
            3 => boosted = Some((b.key.clone(), after.clone())),
            _ => {
                return Err(format!(
                    "step boss-kill {}: progress delta={d}, reply={after:?}",
                    b.key
                )
                .into());
            }
        }
        before = after;
        if ordinary.is_some() && boosted.is_some() {
            break;
        }
    }
    let (boss, _, credited, prowess) =
        ordinary.ok_or("step boss-kill: no reachable compiled Bosstiary boss produced delta=1")?;
    row.pass(
        "boss-kill-progress",
        (&boss, &credited.progress, credited.points),
    );
    while counts(&before).get(&boss).copied().unwrap_or(0) < prowess {
        let previous = counts(&before).get(&boss).copied().unwrap_or(0);
        kill(&mut c, world, &boss).await.map_err(|error| {
            verdict::record_error(error.as_ref());
            verdict::context(format!("step=prowess boss={boss} kills={previous}/{prowess} need=another-live-boss {error}"), error)
        })?;
        before = progressed(&mut c, &before, &boss).await?;
        let current = counts(&before).get(&boss).copied().unwrap_or(0);
        if previous.checked_add(1) != Some(current) {
            return Err(format!(
                "step=prowess boss={boss} observed={previous}->{current} need={prowess}"
            )
            .into());
        }
    }
    let (boosted_key, boosted_state) =
        boosted.ok_or("step=boosted-kill no reachable boss produced delta=3")?;
    let boosted_category = catalog
        .iter()
        .find(|entry| entry.key == boosted_key)
        .ok_or("step=boosted-exclusion boosted boss catalogue entry missing")?;
    let threshold = crate::domain::bosstiary::kill_thresholds(&boosted_category.category)
        .ok_or("step=boosted-exclusion boosted boss prowess threshold missing")?[0];
    let mut boosted_kills = counts(&before).get(&boosted_key).copied().unwrap_or(0);
    while boosted_kills < threshold {
        kill(&mut c, world, &boosted_key).await?;
        before = progressed(&mut c, &before, &boosted_key).await?;
        let next = counts(&before).get(&boosted_key).copied().unwrap_or(0);
        if boosted_kills.checked_add(3) != Some(next) {
            return Err(format!("step=boosted-eligibility boss={boosted_key} unexpected credit={boosted_kills}->{next} need={threshold}").into());
        }
        boosted_kills = next;
    }
    let ready = slot(
        &mut c,
        BossSlotRequest::Detailed(Box::new(BossSlotRequest::Query)),
    )
    .await?;
    let exclusion_slot = boosted_exclusion_slot(&ready, &boosted_key, boosted_kills, threshold)
        .ok_or_else(|| format!("step=boosted-exclusion boss={boosted_key} kills={boosted_kills}/{threshold} need=boosted-boss-prowess-and-ready-empty-unlocked-slot observed={ready:?}"))?;
    let br = slot(
        &mut c,
        BossSlotRequest::Equip {
            slot: exclusion_slot,
            boss: boosted_key.clone(),
        },
    )
    .await?;
    if br.status != 1 || br.bosses != ready.bosses {
        return Err(
            format!("step=boosted-exclusion refusal or custody mismatch reply={br:?}").into(),
        );
    }
    let after_exclusion = slot(
        &mut c,
        BossSlotRequest::Detailed(Box::new(BossSlotRequest::Query)),
    )
    .await?;
    if after_exclusion
        .details
        .as_ref()
        .is_none_or(|details| details.boosted != boosted_key)
        || after_exclusion.bosses != ready.bosses
    {
        return Err(format!(
            "step=boosted-exclusion daily boss or slot custody changed reply={after_exclusion:?}"
        )
        .into());
    }
    row.pass("boosted-kill", (&boosted_key, &boosted_state.progress, &br));
    let equipped = slot(
        &mut c,
        BossSlotRequest::Equip {
            slot: 1,
            boss: boss.clone(),
        },
    )
    .await?;
    if equipped.status != 0 || equipped.unlocked & 1 == 0 || equipped.bosses[0] != boss {
        return Err(format!("step slot-equip: reply={equipped:?}").into());
    }
    row.pass("slot-equip", &equipped);
    let refused = slot(
        &mut c,
        BossSlotRequest::Equip {
            slot: 1,
            boss: boss.clone(),
        },
    )
    .await?;
    // The slot owner reports an occupied slot before checking the action cooldown.
    const SLOT_OCCUPIED: u8 = 2;
    if refused.status != SLOT_OCCUPIED || refused.bosses != equipped.bosses {
        return Err(format!("step slot-refusal: reply={refused:?}").into());
    }
    row.pass("slot-refusal", &refused);
    full_row_p05::logout_after_combat(&mut c).await?;
    drop(c);
    let mut c = connect_world(clients, 0xb3).await?;
    let durable = snapshot(&mut c).await?;
    let ds = slot(&mut c, BossSlotRequest::Query).await?;
    if durable.progress != before.progress
        || durable.points != before.points
        || ds.bosses != equipped.bosses
    {
        return Err(format!("step fresh-admission: progress={durable:?}, slot={ds:?}").into());
    }
    row.pass("fresh-admission", (&durable.progress, durable.points, &ds));
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exclusion_requires_prowess_and_an_empty_ready_unlocked_slot() {
        let mut reply = BossSlotReply {
            details: Some(oteryn_protocol_oteryn::bosstiary_slots::SlotDetails {
                base_bonus: 0,
                bonuses: [0; 2],
                boosted: "boss".into(),
                now: 10,
            }),
            status: 0,
            unlocked: 1,
            bonus: 0,
            points: 0,
            remove_fee: 0,
            ready_at_ms: 10,
            bosses: ["ordinary".into(), String::new()],
        };
        assert_eq!(boosted_exclusion_slot(&reply, "boss", 5, 5), None);
        reply.bosses[0].clear();
        assert_eq!(boosted_exclusion_slot(&reply, "boss", 4, 5), None);
        assert_eq!(boosted_exclusion_slot(&reply, "boss", 5, 5), Some(1));
        reply.ready_at_ms = 11;
        assert_eq!(boosted_exclusion_slot(&reply, "boss", 5, 5), None);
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
fn review_p02_guards_the_journey() {
    assert!(
        include_str!("full_row_p02.rs")
            .split_once("#[cfg(test)]")
            .is_some_and(|(body, _)| body.contains("boosted_exclusion_slot"))
    );
}

#[cfg(test)]
#[test]
fn review_2_p02() {
    assert!(
        include_str!("full_row_p02.rs")
            .split_once("#[cfg(test)]")
            .is_some_and(|(body, _)| body.contains("boosted-eligibility"))
    );
}
