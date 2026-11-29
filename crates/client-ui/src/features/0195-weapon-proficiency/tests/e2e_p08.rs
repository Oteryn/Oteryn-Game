//! P08 replay: server weapon-proficiency replies (catalogue, browse, perk selection and a stale
//! RankUp refusal) applied through the production `request` and `apply_result`; the visible text
//! comes from `panel_text`.
use super::*;
use oteryn_client_runtime::{
    CommandStatus,
    raw_feature::GatedCommandResult,
    weapon_proficiency::{
        ModificationOperation, ModificationReply, ModificationResult,
        PROFICIENCY_CATALOGUE_PAGE_SIZE, ProficiencyCataloguePage, ProficiencyPage,
    },
};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::Path};

type Error = Box<dyn std::error::Error>;

struct Captured {
    catalogue: Vec<GatedCommandResult>,
    state: GatedCommandResult,
    browse: GatedCommandResult,
    select: GatedCommandResult,
    stale: GatedCommandResult,
    expected: String,
    requests: BTreeMap<String, Vec<u8>>,
}

fn captured() -> Result<Captured, Error> {
    let path =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("P08 live capture directory required")?;
    let session =
        std::env::var_os("P08_CAPTURE_SESSION").ok_or("P08 live capture session required")?;
    let digest = std::env::var("P08_CAPTURE_SHA256")?;
    let mut files = BTreeMap::new();
    for file in std::fs::read_dir(Path::new(&path))? {
        let file = file?;
        let name = file
            .file_name()
            .into_string()
            .map_err(|_| "P08 invalid capture filename")?;
        if name.starts_with("p08-") {
            files.insert(name, std::fs::read(file.path())?);
        }
    }
    let mut actual = Sha256::new();
    for (name, bytes) in &files {
        actual.update((name.len() as u64).to_be_bytes());
        actual.update(name.as_bytes());
        actual.update((bytes.len() as u64).to_be_bytes());
        actual.update(bytes);
    }
    let actual: String = actual
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(actual, digest, "P08 capture changed");
    read_capture(&files, &session)
}

fn read_capture(
    files: &BTreeMap<String, Vec<u8>>,
    session: &std::ffi::OsStr,
) -> Result<Captured, Error> {
    let bytes = |name: &str| files.get(name).ok_or_else(|| format!("P08 missing {name}"));
    let expected = String::from_utf8(bytes("p08-expected.txt")?.clone())?;
    let captured_session = value(&expected, "session")?;
    if session != captured_session {
        return Err("P08 capture session does not match the live verdict".into());
    }
    let mut previous = (0, 0);
    let mut requests = BTreeMap::new();
    let mut read = |name: &str| -> Result<GatedCommandResult, Error> {
        let metadata = std::str::from_utf8(bytes(&format!("p08-{name}.meta"))?)?;
        let mut fields = metadata.split_ascii_whitespace();
        let session = fields.next().ok_or("P08 missing frame session")?;
        let command_id = fields.next().ok_or("P08 missing command id")?.parse()?;
        let server_sequence = fields
            .next()
            .ok_or("P08 missing server sequence")?
            .parse()?;
        let status = fields.next().ok_or("P08 missing status")?.parse::<u32>()?;
        if session != captured_session
            || status != CommandStatus::Accepted as u32
            || command_id <= previous.0
            || server_sequence <= previous.1
            || fields.next().is_some()
        {
            return Err(format!("P08 invalid frame metadata for {name}").into());
        }
        previous = (command_id, server_sequence);
        requests.insert(
            name.to_owned(),
            bytes(&format!("p08-{name}.request"))?.clone(),
        );
        Ok(GatedCommandResult {
            command_id,
            server_sequence,
            status: CommandStatus::Accepted,
            payload: bytes(&format!("p08-{name}.bin"))?.clone(),
        })
    };
    let offset = value(&expected, "wand_offset")?.parse::<usize>()?;
    let total = value(&expected, "catalogue_total")?.parse::<usize>()?;
    if offset >= total || offset % PROFICIENCY_CATALOGUE_PAGE_SIZE != 0 {
        return Err("P08 invalid Wand page offset".into());
    }
    let catalogue = (0..total)
        .step_by(PROFICIENCY_CATALOGUE_PAGE_SIZE)
        .map(|offset| read(&format!("catalogue-{offset}")))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Captured {
        catalogue,
        browse: read("browse")?,
        state: read("state")?,
        select: read("select")?,
        stale: read("stale")?,
        expected,
        requests,
    })
}

fn value<'a>(expected: &'a str, key: &str) -> Result<&'a str, Error> {
    expected
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{key}=")))
        .ok_or_else(|| format!("expected capture line {key} absent").into())
}

fn result(status: CommandStatus, payload: &[u8]) -> GatedCommandResult {
    GatedCommandResult {
        command_id: 1,
        status,
        server_sequence: 1,
        payload: payload.to_vec(),
    }
}

#[test]
#[ignore = "requires Node Boot live capture and matching session"]
fn e2e_p08_replays_catalogue_browse_select_and_stale_refusal() -> Result<(), Error> {
    let captured = captured()?;
    let e = captured.expected.as_str();
    let assert_request =
        |name: &str, command: &oteryn_client_runtime::raw_feature::FeatureCommand| {
            assert_eq!(
                captured.requests.get(name),
                Some(
                    &[
                        command.capability.to_be_bytes().as_slice(),
                        command.kind.to_be_bytes().as_slice(),
                        command.payload.as_slice()
                    ]
                    .concat()
                ),
                "native {name} command differs from the live command"
            );
        };
    let mut p = WeaponProficiencyPanel {
        selected: true,
        state_selected: true,
        ..WeaponProficiencyPanel::default()
    };

    let catalogue = request(&mut p, Intent::Catalogue).ok_or("catalogue request")?;
    assert_eq!(
        (catalogue.kind, catalogue.payload.as_slice()),
        (660, &[0, 0, 0, 0][..])
    );
    assert_request("catalogue-0", &catalogue);
    assert!(apply_result(&mut p, &captured.catalogue[0]));
    for (index, reply) in captured.catalogue.iter().enumerate().skip(1) {
        let command =
            tick(&mut p, std::time::Instant::now()).ok_or("P08 next catalogue request")?;
        let offset = u32::try_from(index * PROFICIENCY_CATALOGUE_PAGE_SIZE)?;
        assert_request(&format!("catalogue-{offset}"), &command);
        assert_eq!(
            (command.kind, command.payload),
            (660, offset.to_be_bytes().to_vec())
        );
        assert!(apply_result(&mut p, reply));
    }
    let expected_entries = captured
        .catalogue
        .iter()
        .map(|reply| {
            ProficiencyCataloguePage::decode(&reply.payload).ok_or("P08 invalid captured catalogue")
        })
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .flat_map(|page| page.entries)
        .collect::<Vec<_>>();
    assert_eq!(
        p.catalogue
            .as_ref()
            .ok_or("P08 client catalogue missing")?
            .entries,
        expected_entries
    );
    let catalogue = p.catalogue.as_ref().ok_or("P08 client catalogue missing")?;
    assert_eq!(catalogue.total.to_string(), value(e, "catalogue_total")?);
    let text = panel_text(&p);
    let header = format!("Weapons 1-{} of {}", catalogue.total, catalogue.total);
    let (_, rendered) = text
        .split_once(&format!("\n{header}\n"))
        .ok_or("catalogue heading")?;
    let mut expected = Vec::new();
    for entry in &expected_entries {
        expected.push(format!("{}: {} XP", entry.name, entry.experience));
        expected.push(format!("Level thresholds: {:?}", entry.thresholds));
        for (index, level) in entry.levels.iter().enumerate() {
            expected.push(format!("  Level {}", index + 1));
            for perk in &level.perks {
                expected.push(format!("    ☐ {perk}"));
            }
        }
    }
    assert_eq!(rendered.lines().collect::<Vec<_>>(), expected);

    let browse = request(&mut p, Intent::Browse).ok_or("browse request")?;
    assert_eq!(
        (browse.kind, browse.payload.as_slice()),
        (641, &[0, 0, 0, 0][..])
    );
    assert_request("browse", &browse);
    assert!(apply_result(&mut p, &captured.browse));
    let rows: u32 = value(e, "browse_rows")?.parse()?;
    let total = value(e, "browse_total")?;
    let header = format!("Weapons {}–{rows} / {total}", u32::from(rows > 0));
    assert_eq!(p.page, ProficiencyPage::decode(&captured.browse.payload));
    let confirmed = p.page.clone();
    let text = panel_text(&p);
    let expected = std::iter::once(header)
        .chain(
            confirmed
                .as_ref()
                .ok_or("P08 client Browse missing")?
                .rows
                .iter()
                .map(|row| format!("{}: {} XP, level {}", row.name, row.experience, row.level)),
        )
        .collect::<Vec<_>>();
    assert_eq!(
        text.lines()
            .skip(1)
            .take(expected.len())
            .collect::<Vec<_>>(),
        expected
    );
    assert_eq!(
        text.lines().nth(expected.len() + 1),
        Some("No server result yet")
    );

    // SelectPerk sends the exact weapon/level/perk bytes and shows the server's typed reply.
    let mutation_definition: u32 = value(e, "mutation_definition")?.parse()?;
    let row = p
        .catalogue
        .as_ref()
        .ok_or("P08 missing catalogue")?
        .entries
        .iter()
        .position(|entry| {
            entry.definition == mutation_definition && entry.weapon == "oteryn:item.tibia.i3074"
        })
        .ok_or("P08 Wand missing from client catalogue")?;
    assert!(p.select_weapon(row));
    assert_eq!(
        p.weapon_entry().ok_or("P08 selected Wand missing")?.name,
        "Wand of Vortex"
    );
    assert_eq!(
        p.weapon_entry().ok_or("P08 no selected Wand")?.levels[0].selected,
        None
    );
    assert!(
        request(&mut p, Intent::RankUp).is_none(),
        "RankUp must require committed shaping state"
    );
    let state = request(&mut p, Intent::State).ok_or("P08 shaping refresh")?;
    assert_request("state", &state);
    assert_eq!(
        (state.capability, state.kind, state.payload),
        (448, 732, mutation_definition.to_be_bytes().to_vec())
    );
    assert!(apply_result(&mut p, &captured.state));
    let revision = p
        .shaping
        .as_ref()
        .ok_or("P08 shaping state was not applied")?
        .revision;
    assert_ne!(revision, 0);
    let mut rank_panel = p.clone();
    assert!(p.choose_level(0));
    let select = request(&mut p, Intent::SelectPerk).ok_or("select request")?;
    let mut expected_payload = mutation_definition.to_be_bytes().to_vec();
    expected_payload.extend([0, 0]);
    assert_request("select", &select);
    assert_eq!((select.kind, select.payload), (378, expected_payload));
    assert!(apply_result(&mut p, &captured.select));
    assert_eq!(
        p.weapon_entry()
            .ok_or("P08 selected Wand disappeared")?
            .levels[0]
            .selected,
        Some(0)
    );

    let selected_text = panel_text(&p);
    assert_eq!(
        selected_text
            .lines()
            .filter(|line| *line == "Selection: Accepted; levels: [Some(0), None, None]")
            .count(),
        1
    );
    assert_eq!(
        selected_text
            .lines()
            .filter(|line| *line == "  └ ☑ auto attack critical hit chance (value: 1/50)")
            .count(),
        1
    );

    // The prior panel snapshot loses the race to the committed selection.
    let p = &mut rank_panel;
    let stale = request(p, Intent::RankUp).ok_or("rank-up request")?;
    assert_request("stale", &stale);
    assert_eq!(stale.kind, ModificationOperation::RankUp.command_type());
    let mut expected_payload = mutation_definition.to_be_bytes().to_vec();
    expected_payload.push(1);
    expected_payload.extend(revision.to_be_bytes());
    assert_eq!(stale.payload, expected_payload);
    assert_eq!(
        ModificationReply::decode(&captured.stale.payload),
        Some(ModificationReply {
            result: ModificationResult::StaleRevision,
            slot: None,
        })
    );
    assert!(apply_result(p, &captured.stale));
    assert_eq!(p.page, confirmed);
    assert!(p.shaping.is_none());
    let refused = panel_text(p);
    assert_eq!(
        refused
            .lines()
            .filter(|line| *line == "Modification: StaleRevision; slot: None")
            .count(),
        1
    );
    assert!(!refused.contains("Shaping costs:"));

    Ok(())
}

#[test]
fn browse_refusal_and_decode_failure_keep_the_confirmed_page() -> Result<(), Error> {
    let confirmed = Some(ProficiencyPage {
        offset: 0,
        total: 1,
        rows: vec![oteryn_client_runtime::weapon_proficiency::ProficiencyRow {
            definition: std::num::NonZeroU32::MIN,
            name: "Wand".into(),
            experience: 1750,
            level: 1,
            selections: vec![Some(0)],
        }],
    });
    let mut p = WeaponProficiencyPanel {
        selected: true,
        page: confirmed.clone(),
        ..Default::default()
    };
    // A rejected status and a malformed or mismatched page leave the confirmed page alone.
    request(&mut p, Intent::Browse).ok_or("browse request")?;
    assert!(!apply_result(&mut p, &result(CommandStatus::Rejected, &[])));
    assert_eq!(
        p.feedback,
        Some("The server refused the proficiency action")
    );
    assert_eq!(p.page, confirmed);
    request(&mut p, Intent::Browse).ok_or("browse request")?;
    assert!(!apply_result(
        &mut p,
        &result(CommandStatus::Accepted, &[0xff, 0xff, 0xff])
    ));
    assert_eq!(
        p.feedback,
        Some("The server returned an invalid proficiency page")
    );
    assert_eq!(p.page, confirmed);
    Ok(())
}

#[test]
fn rank_up_rejects_missing_or_mismatched_shaping_observation() -> Result<(), Error> {
    use oteryn_client_runtime::weapon_proficiency_state::State;
    let mut panel = WeaponProficiencyPanel {
        selected: true,
        state_selected: true,
        weapon: 17,
        slot: 1,
        revision: 99,
        ..WeaponProficiencyPanel::default()
    };
    assert!(request(&mut panel, Intent::RankUp).is_none());
    panel.shaping = Some(State {
        definition: 18,
        revision: 41,
        slots: [None, None],
        modify_dust: [0; 2],
        rank_dust: [0; 10],
        reshape_dust: 0,
        clear_dust: 0,
        orbs: 0,
    });
    assert!(request(&mut panel, Intent::RankUp).is_none());
    let state = panel.shaping.as_mut().ok_or("missing fixture state")?;
    state.definition = 17;
    state.revision = 0;
    assert!(request(&mut panel, Intent::RankUp).is_none());
    panel
        .shaping
        .as_mut()
        .ok_or("missing fixture state")?
        .revision = 41;
    let command = request(&mut panel, Intent::RankUp).ok_or("matching committed shaping state")?;
    assert_eq!(&command.payload[5..], &41_u64.to_be_bytes());
    Ok(())
}
