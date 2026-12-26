use crate::content::native_gameplay::mount_taming::TamingRule;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef};
use crate::map::facts::{BundleFacts, MovementSpeech};

const MUSIC_BOX: &str = "oteryn:item.tibia.i16244";
const SOUND_RED: u16 = 20;
const MONSTER_SAY: u8 = 36;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct MusicBoxCues {
    utterances: Vec<(String, String)>,
}

// Invalid embedded content is a build defect. Refuse the entire catalogue.
#[allow(clippy::expect_used)]
static CUES: std::sync::LazyLock<MusicBoxCues> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/cosmetics/music-box-cues.json"
    ))
    .expect("invalid embedded cosmetics/music-box-cues.json")
});

#[test]
fn utterances_load() {
    assert!(!CUES.utterances.is_empty());
    assert!(
        CUES.utterances
            .iter()
            .all(|(key, text)| !key.is_empty() && !text.is_empty())
    );
}

pub(super) fn capture(
    runtime: &ChannelRuntimeV1,
    target: ExactActorRef,
    rule: &TamingRule,
) -> Option<MovementSpeech> {
    if rule.item_key != MUSIC_BOX {
        return None;
    }
    // Crystal 201189f8, data/scripts/actions/items/music_box.lua:2–10.
    let utterance = CUES
        .utterances
        .iter()
        .find(|(candidate, _)| candidate == &rule.creature_key)
        .map(|(_, text)| text.as_str())?;
    MovementSpeech::capture_monster(runtime, target, MONSTER_SAY, utterance)
}

pub(super) fn publish(facts: &BundleFacts, speech: MovementSpeech) {
    facts.emit_movement_effect(speech.position, SOUND_RED);
    facts.emit_movement_speech(speech);
}
