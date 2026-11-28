//! W01c captures the original server envelope for the live damage delta.
use super::full_row_w01c::{ENCOUNTER, adjacent_spiders, walk_to_observing};
use super::*;
use oteryn_dev_client::{DevClientSession, EntityRef, SessionEvent};
use oteryn_protocol_oteryn::analyser::{
    AnalyserDamageSource, AnalyserFact, AttributedFact, CAPABILITY_ANALYSER_HIT_ATTRIBUTION_V1,
};
use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
use oteryn_protocol_oteryn::damage_element::DamageElement;
use oteryn_protocol_oteryn::logout::LogoutResult;
use oteryn_protocol_oteryn::world_spatial::ActorPosition;
use oteryn_protocol_oteryn::{actor_spell, decode_wire_envelope};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::num::NonZeroU32;

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn capture(root: &Path, name: &str, bytes: &[u8]) -> TestResult {
    let result =
        std::fs::File::create_new(root.join(name)).and_then(|mut file| file.write_all(bytes));
    result.map_err(|error| format!("W01c client capture: {name}: {error}"))?;
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IncomingDamage {
    Melee { attacker: EntityRef, amount: u32 },
    Poison { amount: u32 },
}

impl IncomingDamage {
    fn amount(self) -> u32 {
        match self {
            Self::Melee { amount, .. } | Self::Poison { amount } => amount,
        }
    }
}

fn incoming_damage(
    fact: &AttributedFact,
    spiders: &[EntityRef],
) -> TestResult<Option<IncomingDamage>> {
    let AnalyserFact::DamageInput {
        value,
        element,
        source,
    } = &fact.fact
    else {
        return Ok(None);
    };
    let amount = value.get();
    match (element, source, fact.attacker) {
        (DamageElement::Physical, AnalyserDamageSource::Creature(_), Some(attacker))
            if amount <= 20 && spiders.contains(&attacker) =>
        {
            Ok(Some(IncomingDamage::Melee { attacker, amount }))
        }
        // The native poison tick projects a creature source without a live attacker.
        // Global Poison Spider poison deals at most two damage per tick.
        (DamageElement::Earth, AnalyserDamageSource::Creature(None), None) if amount <= 2 => {
            Ok(Some(IncomingDamage::Poison { amount }))
        }
        _ => Err(format!("W01c unexpected incoming damage: {fact:?}").into()),
    }
}

fn verify_relog<T: Eq, P: Eq, V: Eq>(
    original: T,
    admitted: T,
    position: P,
    observed_position: P,
    saved: V,
    observed: Option<V>,
) -> TestResult {
    if admitted == original || observed_position != position || observed != Some(saved) {
        return Err("W01c relog did not restore the exact saved position and vitals".into());
    }
    Ok(())
}

fn spider_race() -> TestResult<NonZeroU32> {
    use oteryn_gameplay_content::content::{ProjectEvidenceLimits, canonical_bestiary_rows};
    let races = canonical_bestiary_rows(ProjectEvidenceLimits {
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
    })?;
    let index = races
        .binary_search_by(|(race, _)| race.key().cmp("oteryn:creature.poison_spider"))
        .map_err(|_| "W01c Poison Spider absent from canonical Bestiary")?;
    NonZeroU32::new(u32::try_from(index + 1)?).ok_or("W01c Poison Spider has no wire race".into())
}

fn check_fixed_encounter(position: TilePos, protected: Option<bool>) -> TestResult {
    if position != ENCOUNTER || protected != Some(false) {
        return Err(format!("W01c expected the authored unprotected encounter: {position:?}, protection={protected:?}").into());
    }
    Ok(())
}

fn check_walk_vitals(events: &[SessionEvent], baseline: actor_spell::ActorVitals) -> TestResult {
    for event in events {
        match event {
            SessionEvent::ActorVitals(delta) if delta.value != baseline => {
                return Err(format!(
                    "W01c unverified walk vitals at sequence {}: {:?} -> {:?}",
                    delta.server_sequence, baseline, delta.value
                )
                .into());
            }
            SessionEvent::AnalyserAttributedFacts(delta) => {
                if let Some(fact) = delta
                    .value
                    .iter()
                    .find(|fact| matches!(fact.fact, AnalyserFact::DamageInput { .. }))
                {
                    return Err(format!(
                        "W01c unverified walk damage at sequence {}: {fact:?}",
                        delta.server_sequence
                    )
                    .into());
                }
            }
            SessionEvent::GatedSnapshotReplaced(_) => {
                return Err("W01c snapshot replaced during walk".into());
            }
            _ => {}
        }
    }
    Ok(())
}

async fn walk_with_vitals(
    client: &mut DevClientSession,
    world: &BundleWorld,
    goal: TilePos,
    baseline: actor_spell::ActorVitals,
) -> TestResult {
    walk_to_observing(client, world, goal, |client, events| {
        check_walk_vitals(events, baseline)?;
        if client.actor_vitals() != Some(&baseline) {
            return Err("W01c walk changed vitals without a verified frame".into());
        }
        Ok(())
    })
    .await
}

struct RetreatDamage {
    actor: ActorPosition,
    spiders: Vec<(EntityRef, ActorPosition)>,
    vitals: actor_spell::ActorVitals,
    hit: Option<(u64, u32)>,
    loss: Option<(u64, u32, u32)>,
}

impl RetreatDamage {
    fn observe(
        &mut self,
        events: &[SessionEvent],
        known: &[EntityRef],
        race: NonZeroU32,
    ) -> TestResult {
        for event in events {
            match event {
                SessionEvent::WorldSpatialEntities(delta) => {
                    self.actor = delta.value.actor_position;
                    for id in &delta.value.leave {
                        update_spider_position(&mut self.spiders, *id, None);
                    }
                    for entity in delta.value.enter.iter().chain(&delta.value.update) {
                        if known.contains(&entity.entity) {
                            update_spider_position(
                                &mut self.spiders,
                                entity.entity,
                                Some(entity.position),
                            );
                        }
                    }
                }
                SessionEvent::WorldSpatial(delta) => self.actor = delta.value.actor_position,
                SessionEvent::GatedSnapshotReplaced(_) => {
                    return Err("W01c snapshot replaced during retreat".into());
                }
                SessionEvent::ActorVitals(delta) => {
                    check_hit_vitals(self.vitals, delta.value)?;
                    let health = delta.value.health;
                    if health > self.vitals.health || health == 0 {
                        return Err(format!("W01c retreat changed HP without verifiable damage at sequence {}: {} -> {health}", delta.server_sequence, self.vitals.health).into());
                    }
                    if health < self.vitals.health
                        && self
                            .loss
                            .replace((delta.server_sequence, self.vitals.health, health))
                            .is_some()
                    {
                        return Err(format!(
                            "W01c retreat has multiple unpaired HP losses at sequence {}",
                            delta.server_sequence
                        )
                        .into());
                    }
                    self.vitals = delta.value;
                }
                SessionEvent::AnalyserAttributedFacts(delta) => {
                    for fact in &delta.value {
                        let Some(IncomingDamage::Melee { attacker, amount }) =
                            checked_damage(fact, known, Some(race))?
                        else {
                            continue;
                        };
                        let position = self
                            .spiders
                            .iter()
                            .find(|(id, _)| *id == attacker)
                            .map(|(_, position)| *position);
                        if !melee_adjacent(self.actor, position)
                            || self.hit.replace((delta.server_sequence, amount)).is_some()
                        {
                            return Err(format!("W01c retreat hit is out of range or ambiguous at sequence {}: {fact:?}", delta.server_sequence).into());
                        }
                    }
                }
                _ => {}
            }
            if let (Some((hit_sequence, amount)), Some((vitals_sequence, before, after))) =
                (self.hit, self.loss)
            {
                if !damage_matches(vitals_sequence, hit_sequence, before, after, amount) {
                    return Err(format!("W01c unpaired retreat damage at sequences {hit_sequence}/{vitals_sequence}: amount={amount}, health={before}->{after}").into());
                }
                self.hit = None;
                self.loss = None;
            }
        }
        Ok(())
    }

    fn finish(&self, observed: Option<&actor_spell::ActorVitals>) -> TestResult {
        if self.hit.is_some() || self.loss.is_some() || observed != Some(&self.vitals) {
            return Err(format!("W01c retreat vitals were not fully reconciled: hit={:?} loss={:?} expected={:?} actual={observed:?}", self.hit, self.loss, self.vitals).into());
        }
        Ok(())
    }
}

async fn walk_retreat(
    client: &mut DevClientSession,
    world: &BundleWorld,
    known: &[EntityRef],
    race: NonZeroU32,
    initial: actor_spell::ActorVitals,
) -> TestResult<actor_spell::ActorVitals> {
    let mut retreat = RetreatDamage {
        actor: client.world_spatial().actor_position,
        spiders: client
            .world_entities()
            .ok_or("W01c retreat entities absent")?
            .iter()
            .filter(|entity| known.contains(&entity.entity))
            .map(|entity| (entity.entity, entity.position))
            .collect(),
        vitals: initial,
        hit: None,
        loss: None,
    };
    walk_to_observing(client, world, TOWN, |_, events| {
        retreat.observe(events, known, race)
    })
    .await?;
    retreat.finish(client.actor_vitals())?;
    Ok(retreat.vitals)
}

type ReleaseSnapshot = (i16, bool, String, i64);

async fn release_snapshot(
    connection: &mut sqlx::PgConnection,
    session: &[u8; 16],
) -> TestResult<ReleaseSnapshot> {
    Ok(sqlx::query_as("SELECT session_state, current_transport_ref IS NOT NULL, control_loss_epoch::text, original_grace_deadline
        FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid")
        .bind(session.as_slice())
        .fetch_one(connection)
        .await?)
}

fn assert_terminal_logout(before: &ReleaseSnapshot, after: &ReleaseSnapshot) -> TestResult {
    if (before.0, before.1) != (1, true)
        || (after.0, after.1) != (3, false)
        || before.2 != after.2
        || before.3 != after.3
    {
        return Err(format!("W01c logout did not commit terminal release on the original transport: {before:?} -> {after:?}").into());
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let capture_root = std::env::var_os("E2E_ALL_CAPTURE_DIR")
        .ok_or("W01c client capture: E2E_ALL_CAPTURE_DIR missing")?;
    let capture_root = Path::new(&capture_root);
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let race = spider_race()?;
    let protected = world
        .base()
        .tile(ENCOUNTER.x, ENCOUNTER.y, ENCOUNTER.floor)
        .map(|tile| tile.protection_zone());
    check_fixed_encounter(ENCOUNTER, protected)?;
    if !is_logout_rest_tile(world, TOWN) {
        return Err("W01c town tile does not permit protection-zone logout".into());
    }
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let mut client = connect_world(clients, 0x0d).await?;
    if !metadata.spawns.sources.iter().any(|source| {
        source.floor == ENCOUNTER.floor
            && source.points.iter().any(|point| {
                point
                    .x
                    .abs_diff(ENCOUNTER.x)
                    .max(point.y.abs_diff(ENCOUNTER.y))
                    == 1
                    && metadata
                        .spawns
                        .creatures
                        .get(point.creature as usize)
                        .is_some_and(|creature| creature.key == "oteryn:creature.poison_spider")
            })
    }) {
        return Err("W01c fixed encounter has no authored adjacent spider spawn".into());
    }
    let initial = client
        .actor_vitals()
        .copied()
        .ok_or("W01c admission vitals missing")?;
    walk_with_vitals(&mut client, world, ENCOUNTER, initial).await?;
    check_fixed_encounter(tile(client.world_spatial().actor_position)?, protected)?;
    let spiders = adjacent_spiders(&client)?;
    let damage = observe_damage_at(&mut client, &spiders, Some(race)).await?;
    let before = damage.before;
    let session_id = client.join_snapshot().game_session_id;

    // Release the character through the normal logout path. Dropping the
    // session at the encounter leaves the fixture held by combat loss/grace.
    let retreat_vitals = walk_retreat(&mut client, world, &spiders, race, damage.damaged).await?;
    let first_session = client.join_snapshot().game_session_id;
    let position = client.world_spatial().actor_position;
    let active = release_snapshot(&mut database, first_session.as_bytes()).await?;
    let saved = *client
        .actor_vitals()
        .ok_or("W01c pre-logout vitals absent")?;
    let logout = client.session_mut().logout().await?;
    if logout.result != Some(LogoutResult::Accepted) {
        return Err(format!("W01c client capture: town logout refused: {logout:?}").into());
    }

    if saved != retreat_vitals
        || saved.health == 0
        || saved.health >= before.health
        || !logout_preserved_vitals(saved, client.actor_vitals().copied())
        || client.world_spatial().actor_position != position
    {
        return Err("W01c logout did not preserve a damaged actor at town".into());
    }
    let terminal = release_snapshot(&mut database, first_session.as_bytes()).await?;
    assert_terminal_logout(&active, &terminal)?;
    evidence(&format!(
        "W01C_TERMINAL_LOGOUT before={active:?} after={terminal:?}"
    ));
    drop(client);
    let mut client = connect_world(clients, 0x0e).await?;
    verify_relog(
        first_session,
        client.join_snapshot().game_session_id,
        position,
        client.world_spatial().actor_position,
        saved,
        client.actor_vitals().copied(),
    )?;
    evidence(&format!(
        "W01C_CLIENT_RELOG position={position:?} vitals={saved:?}"
    ));
    let logout = client.session_mut().logout().await?;
    if logout.result != Some(LogoutResult::Accepted) {
        return Err(format!("W01c client cleanup logout refused: {logout:?}").into());
    }

    write_capture(capture_root, session_id.as_bytes(), damage)
}

pub(super) struct DamageCapture {
    frame: Vec<u8>,
    pub(super) before: actor_spell::ActorVitals,
    pub(super) damaged: actor_spell::ActorVitals,
    revision: u64,
    previous_sequence: u64,
}

fn damage_matches(
    vitals_sequence: u64,
    hit_sequence: u64,
    before: u32,
    after: u32,
    amount: u32,
) -> bool {
    // Vitals refresh and analyser delivery are scheduled independently on the same wire.
    vitals_sequence.abs_diff(hit_sequence) == 1 && before.checked_sub(amount) == Some(after)
}

fn logout_preserved_vitals(
    saved: actor_spell::ActorVitals,
    observed: Option<actor_spell::ActorVitals>,
) -> bool {
    observed == Some(saved)
}

fn reject_uncaptured_damage(
    events: &[SessionEvent],
    mut health: u32,
    captured_sequence: Option<u64>,
    during_cancel: bool,
) -> TestResult<u32> {
    for event in events {
        match event {
            SessionEvent::ActorVitals(delta) => {
                if delta.value.health < health && captured_sequence != Some(delta.server_sequence) {
                    return Err(format!(
                        "W01c uncaptured damage at sequence {}: HP {health} -> {}",
                        delta.server_sequence, delta.value.health
                    )
                    .into());
                }
                health = delta.value.health;
            }
            SessionEvent::AnalyserAttributedFacts(delta) if during_cancel => {
                if delta
                    .value
                    .iter()
                    .any(|fact| matches!(fact.fact, AnalyserFact::DamageInput { .. }))
                {
                    return Err(format!(
                        "W01c damage attribution during attack cancel at sequence {}",
                        delta.server_sequence
                    )
                    .into());
                }
            }
            SessionEvent::GatedSnapshotReplaced(_) => {
                return Err("W01c encounter snapshot replaced during damage observation".into());
            }
            _ => {}
        }
    }
    Ok(health)
}

fn update_spider_position(
    positions: &mut Vec<(EntityRef, ActorPosition)>,
    id: EntityRef,
    position: Option<ActorPosition>,
) {
    positions.retain(|(tracked, _)| *tracked != id);
    if let Some(position) = position {
        positions.push((id, position));
    }
}

fn melee_adjacent(actor: ActorPosition, attacker: Option<ActorPosition>) -> bool {
    attacker.is_some_and(|attacker| {
        actor.floor == attacker.floor
            && actor
                .x
                .abs_diff(attacker.x)
                .max(actor.y.abs_diff(attacker.y))
                == 1
    })
}

pub(super) async fn observe_damage(
    client: &mut DevClientSession,
    spiders: &[EntityRef],
) -> TestResult<DamageCapture> {
    observe_damage_at(client, spiders, None).await
}

fn checked_damage(
    fact: &AttributedFact,
    spiders: &[EntityRef],
    race: Option<NonZeroU32>,
) -> TestResult<Option<IncomingDamage>> {
    if let Some(expected) = race
        && let AnalyserFact::DamageInput {
            element, source, ..
        } = &fact.fact
        && (*element != DamageElement::Physical
            || *source != AnalyserDamageSource::Creature(Some(expected)))
    {
        return Err(format!(
            "W01c damage lacks expected physical Poison Spider race {expected}: {fact:?}"
        )
        .into());
    }
    incoming_damage(fact, spiders)
}

fn check_hit_vitals(
    before: actor_spell::ActorVitals,
    after: actor_spell::ActorVitals,
) -> TestResult {
    if (actor_spell::ActorVitals {
        health: after.health,
        ..before
    }) != after
    {
        return Err(format!("W01c hit changed non-HP vitals: {before:?} -> {after:?}").into());
    }
    Ok(())
}

async fn observe_damage_at(
    client: &mut DevClientSession,
    spiders: &[EntityRef],
    race: Option<NonZeroU32>,
) -> TestResult<DamageCapture> {
    if !client
        .selected_capabilities()
        .contains(&CAPABILITY_ANALYSER_HIT_ATTRIBUTION_V1)
    {
        return Err("W01c missing hit attribution capability".into());
    }
    let encounter = client.world_spatial().actor_position;
    let initial_health = client
        .actor_vitals()
        .ok_or("W01c encounter vitals absent")?
        .health;
    let cancel = client.session_mut().attack_target(None).await?;
    if cancel.disposition != AttackIntentDisposition::Ok {
        return Err(format!("W01c client capture: attack-cancel refused: {cancel:?}").into());
    }
    let mut health = reject_uncaptured_damage(&client.take_events(), initial_health, None, true)?;
    if client.actor_vitals().map(|vitals| vitals.health) != Some(health) {
        return Err("W01c attack cancel changed HP without a captured delta".into());
    }
    let mut actor = client.world_spatial().actor_position;
    if race.is_some() && (actor != encounter || tile(actor)? != ENCOUNTER) {
        return Err("W01c actor displaced from the fixed encounter during cancel".into());
    }
    let mut positions = client
        .world_entities()
        .ok_or("W01c encounter entities absent")?
        .iter()
        .filter(|entity| spiders.contains(&entity.entity))
        .map(|entity| (entity.entity, entity.position))
        .collect::<Vec<_>>();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(45);
    let mut captured = None;
    let mut hit = None;
    loop {
        if captured.is_none() {
            client
                .session_mut()
                .capture_vitals_damage(
                    Duration::from_millis(50),
                    |frame, before, after, revision, sequence| {
                        captured = Some(DamageCapture {
                            frame: frame.to_vec(),
                            before: *before,
                            damaged: *after,
                            revision,
                            previous_sequence: sequence,
                        });
                    },
                )
                .await?;
        } else {
            client.service_liveness(Duration::from_millis(50)).await?;
        }
        let events = client.take_events();
        let captured_sequence = captured
            .as_ref()
            .map(|capture| {
                decode_wire_envelope(&capture.frame).map(|envelope| envelope.server_sequence())
            })
            .transpose()?;
        // Keep the original command barrier strict, then account for every HP decrease
        // while following the position updates in their wire order.
        health = reject_uncaptured_damage(&events, health, captured_sequence, false)?;
        for event in events {
            match event {
                SessionEvent::WorldSpatialEntities(delta) => {
                    actor = delta.value.actor_position;
                    if race.is_some() && actor != encounter {
                        return Err(format!(
                            "W01c actor displaced from fixed encounter at sequence {}",
                            delta.server_sequence
                        )
                        .into());
                    }
                    for id in delta.value.leave {
                        update_spider_position(&mut positions, id, None);
                    }
                    for entity in delta.value.enter.into_iter().chain(delta.value.update) {
                        if spiders.contains(&entity.entity) {
                            update_spider_position(
                                &mut positions,
                                entity.entity,
                                Some(entity.position),
                            );
                        }
                    }
                }
                SessionEvent::WorldSpatial(delta)
                    if race.is_some() && delta.value.actor_position != encounter =>
                {
                    return Err(format!(
                        "W01c actor displaced from fixed encounter at sequence {}",
                        delta.server_sequence
                    )
                    .into());
                }
                SessionEvent::AnalyserAttributedFacts(delta) => {
                    for fact in delta.value {
                        if let Some(damage) = checked_damage(&fact, spiders, race)? {
                            if let IncomingDamage::Melee { attacker, .. } = damage
                                && !melee_adjacent(
                                    actor,
                                    positions
                                        .iter()
                                        .find(|(id, _)| *id == attacker)
                                        .map(|(_, position)| *position),
                                )
                            {
                                return Err(format!("W01c attacker {attacker:?} was outside melee range at sequence {}", delta.server_sequence).into());
                            }
                            if hit.replace((delta.server_sequence, damage)).is_some() {
                                return Err("W01c ambiguous damage attribution".into());
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if let (Some(capture), Some((hit_sequence, damage))) = (&captured, hit) {
            if race.is_some() {
                check_hit_vitals(capture.before, capture.damaged)?;
            }
            let amount = damage.amount();
            let vitals_sequence = decode_wire_envelope(&capture.frame)?.server_sequence();
            if !damage_matches(
                vitals_sequence,
                hit_sequence,
                capture.before.health,
                capture.damaged.health,
                amount,
            ) {
                return Err(format!("W01c unrelated damage: vitals sequence={vitals_sequence} hit sequence={hit_sequence} amount={amount} HP {} -> {}", capture.before.health, capture.damaged.health).into());
            }
            match damage {
                IncomingDamage::Melee { attacker, .. } => {
                    evidence(&format!(
                        "W01C_MELEE vitals_sequence={vitals_sequence} attribution_sequence={hit_sequence} attacker={attacker:?} amount={amount}"
                    ));
                    return captured.ok_or("W01c damage capture missing".into());
                }
                IncomingDamage::Poison { .. } => {
                    evidence(&format!(
                        "W01C_POISON vitals_sequence={vitals_sequence} attribution_sequence={hit_sequence} amount={amount}"
                    ));
                    // Consume this verified poison pair. The original deadline still
                    // applies and only the physical melee pair can return a capture.
                    captured = None;
                    hit = None;
                }
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("W01c client capture: no spider damage delta in 45s".into());
        }
    }
}

pub(super) fn write_capture(
    capture_root: &Path,
    session_id: &[u8; 16],
    damage: DamageCapture,
) -> TestResult<String> {
    let DamageCapture {
        frame,
        before,
        damaged,
        revision,
        previous_sequence,
    } = damage;
    let generation = decode_wire_envelope(&frame)?.connection_generation();
    let session = uuid_text(session_id);
    let frame = [session_id.as_slice(), frame.as_slice()].concat();
    capture(capture_root, "w01c-vitals.bin", &frame)?;
    let checkpoint = actor_spell::encode_actor_vitals(&before)
        .map_err(|error| format!("encode prior vitals: {error:?}"))?;
    let checkpoint = [session_id.as_slice(), checkpoint.as_slice()].concat();
    capture(capture_root, "w01c-before.bin", &checkpoint)?;
    let frame_sha = sha256_hex(&frame);
    let checkpoint_sha = sha256_hex(&checkpoint);
    let expected = format!(
        "session={session}\nframe_sha256={frame_sha}\ncheckpoint_sha256={checkpoint_sha}\ngeneration={generation}\nprevious_sequence={previous_sequence}\nrevision={revision}\nhealth_before={}\nhealth={}\nmax_health={}\nmana={}\nmax_mana={}\nsoul={}\n",
        before.health,
        damaged.health,
        damaged.max_health,
        damaged.mana,
        damaged.max_mana,
        damaged.soul
    );
    capture(capture_root, "w01c-expected.txt", expected.as_bytes())?;
    Ok(expected)
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    // Include both live town traversals and the bounded damage observation.
    match verdict::indexed_timeout(Duration::from_secs(540), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(expected)) => evidence(&format!(
            "e2e_all scenario=W01c.client status=CAPTURED evidence={:?}",
            expected.replace('\n', ";")
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=W01c.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=W01c.client status=FAIL evidence=timeout"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_vitals(health: u32, mana: u32) -> actor_spell::ActorVitals {
        actor_spell::ActorVitals {
            health,
            max_health: 150,
            mana,
            max_mana: 55,
            soul: 100,
            harmony: 0,
            serene: false,
        }
    }

    #[test]
    fn retreat_requires_observed_adjacent_melee_for_every_extra_hp_loss() -> TestResult {
        let actor = ActorPosition {
            x: 10,
            y: 10,
            floor: 7,
        };
        let id = EntityRef {
            identity: [1; 16],
            generation: 1,
        };
        let race = NonZeroU32::MIN;
        let mut retreat = RetreatDamage {
            actor,
            spiders: vec![(id, ActorPosition { x: 11, ..actor })],
            vitals: test_vitals(144, 55),
            hit: None,
            loss: None,
        };
        let vitals = |sequence, hp| {
            SessionEvent::ActorVitals(oteryn_dev_client::AppliedDelta {
                server_sequence: sequence,
                base_revision: sequence,
                new_revision: sequence + 1,
                value: test_vitals(hp, 55),
            })
        };
        let fact = |sequence, element, source, attacker| {
            SessionEvent::AnalyserAttributedFacts(oteryn_dev_client::AppliedDelta {
                server_sequence: sequence,
                base_revision: sequence,
                new_revision: sequence + 1,
                value: vec![AttributedFact {
                    attacker,
                    fact: AnalyserFact::DamageInput {
                        value: NonZeroU32::MIN,
                        element,
                        source,
                    },
                }],
            })
        };
        retreat.observe(&[vitals(10, 143)], &[id], race)?;
        assert!(retreat.finish(Some(&test_vitals(143, 55))).is_err());
        retreat.observe(
            &[fact(
                11,
                DamageElement::Physical,
                AnalyserDamageSource::Creature(Some(race)),
                Some(id),
            )],
            &[id],
            race,
        )?;
        retreat.finish(Some(&test_vitals(143, 55)))?;
        assert!(retreat.observe(&[vitals(12, 144)], &[id], race).is_err());
        assert!(
            retreat
                .observe(
                    &[fact(
                        13,
                        DamageElement::Earth,
                        AnalyserDamageSource::Creature(None),
                        None
                    )],
                    &[id],
                    race
                )
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn client_rejects_protected_missing_or_displaced_encounter() {
        assert!(check_fixed_encounter(ENCOUNTER, Some(false)).is_ok());
        assert!(check_fixed_encounter(ENCOUNTER, Some(true)).is_err());
        assert!(check_fixed_encounter(ENCOUNTER, None).is_err());
        assert!(check_fixed_encounter(TOWN, Some(false)).is_err());
    }

    #[test]
    fn client_rejects_wrong_race_and_anonymous_earth_damage() -> TestResult {
        let race = spider_race()?;
        let id = EntityRef {
            identity: [1; 16],
            generation: 1,
        };
        let fact = |element, source, attacker| AttributedFact {
            fact: AnalyserFact::DamageInput {
                value: NonZeroU32::MIN,
                element,
                source,
            },
            attacker,
        };
        assert!(
            checked_damage(
                &fact(
                    DamageElement::Physical,
                    AnalyserDamageSource::Creature(Some(race)),
                    Some(id)
                ),
                &[id],
                Some(race)
            )?
            .is_some()
        );
        for reported in [None, NonZeroU32::new(race.get() + 1)] {
            assert!(
                checked_damage(
                    &fact(
                        DamageElement::Physical,
                        AnalyserDamageSource::Creature(reported),
                        Some(id)
                    ),
                    &[id],
                    Some(race)
                )
                .is_err()
            );
        }
        assert!(
            checked_damage(
                &fact(
                    DamageElement::Earth,
                    AnalyserDamageSource::Creature(None),
                    None
                ),
                &[id],
                Some(race)
            )
            .is_err()
        );
        Ok(())
    }

    #[test]
    fn walk_and_hit_reject_collateral_vitals_and_replaced_damage() {
        let before = test_vitals(150, 55);
        let hit = test_vitals(144, 55);
        assert!(check_hit_vitals(before, hit).is_ok());
        for changed in [
            test_vitals(144, 54),
            actor_spell::ActorVitals {
                max_health: 151,
                ..hit
            },
            actor_spell::ActorVitals { soul: 99, ..hit },
        ] {
            assert!(check_hit_vitals(before, changed).is_err());
        }
        let vitals = |sequence, value| {
            SessionEvent::ActorVitals(oteryn_dev_client::AppliedDelta {
                server_sequence: sequence,
                base_revision: sequence,
                new_revision: sequence + 1,
                value,
            })
        };
        assert!(check_walk_vitals(&[vitals(10, hit)], before).is_err());
        assert!(check_walk_vitals(&[vitals(11, before), vitals(12, hit)], hit).is_err());
    }

    #[test]
    fn relog_requires_terminal_commit_before_disconnect_and_unchanged_grace_identity() {
        let active = (1, true, String::from("1"), 0);
        assert!(assert_terminal_logout(&active, &(3, false, String::from("1"), 0)).is_ok());
        assert!(assert_terminal_logout(&active, &active).is_err());
        assert!(assert_terminal_logout(&active, &(3, false, String::from("2"), 60)).is_err());
        assert!(assert_terminal_logout(&active, &(3, false, String::from("1"), 60)).is_err());
    }

    #[test]
    fn logout_rejects_hp_and_mana_mutations_even_when_the_new_baseline_would_relog() {
        let saved = test_vitals(117, 55);
        for changed in [test_vitals(116, 55), test_vitals(117, 54)] {
            assert!(verify_relog(1, 2, 3, 3, changed, Some(changed)).is_ok());
            assert!(!logout_preserved_vitals(saved, Some(changed)));
        }
        assert!(logout_preserved_vitals(saved, Some(saved)));
    }

    #[test]
    fn cancel_damage_and_additional_uncaptured_hp_loss_fail_closed() -> TestResult {
        let damage = SessionEvent::AnalyserAttributedFacts(oteryn_dev_client::AppliedDelta {
            server_sequence: 10,
            base_revision: 1,
            new_revision: 2,
            value: vec![AttributedFact {
                attacker: None,
                fact: AnalyserFact::DamageInput {
                    value: std::num::NonZeroU32::new(6).ok_or("zero test damage")?,
                    element: DamageElement::Physical,
                    source: AnalyserDamageSource::Creature(None),
                },
            }],
        });
        let vitals = |sequence, health| {
            SessionEvent::ActorVitals(oteryn_dev_client::AppliedDelta {
                server_sequence: sequence,
                base_revision: 1,
                new_revision: 2,
                value: test_vitals(health, 55),
            })
        };
        assert!(reject_uncaptured_damage(&[damage], 150, None, true).is_err());
        assert!(
            reject_uncaptured_damage(&[vitals(10, 144), vitals(11, 150)], 150, None, true).is_err()
        );
        assert_eq!(
            reject_uncaptured_damage(&[vitals(10, 144)], 150, Some(10), false)?,
            144
        );
        assert!(
            reject_uncaptured_damage(&[vitals(10, 144), vitals(11, 143)], 150, Some(10), false)
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn moving_a_known_spider_out_of_range_invalidates_its_next_hit() {
        let id = EntityRef {
            identity: [1; 16],
            generation: 1,
        };
        let actor = ActorPosition {
            x: 10,
            y: 10,
            floor: 7,
        };
        let adjacent = ActorPosition { x: 11, ..actor };
        let mut positions = vec![(id, adjacent)];
        assert!(melee_adjacent(actor, Some(positions[0].1)));
        update_spider_position(&mut positions, id, Some(ActorPosition { x: 12, ..actor }));
        assert!(!melee_adjacent(actor, Some(positions[0].1)));
        update_spider_position(
            &mut positions,
            id,
            Some(ActorPosition {
                floor: 8,
                ..adjacent
            }),
        );
        assert!(!melee_adjacent(actor, Some(positions[0].1)));
        update_spider_position(&mut positions, id, None);
        assert!(!melee_adjacent(
            actor,
            positions.first().map(|(_, position)| *position)
        ));
    }

    #[test]
    fn only_adjacent_spider_physical_melee_in_global_range_qualifies() -> TestResult {
        let spider = EntityRef {
            identity: [1; 16],
            generation: 1,
        };
        let other = EntityRef {
            identity: [2; 16],
            generation: 1,
        };
        for (attacker, element, amount, accepted) in [
            (Some(spider), DamageElement::Physical, 20, true),
            (Some(other), DamageElement::Physical, 14, false),
            (None, DamageElement::Physical, 14, false),
            (Some(spider), DamageElement::Earth, 2, false),
            (Some(spider), DamageElement::Physical, 21, false),
        ] {
            let fact = AttributedFact {
                fact: AnalyserFact::DamageInput {
                    value: std::num::NonZeroU32::new(amount).ok_or("test amount is zero")?,
                    element,
                    source: AnalyserDamageSource::Creature(None),
                },
                attacker,
            };
            assert_eq!(
                incoming_damage(&fact, &[spider]).ok().flatten(),
                accepted.then_some(IncomingDamage::Melee {
                    attacker: spider,
                    amount
                })
            );
        }
        Ok(())
    }

    #[test]
    fn unattributed_earth_tick_can_only_be_classified_as_poison() -> TestResult {
        let mut fact = AttributedFact {
            fact: AnalyserFact::DamageInput {
                value: std::num::NonZeroU32::new(2).ok_or("test amount is zero")?,
                element: DamageElement::Earth,
                source: AnalyserDamageSource::Creature(None),
            },
            attacker: None,
        };
        assert_eq!(
            incoming_damage(&fact, &[])?,
            Some(IncomingDamage::Poison { amount: 2 })
        );
        let AnalyserFact::DamageInput { value, .. } = &mut fact.fact else {
            return Err("missing test damage input".into());
        };
        *value = std::num::NonZeroU32::new(3).ok_or("test amount is zero")?;
        assert!(incoming_damage(&fact, &[]).is_err());
        Ok(())
    }

    #[test]
    fn matching_amount_from_another_sequence_is_rejected() {
        assert!(damage_matches(10, 11, 150, 136, 14));
        assert!(!damage_matches(10, 12, 150, 136, 14));
        assert!(damage_matches(10, 9, 150, 136, 14));
        assert!(!damage_matches(10, 8, 150, 136, 14));
        assert!(!damage_matches(10, 11, 150, 136, 13));
    }

    #[test]
    fn relog_rejects_old_session_wrong_tile_and_restored_health() {
        assert!(verify_relog(1, 2, 3, 3, 138, Some(138)).is_ok());
        assert!(verify_relog(1, 1, 3, 3, 138, Some(138)).is_err());
        assert!(verify_relog(1, 2, 3, 4, 138, Some(138)).is_err());
        assert!(verify_relog(1, 2, 3, 3, 138, Some(150)).is_err());
    }
}
