//! Client replay capture for SCENARIO_MATRIX C17b.
use super::*;
use oteryn_dev_client::{DevClientSession, SessionEvent, native_session as oteryn_session};
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellTarget};
pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut trace = CloseTrace::new();
    let caster_wire = trace.caster.clone();
    let observer_wire = trace.observer.clone();
    let result = verdict::observe(caster_wire.observe(journey(clients, &caster_wire, &observer_wire))).await;
    trace.finished = true;
    trace.report(result.as_ref().err().map(|error| error.as_ref()));
    match result {
        Ok(()) => evidence(
            "e2e_all scenario=C17b.client status=CAPTURED evidence=live-cast-and-visibility-captured",
        ),
        Err(error) => {
            evidence(&format!(
                "SEAM_EVIDENCE e2e_all scenario=C17b.client status=FAIL evidence={error}"
            ));
        }
    }
}

// Only C17b.client consumes these live diagnostics. Replay takes its own
// immutable prefix from the observer capture before relog.
struct CloseTrace {
    caster: oteryn_session::test_support::WireCapture,
    observer: oteryn_session::test_support::WireCapture,
    started: tokio::time::Instant,
    finished: bool,
}

impl CloseTrace {
    fn new() -> Self {
        Self {
            caster: Default::default(),
            observer: Default::default(),
            started: tokio::time::Instant::now(),
            finished: false,
        }
    }

    fn report(&self, mut error: Option<&(dyn std::error::Error + 'static)>) {
        let detail = error.map(ToString::to_string);
        let mut side = if self.finished || detail.is_some() {
            "local_scope_exit"
        } else {
            "local_completed_or_cancelled"
        };
        let mut client_timeout = None;
        while let Some(cause) = error {
            if let Some(io) = cause.downcast_ref::<std::io::Error>() {
                side = match io.kind() {
                    std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::ConnectionReset => "peer_or_transport",
                    _ => "transport_unknown",
                };
            }
            if let Some(oteryn_session::SessionError::Timeout(stage)) = cause.downcast_ref() {
                client_timeout = Some(*stage);
            }
            if let Some(oteryn_dev_client::DevClientError::Timeout(stage)) = cause.downcast_ref() {
                client_timeout = Some(*stage);
            }
            error = cause.source();
        }
        for (connection, capture) in [("caster", &self.caster), ("observer", &self.observer)] {
            use oteryn_protocol_oteryn::decode_wire_envelope;
            let (received, sent) = capture.take();
            let frame = received.last().and_then(|raw| decode_wire_envelope(raw).ok())
                .map(|frame| (frame.connection_generation(), frame.server_sequence(), frame.message_type()));
            let command = sent.last().and_then(|raw| decode_wire_envelope(raw).ok())
                .and_then(|frame| frame.client_command(frame.connection_generation()).ok())
                .map(|command| (command.command_id, command.command_type));
            evidence(&format!("C17B_CLIENT_CLOSE connection={connection} row_end={side} last_command_sent={command:?} last_frame_received={frame:?} client_timeout={client_timeout:?} elapsed_ms={} detail={detail:?}", self.started.elapsed().as_millis()));
        }
    }
}

impl Drop for CloseTrace {
    fn drop(&mut self) {
        if !self.finished {
            self.report(None);
        }
    }
}

fn own(client: &DevClientSession) -> TestResult<oteryn_dev_client::EntityRef> {
    let entities = client
        .world_entities()
        .ok_or("C17b.client entity snapshot absent")?;
    entities
        .iter()
        .find(|entity| &entity.entity.identity == entities.own_identity())
        .map(|entity| entity.entity)
        .ok_or_else(|| "C17b.client own entity absent".into())
}

async fn journey(clients: &SeamClients<'_>, caster_capture: &oteryn_session::test_support::WireCapture, capture: &oteryn_session::test_support::WireCapture) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let fixture = character_prep::dedicated_character(clients, "NODE_BOOT_C17B_ACCOUNT").await?;
    let caster_clients = fixture.clients(clients);
    let book = full_row_c17b::spell_book()?;
    let spell = book
        .spoken("utana vid")
        .ok_or("C17b.client spell absent")?
        .spell;
    let mut caster =
        full_row_c17b::seeded_caster(&caster_clients, "C17b.client", 0xc1, spell).await?;
    let mut observer = capture.observe(connect_character(clients, 0xc2, 0)).await?;
    full_row_c17b::Staging::new(world, &metadata.spawns)
        .encounter(&mut caster, &mut observer, capture)
        .await?;
    let rat = full_row_c17b::place_rat(&mut caster).await?;
    super::mp::observations::while_servicing_liveness(
        full_row_c17b::wait_for_rat_hit(&mut caster, rat),
        async || {
            capture
                .observe(observer.service_liveness(Duration::from_millis(25)))
                .await?;
            observer.take_events();
            Ok(())
        },
    )
    .await??;
    let caster_ref = own(&caster)?;
    let entities = observer
        .world_entities()
        .ok_or("C17b.client observer entity snapshot absent")?;
    if entities.get(&caster_ref).is_none() {
        return Err("C17b.client caster was not initially visible".into());
    }
    observer.take_events();
    if full_row_c17b::invisibility_remaining(&mut caster)
        .await?
        .is_some()
    {
        return Err("C17b caster was already invisible before first cast".into());
    }
    let vitals_before = *caster.actor_vitals().ok_or("C17b pre-cast vitals absent")?;
    let spell = full_row_c17b::spell_index(&book)?;
    let light = super::client_spell_journey::spell_index(&book, "utevo lux")?;
    if vitals_before.mana < 460 {
        return Err("C17b lacks mana for both Invisibility and the 20-mana Support probe".into());
    }
    let cast_sent = tokio::time::Instant::now();
    let (cast, frames) = oteryn_session::test_support::capture_command_results(caster.cast_spell(
        spell,
        SpellTarget::None,
        false,
    ))
    .await;
    let cast = cast?;
    require_mechanic_acceptance(cast.status, "C17b.client Invisibility")?;
    if cast.disposition != SpellCastDisposition::Cast {
        return Err(format!("C17b.client Invisibility cast refused: {cast:?}").into());
    }
    // The successful cast exchange finishes at the mandatory vitals frame.
    // Send the Support probe as its next command while the cooldown is active.
    let group = caster.cast_spell(light, SpellTarget::None, false).await;
    capture.observe(observer.service_liveness(Duration::from_millis(100))).await?;
    let caster_session = uuid_text(caster.join_snapshot().game_session_id.as_bytes());
    let observer_sequence = observer.last_server_sequence();
    let observer_session = uuid_text(observer.join_snapshot().game_session_id.as_bytes());
    let (received, commands) = capture.take();
    write_capture(clients, caster_ref, &cast, &frames, caster_session.clone(),
        observer_sequence, observer_session, received, commands)?;

    let group = group?;
    let paid = cast.actor_vitals_delta.as_ref().ok_or("C17b cast has no mana delta")?;
    verify_cast_cost(vitals_before, paid.value)?;
    let mut events = caster.take_events();
    verify_no_rat_hit(&events, rat, cast.result_server_sequence)?;
    full_row_c17b::verify_recast(&group, paid.value, paid.server_sequence,
        caster.actor_vitals().copied(), &events, Duration::ZERO)?;
    evidence(&format!("C17B_CLIENT_SUPPORT spell={light} sequence={} disposition={:?}", group.result_server_sequence, group.disposition));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    let support = support_group_ordinal()?;
    let committed_us = cast_commit_clock(&caster_session, cast.command_id)?;
    let expiry_ms = loop {
        events.extend(caster.take_events());
        verify_no_rat_hit(&events, rat, cast.result_server_sequence)?;
        if let Some(projection) = events.iter().find_map(|event| match event {
            SessionEvent::ActorCooldowns(delta) if delta.server_sequence > cast.result_server_sequence => Some(&delta.value),
            _ => None,
        }) {
            break verify_cooldown_projection(projection, spell.get(), support, committed_us)?;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("C17b missing Invisible spell cooldown projection".into());
        }
        caster.service_liveness(Duration::from_millis(25)).await?;
    };
    let mut expired = false;
    let expiry_deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !expired {
        expired = verify_cooldown_expiry(&events, cast.result_server_sequence, spell.get(), support, expiry_ms)?;
        if expired {
            break;
        }
        if tokio::time::Instant::now() >= expiry_deadline {
            return Err("C17b no cooldown expiry publication before the next command".into());
        }
        caster.service_liveness(Duration::from_millis(25)).await?;
        events.extend(caster.take_events());
        verify_no_rat_hit(&events, rat, cast.result_server_sequence)?;
    }
    use tokio::time::Instant;
    let initial_sent = Instant::now();
    let (initial, initial_sequence) = full_row_c17b::invisibility_sample(&mut caster).await?;
    let initial_received = Instant::now();
    let initial = initial.ok_or("C17b cast did not install Invisible")?;
    verify_timer("Invisible", u64::try_from(initial)?, 200_000, 195_000, cast_sent.elapsed())?;
    verify_no_rat_hit(&caster.take_events(), rat, cast.result_server_sequence)?;
    full_row_c17b::require_rat_stops(&mut caster, rat).await?;
    capture
        .observe(observer.service_liveness(Duration::from_millis(100)))
        .await?;
    if observer.take_events().into_iter().any(|event| matches!(event,
        SessionEvent::WorldSpatialEntities(delta) if delta.value.leave.iter().any(|entity| entity.identity == caster_ref.identity)))
        || observer.world_entities().is_none_or(|view| view.get(&caster_ref).is_none()) {
        return Err("Global parity: Invisible removed the caster from the other player's view".into());
    }
    let position = caster.world_spatial().actor_position;
    capture.observe(full_e2ef5::with_observer_liveness(
        &mut observer,
        caster_capture.observe(wait_for_combat_end_without_rat_hits(&mut caster, rat, cast.result_server_sequence)),
    )).await?;
    verdict::Harness::global().progress("c17b-combat-ended");
    let before_sent = Instant::now();
    let (before, before_sequence) = capture.observe(full_e2ef5::with_observer_liveness(
        &mut observer,
        caster_capture.observe(full_row_c17b::invisibility_sample(&mut caster)),
    )).await?;
    let before_received = Instant::now();
    verify_no_rat_hit(&caster.take_events(), rat, cast.result_server_sequence)?;
    let before = before.ok_or("C17b Invisible absent before logout")?;
    if before_sequence <= initial_sequence {
        return Err("C17b pre-logout condition sample did not advance sequence".into());
    }
    let online_min = before_sent - initial_received;
    let online_max = before_received - initial_sent;
    evidence(&format!("C17B_CLIENT_ONLINE initial_sequence={initial_sequence} before_sequence={before_sequence} initial_ms={initial} before_ms={before} online_min_us={} online_max_us={}", online_min.as_micros(), online_max.as_micros()));
    verify_elapsed_condition(initial, before, online_min, online_max)?;
    if observer.take_events().into_iter().any(|event| matches!(event,
        SessionEvent::WorldSpatialEntities(delta) if delta.value.leave.iter().any(|entity| entity.identity == caster_ref.identity)))
        || observer.world_entities().is_none_or(|view| view.get(&caster_ref).is_none()) {
        return Err("C17b caster left the observer view before logout was sent".into());
    }
    let (durable_vitals, logout_sent, logout_received, logout_sequence) =
        capture.observe(full_e2ef5::with_observer_liveness(&mut observer, caster_capture.observe(async {
            let vitals = caster.actor_vitals().ok_or("C17b logout vitals absent")?;
            let durable = *vitals;
            if durable != paid.value {
                return Err(format!("C17b pre-logout mana/Soul differed from paid cast: expected={:?} actual={durable:?}", paid.value).into());
            }
            let logout_sent = Instant::now();
            harness_support::asserted_logout(&mut caster, clients.url).await?;
            let logout_received = Instant::now();
            verify_no_rat_hit(&caster.take_events(), rat, cast.result_server_sequence)?;
            let sequence = caster.last_server_sequence();
            if sequence <= before_sequence {
                return Err(format!("C17b first logout did not advance condition sequence {before_sequence}").into());
            }
            Ok((durable, logout_sent, logout_received, sequence))
        }))).await?;
    let committed_timer = full_row_c17b::persisted_invisibility(&caster_clients, position, durable_vitals).await?;
    capture.observe(full_row_c17b::wait_visible(&mut observer, caster_ref, false)).await?;
    verdict::Harness::global().progress("c17b-logout-observed");
    // Keep the character definitely offline long enough to distinguish a
    // paused timer from one running across the admission round trips.
    capture.observe(full_e2ef5::with_observer_liveness(&mut observer, caster_capture.observe(async {
        tokio::time::sleep(std::time::Duration::from_secs(20)).await;
        Ok(())
    }))).await?;
    let login_sent = Instant::now();
    caster = capture.observe(full_e2ef5::with_observer_liveness(
        &mut observer,
        caster_capture.observe(connect_character(&caster_clients, 0xc3, 0)),
    )).await?;
    let login_received = Instant::now();
    let admission_sequence = caster.last_server_sequence();
    let relog_session = uuid_text(caster.join_snapshot().game_session_id.as_bytes());
    let admission_position = caster.world_spatial().actor_position;
    let admission_vitals = caster.actor_vitals().copied();
    let fresh_ref = own(&caster)?;
    evidence(&format!("C17B_CLIENT_ADMISSION old_session={caster_session} new_session={relog_session} old_entity={caster_ref:?} new_entity={fresh_ref:?} expected_position={position:?} actual_position={admission_position:?} expected_mana_soul={durable_vitals:?} actual_mana_soul={admission_vitals:?} sequence={admission_sequence}"));
    let after_sent = Instant::now();
    let (remaining, after_sequence) = full_row_c17b::invisibility_sample(&mut caster).await?;
    let after_received = Instant::now();
    let online_min = (logout_sent - before_received) + (after_sent - login_received);
    let online_max = (logout_received - before_sent) + (after_received - login_sent);
    let offline_min = login_sent - logout_received;
    let remaining = remaining.ok_or("C17b Invisible missing after relog")?;
    evidence(&format!("C17B_CLIENT_CONDITION before_sequence={before_sequence} logout_sequence={logout_sequence} admission_sequence={admission_sequence} after_sequence={after_sequence} before_ms={before} after_ms={remaining} online_min_us={} online_max_us={} offline_min_us={}", online_min.as_micros(), online_max.as_micros(), offline_min.as_micros()));
    verify_condition_pause(before, remaining, online_min, online_max, offline_min)?;
    if full_row_c17b::persisted_invisibility(&caster_clients, position, durable_vitals).await? != committed_timer
        || !(remaining..=before).contains(&committed_timer)
    {
        return Err("C17b client Invisible timer disagrees with committed readback".into());
    }
    if caster_session == relog_session || fresh_ref == caster_ref
        || admission_position != position || admission_vitals != Some(durable_vitals)
        || after_sequence <= admission_sequence {
        return Err("C17b relog admission state mismatch; see C17B_CLIENT_ADMISSION".into());
    }
    capture.observe(full_row_c17b::wait_visible(&mut observer, fresh_ref, true)).await?;
    evidence(&format!(
        "C17B_CLIENT_RELOG fresh_session=true paid_mana={} invisible_before_ms={initial} remaining_ms={remaining}",
        paid.value.mana
    ));
    harness_support::asserted_logout(&mut caster, clients.url).await?;
    harness_support::asserted_logout(&mut observer, clients.url).await?;
    Ok(())
}

fn write_capture(
    clients: &SeamClients<'_>,
    caster_ref: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
    cast: &oteryn_dev_client::CastOutcome,
    frames: &[Vec<u8>],
    caster_session: String,
    observer_sequence: u64,
    observer_session: String,
    received: Vec<Vec<u8>>,
    commands: Vec<Vec<u8>>,
) -> TestResult {
    use oteryn_protocol_oteryn::{decode_command_result, decode_wire_envelope};
    let [frame] = frames else {
        return Err("C17b expected one original cast reply".into());
    };
    let frame = decode_wire_envelope(frame)?;
    let reply = decode_command_result(frame.payload())?;
    if reply.command_id != cast.command_id
        || reply.status != cast.status
        || frame.server_sequence() != cast.result_server_sequence
    {
        return Err("C17b original cast reply correlation mismatch".into());
    }
    let root = std::path::PathBuf::from(required("E2E_ALL_CAPTURE_DIR")?);
    let run = root
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("C17b invalid capture directory")?;
    let metadata = serde_json::json!({
        "run": run, "caster": caster_session, "observer": observer_session,
        "cast_command": cast.command_id, "cast_sequence": cast.result_server_sequence,
        "observer_sequence": observer_sequence, "identity": caster_ref.identity,
        "generation": caster_ref.generation, "observer_character": clients.characters[0],
        "received": received, "commands": commands,
    });
    use sha2::{Digest as _, Sha256};
    for (name, bytes) in [
        ("c17b-cast.bin", frames[0].as_slice()),
        ("c17b-expected.json", &serde_json::to_vec(&metadata)?),
    ] {
        use std::io::Write as _;
        let mut output = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(root.join(name))?;
        output.write_all(bytes)?;
        let digest = Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        evidence(&format!("C17B_CAPTURE run={run} file={name} sha256={digest}"));
    }
    verdict::Harness::global().progress("c17b-capture-written");
    Ok(())
}

fn verify_no_rat_hit(events: &[SessionEvent], rat: oteryn_dev_client::EntityRef, after: u64) -> TestResult {
    use oteryn_protocol_oteryn::analyser::{AnalyserDamageSource, AnalyserFact};
    for event in events {
        if let SessionEvent::AnalyserAttributedFacts(delta) = event
            && delta.server_sequence > after
            && delta.value.iter().any(|event| event.attacker == Some(rat) &&
                matches!(event.fact, AnalyserFact::DamageInput { source: AnalyserDamageSource::Creature(_), .. }))
        {
            return Err(format!("C17b exact Rat damaged the invisible caster at sequence={}", delta.server_sequence).into());
        }
    }
    Ok(())
}

async fn wait_for_combat_end_without_rat_hits(
    caster: &mut DevClientSession,
    rat: oteryn_dev_client::EntityRef,
    after: u64,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(75);
    loop {
        verify_no_rat_hit(&caster.take_events(), rat, after)?;
        let combat = caster.session_mut().combat_state().ok_or("C17b combat state absent before logout")?;
        if !combat.in_fight {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("C17b combat protection did not clear before first logout".into());
        }
        caster.service_liveness(std::time::Duration::from_millis(100)).await?;
    }
}

fn support_group_ordinal() -> TestResult<u32> {
    let document: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../tools/content-schema/spell-authoring/cooldown-groups.json"
    ))?;
    let index = document["groups"].as_array()
        .and_then(|groups| groups.iter().position(|group| group["key"] == "support"))
        .ok_or("C17b Support cooldown group missing from the wire catalogue")?;
    Ok(u32::try_from(index + 1)?)
}

fn cast_commit_clock(session: &str, command: u64) -> TestResult<u64> {
    let path = required("NODE_BOOT_CAST_EVIDENCE_LOG")?;
    let session = session.replace('-', "");
    let prefix = format!("SEAM_EVIDENCE c17b_cast_clock session={session} command={command} committed_us=");
    let log = std::fs::read_to_string(path)?;
    let mut matches = log.lines().filter_map(|line| line.strip_prefix(&prefix));
    let stamp = matches.next().ok_or("C17b missing authoritative cast commit clock")?.parse()?;
    if matches.next().is_some() {
        return Err("C17b duplicate authoritative cast commit clock".into());
    }
    Ok(stamp)
}

fn verify_cooldown_projection(
    projection: &oteryn_protocol_oteryn::presentation::ActorCooldowns,
    spell: u32,
    support: u32,
    committed_us: u64,
) -> TestResult<u64> {
    use oteryn_protocol_oteryn::presentation::ActorCooldownKind;
    let expiry = |kind, id| projection.entries.iter()
        .find(|entry| entry.kind == kind && entry.id == id)
        .map(|entry| entry.expires_at_ms)
        .ok_or("C17b spell or Support cooldown projection missing");
    let spell_expiry = expiry(ActorCooldownKind::Spell, spell)?;
    let support_expiry = expiry(ActorCooldownKind::Group, support)?;
    // Global Invisible has a 2-second spell cooldown and a 2-second Support
    // cooldown (https://tibia.fandom.com/wiki/Invisible).
    let expected = committed_us.checked_add(2_000_000)
        .ok_or("C17b cooldown deadline overflow")?.div_ceil(1_000);
    if spell_expiry != expected || support_expiry != expected
        || projection.server_now_ms < committed_us / 1_000
        || projection.server_now_ms >= expected
    {
        return Err(format!("C17b wrong cooldown at server_now_ms={} commit_us={committed_us} expected={expected} spell={spell_expiry} support={support_expiry}", projection.server_now_ms).into());
    }
    Ok(spell_expiry)
}

fn verify_cooldown_expiry(
    events: &[SessionEvent],
    cast_sequence: u64,
    spell: u32,
    support: u32,
    expiry_ms: u64,
) -> TestResult<bool> {
    use oteryn_protocol_oteryn::presentation::ActorCooldownKind;
    let mut expired = false;
    for event in events {
        let SessionEvent::ActorCooldowns(delta) = event else { continue };
        if delta.server_sequence <= cast_sequence {
            continue;
        }
        let retained = delta.value.entries.iter().filter(|entry| {
            matches!(entry.kind, ActorCooldownKind::Spell) && entry.id == spell
                || matches!(entry.kind, ActorCooldownKind::Group) && entry.id == support
        }).collect::<Vec<_>>();
        // Protocol truncates server_now_ms and rounds the deadline up.
        if delta.value.server_now_ms >= expiry_ms {
            if !retained.is_empty() {
                return Err(format!("C17b cooldown retained after deadline: {delta:?}").into());
            }
            expired = true;
        } else if expired
            || retained.len() != 2
            || retained.iter().any(|entry| entry.expires_at_ms != expiry_ms)
        {
            return Err(format!("C17b cooldown removed or changed before deadline: {delta:?}").into());
        }
    }
    Ok(expired)
}

fn verify_timer(label: &str, remaining: u64, duration: u64, floor: u64, elapsed: std::time::Duration) -> TestResult {
    let elapsed_ms = u64::try_from(elapsed.as_micros().div_ceil(1_000))?;
    let min = floor.max(duration.saturating_sub(elapsed_ms));
    if !(min..=duration).contains(&remaining) {
        return Err(format!("C17b {label} remaining={remaining}ms expected={min}..={duration}ms cast_elapsed={elapsed_ms}ms").into());
    }
    Ok(())
}

fn verify_cast_cost(
    before: oteryn_protocol_oteryn::actor_spell::ActorVitals,
    after: oteryn_protocol_oteryn::actor_spell::ActorVitals,
) -> TestResult {
    if before.mana.checked_sub(440) != Some(after.mana)
        || (oteryn_protocol_oteryn::actor_spell::ActorVitals { mana: before.mana, ..after }) != before
    {
        return Err(format!("C17b incorrect cast cost mana={}->{} soul={}->{}", before.mana, after.mana, before.soul, after.soul).into());
    }
    Ok(())
}

fn verify_elapsed_condition(
    before: i64,
    after: i64,
    online_min: std::time::Duration,
    online_max: std::time::Duration,
) -> TestResult {
    let min_ms = i64::try_from(online_min.as_millis())?.saturating_sub(1).max(0);
    let max_ms = i64::try_from(online_max.as_micros().div_ceil(1_000))? + 1;
    let lost = before.checked_sub(after).ok_or("C17b online condition time overflow")?;
    if after <= 0 || lost <= 0 || !(min_ms..=max_ms).contains(&lost) {
        return Err(format!("C17b online timer lost {lost} ms with expected elapsed {min_ms}..={max_ms} ms").into());
    }
    Ok(())
}

fn verify_condition_pause(
    before: i64,
    after: i64,
    online_min: std::time::Duration,
    online_max: std::time::Duration,
    offline_min: std::time::Duration,
) -> TestResult {
    // The status response quantizes the owner clock to whole milliseconds.
    let min_ms = i64::try_from(online_min.as_millis())?.saturating_sub(1).max(0);
    let max_ms = i64::try_from(online_max.as_micros().div_ceil(1_000))? + 1;
    if i64::try_from(offline_min.as_millis())? <= max_ms - min_ms {
        return Err("C17b offline interval cannot distinguish a running clock from a paused clock".into());
    }
    let lost = before.checked_sub(after).ok_or("C17b condition time overflow")?;
    if lost > max_ms {
        return Err(format!("BLOCKER-SERVER C17b condition lost {lost} ms with at most {max_ms} ms online").into());
    }
    if after <= 0 || lost < min_ms {
        return Err(format!("C17b condition lost {lost} ms with at least {min_ms} ms online").into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn initial_timers_reject_shortened_lifetimes_and_missing_support() -> TestResult {
        use oteryn_protocol_oteryn::presentation::{ActorCooldown, ActorCooldownKind, ActorCooldowns};
        let elapsed = Duration::from_millis(50);
        let mut observation = ActorCooldowns {
            server_now_ms: 1_487, rtt_ms: None,
            entries: vec![ActorCooldown { kind: ActorCooldownKind::Spell, id: 1, expires_at_ms: 2_980 }],
        };
        assert!(verify_cooldown_projection(&observation, 1, 3, 980_000).is_err());
        observation.entries.push(ActorCooldown { kind: ActorCooldownKind::Group, id: 3, expires_at_ms: 2_980 });
        verify_cooldown_projection(&observation, 1, 3, 980_000)?;
        observation.entries[1].expires_at_ms = 2_979;
        assert!(verify_cooldown_projection(&observation, 1, 3, 980_000).is_err());
        assert!(verify_timer("Invisible", 196_000, 200_000, 195_000, elapsed).is_err());
        Ok(())
    }

    #[test]
    fn cast_cost_rejects_a_soul_debit_alongside_correct_mana() -> TestResult {
        use oteryn_protocol_oteryn::actor_spell::ActorVitals;
        let before = ActorVitals {
            health: 320, max_health: 320, mana: 850, max_mana: 850,
            soul: 100, harmony: 0, serene: false,
        };
        let paid = ActorVitals { mana: 410, ..before };
        verify_cast_cost(before, paid)?;
        assert!(verify_cast_cost(before, ActorVitals { soul: 99, ..paid }).is_err());
        Ok(())
    }

    #[test]
    fn online_condition_rejects_a_frozen_or_accelerated_timer() -> TestResult {
        let min = Duration::from_secs(30);
        let max = Duration::from_secs(31);
        verify_elapsed_condition(198_000, 167_500, min, max)?;
        assert!(verify_elapsed_condition(198_000, 198_000, min, max).is_err());
        assert!(verify_elapsed_condition(198_000, 155_000, min, max).is_err());
        Ok(())
    }

    #[test]
    fn condition_pause_rejects_offline_decay_and_a_reset() -> TestResult {
        let min = Duration::from_secs(2);
        let max = Duration::from_secs(3);
        let offline = Duration::from_secs(10);
        verify_condition_pause(198_000, 195_500, min, max, offline)?;
        assert!(verify_condition_pause(198_000, 185_500, min, max, offline).is_err());
        assert!(verify_condition_pause(198_000, 200_000, min, max, offline).is_err());
        assert!(verify_condition_pause(198_000, 195_500, min, max, Duration::from_secs(1)).is_err());
        Ok(())
    }
}
