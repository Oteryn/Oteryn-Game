//! N07c replay: the analyser facts the server pushed for a real kill, delivered as
//! legacy or attributed session events through the production client path (`Outbox::push` to `reduce` in
//! `protocol.rs`, then `oteryn_client_ui::analyser::protocol::apply`) and projected per tool by
//! the shipped analyser selector and panel. Live capture retains the original analyser payloads.
//! Attacker identities are preserved; combat-context/flash coverage is not claimed.
use crate::play::play_channel;
use oteryn_client_ui::analyser::Tool;
use oteryn_protocol_oteryn::damage_element::DamageElement;
use oteryn_session::{
    AppliedDelta, SessionEvent,
    analyser_transport::{AnalyserDamageSource, AnalyserFact},
};
use std::num::NonZeroU32;

type Error = Box<dyn std::error::Error>;

fn captured() -> Result<String, Error> {
    let root =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("live N07c capture directory required")?;
    Ok(std::fs::read_to_string(
        std::path::Path::new(&root).join("n07c-expected.txt"),
    )?)
}

fn value<'a>(expected: &'a str, key: &str) -> Result<&'a str, Error> {
    let prefix = format!("{key}=");
    let mut values = expected
        .lines()
        .filter_map(|line| line.strip_prefix(&prefix));
    let found = values
        .next()
        .ok_or_else(|| format!("expected capture line {key} absent"))?;
    if values.next().is_some() {
        return Err(format!("duplicate capture line {key}").into());
    }
    Ok(found)
}

fn captured_events(e: &str) -> Result<Vec<SessionEvent>, Error> {
    let selected: bool = value(e, "attribution_selected")?.parse()?;
    if value(e, "capture_kind")? != "raw-analyser-v1" {
        return Err("unknown analyser capture encoding".into());
    }
    let count: usize = value(e, "event_count")?.parse()?;
    if count == 0 {
        return Err("empty analyser event capture".into());
    }
    if e.lines()
        .filter(|line| line.starts_with("event_") && !line.starts_with("event_count="))
        .count()
        != count
    {
        return Err("analyser event count differs from the capture".into());
    }
    let mut previous = None;
    (0..count)
        .map(|index| {
            let fields: Vec<_> = value(e, &format!("event_{index}"))?.split(' ').collect();
            let [kind, sequence, base, revision, facts] = fields.as_slice() else {
                return Err("invalid analyser event metadata".into());
            };
            if facts.is_empty() || facts.len() % 2 != 0 || !facts.is_ascii() {
                return Err("invalid analyser hex".into());
            }
            let bytes = (0..facts.len())
                .step_by(2)
                .map(|at| u8::from_str_radix(&facts[at..at + 2], 16))
                .collect::<Result<Vec<_>, _>>()?;
            let server_sequence = sequence.parse()?;
            let base_revision = base.parse()?;
            let new_revision = revision.parse()?;
            if server_sequence == 0 || new_revision <= base_revision {
                return Err("invalid analyser event revisions".into());
            }
            if let Some((last_sequence, last_revision)) = previous
                && (server_sequence <= last_sequence || base_revision != last_revision)
            {
                return Err("discontinuous analyser event stream".into());
            }
            previous = Some((server_sequence, new_revision));
            use oteryn_session::analyser_transport::{
                decode_analyser_facts, decode_attributed_analyser_facts,
            };
            match (*kind, selected) {
                ("attributed", true) => Ok(SessionEvent::AnalyserAttributedFacts(AppliedDelta {
                    server_sequence,
                    base_revision,
                    new_revision,
                    value: decode_attributed_analyser_facts(&bytes)
                        .map_err(|error| format!("{error:?}"))?,
                })),
                ("legacy", false) => Ok(SessionEvent::AnalyserFacts(AppliedDelta {
                    server_sequence,
                    base_revision,
                    new_revision,
                    value: decode_analyser_facts(&bytes).map_err(|error| format!("{error:?}"))?,
                })),
                _ => Err("analyser event kind disagrees with negotiated selection".into()),
            }
        })
        .collect()
}

fn check_live_phases(capture: &str) -> Result<(), Error> {
    use oteryn_protocol_oteryn::{actor_spell, world_spatial_entities as entities};
    let payload = |key| -> Result<Vec<u8>, Error> {
        let hex = value(capture, key)?;
        if hex.is_empty() || hex.len() % 2 != 0 || !hex.is_ascii() {
            return Err(format!("N07c invalid {key}").into());
        }
        (0..hex.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).map_err(Into::into))
            .collect()
    };
    let approach_sequence: u64 = value(capture, "approach_sequence")?.parse()?;
    let combat_start: u64 = value(capture, "sequence_before")?.parse()?;
    assert!(approach_sequence > 0 && approach_sequence < combat_start);
    let selected = value(capture, "approach_capabilities")?
        .split(',')
        .map(str::parse::<u32>)
        .collect::<Result<Vec<_>, _>>()?;
    let (approach, _, _) = entities::decode_world_spatial_entities_delta_with_sidecar(
        &payload("approach_payload")?,
        entities::EntityFields::selected(&selected),
    )
    .map_err(|error| format!("N07c approach decode: {error:?}"))?;
    let pos = approach.actor_position;
    assert_eq!(
        format!("{},{},{}", pos.x, pos.y, pos.floor),
        value(capture, "approach_position")?
    );
    let original = value(capture, "session")?;
    let recovered = value(capture, "recovery_session")?.replace('-', "");
    assert!(recovered.len() == 32 && recovered.bytes().all(|byte| byte.is_ascii_hexdigit()));
    assert_ne!(original, recovered);
    let vitals = actor_spell::decode_actor_vitals(&payload("recovery_payload")?)
        .map_err(|error| format!("N07c recovery decode: {error:?}"))?;
    assert!(vitals.health > 0 && vitals.health <= vitals.max_health);
    assert_eq!(
        vitals.health.to_string(),
        value(capture, "recovery_health")?
    );
    Ok(())
}

#[test]
#[ignore = "requires this run’s live N07c capture"]
fn e2e_n07c_replays_kill_facts_into_the_analyser_selector() -> Result<(), Error> {
    let e = captured()?;
    check_live_phases(&e)?;
    let lines: Vec<&str> = value(&e, "facts")?
        .split('|')
        .filter(|l| !l.is_empty())
        .collect();
    let events = captured_events(&e)?;
    let dropped: u64 = lines
        .iter()
        .filter_map(|line| line.strip_prefix("dropped "))
        .map(str::parse::<u64>)
        .sum::<Result<_, _>>()?;
    let (kills, raw, gained) = (
        value(&e, "kills")?,
        value(&e, "raw_xp")?,
        value(&e, "gained_xp")?,
    );
    let (gold, items) = (value(&e, "gold")?, value(&e, "loot_items")?);

    let total = |prefix: &str| -> Result<u64, Error> {
        lines
            .iter()
            .filter_map(|line| line.strip_prefix(prefix))
            .map(str::parse::<u64>)
            .try_fold(0u64, |sum, value| {
                sum.checked_add(value?)
                    .ok_or_else(|| "analyser total overflow".into())
            })
    };
    let damage = total("damage ")?;
    let received = total("received ")?;
    let healing = total("healing ")?;
    assert!(received > 0 && healing > 0);
    assert_eq!((kills, raw, gained, damage), ("1", "5", "10", 20));
    assert!(gold.parse::<u64>()? > 0 && items.parse::<u64>()? > 0);

    let (link, _, outbox) = play_channel();
    outbox.analyser_initialize(true);
    // Decode the retained live payloads before delivering them to the shipped client reducer.
    outbox.push(events.clone());
    link.analyser_open();
    let panel = link.analyser_panel();
    assert_eq!(panel.kills.to_string(), kills);
    assert_eq!(panel.raw_xp.to_string(), raw);
    assert_eq!(panel.gained_xp.to_string(), gained);
    assert_eq!(panel.gold.to_string(), gold);
    assert_eq!(panel.loot_items.to_string(), items);
    assert_eq!(panel.dropped, dropped);
    assert_eq!(panel.damage, damage);
    assert_eq!(panel.received, received);
    assert_eq!(panel.healing, healing);

    let select = |tool: Tool| {
        assert!(link.analyser_select(tool.key()));
        link.analyser_text()
    };
    // Each tool shows its title, its totals line and the dropped-facts warning.
    let shows = |text: &str, title: &str, line: &str, warned: bool| {
        let warning = format!("\r\nSession feed incomplete: {dropped} fact(s) dropped");
        text.starts_with(&format!("{title}\r\n"))
            && text.contains(&format!("\r\n{line}"))
            && (text.ends_with(&warning) == warned)
            && (warned || !text.contains("Session feed incomplete"))
    };
    let experience = select(Tool::Experience);
    let line = format!("Experience: {raw} raw / {gained} gained\r\n");
    assert!(
        shows(&experience, "XP Analyser", &line, dropped > 0),
        "{experience}"
    );
    let hunting = select(Tool::Hunting);
    let line = format!("Kills: {kills}\r\n");
    assert!(
        shows(&hunting, "Hunting analyser", &line, dropped > 0),
        "{hunting}"
    );
    let loot = select(Tool::Loot);
    let line = format!("Gold: {gold} | Looted items: {items}");
    assert!(shows(&loot, "Loot Analyser", &line, dropped > 0), "{loot}");
    // Reset session (index 7) preserves the independent Loot report.
    select(Tool::Session);
    link.analyser_reset();
    assert_eq!(link.analyser_panel().gold, 0);
    let preserved = select(Tool::Loot);
    assert!(
        shows(&preserved, "Loot Analyser", &line, dropped > 0),
        "{preserved}"
    );
    // The Loot window's own Reset clears its totals and warning, keeping its selection.
    link.analyser_reset();
    let reset = link.analyser_text();
    assert!(
        shows(&reset, "Loot Analyser", "Gold: 0 | Looted items: 0", false),
        "{reset}"
    );
    assert_eq!(link.analyser_panel().tool, Tool::Loot);

    // Facts after the session ended are ignored: the panel is unselected and stays empty.
    outbox.logged_out();
    outbox.push(events);
    let panel = link.analyser_panel();
    assert!(!panel.selected);
    assert_eq!(
        (panel.kills, panel.raw_xp, panel.gold, panel.dropped),
        (0, 0, 0, 0)
    );
    Ok(())
}

#[test]
fn attributed_capture_retains_attacker_and_requires_selection() -> Result<(), Error> {
    use oteryn_session::analyser_transport::encode_attributed_analyser_fact;
    let attacker = oteryn_protocol_oteryn::world_spatial_entities::EntityRef {
        identity: [7; oteryn_protocol_oteryn::world_spatial_entities::ENTITY_IDENTITY_BYTES],
        generation: 9,
    };
    let fact = AnalyserFact::DamageInput {
        value: NonZeroU32::MIN,
        element: DamageElement::Physical,
        source: AnalyserDamageSource::Player,
    };
    // Local codec regression; no bytes or metadata are written into a live capture.
    let bytes = encode_attributed_analyser_fact(&fact, Some(&attacker))
        .map_err(|error| format!("{error:?}"))?;
    let hex: String = [0x0a, u8::try_from(bytes.len())?]
        .iter()
        .chain(&bytes)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let e = format!(
        "capture_kind=raw-analyser-v1\nattribution_selected=true\nevent_count=1\nevent_0=attributed 12 3 4 {hex}\n"
    );
    let events = captured_events(&e)?;
    let [SessionEvent::AnalyserAttributedFacts(delta)] = events.as_slice() else {
        return Err("attributed event kind lost".into());
    };
    assert_eq!(
        (
            delta.server_sequence,
            delta.base_revision,
            delta.new_revision
        ),
        (12, 3, 4)
    );
    assert_eq!(delta.value.len(), 1);
    assert_eq!(delta.value[0].fact, fact);
    assert_eq!(delta.value[0].attacker, Some(attacker));
    assert!(captured_events(&e.replace("attribution_selected=true\n", "")).is_err());
    assert!(
        captured_events(&e.replace("attribution_selected=true", "attribution_selected=false"))
            .is_err()
    );
    assert!(
        captured_events(&e.replace("attribution_selected=true", "attribution_selected=unknown"))
            .is_err()
    );
    Ok(())
}

#[test]
fn capture_rejects_undeclared_and_discontinuous_events() {
    let capture = "capture_kind=raw-analyser-v1\nattribution_selected=true\nevent_count=2\n\
                   event_0=attributed 12 3 4 0a082206080110061802\n\
                   event_1=attributed 14 4 5 0a082206080110061802\n";
    assert!(captured_events(capture).is_ok());
    assert!(captured_events(&capture.replace("event_count=2", "event_count=1")).is_err());
    assert!(captured_events(&capture.replace("14 4 5", "14 5 6")).is_err());
    assert!(captured_events(&capture.replace("14 4 5", "11 4 5")).is_err());
}
