//! SCENARIO_MATRIX C03 replay coverage.
//!
//! The owning client seam is
//! `crates/client-ui/src/features/0199-cyclopedia-character/protocol.rs`:
//! `request` builds command 388 and `apply_result` consumes its raw result payload into the
//! panel text. The replay derives expected numbers from the captured server payload.

use super::{CyclopediaCharacterPanel, Intent, apply_result, panel_text, request};
use oteryn_client_runtime::{
    CommandStatus,
    cyclopedia_character::{
        CharacterTab, TabView,
        combat::{CombatStat, CombatStatUnit, CombatStats},
    },
    raw_feature::GatedCommandResult,
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// Per-field distinct fixture value, so a swapped or shifted field cannot pass.
fn fixture_value(key: CombatStat) -> i64 {
    i64::from(key as u8) * 1_013 + 7
}

fn fixture(tab: CharacterTab) -> TestResult<(Vec<u8>, String)> {
    let mut stats = CombatStats::new(tab, 1_234, 2, 3).map_err(|_| "combat stats")?;
    let mut text = format!("tab={tab:?} observed=1234 character=2 equipment=3\n");
    for key in CombatStat::for_tab(tab) {
        stats
            .set(*key, fixture_value(*key))
            .map_err(|_| "combat stat")?;
        text.push_str(&format!("{key:?}={}\n", fixture_value(*key)));
    }
    let payload = TabView::Combat(stats)
        .encode()
        .map_err(|_| "combat encoding")?;
    Ok((payload, text))
}

/// Renders the panel text a player must see for the server-observed numbers in `lines`.
fn expected_text(tab: CharacterTab, lines: &[&str]) -> TestResult<String> {
    let header = lines.first().ok_or("expected header absent")?;
    let field = |name: &str| -> TestResult<&str> {
        header
            .split_whitespace()
            .find_map(|part| part.strip_prefix(name))
            .ok_or_else(|| format!("expected header lacks {name}").into())
    };
    let mut rows = vec![
        format!("Cyclopedia character — {tab:?}, offset 0, limit 20\r\n{tab:?}"),
        format!(
            "Observed at: {} ms\nCharacter revision: {}\nEquipment revision: {}",
            field("observed=")?,
            field("character=")?,
            field("equipment=")?
        ),
    ];
    for key in CombatStat::for_tab(tab) {
        let prefix = format!("{key:?}=");
        let raw = lines
            .iter()
            .find_map(|line| line.strip_prefix(prefix.as_str()))
            .ok_or_else(|| format!("expected value for {key:?} absent"))?;
        let shown = if raw == "unavailable" {
            raw.to_owned()
        } else {
            let value: i64 = raw.parse()?;
            match key.unit() {
                CombatStatUnit::PartsPerMillion => {
                    let magnitude = value.unsigned_abs();
                    format!(
                        "{}{}.{:04}%",
                        if value < 0 { "-" } else { "" },
                        magnitude / 10_000,
                        magnitude % 10_000
                    )
                }
                CombatStatUnit::Seconds => format!("{value} seconds"),
                _ => value.to_string(),
            }
        };
        rows.push(format!("{key:?}: {shown}"));
    }
    Ok(rows.join("\n"))
}

fn apply(payload: Vec<u8>, tab: CharacterTab) -> Result<CyclopediaCharacterPanel, &'static str> {
    let mut panel = CyclopediaCharacterPanel {
        selected: true,
        tab,
        ..Default::default()
    };
    request(&mut panel, Intent::Tab).ok_or("combat request")?;
    if !apply_result(
        &mut panel,
        &GatedCommandResult {
            command_id: 1,
            status: CommandStatus::Accepted,
            server_sequence: 1,
            payload,
        },
    ) {
        return Err("combat result");
    }
    Ok(panel)
}

fn check_live_reply(saved: &serde_json::Value, live: Option<&serde_json::Value>) -> TestResult {
    if live != Some(saved) {
        return Err("C03 capture does not match the witnessed live reply".into());
    }
    Ok(())
}

#[test]
fn c03_rejects_a_pre_logout_pair_copied_into_the_relog_capture() -> TestResult {
    for sequence in [10, 11] {
        let relog = serde_json::json!({"command_id": 1, "server_sequence": 2, "payload": [1, 2]});
        let stale =
            serde_json::json!({"command_id": 4, "server_sequence": sequence, "payload": [1, 2]});
        check_live_reply(&relog, Some(&relog))?;
        assert!(check_live_reply(&stale, Some(&relog)).is_err());
        assert!(check_live_reply(&relog, None).is_err());
    }
    Ok(())
}

#[test]
#[ignore = "requires fresh C03 live captures"]
fn e2e_c03_replays_combat_pages_with_server_observed_numbers() -> TestResult {
    let directory =
        std::env::var_os("OTERYN_C03_REPLAY_DIR").ok_or("C03 live capture directory absent")?;
    let directory = std::path::Path::new(&directory);
    let session = directory
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix("c03-"))
        .ok_or("C03 capture directory must identify the live session")?;
    assert!(session.len() == 32 && session.bytes().all(|byte| byte.is_ascii_hexdigit()));
    let live: std::collections::BTreeMap<String, serde_json::Value> =
        serde_json::from_str(&std::env::var("OTERYN_C03_LIVE_REPLIES")?)?;
    assert_eq!(live.len(), 6);
    let load = |directory: &std::path::Path, name: &str| -> TestResult<GatedCommandResult> {
        let value: serde_json::Value =
            serde_json::from_slice(&std::fs::read(directory.join(name))?)?;
        check_live_reply(
            &value,
            live.get(name.strip_suffix(".json").ok_or("C03 reply filename")?),
        )?;
        assert_eq!(
            value["session"].as_str(),
            directory.file_name().and_then(|name| name.to_str())
        );
        assert_eq!(
            value["status"].as_u64(),
            Some(CommandStatus::Accepted as u64)
        );
        Ok(GatedCommandResult {
            command_id: value["command_id"].as_u64().ok_or("command id")?,
            server_sequence: value["server_sequence"].as_u64().ok_or("server sequence")?,
            status: CommandStatus::Accepted,
            payload: serde_json::from_value(value["payload"].clone())?,
        })
    };
    let mut relogs = std::fs::read_dir(directory)?
        .filter_map(|entry| match entry {
            Ok(entry) if entry.path().is_dir() => Some(Ok(entry.path())),
            Ok(_) => None,
            Err(error) => Some(Err(error)),
        })
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(relogs.len(), 1);
    let relog = relogs.pop().ok_or("C03 relog capture absent")?;
    let relog_id = relog
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix("c03-"))
        .ok_or("C03 relog identity absent")?;
    assert!(relog_id.len() == 32 && relog_id.bytes().all(|byte| byte.is_ascii_hexdigit()));
    assert_ne!(session, relog_id);
    let mut previous = None;
    for (root, phase) in [
        (directory, "before"),
        (directory, "after"),
        (relog.as_path(), "relog"),
    ] {
        let offence = load(root, &format!("{phase}-offence.json"))?;
        let defence = load(root, &format!("{phase}-defence.json"))?;
        assert!(offence.command_id > 0 && defence.command_id > offence.command_id);
        assert!(offence.server_sequence > 0 && defence.server_sequence > offence.server_sequence);
        if let Some((command, sequence)) = previous
            && phase == "after"
        {
            assert!(offence.command_id > command && offence.server_sequence > sequence);
        }
        previous = Some((defence.command_id, defence.server_sequence));
        for (tab, reply) in [
            (CharacterTab::Offence, offence),
            (CharacterTab::Defence, defence),
        ] {
            let stats =
                CombatStats::decode(&reply.payload).map_err(|_| "invalid live combat stats")?;
            assert_eq!(stats.tab(), tab);
            let mut expected = format!(
                "observed={} character={} equipment={}\n",
                stats.observed_at_unix_ms, stats.character_revision, stats.equipment_revision,
            );
            for key in CombatStat::for_tab(tab) {
                use std::fmt::Write as _;
                let value = stats
                    .get(*key)
                    .map_or_else(|| "unavailable".to_owned(), |v| v.to_string());
                writeln!(expected, "{key:?}={value}")?;
            }
            let mut panel = CyclopediaCharacterPanel {
                selected: true,
                tab,
                ..Default::default()
            };
            request(&mut panel, Intent::Tab).ok_or("combat request")?;
            assert!(apply_result(&mut panel, &reply));
            assert_eq!(
                panel_text(&panel),
                expected_text(tab, &expected.lines().collect::<Vec<_>>())?
            );
        }
    }
    println!("C03_LIVE_REPLAY c03-{session}");
    Ok(())
}

#[test]
fn c03_fixture_checks_exact_numbers_and_cross_tab_refusal() -> TestResult {
    let (offence, offence_text) = fixture(CharacterTab::Offence)?;
    let (defence, defence_text) = fixture(CharacterTab::Defence)?;
    let expected = format!("{offence_text}{defence_text}");
    let lines: Vec<&str> = expected.lines().collect();
    let split = lines
        .iter()
        .skip(1)
        .position(|line| line.starts_with("tab="))
        .map(|at| at + 1)
        .ok_or("expected file lacks the Defence section")?;
    let offence_panel = apply(offence, CharacterTab::Offence)?;
    let defence_panel = apply(defence, CharacterTab::Defence)?;
    assert_eq!(
        panel_text(&offence_panel),
        expected_text(CharacterTab::Offence, &lines[..split])?
    );
    assert_eq!(
        panel_text(&defence_panel),
        expected_text(CharacterTab::Defence, &lines[split..])?
    );

    {
        // Fixture mode: pin exact literals so the formatter above cannot mirror a client bug.
        let offence_text = panel_text(&offence_panel);
        assert!(offence_text.contains("Observed at: 1234 ms\nCharacter revision: 2\n"));
        assert!(offence_text.contains("\nCriticalChance: 0.1020%\n"));
        assert!(offence_text.contains("\nCriticalDamage: 0.7098%\n"));
        assert!(offence_text.contains("\nPerfectShot1: 24319\n"));
        let defence_text = panel_text(&defence_panel);
        assert!(defence_text.contains("\nPhysicalReflection: 71930\n"));
        assert!(defence_text.contains("\nDodge: 6.4839%\n"));
    }

    // A Defence payload delivered for an Offence request is refused and changes nothing.
    let visible_before = offence_panel.result.clone();
    let mut invalid = offence_panel;
    assert!(request(&mut invalid, Intent::Tab).is_some());
    let wrong_tab = fixture(CharacterTab::Defence)?.0;
    assert!(!apply_result(
        &mut invalid,
        &GatedCommandResult {
            command_id: 2,
            status: CommandStatus::Accepted,
            server_sequence: 2,
            payload: wrong_tab,
        }
    ));
    assert_eq!(invalid.result, visible_before);
    Ok(())
}
