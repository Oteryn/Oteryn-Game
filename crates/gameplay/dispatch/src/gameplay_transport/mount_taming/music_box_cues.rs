use crate::content::native_gameplay::mount_taming::TamingRule;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef};
use crate::map::facts::{BundleFacts, MovementSpeech};

const MONSTER_SAY: u8 = 36;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct MusicBoxCues {
    item: &'static str,
    effect: u16,
    utterances: std::collections::HashMap<String, String>,
}

// Malformed embedded content is a build defect.
#[allow(clippy::expect_used)]
static MUSIC_BOX_CUES: std::sync::LazyLock<MusicBoxCues> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/cosmetics/music-box-cues.json"
    ))
    .expect("invalid embedded music-box-cues")
});

#[test]
fn music_box_cues_loads() {
    assert!(
        !MUSIC_BOX_CUES.utterances.is_empty()
            && MUSIC_BOX_CUES
                .utterances
                .values()
                .all(|value| !value.is_empty())
    );
}

pub(super) fn capture(
    runtime: &ChannelRuntimeV1,
    target: ExactActorRef,
    rule: &TamingRule,
) -> Option<MovementSpeech> {
    if rule.item_key != MUSIC_BOX_CUES.item {
        return None;
    }
    // Crystal 201189f8, data/scripts/actions/items/music_box.lua:2–10.
    let utterance = MUSIC_BOX_CUES.utterances.get(rule.creature_key.as_str())?;
    MovementSpeech::capture_monster(runtime, target, MONSTER_SAY, utterance)
}

pub(super) fn publish(facts: &BundleFacts, speech: MovementSpeech) {
    facts.emit_movement_effect(speech.position, MUSIC_BOX_CUES.effect);
    facts.emit_movement_speech(speech);
}
