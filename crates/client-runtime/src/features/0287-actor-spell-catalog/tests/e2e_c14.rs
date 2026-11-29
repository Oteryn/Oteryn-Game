//! Replays C14 payloads through the client runtime consumers: `SkillDisplay::decode` (re-exported
//! from `client-runtime/src/lib.rs`) consumes level, experience, and trained-skill replies, while
//! `replacement` and `CatalogState::replace` in
//! `features/0287-actor-spell-catalog/{protocol,state}.rs` consume automatic-learning snapshots.

use crate::{skill_display, spell_catalog};
use oteryn_session::spell_catalog as wire_catalog;
use oteryn_session::{AppliedDelta, GatedSnapshot, SessionEvent};

type Fixture = (Vec<u8>, Vec<u8>, String);

#[test]
#[ignore = "requires the fresh C14 node-boot capture"]
fn e2e_c14_replays_progression_and_automatic_learning() -> Result<(), Box<dyn std::error::Error>> {
    let path =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("missing live C14 capture directory")?;
    let path = std::path::Path::new(&path);
    let meta = std::fs::read_to_string(path.join("c14-spell-catalog-meta.txt"))?;
    let fields: Vec<_> = meta.split_whitespace().collect();
    let [session, command, before, sequence, domain, kind, revision] = fields.as_slice() else {
        return Err("captured C14 metadata was malformed".into());
    };
    if session.len() != 36
        || command.parse::<u64>()? == 0
        || sequence.parse::<u64>()? <= before.parse::<u64>()?
    {
        return Err("captured C14 reply sequence was malformed".into());
    }
    let display =
        skill_display::SkillDisplay::decode(&std::fs::read(path.join("c14-skill-display.bin"))?)
            .ok_or("captured C14 skill display was malformed")?;
    // Global Rat: 5 base XP; the low-level bonus is 100%; level 2 starts at 100 XP.
    assert_eq!((display.level, display.experience), (2, 100));
    let snapshot = GatedSnapshot {
        domain_id: domain.parse()?,
        snapshot_type: kind.parse()?,
        revision: revision.parse()?,
        payload: std::fs::read(path.join("c14-spell-catalog.bin"))?,
    };
    let mut state = spell_catalog::CatalogState::default();
    state.replace(wire_catalog::decode_snapshot(&snapshot)?);
    assert!(!state.entries().is_empty(), "live C14 catalog was empty");
    Ok(())
}

#[test]
fn catalog_replacement_rejects_invalid_snapshot_without_mutating_display()
-> Result<(), Box<dyn std::error::Error>> {
    let (display, payload, expected) = fixture()?;
    let display = skill_display::SkillDisplay::decode(&display).ok_or("display decode")?;
    let mut snapshot = GatedSnapshot {
        domain_id: wire_catalog::STATE_DOMAIN_ACTOR_SPELL_CATALOG,
        snapshot_type: 1,
        revision: 1,
        payload,
    };
    let event = |value| {
        SessionEvent::GatedSnapshotReplaced(AppliedDelta {
            server_sequence: 1,
            base_revision: 0,
            new_revision: 1,
            value,
        })
    };
    let mut state = spell_catalog::CatalogState::default();
    state.replace(
        spell_catalog::replacement(&event(snapshot.clone()))
            .ok_or("catalog replacement event")??,
    );
    assert_eq!(visible(&display, state.entries()), expected);
    let before = state.entries().to_vec();
    snapshot.payload = vec![0xff];
    assert!(wire_catalog::decode_snapshot(&snapshot).is_err());
    assert!(
        spell_catalog::replacement(&event(snapshot))
            .ok_or("invalid replacement event")?
            .is_err()
    );
    assert_eq!(state.entries(), before);
    Ok(())
}

fn fixture() -> Result<Fixture, Box<dyn std::error::Error>> {
    let display = skill_display::SkillDisplay {
        trained: crate::skill_progress::SkillProgressSnapshot {
            skills: std::array::from_fn(|index| crate::skill_progress::SkillProgress {
                level: 10 + u16::try_from(index).unwrap_or_default(),
                progress: u64::try_from(index).unwrap_or_default(),
                required: 100,
                percent: u16::try_from(index).unwrap_or_default() * 100,
            }),
        },
        level: 9,
        experience: 5_000,
        level_percent: 2_500,
        loyalty_bonus_percent: 0,
        loyalty_levels: std::array::from_fn(|index| 10 + u16::try_from(index).unwrap_or_default()),
        current_levels: Some(std::array::from_fn(|index| {
            10 + u32::try_from(index).unwrap_or_default()
        })),
    };
    let entries = vec![spell_catalog::SpellCatalogEntry {
        cast_index: 7,
        name: "Light Healing".into(),
        words: "exura".into(),
        level: 9,
        mana: 20,
        mana_percent: false,
        soul: 0,
        learned: true,
        available: true,
        cooldown_groups: vec![1],
        rune_item: None,
    }];
    let display_payload = display.encode().ok_or("display encode")?;
    let catalog_payload = wire_catalog::encode_catalog(&entries)
        .map_err(|error| format!("catalog encode: {error:?}"))?;
    let expected = visible(&display, &entries);
    Ok((display_payload, catalog_payload, expected))
}

fn visible(
    display: &skill_display::SkillDisplay,
    entries: &[spell_catalog::SpellCatalogEntry],
) -> String {
    let skills = display
        .trained
        .skills
        .iter()
        .map(|skill| {
            format!(
                "{}:{}/{}:{}",
                skill.level, skill.progress, skill.required, skill.percent
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let learned = entries
        .iter()
        .filter(|entry| entry.learned)
        .map(|entry| entry.cast_index.to_string())
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "level={} experience={} level_percent={} skills={} learned={}\n",
        display.level, display.experience, display.level_percent, skills, learned
    )
}
