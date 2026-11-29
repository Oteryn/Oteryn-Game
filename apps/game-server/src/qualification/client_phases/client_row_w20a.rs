//! W20a captures the original server frames from one natural World clock session.
use super::*;
use oteryn_dev_client::SessionEvent;
use oteryn_protocol_oteryn::world_clock::{
    CAPABILITY_WORLD_LIGHT_V1, STATE_DOMAIN_WORLD_CLOCK, decode_world_clock,
};

// Global Time: 2.5 real minutes per Tibian hour. WORLD-INTERACTION-0 §11
// pins the UTC epoch and the wire light curve and publication policy.
const TIBIAN_MINUTE_MS: u64 = 2_500;
const CLOCK_DELTA_WAIT: Duration = Duration::from_secs(165);
// Both natural transitions occur within one real hour. Allow for admission and logout.
const JOURNEY_WAIT: Duration = Duration::from_secs(62 * 60);
const DAWN: u64 = 900_000;
const SUNSET: u64 = 2_625_000;

fn capture(name: &str, bytes: &[u8]) -> TestResult {
    use std::io::Write;

    let Some(root) = std::env::var_os("NODE_BOOT_W20A_CAPTURE_DIR")
        .or_else(|| std::env::var_os("E2E_ALL_CAPTURE_DIR"))
    else {
        return Err("step=capture directory missing".into());
    };
    std::fs::File::create_new(Path::new(&root).join(name))?.write_all(bytes)?;
    Ok(())
}

fn advances_revision(previous: u64, base: u64, next: u64) -> bool {
    base == previous && next > previous
}

// Independent expectations from WORLD-INTERACTION-0 §11.3.
fn expected_light(minute: u16) -> u8 {
    match minute {
        360..480 => (40 + 7 * ((minute - 360) / 4 + 1)).min(250) as u8,
        480..1050 => 250,
        1050..1170 => (250_u16.saturating_sub(7 * ((minute - 1050) / 4 + 1))).max(40) as u8,
        _ => 40,
    }
}

fn clock_minute(utc_ms: u64) -> u16 {
    ((utc_ms / TIBIAN_MINUTE_MS) % 1_440) as u16
}

// WORLDINT0-RL-19 bounds the normalized World clock against deployment UTC.
const CLOCK_SKEW_MS: u64 = 1_000;
const PUBLICATION_INTERVAL_MS: u64 = 10_000;
const HOUR_MS: u64 = 3_600_000;

fn phase_matches(wall: u64, owner: u64) -> bool {
    wall.abs_diff(owner) <= CLOCK_SKEW_MS
}

fn publication_due(previous_ms: u64, previous_minute: u16, now: u64) -> bool {
    let minute = clock_minute(now);
    now.saturating_sub(previous_ms) >= PUBLICATION_INTERVAL_MS
        && (minute / 60 != previous_minute / 60
            || expected_light(minute) != expected_light(previous_minute))
}

fn first_due(previous_ms: u64, minute: u16) -> u64 {
    let mut candidate = previous_ms + PUBLICATION_INTERVAL_MS;
    while !publication_due(previous_ms, minute, candidate) {
        candidate = (candidate / TIBIAN_MINUTE_MS + 1) * TIBIAN_MINUTE_MS;
    }
    candidate
}

fn first_due_light_matches(before: u64, minute: u16, now: u64) -> bool {
    let due = first_due(before, minute);
    now < due + PUBLICATION_INTERVAL_MS
        && expected_light(clock_minute(due)) == expected_light(clock_minute(now))
}

fn verify_clock_samples(session: &str, samples: &[(u64, u16, u8)]) -> TestResult {
    use std::io::BufRead;
    let log = std::fs::File::open(required("NODE_BOOT_ASSERTED_LOGOUT_LOG")?)?;
    let mut samples = samples.iter().peekable();
    let mut previous = None;
    for line in std::io::BufReader::new(log).lines() {
        let line = line?;
        let field = |name: &str| {
            line.split_whitespace().find_map(|word| {
                let (key, value) = word.split_once('=')?;
                (key == name).then_some(value)
            })
        };
        if field("event") != Some("w20a_clock_sample") || field("session") != Some(session) {
            continue;
        }
        // The diagnostic emitter samples host SystemTime independently of the World owner.
        let wall = field("ts")
            .ok_or("clock evidence missing host UTC")?
            .parse()?;
        let owner = field("utc_ms")
            .ok_or("clock evidence missing owner UTC")?
            .parse()?;
        if !phase_matches(wall, owner) {
            return Err(format!("W20a clock phase or rate disagrees with host UTC: {line}").into());
        }
        let revision = field("revision").ok_or("clock evidence missing revision")?;
        if let Some((before, minute)) = previous {
            let due = publication_due(before, minute, owner);
            if due == (revision == "none")
                || (due && !first_due_light_matches(before, minute, owner))
            {
                return Err(format!(
                    "W20a missed or unexpected clock publication due={due}: {line}"
                )
                .into());
            }
            if revision == "none" {
                continue;
            }
        }
        let Some(&(expected_revision, minute, light)) = samples.next() else {
            return Err(format!("W20a unobserved publication: {line}").into());
        };
        if revision.parse::<u64>()? != expected_revision
            || clock_minute(owner) != minute
            || expected_light(minute) != light
        {
            return Err(format!("W20a wire clock differs from UTC evidence: {line}").into());
        }
        evidence(&format!(
            "W20A_CLOCK_MATCH minute={minute} light={light} {line}"
        ));
        previous = Some((owner, minute));
        if samples.peek().is_none() {
            return Ok(());
        }
    }
    Err("W20a missing UTC evidence for captured clock publications".into())
}

fn transition_wait(utc_ms: u64, transition: u64) -> Duration {
    // Reserve sufficient time to admit before the first twilight step.
    let phase = utc_ms % HOUR_MS;
    let until = (transition + HOUR_MS - phase) % HOUR_MS;
    Duration::from_millis(if until < 20_000 {
        until + HOUR_MS - 60_000
    } else {
        until.saturating_sub(60_000)
    })
}

async fn journey(
    clients: &SeamClients<'_>,
    dawn: bool,
) -> TestResult<(oteryn_dev_client::DevClientSession, String, String)> {
    let mut client = connect_world(clients, 0x96).await?;
    if !client
        .selected_capabilities()
        .contains(&CAPABILITY_WORLD_LIGHT_V1)
    {
        return Err("step=admission world light capability 19 not selected".into());
    }
    let snapshot = client
        .session_mut()
        .gated_snapshot(STATE_DOMAIN_WORLD_CLOCK)
        .ok_or("step=snapshot domain 18 absent")?;
    let (snapshot_revision, snapshot_payload) = (snapshot.revision, snapshot.payload.clone());
    let first = decode_world_clock(&snapshot_payload)
        .map_err(|error| format!("step=snapshot decode {error:?}"))?;
    if first.light_color != 215
        || first.tibian_minute >= 1_440
        || first.light_level != expected_light(first.tibian_minute)
    {
        return Err(format!("step=snapshot clock={first:?}").into());
    }
    if (dawn && !(300..360).contains(&first.tibian_minute))
        || (!dawn && !(990..1050).contains(&first.tibian_minute))
    {
        return Err(format!("admission did not precede the selected transition: {first:?}").into());
    }
    let mut expected = format!(
        "snapshot_revision={snapshot_revision}\nsnapshot={}:{}:{}\n",
        first.tibian_minute, first.light_level, first.light_color
    );
    let mut previous = snapshot_revision;
    let mut last = first;
    let mut pending = std::collections::VecDeque::new();
    let mut samples = vec![(snapshot_revision, first.tibian_minute, first.light_level)];
    let mut step = 1;
    let mut light_changes = 0;
    loop {
        let deadline = tokio::time::Instant::now() + CLOCK_DELTA_WAIT;
        verdict::Harness::global().bounded_wait(deadline, "world-clock-delta");
        let delta = loop {
            if let Some(delta) = pending.pop_front() {
                break delta;
            }
            let remaining = deadline
                .checked_duration_since(tokio::time::Instant::now())
                .ok_or_else(|| format!("step=delta{step} timeout"))?;
            pending.extend(
                client
                    .wait_for_events(remaining)
                    .await?
                    .into_iter()
                    .filter_map(|event| match event {
                        SessionEvent::WorldClock(delta) => Some(delta),
                        _ => None,
                    }),
            );
        };
        let clock = delta.value;
        if !advances_revision(previous, delta.base_revision, delta.new_revision)
            || clock.light_color != 215
            || clock.tibian_minute >= 1_440
            || clock.tibian_minute == last.tibian_minute
            || clock.light_level != expected_light(clock.tibian_minute)
        {
            return Err(format!(
                "step=delta{step} base={} new={} clock={clock:?}",
                delta.base_revision, delta.new_revision
            )
            .into());
        }
        expected.push_str(&format!(
            "delta{step}={}:{}:{}\ndelta{step}_sequence={}\ndelta{step}_base={}\ndelta{step}_new={}\n",
            clock.tibian_minute, clock.light_level, clock.light_color, delta.server_sequence, delta.base_revision, delta.new_revision
        ));
        previous = delta.new_revision;
        light_changes += u32::from(clock.light_level != last.light_level);
        last = clock;
        samples.push((previous, last.tibian_minute, last.light_level));
        if light_changes >= 2 && last.light_level != first.light_level && pending.is_empty() {
            break;
        }
        step += 1;
    }

    verify_clock_samples(
        &uuid_text(client.join_snapshot().game_session_id.as_bytes()),
        &samples,
    )?;
    expected.push_str(&format!("delta_count={step}\n"));
    Ok((
        client,
        expected,
        format!(
            "minute={}..{} light={}",
            first.tibian_minute, last.tibian_minute, last.light_level
        ),
    ))
}

async fn capture_transition(clients: &SeamClients<'_>, dawn: bool) -> TestResult<String> {
    let (result, transcript) = oteryn_dev_client::native_session::capture_inbound_frames(async {
        let (mut client, mut expected, observed) = journey(clients, dawn).await?;
        let (sequence, probe) = client.session_mut().frame_marker();
        expected.push_str(&format!(
            "logout_sequence={sequence}\nlogout_probe={probe}\n"
        ));
        harness_support::asserted_logout(&mut client, clients.url).await?;
        for event in client.take_events() {
            if matches!(
                event,
                SessionEvent::WorldClock(_)
                    | SessionEvent::Inventory(_)
                    | SessionEvent::ContainerViews(_)
                    | SessionEvent::OpenContainer(_)
            ) {
                return Err(format!("unexpected event through W20a logout: {event:?}").into());
            }
        }
        Ok::<_, Box<dyn std::error::Error>>((expected, observed))
    })
    .await;
    let (expected, observed) = result?;
    let phase = if dawn { "dawn" } else { "sunset" };
    capture(&format!("w20a-{phase}-inbound.bin"), &transcript)?;
    capture(&format!("w20a-{phase}-expected.txt"), expected.as_bytes())?;
    Ok(observed)
}

async fn capture_journey(clients: &SeamClients<'_>) -> TestResult<String> {
    fn utc_ms() -> TestResult<u64> {
        Ok(std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_millis()
            .try_into()?)
    }

    let now = utc_ms()?;
    let mut transitions = [DAWN, SUNSET];
    transitions.sort_by_key(|transition| transition_wait(now, *transition));
    let mut observed = Vec::new();
    for transition in transitions {
        let admission = tokio::time::Instant::now() + transition_wait(utc_ms()?, transition);
        verdict::Harness::global().bounded_wait(admission, "world-clock-admission");
        tokio::time::sleep_until(admission).await;
        observed.push(capture_transition(clients, transition == DAWN).await?);
    }
    Ok(observed.join(","))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    evidence("W20A_CAPTURE_STARTED");
    match verdict::indexed_timeout(JOURNEY_WAIT, verdict::observe(capture_journey(clients))).await {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_all scenario=W20a.client status=CAPTURED evidence={observed}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=W20a.client status=FAIL evidence={}",
            error.to_string().replace(' ', "_")
        )),
        Err(_) => evidence("e2e_all scenario=W20a.client status=FAIL evidence=timeout"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_oracle_rejects_backward_and_oversized_steps_and_checks_transitions() {
        assert_eq!(clock_minute(899_999), 359);
        assert_eq!(clock_minute(900_000), 360);
        assert_eq!(clock_minute(3_600_000), 0);
        for (minute, level) in [
            (359, 40),
            (360, 47),
            (480, 250),
            (1049, 250),
            (1050, 243),
            (1170, 40),
        ] {
            assert_eq!(expected_light(minute), level);
        }
    }

    #[test]
    fn clock_oracle_rejects_shifted_and_double_rate_owners() {
        assert!(phase_matches(2_400_000, 2_400_000));
        assert!(!phase_matches(2_400_000, 2_550_000));
        assert!(!phase_matches(2_475_000, 2_550_000));
    }

    #[test]
    fn clock_oracle_requires_sunset_before_the_next_hour() {
        let before = 1020 * TIBIAN_MINUTE_MS;
        assert!(!publication_due(before, 1020, 1050 * TIBIAN_MINUTE_MS - 1));
        assert!(publication_due(before, 1020, 1050 * TIBIAN_MINUTE_MS));
        assert_eq!(first_due(before, 1020), 1050 * TIBIAN_MINUTE_MS);
        assert!(1080 * TIBIAN_MINUTE_MS >= first_due(before, 1020) + PUBLICATION_INTERVAL_MS);
        let sunset = 1050 * TIBIAN_MINUTE_MS;
        assert!(!publication_due(sunset, 1050, sunset + 9_999));
        assert!(publication_due(sunset, 1050, sunset + 10_000));
    }

    #[test]
    fn rejects_skipping_first_eligible_light_level() {
        let before = 1051 * TIBIAN_MINUTE_MS;
        assert_eq!(expected_light(1055), 236);
        assert!(first_due_light_matches(
            before,
            1051,
            1055 * TIBIAN_MINUTE_MS
        ));
        assert!(!first_due_light_matches(
            before,
            1051,
            1058 * TIBIAN_MINUTE_MS
        ));
    }

    #[test]
    fn journey_regression_rejects_reversed_capture_revisions() {
        assert!(advances_revision(7, 7, 8));
        assert!(!advances_revision(7, 6, 8));
        assert!(!advances_revision(7, 7, 7));
        assert!(!advances_revision(7, 7, 6));
    }
}
