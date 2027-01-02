//! Every sound the game can ask for has an original recording behind it.
#[cfg(windows)]
use oteryn_client::play::SoundCatalog;
use oteryn_client::play::{Landing, UiSound};
use std::collections::BTreeMap;
#[cfg(windows)]
use std::collections::BTreeSet;
use std::ops::RangeInclusive;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// Numbers with a recording in the sound catalogue of the original client 15.30.
const RECORDED: &[RangeInclusive<u32>] = &[
    1..=9,
    12..=20,
    100..=107,
    1001..=1033,
    1036..=1036,
    1038..=1039,
    1042..=1045,
    1049..=1051,
    1054..=1057,
    1059..=1059,
    1061..=1062,
    1071..=1078,
    1080..=1094,
    1105..=1107,
    1110..=1135,
    1138..=1160,
    1166..=1169,
    1172..=1180,
    1194..=1197,
    1237..=1245,
    2002..=2013,
    2015..=2026,
    2028..=2039,
    2041..=2052,
    2054..=2068,
    2500..=2530,
    2532..=2541,
    2600..=2630,
    2632..=2649,
    2651..=2736,
    2738..=2749,
    2751..=2811,
    2813..=2825,
    2828..=2829,
    2831..=2836,
    2838..=2851,
    2854..=2859,
    2861..=2912,
    2914..=2929,
];
/// The general sound of a cast: the original client has no recording for it.
const SILENT: u32 = 10;
/// Blows, shots, bolts and their impacts, as the server sends them for each weapon.
const WEAPONS: &[u32] = &[1, 3, 4, 5, 6, 7, 8, 9, 13, 14, 15, 17];

fn recorded(id: u32) -> bool {
    RECORDED.iter().any(|range| range.contains(&id))
}

fn repository(path: &str) -> TestResult<serde_json::Value> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    Ok(serde_json::from_slice(&std::fs::read(root.join(path))?)?)
}

/// The sounds of each spell a player can cast: at the cast and at the impact.
fn spells() -> TestResult<Vec<(String, Vec<u32>)>> {
    let cues = repository("tools/content-schema/native-gameplay/spell-cues.json")?;
    let ids: BTreeMap<_, _> = cues["records"]
        .as_array()
        .ok_or("cue records")?
        .iter()
        .filter(|cue| cue["kind"] == "sound")
        .filter_map(|cue| {
            Some((
                cue["alias"].as_str()?,
                u32::try_from(cue["value"].as_u64()?).ok()?,
            ))
        })
        .collect();
    let spells = repository("content/abilities/definitions/player-spells.json")?;
    spells["bundles"]
        .as_array()
        .ok_or("spells")?
        .iter()
        .map(|bundle| {
            let spell = &bundle["bundle"]["spell"];
            let name = spell["name"].as_str().ok_or("spell name")?.to_owned();
            let sounds = ["cast_cue", "impact_cue"]
                .into_iter()
                .filter_map(|cue| spell["presentation"][cue].as_str())
                .map(|alias| ids.get(alias).copied().ok_or(format!("{name}: {alias}")))
                .collect::<Result<_, _>>()?;
            Ok((name, sounds))
        })
        .collect()
}

fn interface() -> Vec<UiSound> {
    use Landing::{Ammo, Bag, Body, Feet, Finger, Ground, Hand, Head, Legs, Neck};
    [
        UiSound::Interaction,
        UiSound::Party,
        UiSound::Vip,
        UiSound::VipLeft,
        UiSound::Chat,
        UiSound::Local,
        UiSound::PartyMessage,
        UiSound::Guild,
        UiSound::Global,
        UiSound::Npc,
        UiSound::Private,
        UiSound::PrivateWithoutTab,
        UiSound::System,
        UiSound::Advance,
        UiSound::Potion,
    ]
    .into_iter()
    .chain(
        [
            Bag, Ground, Head, Neck, Body, Hand, Legs, Feet, Finger, Ammo,
        ]
        .map(UiSound::Moved),
    )
    .collect()
}

#[test]
fn every_spell_weapon_and_interface_sound_has_an_original_recording() -> TestResult {
    let spells = spells()?;
    assert!(spells.len() > 200, "only {} spells", spells.len());
    for (name, sounds) in &spells {
        assert!(!sounds.is_empty(), "{name} asks for no sound");
        for id in sounds {
            assert!(recorded(*id) || *id == SILENT, "{name}: no recording {id}");
        }
    }
    assert!(!recorded(SILENT));
    for id in WEAPONS {
        assert!(recorded(*id), "weapon sound {id}");
    }
    for sound in interface() {
        assert!(recorded(sound.recording()), "{sound:?}");
    }
    Ok(())
}

/// Runs where the original sounds are installed; elsewhere there is nothing to decode.
#[cfg(windows)]
#[test]
fn the_installed_recordings_all_decode() -> TestResult {
    let (Ok(dir), Ok(manifest), Ok(pin)) = (
        std::env::var("OTERYN_SOUND_DIR"),
        std::env::var("OTERYN_SOUND_MANIFEST"),
        std::env::var("OTERYN_SOUND_MANIFEST_SHA256"),
    ) else {
        return Ok(());
    };
    let catalog = SoundCatalog::open(dir.as_ref(), manifest.as_ref(), &pin)?;
    let silent = |id: u32| -> TestResult<bool> {
        let Some(bytes) = catalog.read(id, 0)? else {
            return Ok(true);
        };
        let mut samples = rodio::Decoder::try_from(std::io::Cursor::new(bytes))?;
        Ok(samples.all(|sample| sample == 0.0))
    };
    let mut broken = BTreeSet::new();
    for id in RECORDED.iter().cloned().flatten() {
        if silent(id)? {
            broken.insert(id);
        }
    }
    assert!(broken.is_empty(), "without sound: {broken:?}");
    Ok(())
}
