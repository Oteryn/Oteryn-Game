//! C05 — parameter spells (locate/find person and named targets).
//!
//! Concrete player scenario derived from the C05 audit/matrix row and its chat,
//! parameter-cast, Exiva-preference, and PostgreSQL owner tests:
//! 1. Prepare the dedicated caster at level 8, then admit it and the ordinary target.
//!    Obtain the target's served name.
//! 2. Verify privacy enforcement for the untouched target, then enable Allow All
//!    and prove the exact nearby locate reply and 20-mana cost.
//! 3. Disable Allow All and prove the caster is refused without cost.
//! 4. Log out and readmit the target, then prove the exact denial and refusal survived.
use super::full_row_c01::admission_error;
use super::*;
use oteryn_dev_client::{
    ChatDisposition, ChatIntent, ChatLine, ChatSpeechMode, DevClientSession, SessionEvent,
};
use oteryn_protocol_oteryn::{actor_spell::ActorVitals, exiva};

// Global Exiva mana, cooldown and distance text: https://www.tibiawiki.com.br/wiki/Find_Person
const PROTECTED_FEEDBACK: &str =
    "The character you are trying to find with Exiva is currently protected from your spell.";

const ACTIONS: &[&str] = &["allow", "locate", "deny", "refusal", "fresh-admission"];

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    character_prep::declare_seeded("C05", "level-8-exiva-build", "learn and cast Exiva");
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(90), verdict::observe(journey(clients))).await;
    let result = match result {
        Ok(result) => result,
        Err(_) => Err("step deadline: observed timeout while awaiting C05 server reply".into()),
    };
    if let Err(error) = &result {
        evidence(&format!("C05_GAP {error}"));
    }
    evidence(&format!(
        "SEAM_EVIDENCE e2e_all scenario=C05.full status={} seconds={:.3} evidence={}",
        if result.is_ok() { "PASS" } else { "FAIL" },
        started.elapsed().as_secs_f64(),
        result.as_ref().err().map_or_else(
            || "observed-all-required-actions".to_owned(),
            |error| super::full_row_c04::evidence_token(&error.to_string()),
        ),
    ));
}

async fn setting(client: &mut DevClientSession, payload: &[u8]) -> TestResult<Vec<u8>> {
    let reply = client
        .session_mut()
        .gated_command(
            exiva::CAPABILITY_EXIVA_SETTINGS_V1,
            exiva::COMMAND_TYPE_EXIVA_SETTINGS,
            payload,
        )
        .await?;
    evidence(&format!(
        "C05_SETTINGS opcode={} command={} sequence={} status={:?}",
        payload[0], reply.command_id, reply.server_sequence, reply.status
    ));
    if reply.status != CommandStatus::Accepted {
        return Err(format!("C05 settings refused: {reply:?}").into());
    }
    Ok(reply.payload)
}

pub(super) fn own_name(client: &DevClientSession) -> TestResult<String> {
    let entities = client
        .world_entities()
        .ok_or("name step missing entity snapshot")?;
    entities
        .iter()
        .find(|entry| entry.entity.identity == *entities.own_identity())
        .and_then(|entry| entry.display_name)
        .ok_or("name step missing own display name")?
        .as_str()
        .map(str::to_owned)
        .map_err(|error| format!("name step invalid UTF-8: {error:?}").into())
}

#[derive(Default)]
struct ManaDebit {
    observed: Option<(u32, u32)>,
}

impl ManaDebit {
    fn observe(&mut self, before: u32, after: u32) -> TestResult {
        if after < before {
            if self.observed.is_some() || before.checked_sub(20) != Some(after) {
                return Err(
                    format!("C05 expected one 20-mana debit, observed {before}->{after}").into(),
                );
            }
            self.observed = Some((before, after));
        }
        Ok(())
    }
}

fn verify_commit(
    log: &str,
    session: &str,
    command: u64,
    before: u32,
    after: u32,
) -> TestResult<u64> {
    let prefix = format!("SEAM_EVIDENCE exiva_commit {session} {command} ");
    let mut records = log.lines().filter_map(|line| line.strip_prefix(&prefix));
    let record = records
        .next()
        .ok_or("C05 missing command-correlated Exiva commit")?;
    if records.next().is_some() {
        return Err("C05 duplicate Exiva commits".into());
    }
    let values = record
        .split_ascii_whitespace()
        .map(str::parse::<u64>)
        .collect::<Result<Vec<_>, _>>()?;
    match values.as_slice() {
        [now, debit_before, debit_after, ready, support]
            if *now > 0
                && now.checked_add(2_000_000) == Some(*ready)
                && ready == support
                && *debit_before == u64::from(before)
                && *debit_after == u64::from(after)
                && before.checked_sub(20) == Some(after) =>
        {
            Ok(*ready)
        }
        _ => Err(format!("C05 invalid Exiva debit or cooldown evidence: {record}").into()),
    }
}

fn verify_parameter_feedback(log: &str, session: &str, command: u64, wire: &[u64]) -> TestResult {
    let prefix = format!("SEAM_EVIDENCE parameter_feedback {session} {command} ");
    let sequences = log
        .lines()
        .filter_map(|line| line.strip_prefix(&prefix))
        .map(str::parse::<u64>)
        .collect::<Result<Vec<_>, _>>()?;
    if wire.len() != 1 || sequences != wire {
        return Err(format!("C05 feedback correlation failed session={session} command={command} wire={wire:?} committed={sequences:?}").into());
    }
    Ok(())
}

fn verify_cast_cooldown_wire(
    deadline_us: u64,
    spell_id: u32,
    receipts: &[oteryn_protocol_oteryn::presentation::ActorCooldowns],
) -> TestResult {
    use oteryn_protocol_oteryn::presentation::ActorCooldownKind;
    // Support is group ordinal 3 in the S9 cooldown group catalogue.
    let expected = deadline_us.div_ceil(1_000);
    let first = receipts
        .first()
        .ok_or("C05 missing first cooldown publication")?;
    if first.entries.len() != 2 || expected <= first.server_now_ms {
        return Err(format!("C05 incorrect first cooldown publication: {first:?}").into());
    }
    for (kind, id) in [
        (ActorCooldownKind::Spell, spell_id),
        (ActorCooldownKind::Group, 3),
    ] {
        if first
            .entries
            .iter()
            .filter(|entry| entry.kind == kind && entry.id == id && entry.expires_at_ms == expected)
            .count()
            != 1
        {
            return Err(format!(
                "C05 wrong first {kind:?} cooldown id={id} expected deadline {expected}: {first:?}"
            )
            .into());
        }
    }
    for receipt in &receipts[1..] {
        if receipt.server_now_ms < expected || !receipt.entries.is_empty() {
            return Err(
                format!("C05 unexpected subsequent cooldown publication: {receipt:?}").into(),
            );
        }
    }
    Ok(())
}

fn verify_refusal_cooldowns(log: &str, session: &str, command: u64) -> TestResult {
    let paid = format!("SEAM_EVIDENCE exiva_commit {session} {command} ");
    if log.lines().any(|line| line.starts_with(&paid)) {
        return Err("C05 refused cast has a paid commit".into());
    }
    let prefix = format!("SEAM_EVIDENCE exiva_refusal {session} {command} ");
    let mut records = log.lines().filter_map(|line| line.strip_prefix(&prefix));
    let record = records
        .next()
        .ok_or("C05 missing refusal cooldown record")?;
    let fields: Vec<_> = record.split_ascii_whitespace().collect();
    if records.next().is_some()
        || !matches!(fields.as_slice(), [now, "true"] if now.parse::<u64>().is_ok_and(|now| now > 0))
    {
        return Err(format!(
            "C05 refused cast changed cooldowns or evidence was invalid: {record}"
        )
        .into());
    }
    Ok(())
}

pub(super) async fn cast(
    client: &mut DevClientSession,
    target: &str,
    expected: CommandStatus,
    full_refusal_window: bool,
) -> TestResult<(oteryn_dev_client::ChatOutcome, Vec<String>)> {
    cast_from_mana(client, target, expected, full_refusal_window, None).await
}

pub(super) async fn cast_from_mana(
    client: &mut DevClientSession,
    target: &str,
    expected: CommandStatus,
    full_refusal_window: bool,
    anchor: Option<ActorVitals>,
) -> TestResult<(oteryn_dev_client::ChatOutcome, Vec<String>)> {
    check_quiet(client, anchor, Some((67_000, 44_730)))?;
    let before = client
        .actor_vitals()
        .copied()
        .ok_or("C05 caster vitals absent")?;
    if expected == CommandStatus::Accepted && anchor.is_none() && before.mana != before.max_mana {
        return Err("C05 accepted cast requires a full mana pool".into());
    }
    let reply = client
        .chat(&ChatIntent::Say {
            mode: ChatSpeechMode::Say,
            text: format!("exiva \"{target}\""),
        })
        .await?;
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    evidence(&format!(
        "C05_CAST_RESULT session={session} command={} type=13 sequence={} status={:?} disposition={:?}",
        reply.command_id, reply.result_server_sequence, reply.status, reply.disposition
    ));
    if expected != reply.status {
        return Err(format!("C05 unexpected cast status: {reply:?}").into());
    }
    let mut recast = None;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut messages = Vec::new();
    let mut feedback_sequences = Vec::new();
    let mut cooldown_receipts = Vec::new();
    let mut first_cooldown_sequence = None;
    let mut cast_visuals = Vec::new();
    let mut debit = ManaDebit::default();
    let mut previous = before;
    loop {
        for event in client.take_events() {
            check_cast_collateral(&event)?;
            match event {
                SessionEvent::ChatLine(delta) => {
                    evidence(&format!(
                        "C05_CAST_CHAT_FRAME session={session} command={} sequence={} line={:?}",
                        reply.command_id, delta.server_sequence, delta.value
                    ));
                    if let ChatLine::Private { speaker_name, text } = delta.value
                        && speaker_name == "Game"
                    {
                        if delta.server_sequence <= reply.result_server_sequence {
                            return Err(
                                format!("C05 feedback preceded its cast receipt: {text}").into()
                            );
                        }
                        messages.push(text);
                        feedback_sequences.push(delta.server_sequence);
                    }
                }
                SessionEvent::ActorCooldowns(delta) => {
                    if expected != CommandStatus::Accepted && !delta.value.entries.is_empty() {
                        return Err(
                            format!("C05 uncorrelated cooldown publication: {delta:?}").into()
                        );
                    }
                    first_cooldown_sequence.get_or_insert(delta.server_sequence);
                    cooldown_receipts.push(delta.value.value);
                }
                SessionEvent::Presentation(delta) => {
                    use oteryn_protocol_oteryn::presentation::{
                        PresentationEventKind, PresentationSource,
                    };
                    for frame in delta.value {
                        if let PresentationEventKind::MagicEffect {
                            position,
                            effect_id,
                            source: PresentationSource::Own,
                        } = frame.kind
                        {
                            cast_visuals.push((delta.server_sequence, position, effect_id));
                        }
                    }
                }
                SessionEvent::ActorVitals(delta) => {
                    verify_vitals(
                        client,
                        previous,
                        &delta,
                        expected == CommandStatus::Accepted,
                    )
                    .map_err(|error| format!("C05 sequence {}: {error}", delta.server_sequence))?;
                    debit.observe(previous.mana, delta.value.mana)?;
                    previous = delta.value;
                }
                _ => {}
            }
        }
        // Service the first cast's queued feedback before sending another command.
        if recast.is_none()
            && expected == CommandStatus::Accepted
            && full_refusal_window
            && !messages.is_empty()
        {
            if messages != [format!("{target} is standing next to you.")] {
                return Err(format!("C05 unexpected first locate feedback: {messages:?}").into());
            }
            let attempt = client
                .chat(&ChatIntent::Say {
                    mode: ChatSpeechMode::Say,
                    text: format!("exiva \"{target}\""),
                })
                .await?;
            evidence(&format!(
                "C05_RECAST session={session} command={} sequence={} status={:?} disposition={:?}",
                attempt.command_id,
                attempt.result_server_sequence,
                attempt.status,
                attempt.disposition
            ));
            if attempt.status != CommandStatus::Rejected
                || attempt.disposition != ChatDisposition::Rejected
                || attempt.wait_seconds != 0
            {
                return Err(
                    format!("C05 early recast expected a cooldown refusal: {attempt:?}").into(),
                );
            }
            recast = Some(attempt);
            continue;
        }
        // Keep observing after feedback for a delayed debit or collateral frame.
        if (!full_refusal_window && expected == CommandStatus::Rejected && !messages.is_empty())
            || tokio::time::Instant::now() >= deadline
        {
            break;
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
    let log = std::fs::read_to_string(required("NODE_BOOT_CAST_EVIDENCE_LOG")?)?;
    verify_parameter_feedback(&log, &session, reply.command_id, &feedback_sequences)?;
    if expected == CommandStatus::Accepted {
        // A revision-proven regeneration delta can arrive between the command
        // send and the debit. Match the commit to the actual wire transition.
        let (debit_before, debit_after) = debit
            .observed
            .ok_or("C05 accepted cast emitted no 20-mana debit")?;
        let deadline = verify_commit(&log, &session, reply.command_id, debit_before, debit_after)?;
        use oteryn_protocol_oteryn::actor_spell_catalog::{
            STATE_DOMAIN_ACTOR_SPELL_CATALOG, decode_catalog,
        };
        let snapshot = client
            .session_mut()
            .gated_snapshot(STATE_DOMAIN_ACTOR_SPELL_CATALOG)
            .ok_or("C05 missing served spell catalogue")?;
        let catalog = decode_catalog(&snapshot.payload)
            .map_err(|error| format!("C05 invalid spell catalogue: {error:?}"))?;
        let exiva = catalog
            .iter()
            .find(|entry| entry.words.eq_ignore_ascii_case("exiva"))
            .ok_or("C05 missing Exiva cast index")?;
        let sequence = first_cooldown_sequence.ok_or("C05 missing wire cooldown")?;
        let prefix = format!("SEAM_EVIDENCE cooldown_wire {session} {sequence} ");
        let mut publications = log.lines().filter_map(|line| line.strip_prefix(&prefix));
        let now = publications
            .next()
            .ok_or("C05 wire cooldown missing server clock")?
            .parse::<u64>()?;
        if publications.next().is_some()
            || now < deadline.saturating_sub(2_000_000)
            || now >= deadline
        {
            return Err("C05 cooldown wire publication is outside the installed interval".into());
        }
        let expected_wire_deadline = if client
            .session_mut()
            .is_selected(oteryn_protocol_oteryn::presentation::CAPABILITY_ACTOR_COOLDOWN_DELTAS_V1)
        {
            if cooldown_receipts[0].server_now_ms != 0 {
                return Err("C05 sparse cooldown must have a zero wire base".into());
            }
            deadline - now
        } else {
            if cooldown_receipts[0].server_now_ms != now / 1000 {
                return Err(
                    "C05 full cooldown wire clock differs from the server timestamp".into(),
                );
            }
            deadline
        };
        verify_cast_cooldown_wire(expected_wire_deadline, exiva.cast_index, &cooldown_receipts)
            .map_err(|error| format!("{error} session={session} command={}", reply.command_id))?;
        if full_refusal_window {
            let recast = recast.ok_or("C05 missing one-shot recast")?;
            let refused = format!(
                "SEAM_EVIDENCE parameter_cast_refused spell=candidate:spell/find_person session={session} command={} gate=prepare disposition=CoolingDown now_us=",
                recast.command_id
            );
            let paid = format!(
                "SEAM_EVIDENCE exiva_commit {session} {} ",
                recast.command_id
            );
            let mut refusal_times = log.lines().filter_map(|line| line.strip_prefix(&refused));
            let refused_at = refusal_times
                .next()
                .ok_or("C05 missing typed recast refusal")?
                .parse::<u64>()?;
            if refusal_times.next().is_some()
                || refused_at < deadline - 2_000_000
                || refused_at >= deadline
                || sequence >= recast.result_server_sequence
                || feedback_sequences
                    .iter()
                    .any(|sequence| *sequence >= recast.result_server_sequence)
                || log.lines().any(|line| line.starts_with(&paid))
            {
                return Err(format!(
                    "C05 missing typed early-recast refusal or found a paid recast: {refused}"
                )
                .into());
            }
            // Crystal 201189f8, find_person.lua:74, supplies the visual absent from the Global table.
            if !matches!(cast_visuals.as_slice(), [(sequence, position, 13)]
                if reply.result_server_sequence < *sequence && *sequence < recast.result_server_sequence
                    && *position == client.world_spatial().actor_position)
            {
                return Err(format!(
                    "C05 expected one own blue cast visual before recast: {cast_visuals:?}"
                )
                .into());
            }
        }
    } else {
        verify_refusal_cooldowns(&log, &session, reply.command_id)?;
    }
    check_duplicates(client)?;
    Ok((reply, messages))
}

pub(super) async fn connect_caster(clients: &SeamClients<'_>) -> TestResult<DevClientSession> {
    prepare_caster(clients).await
}

pub(super) async fn connect_target(
    clients: &SeamClients<'_>,
    tag: u8,
) -> TestResult<DevClientSession> {
    let mut target = connect_character(clients, tag, 0).await?;
    require_admission_capacity(&mut target, (60_000, 37_730)).await?;
    Ok(target)
}

fn verify_initial_capacity(log: &str, session: &str, sequence: u64) -> TestResult {
    let session = format!("session={session}");
    let sequence = format!("sequence={sequence}");
    if log
        .lines()
        .filter(|line| {
            let fields = line.split_ascii_whitespace();
            fields
                .clone()
                .any(|word| word == "event=qualification_capacity_initial")
                && fields.clone().any(|word| word == session)
                && fields.clone().any(|word| word == sequence)
        })
        .count()
        != 1
    {
        return Err(format!(
            "C05 missing initial capacity publication for {session} sequence={sequence}"
        )
        .into());
    }
    Ok(())
}

async fn require_admission_capacity(
    client: &mut DevClientSession,
    expected: (u32, u32),
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
    loop {
        let mut first_sequence = None;
        for event in client.take_events() {
            check_capacity(&event, Some(expected))?;
            check_collateral(&event)?;
            if let SessionEvent::InventoryCapacity(delta) = event {
                first_sequence.get_or_insert(delta.server_sequence);
            }
        }
        if let Some(sequence) = first_sequence {
            let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
            let log = std::fs::read_to_string(required("NODE_BOOT_CAST_EVIDENCE_LOG")?)?;
            return verify_initial_capacity(&log, &session, sequence);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(
                format!("C05 first capacity publication missing: expected {expected:?}").into(),
            );
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

async fn prepare_caster(clients: &SeamClients<'_>) -> TestResult<DevClientSession> {
    let mut initial = connect_character(clients, 0xc5, 0)
        .await
        .map_err(|error| admission_error("caster-initial-admission", error))?;
    require_admission_capacity(&mut initial, (60_000, 37_730)).await?;
    let old_session = initial.join_snapshot().game_session_id;
    request_fixture_control(
        uuid_text(old_session.as_bytes()),
        "--profile",
        "c05-exiva".to_owned(),
    )
    .await?;
    evidence(&format!(
        "FIXTURE C05 profile=c05-exiva session={}",
        uuid_text(old_session.as_bytes())
    ));
    logout_checked(&mut initial, None, true).await?;
    drop(initial);
    let mut caster = connect_character(clients, 0xc5, 0)
        .await
        .map_err(|error| admission_error("caster-preparation", error))?;
    if caster.join_snapshot().game_session_id == old_session {
        return Err("C05 caster preparation reused its original session".into());
    }
    if full_e2ef7::player_level(&mut caster).await? != 8 {
        return Err("Exiva caster did not admit at level 8".into());
    }
    // Level-8 sorcerer fixture expectations, independent of the server projection.
    let (max_health, max_mana) = (185, 90);
    if !caster.actor_vitals().is_some_and(|vitals| {
        vitals.max_health == max_health && vitals.max_mana == max_mana && vitals.mana >= 20
    }) {
        return Err(format!(
            "caster preparation did not load level-8 sorcerer vitals: {:?}",
            caster.actor_vitals()
        )
        .into());
    }
    require_admission_capacity(&mut caster, (67_000, 44_730)).await?;
    Ok(caster)
}

/// Validate every queued publication up to the correlated logout result. The
/// session validates envelope sequence and rejects mismatched command results.
pub(super) async fn logout_caster(client: &mut DevClientSession) -> TestResult {
    let before = client
        .actor_vitals()
        .copied()
        .ok_or("C05 logout vitals absent")?;
    logout_checked(client, Some(before), false).await
}

fn verify_regeneration(
    log: &str,
    session: &str,
    revision: u64,
    before: u32,
    after: u32,
) -> TestResult {
    let prefix = format!("SEAM_EVIDENCE exiva_regeneration {session} ");
    let mut matching = log
        .lines()
        .filter_map(|line| line.strip_prefix(&prefix))
        .filter(|record| {
            let values = record
                .split_ascii_whitespace()
                .map(str::parse::<u64>)
                .collect::<Result<Vec<_>, _>>();
            matches!(values.as_deref(), Ok([now, observed_revision, start, end]) if *now > 0 && *observed_revision == revision
            && *start == u64::from(before) && *end == u64::from(after))
        });
    if matching.next().is_none() || matching.next().is_some() {
        return Err(format!("C05 unproven mana increase {before}->{after}").into());
    }
    Ok(())
}

fn verify_vitals(
    client: &DevClientSession,
    before: ActorVitals,
    delta: &oteryn_dev_client::AppliedDelta<ActorVitals>,
    allow_debit: bool,
) -> TestResult {
    let after = delta.value;
    check_vitals(before, after, allow_debit)?;
    if after.mana > before.mana {
        let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
        let log = std::fs::read_to_string(required("NODE_BOOT_CAST_EVIDENCE_LOG")?)?;
        verify_regeneration(&log, &session, delta.new_revision, before.mana, after.mana)?;
    }
    Ok(())
}

fn check_vitals(
    before: oteryn_protocol_oteryn::actor_spell::ActorVitals,
    after: oteryn_protocol_oteryn::actor_spell::ActorVitals,
    allow_debit: bool,
) -> TestResult {
    let regeneration = (before.mana + 2).min(before.max_mana);
    if after
        != (oteryn_protocol_oteryn::actor_spell::ActorVitals {
            mana: after.mana,
            ..before
        })
        || (after.mana > before.mana && after.mana != regeneration)
        || (!allow_debit && after.mana < before.mana)
    {
        return Err(format!("C05 unexpected vitals: {before:?} -> {after:?}").into());
    }
    Ok(())
}

pub(super) async fn logout(client: &mut DevClientSession) -> TestResult {
    logout_checked(client, None, false).await
}

async fn logout_checked(
    client: &mut DevClientSession,
    vitals: Option<oteryn_protocol_oteryn::actor_spell::ActorVitals>,
    profile_transition: bool,
) -> TestResult {
    let expected = if profile_transition {
        None
    } else if vitals.is_some() {
        Some((67_000, 44_730))
    } else {
        Some((60_000, 37_730))
    };
    super::harness_support::asserted_logout(
        client,
        &required("NODE_BOOT_DATABASE_URL")?,
        |client| check_quiet(client, vitals, expected).map(|_| ()),
    )
    .await?;
    Ok(())
}

fn check_quiet(
    client: &mut DevClientSession,
    mut vitals: Option<oteryn_protocol_oteryn::actor_spell::ActorVitals>,
    expected_capacity: Option<(u32, u32)>,
) -> TestResult<bool> {
    let mut saw_capacity = false;
    for event in client.take_events() {
        saw_capacity |= matches!(&event, SessionEvent::InventoryCapacity(_));
        check_capacity(&event, expected_capacity)?;
        check_collateral(&event)?;
        if let Some(before) = vitals
            && let SessionEvent::ActorVitals(delta) = &event
        {
            verify_vitals(client, before, &delta, false)?;
            vitals = Some(delta.value);
        }
        if matches!(event, SessionEvent::ChatLine(delta)
            if matches!(&delta.value, ChatLine::Private { speaker_name, .. } if speaker_name == "Game"))
        {
            return Err("C05 unexpected late private Game reply".into());
        }
    }
    check_duplicates(client)?;
    Ok(saw_capacity)
}

fn check_duplicates(client: &mut DevClientSession) -> TestResult {
    let duplicates = client.take_duplicate_outcomes();
    if !duplicates.is_empty() {
        return Err(format!("C05 unexpected duplicate replies: {duplicates:?}").into());
    }
    Ok(())
}

fn check_cast_collateral(event: &SessionEvent) -> TestResult {
    check_capacity(event, Some((67_000, 44_730)))?;
    check_collateral(event)
}

fn check_capacity(event: &SessionEvent, expected: Option<(u32, u32)>) -> TestResult {
    if let (SessionEvent::InventoryCapacity(delta), Some(expected)) = (event, expected) {
        super::harness_support::capacity_baseline(delta.value, expected)?;
    }
    Ok(())
}

fn check_collateral(event: &SessionEvent) -> TestResult {
    use oteryn_protocol_oteryn::{
        container_tree::STATE_DOMAIN_CONTAINER_VIEWS,
        item_view::{STATE_DOMAIN_CHARACTER_INVENTORY, STATE_DOMAIN_OPEN_CONTAINER},
    };
    // Profile admission can publish the old or new level's capacity asynchronously.
    // Both projections must retain the exact weight of the unchanged starter loadout.
    if let SessionEvent::InventoryCapacity(delta) = event
        && matches!(
            (delta.value.capacity, delta.value.free),
            (60_000, 37_730) | (67_000, 44_730)
        )
    {
        return Ok(());
    }
    if matches!(
        event.domain_id(),
        STATE_DOMAIN_CHARACTER_INVENTORY
            | STATE_DOMAIN_OPEN_CONTAINER
            | STATE_DOMAIN_CONTAINER_VIEWS
    ) || matches!(
        event,
        SessionEvent::AchievementEarned(_) | SessionEvent::InventoryCapacity(_)
    ) {
        return Err(format!("C05 unexpected grant or collateral publication: {event:?}").into());
    }
    Ok(())
}

pub(super) async fn verify_durable_privacy(
    character: &[u8; 16],
    modes: u8,
    players: &[[u8; 16]],
) -> TestResult {
    use sqlx::Connection;
    let mut db = sqlx::PgConnection::connect(&required("NODE_BOOT_DATABASE_URL")?).await?;
    let stored: serde_json::Value = sqlx::query_scalar(
        "SELECT preferences FROM game_character_spell_privacy WHERE character_id=encode($1,'hex')::uuid",
    ).bind(character.as_slice()).fetch_one(&mut db).await?;
    let expected = serde_json::json!({
        "allow_all": modes & 1 != 0,
        "allow_player_whitelist": modes & 2 != 0,
        "allow_own_guild": modes & 4 != 0,
        "allow_own_party": modes & 8 != 0,
        "allow_vip_list": modes & 16 != 0,
        "allow_guild_whitelist": true,
        "player_whitelist": players,
        "guild_whitelist": [],
    });
    if stored != expected {
        return Err(
            format!("C05 durable privacy mismatch: expected {expected}, got {stored}").into(),
        );
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let identity =
        character_prep::dedicated_character(clients, "NODE_BOOT_EXIVA_ACCOUNT_ID").await?;
    let caster_clients = identity.clients(clients);
    let target_identity =
        character_prep::dedicated_character(clients, "NODE_BOOT_C05_TARGET_ACCOUNT").await?;
    let target_clients = target_identity.clients(clients);
    let mut caster = prepare_caster(&caster_clients).await?;
    let mut target = connect_target(&target_clients, 0xc6)
        .await
        .map_err(|error| admission_error("target-admission", error))?;
    let target_name = own_name(&target)?;
    let initial = exiva::PlayerList::decode(&setting(&mut target, &[5]).await?)
        .ok_or("initial settings list invalid")?;
    if initial.modes != 30 || !initial.players.is_empty() {
        return Err(
            format!("initial Exiva settings differ from expected defaults: {initial:?}").into(),
        );
    }
    let caster_position = caster.world_spatial().actor_position;
    let target_position = target.world_spatial().actor_position;
    if caster_position.floor != target_position.floor
        || caster_position
            .x
            .abs_diff(target_position.x)
            .max(caster_position.y.abs_diff(target_position.y))
            >= 5
    {
        return Err(format!(
            "C05 expected adjacent spawn positions, got {caster_position:?} and {target_position:?}"
        )
        .into());
    }
    let catalog = caster
        .session_mut()
        .gated_snapshot(
            oteryn_protocol_oteryn::actor_spell_catalog::STATE_DOMAIN_ACTOR_SPELL_CATALOG,
        )
        .ok_or("step=locate-eligibility observed=no-served-spell-catalog")?;
    let entries = oteryn_protocol_oteryn::actor_spell_catalog::decode_catalog(&catalog.payload)
        .map_err(|error| format!("step=locate-eligibility observed=invalid-catalog:{error:?}"))?;
    if let Some(gap) = locate_eligibility(&entries) {
        return Err(gap.into());
    }
    let before_default = caster
        .actor_vitals()
        .copied()
        .ok_or("initial privacy step missing caster vitals")?;
    let (default_reply, default_messages) =
        cast(&mut caster, &target_name, CommandStatus::Rejected, true).await?;
    if default_reply.status != CommandStatus::Rejected
        || default_reply.disposition != ChatDisposition::Rejected
        || caster
            .actor_vitals()
            .is_none_or(|after| after.mana < before_default.mana)
        || default_messages != [PROTECTED_FEEDBACK]
    {
        return Err(format!(
            "initial privacy step expected protected refusal and no debit before any settings write; got {default_reply:?} {default_messages:?} mana_debited={}",
            caster.actor_vitals().is_none_or(|after| after.mana < before_default.mana),
        ).into());
    }
    evidence("C05_CHECK initial-privacy PASS untouched-target-protected-no-cost");

    if setting(&mut target, &[0, 1]).await? != [1] {
        return Err("allow step missing committed [1] reply".into());
    }
    let list = exiva::PlayerList::decode(&setting(&mut target, &[5]).await?)
        .ok_or("allow step invalid settings list")?;
    if list.modes != 1 || !list.players.is_empty() {
        return Err(format!("allow step observed modes={}", list.modes).into());
    }
    evidence(&format!(
        "C05_CHECK {} PASS accepted-settings-reply",
        ACTIONS[0]
    ));

    let (reply, messages) = cast(&mut caster, &target_name, CommandStatus::Accepted, true).await?;
    if reply.status != CommandStatus::Accepted
        || reply.disposition != ChatDisposition::Ok
        || messages != [format!("{target_name} is standing next to you.")]
    {
        return Err(format!(
            "locate step command={} observed status={:?} disposition={:?} replies={messages:?}",
            reply.command_id, reply.status, reply.disposition
        )
        .into());
    }
    evidence(&format!(
        "C05_CHECK {} PASS locate-reply-and-mana-delta",
        ACTIONS[1]
    ));

    if setting(&mut target, &[0, 0]).await? != [1] {
        return Err("deny step missing committed [1] reply".into());
    }
    let denied = exiva::PlayerList::decode(&setting(&mut target, &[5]).await?)
        .ok_or("deny step invalid settings list")?;
    if denied.modes != 0 || !denied.players.is_empty() {
        return Err(format!("deny step observed {denied:?}").into());
    }
    evidence(&format!(
        "C05_CHECK {} PASS observed-deny-settings",
        ACTIONS[2]
    ));
    let before_refusal = caster
        .actor_vitals()
        .copied()
        .ok_or("refusal step missing vitals")?;
    let (refused, messages) =
        cast(&mut caster, &target_name, CommandStatus::Rejected, true).await?;
    let after_refusal = caster
        .actor_vitals()
        .copied()
        .ok_or("refusal step missing post-cast vitals")?;
    if refused.status != CommandStatus::Rejected
        || refused.disposition != ChatDisposition::Rejected
        || before_refusal.mana > after_refusal.mana
        || messages != [PROTECTED_FEEDBACK]
    {
        return Err(format!("refusal step observed status={:?} disposition={:?} replies={messages:?} mana_debited={}", refused.status, refused.disposition, before_refusal.mana > after_refusal.mana).into());
    }
    evidence(&format!("C05_CHECK {} PASS protected-no-cost", ACTIONS[3]));

    let old_session = target.join_snapshot().game_session_id;
    logout(&mut target).await?;
    drop(target);
    let mut target = connect_target(&target_clients, 0xc7)
        .await
        .map_err(|error| admission_error("target-readmission", error))?;
    if target.join_snapshot().game_session_id == old_session {
        return Err("fresh-admission step reused game session".into());
    }
    let list = exiva::PlayerList::decode(&setting(&mut target, &[5]).await?)
        .ok_or("fresh-admission step invalid settings list")?;
    if list != denied {
        return Err(format!("fresh-admission step observed modes={}", list.modes).into());
    }
    let before = caster
        .actor_vitals()
        .copied()
        .ok_or("fresh refusal missing vitals")?;
    let (refused, messages) =
        cast(&mut caster, &target_name, CommandStatus::Rejected, true).await?;
    let after = caster
        .actor_vitals()
        .copied()
        .ok_or("fresh refusal missing post-cast vitals")?;
    if refused.status != CommandStatus::Rejected
        || refused.disposition != ChatDisposition::Rejected
        || before.mana > after.mana
        || messages != [PROTECTED_FEEDBACK]
    {
        return Err(format!(
            "fresh-admission refusal observed status={:?} disposition={:?} before={before:?} after={after:?} replies={messages:?}",
            refused.status, refused.disposition
        )
        .into());
    }
    verify_durable_privacy(&target_clients.characters[0], 0, &[]).await?;
    evidence(&format!("C05_CHECK {} PASS durable-denial", ACTIONS[4]));
    logout(&mut target).await?;
    logout_caster(&mut caster).await?;
    Ok(())
}

fn locate_eligibility(
    entries: &[oteryn_protocol_oteryn::actor_spell_catalog::SpellCatalogEntry],
) -> Option<String> {
    match entries.iter().find(|entry| entry.words.eq_ignore_ascii_case("exiva")) {
        Some(entry) if entry.available => None,
        Some(entry) => Some(format!("step=locate-eligibility observed=exiva-unavailable required-level={} learned={} need=prepared-exiva-eligibility", entry.level, entry.learned)),
        None => Some("step=locate-eligibility observed=exiva-absent-from-vocation-catalogue need=served-exiva-for-admitted-vocation".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delayed_feedback_cannot_satisfy_a_later_cast() -> TestResult {
        let log = "SEAM_EVIDENCE parameter_feedback caster 3 11";
        verify_parameter_feedback(log, "caster", 3, &[11])?;
        assert!(verify_parameter_feedback(log, "caster", 4, &[11]).is_err());
        assert!(verify_parameter_feedback(log, "caster", 3, &[11, 12]).is_err());
        Ok(())
    }

    #[test]
    fn installed_cooldown_without_support_wire_delta_fails() -> TestResult {
        use oteryn_protocol_oteryn::presentation::{
            ActorCooldown, ActorCooldownKind, ActorCooldowns,
        };
        let mut receipt = ActorCooldowns {
            server_now_ms: 100,
            rtt_ms: None,
            entries: vec![ActorCooldown {
                kind: ActorCooldownKind::Spell,
                id: 3,
                expires_at_ms: 2100,
            }],
        };
        assert!(verify_cast_cooldown_wire(2_100_000, 3, &[receipt.clone()]).is_err());
        receipt.entries.push(ActorCooldown {
            kind: ActorCooldownKind::Group,
            id: 3,
            expires_at_ms: 2100,
        });
        verify_cast_cooldown_wire(2_100_000, 3, &[receipt.clone()])?;
        let mut wrong = receipt.clone();
        wrong.entries[1].expires_at_ms += 1;
        assert!(verify_cast_cooldown_wire(2_100_000, 3, &[wrong, receipt.clone()]).is_err());
        receipt.entries.remove(0);
        assert!(verify_cast_cooldown_wire(2_100_000, 3, &[receipt]).is_err());
        Ok(())
    }

    #[test]
    fn later_capacity_refresh_cannot_mask_initial_miss() {
        let log = "event=qualification_capacity_initial trace=diagnostic session=target sequence=8";
        assert!(verify_initial_capacity("", "target", 8).is_err());
        assert!(verify_initial_capacity(log, "target", 9).is_err());
        assert!(verify_initial_capacity(log, "other", 8).is_err());
        assert!(verify_initial_capacity(log, "target", 8).is_ok());
    }

    #[test]
    fn exiva_debit_is_checked_before_regeneration() -> TestResult {
        let mut exact = ManaDebit::default();
        exact.observe(90, 70)?;
        exact.observe(70, 72)?;
        assert_eq!(exact.observed, Some((90, 70)));
        assert!(exact.observe(72, 52).is_err());
        assert!(ManaDebit::default().observe(90, 68).is_err());
        assert!(ManaDebit::default().observe(90, 72).is_err());
        Ok(())
    }

    #[test]
    fn regeneration_before_debit_preserves_exact_commit_correlation() -> TestResult {
        let mut wire = ManaDebit::default();
        wire.observe(70, 72)?;
        wire.observe(72, 52)?;
        let (before, after) = wire.observed.ok_or("missing debit")?;
        let log = "SEAM_EVIDENCE exiva_commit session 3 10 72 52 2000010 2000010";
        verify_commit(log, "session", 3, before, after)?;
        assert!(verify_commit(log, "session", 3, 70, 50).is_err());
        Ok(())
    }

    #[test]
    fn a_delayed_refusal_debit_cannot_supply_the_locates_commit() -> TestResult {
        let mut wire = ManaDebit::default();
        wire.observe(90, 70)?;
        assert_eq!(wire.observed, Some((90, 70)));
        let wrong_command = "SEAM_EVIDENCE exiva_commit session 2 10 90 70 2000010 2000010";
        assert!(verify_commit(wrong_command, "session", 3, 90, 70).is_err());
        let no_debit = "SEAM_EVIDENCE exiva_commit session 3 10 90 90 2000010 2000010";
        assert!(verify_commit(no_debit, "session", 3, 90, 70).is_err());
        let wrong_deadline = "SEAM_EVIDENCE exiva_commit session 3 10 90 70 2000011 2000010";
        assert!(verify_commit(wrong_deadline, "session", 3, 90, 70).is_err());
        verify_commit(
            "SEAM_EVIDENCE exiva_commit session 3 10 90 70 2000010 2000010",
            "session",
            3,
            90,
            70,
        )?;
        Ok(())
    }

    #[test]
    fn rejects_missing_support_and_refusal_cooldown_mutations() -> TestResult {
        for support in [0, 2_000_011] {
            let log = format!("SEAM_EVIDENCE exiva_commit session 3 10 90 70 2000010 {support}");
            assert!(verify_commit(&log, "session", 3, 90, 70).is_err());
        }
        assert!(verify_refusal_cooldowns("", "session", 4).is_err());
        assert!(
            verify_refusal_cooldowns(
                "SEAM_EVIDENCE exiva_refusal session 4 10 false",
                "session",
                4
            )
            .is_err()
        );
        verify_refusal_cooldowns(
            "SEAM_EVIDENCE exiva_refusal session 4 10 true",
            "session",
            4,
        )
    }

    #[test]
    fn refusal_rejects_a_regeneration_sized_grant() -> TestResult {
        assert!(verify_regeneration("", "session", 8, 70, 72).is_err());
        assert!(
            verify_regeneration(
                "SEAM_EVIDENCE exiva_regeneration other 100 8 70 72",
                "session",
                8,
                70,
                72
            )
            .is_err()
        );
        let genuine = "SEAM_EVIDENCE exiva_regeneration session 100 8 70 72";
        assert!(
            verify_regeneration(&format!("{genuine}\n{genuine}"), "session", 8, 70, 72).is_err()
        );
        assert!(verify_regeneration(genuine, "session", 9, 70, 72).is_err());
        verify_regeneration(genuine, "session", 8, 70, 72)
    }

    #[test]
    fn cast_rejects_stale_capacity_even_with_unchanged_weight() -> TestResult {
        let capacity = |capacity, free| {
            SessionEvent::InventoryCapacity(oteryn_dev_client::AppliedDelta {
                server_sequence: 7,
                base_revision: 1,
                new_revision: 2,
                value: oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity {
                    capacity,
                    free,
                },
            })
        };
        let stale = capacity(60_000, 37_730);
        check_collateral(&stale)?;
        assert!(check_cast_collateral(&stale).is_err());
        check_cast_collateral(&capacity(67_000, 44_730))
    }

    #[test]
    fn missing_exiva_is_distinct_from_a_cast_refusal() {
        assert_eq!(
            locate_eligibility(&[]).as_deref(),
            Some(
                "step=locate-eligibility observed=exiva-absent-from-vocation-catalogue need=served-exiva-for-admitted-vocation"
            )
        );
    }
}
