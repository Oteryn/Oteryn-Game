//! Qualify poison and its cure using a live journey and the original inbound Server frames.
use super::full_row_c08::{
    cast_c08_cure, damage_after, poison_observation,
    poison_status, poison_tick_fact, report_condition_receipt, require_isolated_poison_site,
    wait_for_c08_logout, walk_c08, walk_to_c08_isolated_site,
};
use super::*;
use oteryn_dev_client::native_session::test_support::{capture_inbound, capture_outbound};
use oteryn_dev_client::{DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::GameSessionId;
use oteryn_protocol_oteryn::actor_spell::ActorVitals;
use oteryn_protocol_oteryn::actor_spell_catalog as catalogue;
use oteryn_protocol_oteryn::{
    analyser::{AnalyserDamageSource, AnalyserFact, AttributedFact},
    damage_element::DamageElement,
};

const CURE_MANA: u32 = 30;
const POISON_INTERVAL_US: u64 = 4_000_000;

struct Replay {
    account: character_prep::DedicatedCharacter,
    session: GameSessionId,
    checkpoints: [(u64, ActorVitals); 5],
    observed: String,
    cast_after_sequence: u64,
    cast_result_sequence: u64,
    cast_wire: Vec<u8>,
}

/// The next health decrease must match the attributed hit or condition tick.
async fn next_damage(
    client: &mut DevClientSession,
    pending: &mut std::collections::VecDeque<SessionEvent>,
    above: u32,
    seconds: u64,
    spider: oteryn_dev_client::EntityRef,
    periodic: bool,
) -> TestResult<(u64, ActorVitals, Vec<u32>)> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(seconds);
    let mut observed: Option<(u64, ActorVitals)> = None;
    let mut attributed_damage = 0u32;
    let mut poison_amounts = Vec::new();
    loop {
        if client
            .world_entities()
            .and_then(|entities| entities.get(&spider))
            .is_none()
        {
            return Err("C08 placed spider generation left the damage observation".into());
        }
        pending.extend(client.take_events());
        while let Some(event) = pending.pop_front() {
            match event {
                SessionEvent::ActorVitals(delta)
                    if observed.is_some() || delta.value.health < above =>
                {
                    if observed.is_some_and(|(_, vitals)| vitals.health < delta.value.health) {
                        return Err("C08 health recovered during the damage observation".into());
                    }
                    observed = Some((delta.server_sequence, delta.value));
                }
                SessionEvent::AnalyserAttributedFacts(delta) => {
                    for fact in &delta.value {
                        if let AnalyserFact::DamageInput { value, .. } = fact.fact {
                            if damage_kind(fact, spider, periodic)? {
                                poison_amounts.push(value.get());
                            }
                            attributed_damage = attributed_damage
                                .checked_add(value.get())
                                .ok_or("C08 damage attribution overflow")?;
                        }
                    }
                }
                _ => {}
            }
            // The analyser and vitals can arrive in either order. Preserve the
            // later frames for the next checkpoint when the amounts first agree.
            if let Some((sequence, vitals)) = observed
                && (if periodic {
                    poison_amounts.len() >= 2
                } else {
                    attributed_damage > 0
                })
                && above - vitals.health == attributed_damage
            {
                return Ok((sequence, vitals, poison_amounts));
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "C08 damage did not reconcile within the observation: starting_health={above} vitals={observed:?} attributed_damage={attributed_damage} poison={poison_amounts:?}"
            ).into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

fn damage_kind(
    fact: &AttributedFact,
    spider: oteryn_dev_client::EntityRef,
    periodic: bool,
) -> TestResult<bool> {
    let AnalyserFact::DamageInput {
        value,
        element,
        source,
    } = fact.fact
    else {
        return Err("C08 expected a damage fact".into());
    };
    if fact.attacker == Some(spider)
        && element == DamageElement::Physical
        && matches!(source, AnalyserDamageSource::Creature(_))
        && value.get() <= 20
    {
        return Ok(false);
    }
    if periodic && poison_tick_fact(fact) && (1..=2).contains(&value.get()) {
        return Ok(true);
    }
    Err(format!("C08 unexpected damage attribution or magnitude: {fact:?}").into())
}

fn verify_tick_receipts(
    client: &DevClientSession,
    spider: oteryn_dev_client::EntityRef,
    amounts: &[u32],
) -> TestResult {
    use super::full_row_c08::c08_timing_receipts;
    let session = client.join_snapshot().game_session_id;
    let session_field = format!("session={}", uuid_text(session.as_bytes()));
    let identity = spider
        .identity
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let source = format!("source=creature:{identity}");
    let applied_us = super::full_row_c08::spider_poison_application(client, spider, &source, 0)?;
    let mut ticks = Vec::new();
    for line in c08_timing_receipts(client, "qualification_poison_tick")? {
        if let Some(receipt) = read_tick_receipt(&line, &session_field, &source)? {
            evidence(&format!("C08_CLIENT_TICK_RECEIPT {line}"));
            ticks.push(receipt);
        }
    }
    verify_tick_series(applied_us, &ticks, amounts)?;
    use harness_support::{DamageKey, DamageValue, ServerDamageEvidence};
    let records: Vec<_> = ticks
        .into_iter()
        .map(|tick| ServerDamageEvidence {
            key: DamageKey::ConditionTick {
                session,
                due_us: tick.due_us,
            },
            value: DamageValue::Hit(u64::from(tick.amount)),
        })
        .collect();
    for (index, amount) in amounts.iter().enumerate() {
        harness_support::server_damage_oracle(
            DamageKey::ConditionTick {
                session,
                due_us: tick_deadline(applied_us, index)?,
            },
            DamageValue::Hit(u64::from(*amount)),
            &records,
        )?;
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TickReceipt {
    due_us: u64,
    processed_us: u64,
    amount: u32,
}

fn read_tick_receipt(line: &str, session: &str, source: &str) -> TestResult<Option<TickReceipt>> {
    use super::full_row_c08::timing_field;
    let tokens = line.split_ascii_whitespace();
    if !tokens
        .clone()
        .any(|token| token == "event=qualification_poison_tick")
        || !tokens.clone().any(|token| token == session)
    {
        return Ok(None);
    }
    if !tokens.clone().any(|token| token == source) {
        return Err(format!("C08 poison came from a different source: {line}").into());
    }
    Ok(Some(TickReceipt {
        due_us: timing_field(line, "due_us")?,
        processed_us: timing_field(line, "processed_us")?,
        amount: timing_field(line, "amount")?.try_into()?,
    }))
}

// Global Poisoned: first delayed tick at four seconds, then every four seconds.
fn tick_deadline(applied_us: u64, index: usize) -> TestResult<u64> {
    u64::try_from(index)?
        .checked_add(1)
        .and_then(|tick| tick.checked_mul(POISON_INTERVAL_US))
        .and_then(|offset| applied_us.checked_add(offset))
        .ok_or_else(|| "C08 poison deadline overflow".into())
}

fn verify_tick_series(applied_us: u64, ticks: &[TickReceipt], amounts: &[u32]) -> TestResult {
    if ticks.len() < 2 || ticks.len() != amounts.len() {
        return Err(
            format!("C08 incomplete poison ticks: owner={ticks:?} wire={amounts:?}").into(),
        );
    }
    for (index, (receipt, amount)) in ticks.iter().zip(amounts).enumerate() {
        let expected = tick_deadline(applied_us, index)?;
        if receipt.due_us != expected
            || receipt.processed_us != expected
            || receipt.amount != *amount
            || !(1..=2).contains(amount)
            || (index > 0 && receipt.amount > ticks[index - 1].amount)
        {
            return Err(format!("C08 poison tick did not match its application-relative deadline or wire damage: applied_us={applied_us} expected_us={expected} owner={receipt:?} wire={amount}").into());
        }
    }
    Ok(())
}

pub(super) fn precast_vitals(
    sampled: (u64, ActorVitals),
    result_sequence: u64,
    events: &[SessionEvent],
) -> TestResult<(u64, ActorVitals)> {
    let mut observed = sampled;
    let mut damage = 0_u32;
    for event in events {
        match event {
            SessionEvent::ActorVitals(delta) if delta.server_sequence < result_sequence => {
                observed = (delta.server_sequence, delta.value);
            }
            SessionEvent::AnalyserAttributedFacts(delta) => {
                for fact in &delta.value {
                    let AnalyserFact::DamageInput { value, .. } = fact.fact else {
                        continue;
                    };
                    if delta.server_sequence >= result_sequence
                        || !poison_tick_fact(fact)
                        || !(1..=2).contains(&value.get())
                    {
                        return Err(
                            format!("C08 unexpected damage in cast receipt: {fact:?}").into()
                        );
                    }
                    damage = damage
                        .checked_add(value.get())
                        .ok_or("C08 pre-cast damage overflow")?;
                }
            }
            _ => {}
        }
    }
    if sampled.1.health.checked_sub(damage) != Some(observed.1.health)
        || sampled.1.mana != observed.1.mana
    {
        return Err(format!("C08 damage before accepted cure did not reconcile: sampled={sampled:?} observed={observed:?} damage={damage}").into());
    }
    Ok(observed)
}

pub(super) fn verify_cure_vitals(
    before: ActorVitals,
    after: ActorVitals,
    advertised_mana: u32,
) -> TestResult {
    if advertised_mana != CURE_MANA
        || after.mana.checked_add(CURE_MANA) != Some(before.mana)
        || before.health != after.health
    {
        return Err(format!("C08 cure vitals or Global cost disagreed: before={before:?} after={after:?} advertised={advertised_mana}").into());
    }
    Ok(())
}

fn verify_cure_window(
    remaining: Option<i64>,
    sampled: u64,
    cleared: u64,
    post: Option<i64>,
) -> TestResult {
    if post.is_some()
        || !remaining
            .and_then(|remaining| u64::try_from(remaining).ok())
            .zip(cleared.checked_sub(sampled))
            .is_some_and(|(remaining, elapsed)| remaining > elapsed)
    {
        return Err(format!("C08 cure cannot exclude natural expiry: remaining={remaining:?} sampled={sampled} cleared={cleared} post={post:?}").into());
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<Replay> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let (account, mut client) =
        character_prep::connect_c08(clients, 0x30, "Poison Replay Caster").await?;
    c08_wait_first_capacity(&mut client).await?;
    let starting_position = client.world_spatial().actor_position;
    let original_items = c08_item_observation(&mut client, None)?;
    let durable_items = c08_durable_items(&account.clients(clients)).await?;
    if poison_status(&mut client).await? {
        return Err("C08 initial character already poisoned".into());
    }
    let encounter = walk_to_c08_isolated_site(&mut client, world, &metadata.spawns, "client-encounter").await?;
    if poison_status(&mut client).await? {
        return Err("C08 character was poisoned before the isolated encounter".into());
    }
    let before = *client.actor_vitals().ok_or("C08 encounter vitals absent")?;
    let before_sequence = client.last_server_sequence();
    client.take_events();
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let answer = request_spawn(session, "oteryn:creature.poison_spider".into())
        .await
        .map_err(|reason| format!("C08 isolated Poison Spider placement refused: {reason}"))?;
    let spider = parse_spawned_entity(&answer)?;
    evidence(&format!("FIXTURE_PLACEMENT row=C08.client spider={spider:?} encounter={encounter:?}"));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(actor) = client.world_entities().and_then(|view| view.get(&spider)) {
            if actor.kind != oteryn_dev_client::EntityKind::Creature
                || actor.position.floor != encounter.floor
                || actor.position.x.abs_diff(encounter.x).max(actor.position.y.abs_diff(encounter.y)) != 1
            {
                return Err(format!("C08 placed spider did not arrive adjacent: {actor:?}").into());
            }
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("C08 placed spider was absent from live visibility".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
    let mut approach = std::collections::VecDeque::new();
    let (direct_sequence, direct, _) =
        next_damage(&mut client, &mut approach, before.health, 30, spider, false).await?;
    let (delayed_sequence, delayed, poison_amounts) =
        next_damage(&mut client, &mut approach, direct.health, 15, spider, true).await?;
    verify_tick_receipts(&client, spider, &poison_amounts)?;
    if !poison_status(&mut client).await? {
        return Err("C08 Poison Spider damage did not leave an active poison condition".into());
    }

    let snapshot = client
        .session_mut()
        .gated_snapshot(catalogue::STATE_DOMAIN_ACTOR_SPELL_CATALOG)
        .ok_or("C08 spell catalogue absent")?;
    let entry = catalogue::decode_catalog(&snapshot.payload)
        .map_err(|error| format!("C08 catalogue decode: {error:?}"))?
        .into_iter()
        .find(|entry| entry.words == "exana pox" && entry.available)
        .ok_or("C08 exana pox not served as available")?;
    let site = walk_to_c08_isolated_site(&mut client, world, &metadata.spawns, "dispel").await?;
    let (active_sequence, remaining) = poison_observation(&mut client).await?;
    let active_ts = report_condition_receipt(&client, active_sequence)?;
    if !remaining.is_some_and(|remaining| remaining > 0) || entry.mana != CURE_MANA {
        return Err(
            "C08 cure precondition failed: finite poison and Global 30 mana required".into(),
        );
    }
    let pre_cast = *client.actor_vitals().ok_or("C08 pre-cast vitals absent")?;
    let pre_cast_sequence = client.last_server_sequence();
    client.take_events();
    let cast_after_sequence = client.last_server_sequence();
    let (cast, cast_wire) = capture_outbound(cast_c08_cure(
        &mut client,
        std::num::NonZeroU32::new(entry.cast_index).ok_or("C08 zero cast index")?,
    ))
    .await;
    let cast = cast?;
    let dispel = cast
        .actor_vitals_delta
        .ok_or("C08 cure vitals delta absent")?;
    let dispel_sequence = dispel.server_sequence;
    let dispelled = dispel.value;
    let cast_events = client.take_events();
    let (pre_cast_sequence, pre_cast) = precast_vitals(
        (pre_cast_sequence, pre_cast),
        cast.result_server_sequence,
        &cast_events,
    )?;
    if damage_after(cast_events, cast.result_server_sequence) {
        return Err("C08 took damage between the accepted cure and its vitals publication".into());
    }
    verify_cure_vitals(pre_cast, dispelled, entry.mana)?;
    let (clear_sequence, clear) = poison_observation(&mut client).await?;
    if clear_sequence <= dispel_sequence || dispel_sequence <= cast.result_server_sequence {
        return Err("C08 cure receipt sequence is out of order".into());
    }
    let clear_ts = report_condition_receipt(&client, clear_sequence)?;
    verify_cure_window(remaining, active_ts, clear_ts, clear)?;
    loop {
        require_isolated_poison_site(&mut client, site, "client-post-cure")?;
        if damage_after(client.take_events(), cast.result_server_sequence) {
            return Err("C08 residual poison tick after cast".into());
        }
        let (sequence, poison) = poison_observation(&mut client).await?;
        if poison.is_some() {
            return Err("C08 poison returned after the cure".into());
        }
        if report_condition_receipt(&client, sequence)?.saturating_sub(clear_ts) >= 8_000 {
            if damage_after(client.take_events(), cast.result_server_sequence) {
                return Err("C08 residual poison tick at cure observation end".into());
            }
            break;
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
    let session = client.join_snapshot().game_session_id;
    let safe = route(world, tile(client.world_spatial().actor_position)?, |at| {
        is_logout_rest_tile(world, at)
    })
    .ok_or("C08 replay cleanup has no reachable logout tile")?;
    walk_c08(&mut client, world, &safe).await?;

    wait_for_c08_logout(&mut client, Some(spider)).await?;
    let saved_position = client.world_spatial().actor_position;
    if saved_position == starting_position || poison_status(&mut client).await? {
        return Err("C08 pre-logout position or cured state did not discriminate".into());
    }
    harness_support::asserted_logout(&mut client).await?;
    drop(client);
    let dedicated = account.clients(clients);
    let saved_conditions = super::full_row_c08::c08_saved_conditions(&dedicated).await?;
    if super::full_row_c08::c08_saved_poison(&saved_conditions)?.is_some() {
        return Err("C08 committed logout retained the cured poison".into());
    }
    let mut fresh = connect_character(&dedicated, 0x31, 0).await?;
    super::full_row_c08::verify_saved_actor(&dedicated, &fresh, saved_position).await?;
    if super::full_row_c08::c08_saved_conditions(&dedicated).await? != saved_conditions {
        return Err("C08 fresh admission changed the committed condition snapshot".into());
    }
    c08_wait_first_capacity(&mut fresh).await?;
    if fresh.join_snapshot().game_session_id == session
        || fresh.world_spatial().actor_position != saved_position
        || poison_status(&mut fresh).await?
    {
        return Err("C08 relog did not preserve the cured state and exact retreat position".into());
    }
    if c08_item_observation(&mut fresh, None)? != original_items
        || c08_durable_items(&dedicated).await? != durable_items
    {
        return Err("C08 fresh admission changed durable inventory".into());
    }
    wait_for_c08_logout(&mut fresh, None).await?;
    harness_support::asserted_logout(&mut fresh).await?;
    Ok(Replay {
        account,
        session,
        cast_after_sequence,
        cast_result_sequence: cast.result_server_sequence,
        cast_wire,
        checkpoints: [
            (before_sequence, before),
            (direct_sequence, direct),
            (delayed_sequence, delayed),
            (pre_cast_sequence, pre_cast),
            (dispel_sequence, dispelled),
        ],
        observed: format!(
            "health={}>{}>{} mana={}>{}",
            before.health, direct.health, delayed.health, pre_cast.mana, dispelled.mana
        ),
    })
}

fn check_cured_health(health: &mut u32, next: u32, sequence: u64) -> TestResult {
    if next < *health {
        return Err(format!(
            "C08 lost HP after cure: server_sequence={sequence} health={health}->{next}"
        )
        .into());
    }
    *health = next;
    Ok(())
}

fn check_cured_damage(facts: &[AttributedFact], sequence: u64) -> TestResult {
    if let Some(hit) = facts
        .iter()
        .find(|fact| matches!(fact.fact, AnalyserFact::DamageInput { .. }))
    {
        return Err(
            format!("C08 damage after cure: server_sequence={sequence} fact={hit:?}").into(),
        );
    }
    Ok(())
}

async fn audit_cured_retreat(
    frames: &[u8],
    session: GameSessionId,
    cast_result_sequence: u64,
    mut health: u32,
) -> TestResult {
    use oteryn_dev_client::native_session::read_frame;
    use oteryn_protocol_oteryn::{
        MessageType, actor_spell as vitals, analyser as damage, decode_server_accepted,
        decode_state_delta, decode_wire_envelope,
    };
    let mut cursor = std::io::Cursor::new(frames);
    let mut current = None;
    let mut saw_cast_vitals = false;
    while cursor.position() < frames.len() as u64 {
        let body = read_frame(&mut cursor).await?;
        let frame = decode_wire_envelope(&body)?;
        if frame.message_type() == MessageType::ServerAccepted {
            current = Some(decode_server_accepted(frame.payload())?.game_session_id);
        }
        let sequence = frame.server_sequence();
        if current != Some(session)
            || sequence <= cast_result_sequence
            || frame.message_type() != MessageType::StateDelta
        {
            continue;
        }
        let delta = decode_state_delta(frame.payload())?;
        match delta.domain_id {
            vitals::STATE_DOMAIN_ACTOR_VITALS => {
                let observed = vitals::decode_actor_vitals(delta.payload).map_err(|error| {
                    format!("C08 cured retreat invalid vitals at {sequence}: {error:?}")
                })?;
                check_cured_health(&mut health, observed.health, sequence)?;
                saw_cast_vitals = true;
            }
            damage::STATE_DOMAIN_ACTOR_ANALYSER => {
                let facts =
                    damage::decode_attributed_analyser_facts(delta.payload).map_err(|error| {
                        format!("C08 cured retreat invalid damage at {sequence}: {error:?}")
                    })?;
                check_cured_damage(&facts, sequence)?;
            }
            _ => {}
        }
    }
    if !saw_cast_vitals {
        return Err("C08 cured retreat audit did not find the cast vitals frame".into());
    }
    Ok(())
}

async fn qualify(clients: &SeamClients<'_>) -> TestResult<String> {
    let directory =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("C08 capture directory absent")?;
    let (result, frames) = capture_inbound(journey(clients)).await;
    let path = Path::new(&directory).join("c08-inbound.bin");
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    std::io::Write::write_all(&mut file, &frames)?;
    drop(file);
    let replay = result?;
    audit_c08_frames(&frames).await?;
    audit_cured_retreat(
        &frames,
        replay.session,
        replay.cast_result_sequence,
        replay.checkpoints[3].1.health,
    )
    .await?;
    let dedicated = replay.account.clients(clients);
    let checkpoints = replay
        .checkpoints
        .iter()
        .map(|(sequence, vitals)| {
            Ok((
                *sequence,
                oteryn_protocol_oteryn::actor_spell::encode_actor_vitals(vitals)
                    .map_err(|error| format!("encode C08 vitals: {error:?}"))?,
            ))
        })
        .collect::<TestResult<Vec<_>>>()?;
    let metadata = (
        dedicated.characters[0],
        replay.session.as_bytes(),
        checkpoints,
        replay.cast_after_sequence,
        replay.cast_wire,
    );
    let mut metadata_file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(Path::new(&directory).join("c08-checkpoints.json"))?;
    let metadata = serde_json::to_vec(&metadata)?;
    std::io::Write::write_all(&mut metadata_file, &metadata)?;
    use sha2::{Digest, Sha256};
    let digest = |bytes: &[u8]| -> String {
        Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    };
    evidence(&format!(
        "C08_CAPTURE_SHA256 inbound={} checkpoints={}",
        digest(&frames),
        digest(&metadata),
    ));
    Ok(format!("{} relog=verified", replay.observed))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    character_prep::declare_seeded("C08.client", "level-10-sorcerer", "Cure Poison eligibility");
    let started = std::time::Instant::now();
    match verdict::indexed_timeout(Duration::from_secs(420), verdict::observe(qualify(clients)))
        .await
    {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_all scenario=C08.client status=CAPTURED seconds={:.3} evidence={observed}",
            started.elapsed().as_secs_f64()
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=C08.client status=FAIL evidence={}",
            error.to_string().replace(' ', "_")
        )),
        Err(_) => evidence("e2e_all scenario=C08.client status=FAIL evidence=timeout"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spider(byte: u8) -> oteryn_dev_client::EntityRef {
        oteryn_dev_client::EntityRef {
            identity: [byte; 16],
            generation: 1,
        }
    }

    fn hit(
        element: DamageElement,
        amount: u32,
        attacker: Option<oteryn_dev_client::EntityRef>,
    ) -> TestResult<AttributedFact> {
        Ok(AttributedFact {
            fact: AnalyserFact::DamageInput {
                value: std::num::NonZeroU32::new(amount).ok_or("zero test damage")?,
                element,
                source: AnalyserDamageSource::Creature(None),
            },
            attacker,
        })
    }

    #[test]
    fn c08_rejects_wrong_spider_damage_and_out_of_range_hits() -> TestResult {
        let exact = spider(1);
        assert!(!damage_kind(
            &hit(DamageElement::Physical, 20, Some(exact))?,
            exact,
            false
        )?);
        assert!(
            damage_kind(
                &hit(DamageElement::Physical, 21, Some(exact))?,
                exact,
                false
            )
            .is_err()
        );
        assert!(
            damage_kind(
                &hit(DamageElement::Physical, 1, Some(spider(2)))?,
                exact,
                false
            )
            .is_err()
        );
        assert!(
            damage_kind(
                &hit(DamageElement::Physical, 1, Some(spider(2)))?,
                exact,
                true
            )
            .is_err()
        );
        assert!(damage_kind(
            &hit(DamageElement::Earth, 2, None)?,
            exact,
            true
        )?);
        assert!(damage_kind(&hit(DamageElement::Earth, 3, None)?, exact, true).is_err());
        Ok(())
    }

    #[test]
    fn c08_rejects_an_attackerless_tick_with_foreign_owner_provenance() -> TestResult {
        let line = "event=qualification_poison_tick session=one source=creature:b due_us=7 processed_us=7 amount=2";
        assert_eq!(
            read_tick_receipt(line, "session=one", "source=creature:b")?,
            Some(TickReceipt {
                due_us: 7,
                processed_us: 7,
                amount: 2
            })
        );
        assert_eq!(
            read_tick_receipt(line, "session=two", "source=creature:b")?,
            None
        );
        assert!(read_tick_receipt(line, "session=one", "source=creature:a").is_err());
        Ok(())
    }

    #[test]
    fn c08_requires_application_relative_cadence_and_matching_wire_amounts() -> TestResult {
        let tick = |due_us, amount| TickReceipt {
            due_us,
            processed_us: due_us,
            amount,
        };
        let exact = [tick(4_000_001, 2), tick(8_000_001, 1)];
        verify_tick_series(1, &exact, &[2, 1])?;
        assert!(verify_tick_series(1, &[tick(2_000_001, 2), tick(6_000_001, 1)], &[2, 1]).is_err());
        assert!(
            verify_tick_series(
                1,
                &[
                    exact[0],
                    TickReceipt {
                        processed_us: 10_273_001,
                        ..exact[1]
                    }
                ],
                &[2, 1]
            )
            .is_err()
        );
        assert!(verify_tick_series(1, &[exact[0], tick(12_000_001, 1)], &[2, 1]).is_err());
        assert!(verify_tick_series(1, &[tick(4_000_001, 1), tick(8_000_001, 2)], &[1, 2]).is_err());
        assert!(verify_tick_series(1, &exact, &[1, 2]).is_err());
        Ok(())
    }

    #[test]
    fn c08_rejects_a_residual_tick_during_retreat_even_if_health_recovers() -> TestResult {
        let mut health = 150;
        check_cured_health(&mut health, 151, 80)?;
        assert!(check_cured_health(&mut health, 150, 81).is_err());
        check_cured_damage(&[], 81)?;
        assert!(check_cured_damage(&[hit(DamageElement::Earth, 1, None)?], 82).is_err());
        Ok(())
    }

    #[test]
    fn c08_rejects_natural_expiry_retained_poison_wrong_cost_and_hp_change() -> TestResult {
        let before = ActorVitals {
            health: 150,
            max_health: 195,
            mana: 150,
            max_mana: 150,
            soul: 100,
            harmony: 0,
            serene: false,
        };
        let correct = ActorVitals {
            mana: 120,
            ..before
        };
        verify_cure_vitals(before, correct, 30)?;
        assert!(
            verify_cure_vitals(
                before,
                ActorVitals {
                    mana: 121,
                    ..before
                },
                29
            )
            .is_err()
        );
        assert!(
            verify_cure_vitals(
                before,
                ActorVitals {
                    health: 151,
                    ..correct
                },
                30
            )
            .is_err()
        );
        verify_cure_window(Some(5_000), 100, 200, None)?;
        assert!(verify_cure_window(Some(100), 100, 200, None).is_err());
        assert!(verify_cure_window(Some(5_000), 100, 200, Some(1)).is_err());
        Ok(())
    }
}
