//! E2EF18 C14: ordinary combat progression, skill training, spell learning and reload.
use super::*;
use oteryn_dev_client::{DevClientSession, EntityDetail, EntityKind};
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

async fn stats(client: &mut DevClientSession) -> TestResult<GeneralStats> {
    let reply = client
        .session_mut()
        .gated_command(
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
        .gated_command(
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
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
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

fn adjacent_rat(
    entry: &oteryn_dev_client::WorldSpatialEntity,
    at: oteryn_protocol_oteryn::world_spatial::ActorPosition,
) -> bool {
    entry.kind == EntityKind::Creature
        && entry.position.floor == at.floor
        && entry.position.x.abs_diff(at.x).max(entry.position.y.abs_diff(at.y)) == 1
        && entry.display_name.as_ref().and_then(|name| name.as_str().ok())
            .is_some_and(|name| name.eq_ignore_ascii_case("Rat"))
}

async fn approach_rat(
    client: &mut DevClientSession,
    world: &BundleWorld,
    positions: &[TilePos],
) -> TestResult<(TilePos, oteryn_dev_client::WorldSpatialEntity)> {
    let start = tile(client.world_spatial().actor_position)?;
    let adjacent = |at: TilePos, spawn: TilePos| {
        spawn.floor == at.floor && spawn.x.abs_diff(at.x).max(spawn.y.abs_diff(at.y)) == 1
    };
    let path = route(world, start, |at| {
        world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_some_and(|cell| !cell.protection_zone())
            && positions.iter().any(|&spawn| adjacent(at, spawn))
    })
    .ok_or("step=walk-to-weak-spawn observed=no-route-within-160-tiles need=reachable-rat")?;
    let landing = path.iter().try_fold(start, |at, &direction| {
        destination(world, at, direction).ok_or("C14 planned step has no destination")
    })?;
    let spawn = positions.iter().copied().find(|&spawn| adjacent(landing, spawn))
        .ok_or("C14 planned route has no adjacent Rat spawn")?;
    for direction in path {
        let before = tile(client.world_spatial().actor_position)?;
        let expected =
            destination(world, before, direction).ok_or("C14 planned step has no destination")?;
        let reply = client.step(direction).await?;
        let after = tile(client.world_spatial().actor_position)?;
        if reply.status != CommandStatus::Accepted
            || reply.disposition != StepDisposition::Moved
            || reply.world_spatial_delta.is_none()
            || after != expected
        {
            let occupants: Vec<_> = client
                .world_entities()
                .into_iter()
                .flat_map(|view| view.iter())
                .filter(|entry| tile(entry.position).ok() == Some(expected))
                .map(|entry| entry.entity)
                .collect();
            return Err(format!("C14 route step from={before:?} expected={expected:?} actual={after:?} occupants={occupants:?} reply={reply:?}").into());
        }
        for event in client.take_events() {
            reject_inventory_event(&event)?;
        }
        verdict::Harness::global().progress("C14 planned step");
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    loop {
        let here = client.world_spatial().actor_position;
        if let Some(view) = client.world_entities() {
            let mut matches = view.iter().filter(|entry| {
                adjacent_rat(entry, here) && tile(entry.position).ok() == Some(spawn)
            });
            if let Some(target) = matches.next() {
                if matches.next().is_some() {
                    return Err(format!("C14 expected one Rat at {spawn:?}").into());
                }
                evidence(&format!("C14_ROUTE landing={landing:?} spawn={spawn:?} target={:?}", target.entity));
                return Ok((spawn, *target));
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(
                "step=walk-to-weak-spawn observed=no-adjacent-creature-frame need=spawn-respawn"
                    .into(),
            );
        }
        client.service_liveness(Duration::from_millis(100)).await?;
        for event in client.take_events() {
            reject_inventory_event(&event)?;
        }
    }
}

fn reject_inventory_event(event: &oteryn_dev_client::SessionEvent) -> TestResult {
    use oteryn_dev_client::SessionEvent;
    if matches!(event, SessionEvent::Inventory(_) | SessionEvent::ContainerViews(_) | SessionEvent::OpenContainer(_)) {
        return Err(format!("unexpected inventory or container update in C14: {event:?}").into());
    }
    Ok(())
}

async fn kill(
    client: &mut DevClientSession,
    target: oteryn_dev_client::WorldSpatialEntity,
) -> TestResult {
    let reply = client.session_mut().attack_target(Some(&target.entity)).await?;
    if reply.disposition != AttackIntentDisposition::Ok {
        return Err(format!("step=melee-attack observed={reply:?} need=accepted-adjacent-attack").into());
    }
    let before_health = match target.detail {
        EntityDetail::Actor { health_percent, .. } => health_percent,
        _ => return Err("step=melee-attack observed=target-without-health need=actor-frame".into()),
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    let mut damaged = false;
    loop {
        client.service_liveness(Duration::from_millis(50)).await?;
        for event in client.take_events() {
            reject_inventory_event(&event)?;
            if let oteryn_dev_client::SessionEvent::WorldSpatialEntities(delta) = event {
                damaged |= delta.value.update.iter().any(|entry| {
                    entry.entity == target.entity
                        && matches!(entry.detail, EntityDetail::Actor { health_percent, .. } if health_percent < before_health)
                });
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

fn melee_progress(before: &SkillProgressSnapshot, after: &SkillProgressSnapshot) -> bool {
    // Fist, club, sword and axe are indices 1..=4; the equipped starter weapon decides which.
    (1..=4).any(|index| {
        after.skills[index].level > before.skills[index].level
            || after.skills[index].progress > before.skills[index].progress
    })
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

pub(super) async fn ordinary_logout(client: &mut DevClientSession) -> TestResult {
    // Node boot configures a 60-second combat lock. Observe its server state
    // before issuing the single asserted logout.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    loop {
        let state = client
            .session_mut()
            .combat_state()
            .ok_or("step=logout observed=no-combat-state")?;
        if state.target.is_some() {
            return Err(format!("step=logout observed=held-target need=disengaged state={state:?}").into());
        }
        if !state.in_fight {
            break;
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err("step=logout observed=combat-lock-still-active need=natural-expiry".into());
        }
        client.service_liveness(remaining.min(Duration::from_millis(250))).await?;
        for event in client.take_events() {
            reject_inventory_event(&event)?;
        }
    }
    let reply = client.session_mut().logout().await?;
    if reply.status != CommandStatus::Accepted
        || reply.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err(format!("step=logout observed={reply:?} need=accepted-after-lock").into());
    }
    Ok(())
}

pub(super) async fn train_for_capture(
    clients: &SeamClients<'_>,
    client: &mut DevClientSession,
) -> TestResult<(u32, u64)> {
    let baseline = progress(client).await?;
    let reached = train_on_rats(clients, client, baseline, None, "C14.client").await?;
    Ok((reached.stats.level, reached.stats.experience))
}

async fn fixture_rat(
    client: &mut DevClientSession,
    scenario: &str,
) -> TestResult<oteryn_dev_client::WorldSpatialEntity> {
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let answer = request_spawn(session.clone(), "oteryn:creature.rat".into()).await;
    evidence(&format!(
        "FIXTURE_PLACEMENT scenario={scenario} session={session} species=oteryn:creature.rat response={answer:?}"
    ));
    let entity = parse_spawned_entity(&answer?)?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    loop {
        let here = client.world_spatial().actor_position;
        if let Some(entry) = client.world_entities().and_then(|view| view.get(&entity))
            && adjacent_rat(entry, here)
        {
            return Ok(*entry);
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err(format!(
                "step=fixture-rat observed=not-adjacent target={entity:?} actor={here:?}"
            )
            .into());
        }
        client
            .service_liveness(remaining.min(Duration::from_millis(100)))
            .await?;
        for event in client.take_events() {
            reject_inventory_event(&event)?;
        }
    }
}

async fn train_on_rats(
    clients: &SeamClients<'_>,
    client: &mut DevClientSession,
    baseline: Progress,
    mut row: Option<&mut Row>,
    scenario: &str,
) -> TestResult<Progress> {
    // Global Rat grants 5 base XP. The fresh free account has the +100%
    // novice bonus and normal stamina. Global level 2 requires 100 XP.
    const RAT_XP: u64 = 10;
    const LEVEL_TWO_XP: u64 = 100;
    if baseline.stats.level != 1 || baseline.stats.experience != 0 || baseline.stats.stamina_minutes <= 840 {
        return Err(format!("step=exact-kill-experience expected=level-1-zero-xp-normal-stamina observed={:?}", baseline.stats).into());
    }
    let world = qualification_world(clients)?;
    let mut positions = rat_spawns()?;
    let (mut spawn, mut target) = approach_rat(client, world, &positions).await?;
    let mut defeated = std::collections::BTreeSet::new();
    if let Some(row) = row.as_deref_mut() {
        row.pass("walk-to-weak-spawn", format!("target={:?}", target.entity));
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(420);
    for expected in (RAT_XP..=LEVEL_TWO_XP).step_by(RAT_XP as usize) {
        if expected > RAT_XP {
            if row.is_some() {
                target = fixture_rat(client, scenario).await?;
            } else {
                positions.retain(|&position| position != spawn);
                (spawn, target) = approach_rat(client, world, &positions).await?;
            }
        }
        if !defeated.insert((target.entity.identity, target.entity.generation)) {
            return Err(format!("C14 repeated Rat identity {:?}", target.entity).into());
        }
        kill(client, target).await?;
        let after = progress(client).await?;
        let level = if expected == LEVEL_TWO_XP { 2 } else { 1 };
        if after.stats.experience != expected || after.stats.level != level {
            return Err(format!("step=exact-kill-experience target={:?} observed={:?} expected-xp={expected} expected-level={level}", target.entity, after.stats).into());
        }
        evidence(&format!("C14_KILL scenario={scenario} target={:?} award={RAT_XP} total={expected} level={level}", target.entity));
        if let Some(row) = row.as_deref_mut() {
            row.pass("exact-kill-experience", format!("creature=oteryn:creature.rat target={:?} delta={RAT_XP}", target.entity));
            if melee_progress(&baseline.skills, &after.skills) {
                row.pass("melee-skill-progress", format!("before={:?} after={:?}", baseline.skills.skills, after.skills.skills));
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("step=level-and-maxima observed=timeout level={level} xp={expected}").into());
        }
        if expected == LEVEL_TWO_XP {
            return Ok(after);
        }
    }
    Err("step=level-and-maxima observed=no-level".into())
}

async fn journey(row: &mut Row, clients: &SeamClients<'_>) -> TestResult {
    let mut client = connect_character(clients, 0xe2, 0).await?;
    let old_session = client.join_snapshot().game_session_id;
    let baseline = progress(&mut client).await?;
    let spells_before = learned(&mut client)?;

    let own = client
        .world_entities()
        .and_then(|entities| entities.iter().find(|entry| entry.entity.identity == *entities.own_identity()))
        .copied()
        .ok_or("step=non-attackable-refusal observed=own-entity-absent")?;
    let before_refusal_position = client.world_spatial().actor_position;
    let refusal = client.session_mut().attack_target(Some(&own.entity)).await?;
    evidence(&format!(
        "C14_REFUSAL command_id={} server_sequence={} disposition={:?}",
        refusal.command_id, refusal.result_server_sequence, refusal.disposition,
    ));
    let after_refusal = progress(&mut client).await?;
    if refusal.disposition != AttackIntentDisposition::TargetNotACreature
        || client.world_spatial().actor_position != before_refusal_position
        || after_refusal.stats.level != baseline.stats.level
        || after_refusal.stats.experience != baseline.stats.experience
        || after_refusal.skills != baseline.skills
    {
        return Err(format!("step=non-attackable-refusal observed={refusal:?}/{after_refusal:?} need=TargetNotACreature-and-unchanged-position-xp-level-skills").into());
    }
    row.pass("non-attackable-refusal", format!("reply={:?}", refusal.disposition));

    let reached = train_on_rats(clients, &mut client, baseline, Some(row), "C14.full").await?;
    if reached.stats.level != baseline.stats.level + 1
        || reached.vitals.max_health <= baseline.vitals.max_health
        || reached.vitals.max_mana < baseline.vitals.max_mana
    {
        return Err(format!("step=level-and-maxima observed=before-{baseline:?}/after-{reached:?} need=level+1-and-vital-maxima").into());
    }
    evidence(&format!("E2EF18_OBSERVATION C14 level-and-vitals level={}=>{} health={}=>{} mana={}=>{} capacity=absent-from-server-frame", baseline.stats.level, reached.stats.level, baseline.vitals.max_health, reached.vitals.max_health, baseline.vitals.max_mana, reached.vitals.max_mana));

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
    if eligible.is_empty() {
        return Err(format!("step=automatic-spell-learning observed=no-learned-level-{}-spell need=catalog-delta", reached.stats.level).into());
    }
    row.pass("automatic-spell-learning", format!("new-level-spells={eligible:?}"));

    ordinary_logout(&mut client).await?;
    drop(client);
    let mut fresh = connect_character(clients, 0xe3, 0).await?;
    let persisted = progress(&mut fresh).await?;
    if fresh.join_snapshot().game_session_id == old_session
        || persisted.stats.experience != reached.stats.experience
        || persisted.stats.level != reached.stats.level
        || persisted.skills != reached.skills
    {
        return Err(format!("step=fresh-admission-persistence observed={persisted:?} expected={reached:?} need=durable-xp-level-skills").into());
    }
    use sqlx::Connection;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let character = clients.characters[0].as_slice();
    let stored: (i64, i64) = sqlx::query_as(
        "SELECT level, total_experience FROM game_character_progression_state
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character)
    .fetch_one(&mut database)
    .await?;
    if stored != (2, 100) {
        return Err(format!("C14 durable level and XP mismatch: {stored:?}").into());
    }
    let awards: Vec<(i64, i64, i64)> = sqlx::query_as(
        "SELECT experience_before, experience_after, experience_awarded
         FROM game_character_xp_receipts WHERE character_id=encode($1,'hex')::uuid
         ORDER BY experience_before, reward_occurrence_id LIMIT 11",
    )
    .bind(character)
    .fetch_all(&mut database)
    .await?;
    let expected: Vec<_> = (0..100).step_by(10).map(|xp| (xp, xp + 10, 10)).collect();
    if awards != expected {
        return Err(format!("C14 durable Rat XP receipts mismatch: {awards:?}").into());
    }
    let persisted_spells = learned(&mut fresh)?;
    let learned_ids = |spells: &[oteryn_protocol_oteryn::actor_spell_catalog::SpellCatalogEntry]| {
        let mut ids: Vec<_> = spells.iter().filter(|spell| spell.learned).map(|spell| spell.cast_index).collect();
        ids.sort_unstable();
        ids
    };
    let learned_before_logout = learned_ids(&spells_after);
    if learned_before_logout.windows(2).any(|ids| ids[0] == ids[1])
        || learned_ids(&persisted_spells) != learned_before_logout
    {
        return Err("step=fresh-admission-persistence observed=learned-spell-missing need=durable-known-spells".into());
    }
    row.pass("fresh-admission-persistence", format!("xp={} level={} skill-progress-retained", persisted.stats.experience, persisted.stats.level));
    ordinary_logout(&mut fresh).await?;

    // Capacity has no field in ActorVitalsV1 or either native progression reply. Do not
    // silently claim it: this failure is reached only after the complete live lifecycle.
    Err("step=level-and-maxima observed=capacity-field-absent-in-server-frames need=server-reported-carry-capacity-delta;source:crates/protocol-oteryn/src/actor_spell.rs:128".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rat_target_requires_species_adjacency_and_floor() -> TestResult {
        use oteryn_protocol_oteryn::{entity_names::EntityDisplayName, world_spatial::ActorPosition};

        let at = ActorPosition { x: 100, y: 100, floor: -7 };
        let mut entity = oteryn_dev_client::WorldSpatialEntity {
            motion: None,
            entity: oteryn_dev_client::EntityRef { identity: [1; 16], generation: 1 },
            position: ActorPosition { x: 101, ..at },
            kind: EntityKind::Creature,
            display_name: Some(EntityDisplayName::new("Rat").map_err(|error| format!("{error:?}"))?),
            detail: EntityDetail::Actor {
                direction: StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            },
        };
        assert!(adjacent_rat(&entity, at));
        assert!(!adjacent_rat(&entity, ActorPosition { floor: -6, ..at }));
        assert!(!adjacent_rat(&entity, ActorPosition { x: 99, ..at }));
        entity.display_name = Some(EntityDisplayName::new("rat").map_err(|error| format!("{error:?}"))?);
        assert!(adjacent_rat(&entity, at));
        entity.display_name = Some(EntityDisplayName::new("Cave Rat").map_err(|error| format!("{error:?}"))?);
        assert!(!adjacent_rat(&entity, at));
        entity.display_name = None;
        assert!(!adjacent_rat(&entity, at));
        Ok(())
    }

    #[test]
    fn melee_progress_accepts_only_melee_family_growth() {
        let before = SkillProgressSnapshot::default();
        let mut after = before;
        after.skills[4].progress = 1;
        assert!(melee_progress(&before, &after));
        after = before;
        after.skills[5].progress = 1;
        assert!(!melee_progress(&before, &after));
    }
}
