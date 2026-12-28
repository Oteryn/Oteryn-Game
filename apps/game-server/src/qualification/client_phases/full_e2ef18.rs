//! E2EF18 C14: ordinary combat progression, skill training, spell learning and reload.
use super::*;
use oteryn_dev_client::{DevClientSession, EntityDetail};
use oteryn_protocol_oteryn::{
    attack::AttackIntentDisposition,
    cyclopedia_character::{self as character, CharacterTab, GeneralStats},
    skill_progress::{self, SkillProgressSnapshot},
};

const ACTIONS: &[&str] = &[
    "non-attackable-refusal",
    "walk-to-weak-spawn",
    "exact-kill-experience",
    "level-and-maxima",
    "melee-skill-progress",
    "automatic-spell-learning",
    "fresh-admission-persistence",
];

struct Row {
    passed: std::collections::BTreeSet<&'static str>,
    started: std::time::Instant,
}

impl Row {
    fn new() -> Self {
        Self {
            passed: Default::default(),
            started: std::time::Instant::now(),
        }
    }

    fn pass(&mut self, action: &'static str, detail: impl std::fmt::Display) {
        if ACTIONS.contains(&action) && self.passed.insert(action) {
            evidence(&format!("E2EF18_CHECK C14 {action} PASS {detail}"));
        }
    }

    fn finish(self, result: &TestResult) {
        for action in ACTIONS {
            if !self.passed.contains(action) {
                evidence(&format!("E2EF18_GAP C14 step={action} observed=unproven"));
            }
        }
        if let Err(error) = result {
            evidence(&format!(
                "E2EF18_GAP C14 observed={}",
                error.to_string().replace(['\n', '\r'], " ")
            ));
        }
        evidence(&format!(
            "e2e_all scenario=C14.full status={} seconds={:.3}",
            if result.is_ok() && self.passed.len() == ACTIONS.len() {
                "PASS"
            } else {
                "FAIL"
            },
            self.started.elapsed().as_secs_f64()
        ));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Progress {
    stats: GeneralStats,
    skills: SkillProgressSnapshot,
    vitals: oteryn_protocol_oteryn::actor_spell::ActorVitals,
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut row = Row::new();
    let result = tokio::time::timeout(Duration::from_secs(600), journey(&mut row, clients))
        .await
        .unwrap_or_else(|_| Err("step=journey observed=timeout-600s need=responsive-combat-progression".into()));
    row.finish(&result);
}

/// The total the server publishes after admission, in hundredths of an ounce. It is refreshed every
/// five seconds and can wait for the durability holder.
async fn admitted_capacity(client: &mut DevClientSession) -> TestResult<u32> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    loop {
        for event in client.take_events() {
            if let oteryn_dev_client::SessionEvent::InventoryCapacity(delta) = event {
                return Ok(delta.value.capacity);
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("step=level-and-maxima observed=no-capacity-frame need=admission-capacity".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

/// The accepted vocation table the server derives its capacity from, in hundredths of an ounce.
fn source_capacity(vocation: crate::spell::Vocation, level: u32) -> TestResult<u32> {
    let table: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tools/content-schema/spell-authoring/samples/vocation-vitals-candidate-2026-09-28.json"
    )))?;
    let profile = table["vocations"]
        .as_object()
        .and_then(|vocations| {
            vocations.iter().find(|(key, _)| crate::spell::Vocation::from_key(key) == Some(vocation))
        })
        .map(|(_, profile)| profile)
        .ok_or("source capacity vocation missing")?;
    let rookie = profile["rookie_until_level"].as_u64().ok_or("source rookie level missing")?;
    let curve = &profile["capacity"][if u64::from(level) < rookie { "rookie_total" } else { "total" }];
    let (Some(factor), Some(offset)) = (curve["level_factor"].as_i64(), curve["offset"].as_i64()) else {
        return Err("source capacity curve missing".into());
    };
    Ok(u32::try_from((factor * i64::from(level) + offset) * 100)?)
}

pub(super) async fn stats(client: &mut DevClientSession) -> TestResult<GeneralStats> {
    let reply = client
        .session_mut()
        .settled_reply(
            character::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
            character::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
            &[CharacterTab::GeneralStats as u8, 0, 0, 50],
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("step=general-stats observed={reply:?} need=accepted-GeneralStats").into());
    }
    if general_stats::validate(&reply.payload, general_stats::selected(client)).is_err()
        || reply.payload.first() != Some(&(CharacterTab::GeneralStats as u8))
        || reply.payload[33] > 1
    {
        return Err("step=general-stats observed=malformed-frame need=negotiated-GeneralStats".into());
    }
    let mut skills = [0; 7];
    for (slot, bytes) in skills
        .iter_mut()
        .zip(reply.payload[15..29].as_chunks::<2>().0)
    {
        *slot = u16::from_le_bytes(*bytes);
    }
    let stats = GeneralStats {
        experience: u64::from_le_bytes(reply.payload[1..9].try_into()?),
        level: u32::from_le_bytes(reply.payload[9..13].try_into()?),
        magic_level: u16::from_le_bytes(reply.payload[13..15].try_into()?),
        skills,
        stamina_minutes: u16::from_le_bytes(reply.payload[29..31].try_into()?),
        offline_training_minutes: u16::from_le_bytes(reply.payload[31..33].try_into()?),
        last_vitals: (reply.payload[33] == 1).then(|| {
            (
                u32::from_le_bytes(reply.payload[34..38].try_into().unwrap_or_default()),
                u32::from_le_bytes(reply.payload[38..42].try_into().unwrap_or_default()),
            )
        }),
    };
    if stats.level == 0 {
        return Err("step=general-stats observed=zero-level need=nonzero-level".into());
    }
    Ok(stats)
}

async fn skills(client: &mut DevClientSession) -> TestResult<SkillProgressSnapshot> {
    let reply = client
        .session_mut()
        .settled_reply(
            skill_progress::CAPABILITY_SKILL_PROGRESS_V1,
            skill_progress::COMMAND_TYPE_SKILL_PROGRESS_QUERY,
            &[],
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("step=skill-progress observed={reply:?} need=accepted-capability-279").into());
    }
    SkillProgressSnapshot::decode(&reply.payload)
        .ok_or_else(|| "step=skill-progress observed=malformed-frame need=160-byte-snapshot".into())
}

async fn progress(client: &mut DevClientSession) -> TestResult<Progress> {
    Ok(Progress {
        stats: stats(client).await?,
        skills: skills(client).await?,
        vitals: *client.actor_vitals().ok_or("step=vitals observed=missing-frame")?,
    })
}

fn rat_spawns() -> TestResult<Vec<TilePos>> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = crate::qualification::client_world::served_walk(&bytes)?;
    let mut positions: Vec<_> = metadata
        .spawns
        .sources
        .iter()
        .flat_map(|source| source.points.iter().map(move |point| (source.floor, point)))
        .filter(|(_, point)| {
            metadata
                .spawns
                .creatures
                .get(point.creature as usize)
                .is_some_and(|creature| creature.key == "oteryn:creature.rat")
        })
        .map(|(floor, point)| TilePos {
            x: point.x,
            y: point.y,
            floor,
        })
        .collect();
    positions.sort_by_key(|position| (position.x.abs_diff(TOWN.x) + position.y.abs_diff(TOWN.y), position.floor));
    positions.dedup();
    if positions.is_empty() {
        return Err("step=spawn-selection observed=no-rat-in-bundle need=weak-creature-spawn".into());
    }
    Ok(positions)
}

fn qualification_world(clients: &SeamClients<'_>) -> TestResult<&'static BundleWorld> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )
}

async fn approach_rat(
    client: &mut DevClientSession,
    world: &BundleWorld,
    positions: &[TilePos],
) -> TestResult<oteryn_dev_client::WorldSpatialEntity> {
    let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
        world.base().tile(at.x, at.y, at.floor).is_some_and(|cell| !cell.protection_zone())
            && positions.iter().any(|spawn| {
                spawn.floor == at.floor && spawn.x.abs_diff(at.x).max(spawn.y.abs_diff(at.y)) <= 1
            })
    })
    .ok_or("step=walk-to-weak-spawn observed=no-route-within-160-tiles need=reachable-rat")?;
    walk(client, world, &path).await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    loop {
        let here = client.world_spatial().actor_position;
        if let Some(target) = client.world_entities().and_then(|entities| {
            entities.iter().find(|entry| {
                // The experience award is read as a Rat's, so no other creature counts.
                creature_sweep::creature_named(entry, "rat")
                    && entry.position.floor == here.floor
                    && entry.position.x.abs_diff(here.x).max(entry.position.y.abs_diff(here.y)) <= 1
            })
        }) {
            return Ok(*target);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("step=walk-to-weak-spawn observed=no-adjacent-creature-frame need=spawn-respawn".into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
        client.take_events();
    }
}

async fn kill(
    client: &mut DevClientSession,
    target: oteryn_dev_client::WorldSpatialEntity,
) -> TestResult {
    let reply = client.session_mut().attack_target(Some(&target.entity)).await?;
    if reply.disposition != AttackIntentDisposition::Ok {
        return Err(format!("step=melee-attack observed={reply:?} need=accepted-adjacent-attack").into());
    }
    let mut health = match target.detail {
        EntityDetail::Actor { health_percent, .. } => health_percent,
        _ => return Err("step=melee-attack observed=target-without-health need=actor-frame".into()),
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    let mut damaged = false;
    loop {
        client.service_liveness(Duration::from_millis(50)).await?;
        for event in client.take_events() {
            if let oteryn_dev_client::SessionEvent::WorldSpatialEntities(delta) = event {
                for entry in &delta.value.update {
                    if let EntityDetail::Actor { health_percent, .. } = entry.detail
                        && entry.entity == target.entity
                        && health_percent < health
                    {
                        // Each lost share of health is progress: two slow kills in a row are
                        // longer than the watchdog allows a silent row.
                        health = health_percent;
                        damaged = true;
                        verdict::Harness::global().progress("melee-damage");
                    }
                }
            }
        }
        if client.world_entities().is_some_and(|entities| entities.get(&target.entity).is_none()) {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("step=melee-kill observed=timeout damage-frame={damaged} need=creature-death").into());
        }
    }
    let stopped = client.session_mut().attack_target(None).await?;
    if !damaged || stopped.disposition != AttackIntentDisposition::Ok {
        return Err(format!("step=melee-kill observed=damage-{damaged}/stop-{stopped:?} need=damage-and-stop").into());
    }
    Ok(())
}

// content/items/definitions/items-19500-19999.json identifies this starter sword
// as SWORD. The SkillProgress wire order puts sword at index 3.
const STARTER_SWORD: u32 = 3272;
const SWORD_SKILL: usize = 3;

async fn equip_training_sword(client: &mut DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::item_view::{EquipmentSlot, ItemMoveOutcome};

    let sword = provisioning::item_reference(&provisioning::item_index()?, STARTER_SWORD)?;
    let hands = [EquipmentSlot::RightHand, EquipmentSlot::LeftHand];
    full_e2ef5::unequip(client, &hands).await?;
    let (moved, _, _) = character_prep::equip_unless_busy(client, sword).await?;
    if moved.outcome != ItemMoveOutcome::Moved {
        return Err(format!("C14 starter sword equip refused: {moved:?}").into());
    }
    character_prep::await_state(client, "C14 worn starter sword", |client, _| {
        let inventory = client.inventory()?;
        inventory
            .equipment
            .iter()
            .any(|item| hands.contains(&item.slot) && item.item.item_definition_ref == sword)
            .then_some(())
    })
    .await
}

fn melee_progress(
    family: usize,
    before: &SkillProgressSnapshot,
    after: &SkillProgressSnapshot,
) -> bool {
    let (before, after) = (before.skills[family], after.skills[family]);
    (after.level, after.progress) > (before.level, before.progress)
}

fn rat_base_experience() -> TestResult<i64> {
    let source: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/creatures/definitions/creatures-01000-01499.json"
    )))?;
    source["records"]
        .as_array()
        .and_then(|records| {
            records
                .iter()
                .find(|record| record["definition"]["identity"]["key"] == "oteryn:creature.rat")
        })
        .and_then(|record| record["authoring"]["profile"]["experience"].as_i64())
        .filter(|xp| *xp > 0)
        .ok_or_else(|| "missing authored rat experience".into())
}

pub(super) async fn premium_active(client: &mut DevClientSession) -> TestResult<bool> {
    use oteryn_protocol_oteryn::{character_info, premium_overview};

    let reply = character_prep::command_unless_busy(
        client,
        character_info::CAPABILITY_CHARACTER_INFO_V1,
        character_info::COMMAND_TYPE_CHARACTER_INFO,
        &[premium_overview::OPERATION],
    )
    .await?;
    let overview = premium_overview::Overview::decode(&reply.payload)
        .filter(|view| {
            reply.status == CommandStatus::Accepted
                && view.state != premium_overview::State::Unavailable
        })
        .ok_or("C14 needs the account Premium state for the stamina multiplier")?;
    Ok(overview.state == premium_overview::State::Active && overview.valid_for_us > 0)
}

fn expected_rat_award(
    base: i64,
    before: GeneralStats,
    premium: bool,
    rate: u32,
) -> TestResult<u64> {
    use oteryn_gameplay_characters::hunting_experience::hunting_experience_for_shares;

    // A solo, ordinary rat gives the whole share, with no Prey or XP boost activated
    // here. Hunting XP uses the pre-kill level and the stamina band after the debit.
    // C15's first-hunt rule can debit two minutes. Start far enough inside the green
    // band that this kill cannot cross the 39-hour threshold.
    if before.stamina_minutes <= 2342 {
        return Err("step=exact-kill-experience needs a hunter with over 39h02m stamina".into());
    }
    let event_share = base * i64::from(rate) / 100;
    let earned = hunting_experience_for_shares(
        event_share,
        (base, 0),
        0,
        0,
        i32::from(before.stamina_minutes),
        premium,
        before.level,
    )
    .map_err(|_| "invalid C14 hunting XP inputs")?;
    Ok(u64::try_from(earned)?)
}

fn learned(
    client: &mut DevClientSession,
) -> TestResult<Vec<oteryn_protocol_oteryn::actor_spell_catalog::SpellCatalogEntry>> {
    Ok(client
        .session_mut()
        .spell_catalog()?
        .ok_or("step=spell-list observed=missing-catalog need=capability-287")?
        .entries)
}

async fn ordinary_logout(client: &mut DevClientSession) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(180);
    verdict::Harness::global().bounded_wait(deadline, "in-fight-logout");
    loop {
        let reply = client.session_mut().logout().await?;
        match reply.result {
            Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) => return Ok(()),
            Some(oteryn_protocol_oteryn::logout::LogoutResult::InFight { .. })
                if tokio::time::Instant::now() < deadline =>
            {
                client.service_liveness(Duration::from_millis(250)).await?;
                client.take_events();
            }
            _ => return Err(format!("step=logout observed={reply:?} need=accepted-after-lock").into()),
        }
    }
}

async fn journey(row: &mut Row, clients: &SeamClients<'_>) -> TestResult {
    let world = qualification_world(clients)?;
    let positions = rat_spawns()?;
    let mut seed = connect_character(clients, 0xe2, 0).await?;
    character_prep::declare_seeded(
        "C14.full",
        "one starter sword",
        "the default vocation kit can carry a wand; the skill step needs a known melee weapon",
    );
    character_prep::grant_item(&seed, STARTER_SWORD, 1).await?;
    harness_support::seed_logout(&mut seed).await?;
    drop(seed);
    wait_character_released(clients, 0).await?;
    let mut client = connect_character(clients, 0xe2, 0).await?;
    let old_session = client.join_snapshot().game_session_id;
    let capacity_before = admitted_capacity(&mut client).await?;
    equip_training_sword(&mut client).await?;
    let vocation = full_e2ef5::current_vocation(&mut client).await?;
    let base_xp = rat_base_experience()?;
    let premium = premium_active(&mut client).await?;
    let baseline = progress(&mut client).await?;
    let spells_before = learned(&mut client)?;

    let own = client
        .world_entities()
        .and_then(|entities| entities.iter().find(|entry| entry.entity.identity == *entities.own_identity()))
        .copied()
        .ok_or("step=non-attackable-refusal observed=own-entity-absent")?;
    let refusal = client.session_mut().attack_target(Some(&own.entity)).await?;
    if refusal.disposition == AttackIntentDisposition::Ok {
        return Err("step=non-attackable-refusal observed=accepted-player-self need=refusal".into());
    }
    row.pass("non-attackable-refusal", format!("reply={:?}", refusal.disposition));

    let mut previous = baseline;
    let mut levelled = None;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(420);
    while levelled.is_none() {
        let target = approach_rat(&mut client, world, &positions).await?;
        row.pass("walk-to-weak-spawn", format!("target={:?}", target.entity));
        let rate = oteryn_gameplay_foundation::scheduled_events::current_rates().experience;
        kill(&mut client, target).await?;
        let after = progress(&mut client).await?;
        let delta = after.stats.experience.checked_sub(previous.stats.experience).ok_or(
            "step=exact-kill-experience observed=experience-regressed need=positive-delta",
        )?;
        if delta == 0 {
            return Err("step=exact-kill-experience observed=zero-delta need=creature-experience".into());
        }
        let expected = expected_rat_award(base_xp, previous.stats, premium, rate)?;
        if delta != expected {
            return Err(format!(
                "step=exact-kill-experience observed={delta} expected={expected} authored-base={base_xp} rate={rate}"
            ).into());
        }
        row.pass("exact-kill-experience", format!("creature=oteryn:creature.rat delta={delta}"));
        if melee_progress(SWORD_SKILL, &baseline.skills, &after.skills) {
            row.pass(
                "melee-skill-progress",
                format!(
                    "sword before={:?} after={:?}",
                    baseline.skills.skills[SWORD_SKILL], after.skills.skills[SWORD_SKILL]
                ),
            );
        }
        if after.stats.level > baseline.stats.level {
            levelled = Some(after);
        }
        previous = after;
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("step=level-and-maxima observed=timeout level={} xp={} need=next-level", after.stats.level, after.stats.experience).into());
        }
    }
    let reached = levelled.ok_or("step=level-and-maxima observed=no-level")?;
    if reached.stats.level != baseline.stats.level + 1
        || reached.vitals.max_health <= baseline.vitals.max_health
        || reached.vitals.max_mana < baseline.vitals.max_mana
    {
        return Err(format!("step=level-and-maxima observed=before-{baseline:?}/after-{reached:?} need=level+1-and-vital-maxima").into());
    }
    let spells_after = learned(&mut client)?;
    let eligible: Vec<_> = spells_after
        .iter()
        .filter(|spell| {
            spell.level == reached.stats.level
                && spell.learned
                && !spells_before
                    .iter()
                    .any(|before| before.cast_index == spell.cast_index && before.learned)
        })
        .map(|spell| spell.name.as_str())
        .collect();
    let next = spells_after.iter().filter(|spell| !spell.learned && spell.level > reached.stats.level).map(|spell| spell.level).min();
    if spells_after
        .iter()
        .any(|spell| spell.level == reached.stats.level && !spell.learned)
        && eligible.is_empty()
    {
        return Err(format!("step=automatic-spell-learning observed=no-learned-level-{}-spell need=catalog-delta", reached.stats.level).into());
    }
    // A level that unlocks nothing observes no learning, so the action stays unproven.
    if eligible.is_empty() {
        evidence(&format!("E2EF18_GAP C14 needed: a level-up that unlocks a spell; level={} next-required-level={next:?}", reached.stats.level));
    } else {
        row.pass("automatic-spell-learning", format!("new-level-spells={eligible:?}"));
    }

    ordinary_logout(&mut client).await?;
    drop(client);
    let mut fresh = connect_character(clients, 0xe3, 0).await?;
    let capacity_after = admitted_capacity(&mut fresh).await?;
    let persisted = progress(&mut fresh).await?;
    if fresh.join_snapshot().game_session_id == old_session
        || persisted.stats.experience != reached.stats.experience
        || persisted.stats.level != reached.stats.level
        || persisted.skills != reached.skills
    {
        return Err(format!("step=fresh-admission-persistence observed={persisted:?} expected={reached:?} need=durable-xp-level-skills").into());
    }
    let persisted_spells = learned(&mut fresh)?;
    if spells_after.iter().filter(|spell| spell.learned).any(|spell| !persisted_spells.iter().any(|saved| saved.cast_index == spell.cast_index && saved.learned)) {
        return Err("step=fresh-admission-persistence observed=learned-spell-missing need=durable-known-spells".into());
    }
    row.pass("fresh-admission-persistence", format!("xp={} level={} skill-progress-retained", persisted.stats.experience, persisted.stats.level));
    ordinary_logout(&mut fresh).await?;

    let gained = source_capacity(vocation, reached.stats.level)?
        .checked_sub(source_capacity(vocation, baseline.stats.level)?)
        .ok_or("step=level-and-maxima observed=source-capacity-shrinks")?;
    if capacity_after.checked_sub(capacity_before) != Some(gained) {
        return Err(format!("step=level-and-maxima observed=capacity-{capacity_before}=>{capacity_after} need=source-gain-{gained}").into());
    }
    row.pass("level-and-maxima", format!("level={}=>{} health={}=>{} mana={}=>{} capacity={capacity_before}=>{capacity_after}", baseline.stats.level, reached.stats.level, baseline.vitals.max_health, reached.vitals.max_health, baseline.vitals.max_mana, reached.vitals.max_mana));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_capacity_grows_by_the_vocation_gain() -> TestResult {
        use crate::spell::Vocation;
        assert_eq!(source_capacity(Vocation::Sorcerer, 8)?, 47_000);
        assert_eq!(source_capacity(Vocation::Sorcerer, 9)? - source_capacity(Vocation::Sorcerer, 8)?, 1_000);
        assert_eq!(source_capacity(Vocation::Knight, 8)? - source_capacity(Vocation::Knight, 7)?, 1_000);
        assert_eq!(source_capacity(Vocation::Knight, 9)? - source_capacity(Vocation::Knight, 8)?, 2_500);
        Ok(())
    }

    #[test]
    fn melee_progress_accepts_only_melee_family_growth() {
        let before = SkillProgressSnapshot::default();
        let mut after = before;
        after.skills[4].progress = 1;
        assert!(melee_progress(4, &before, &after));
        assert!(!melee_progress(3, &before, &after));
        after = before;
        after.skills[5].progress = 1;
        assert!(!melee_progress(4, &before, &after));
    }
}
