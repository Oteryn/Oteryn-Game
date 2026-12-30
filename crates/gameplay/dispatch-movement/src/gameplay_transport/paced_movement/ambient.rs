//! Source tile speech runs only on a committed step. Replaying the command
//! returns its original movement reply without publishing another cue.
use super::{
    ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementHost, MovementOwner,
    MovementPositionSnapshot,
};
use crate::map::{facts::MovementSpeech, overlay::TilePos};
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};
use sha2::{Digest, Sha256};
use std::sync::LazyLock;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    #[serde(rename = "sources")]
    _sources: Vec<String>,
    floor: i8,
    columns: Vec<[u16; 3]>,
    appearance: u16,
    radius: u8,
    talk_type: u8,
    lines: Vec<String>,
}

static RULES: LazyLock<Vec<Rule>> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/movement/ambient-speech.json"
    ))
    .unwrap_or_default()
});

pub(super) fn publish(
    owner: &MovementOwner<'_, '_, '_, '_, impl MovementHost>,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
    step: MovementPositionSnapshot,
) -> Option<()> {
    let at = step.position();
    let floor = i8::try_from(at.floor.checked_neg()?).ok()?;
    let x = u16::try_from(at.x).ok()?;
    let y = u16::try_from(at.y).ok()?;
    let rule = RULES.iter().find(|rule| {
        rule.floor == floor
            && rule
                .columns
                .iter()
                .any(|&[column, start, end]| x == column && (start..=end).contains(&y))
    })?;
    let map = owner.host.bundle_map()?;
    let tile = map.overlay.base().tile(x, y, floor)?;
    if !(0..oteryn_world_bundle::bundle::MAX_TILE_BASE_ENTRIES)
        .filter_map(|i| u8::try_from(i).ok())
        .any(|i| tile.appearance(i) == Some(rule.appearance))
    {
        return None;
    }
    let digest = Sha256::new()
        .chain_update(actor.placement_identity())
        .chain_update(session.as_bytes())
        .chain_update(step.revision().to_be_bytes())
        .finalize();
    let occurrence = DecisionOccurrenceId::from_bytes(digest[..16].try_into().ok()?);
    let root = GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
    let draw = |index, limit| {
        deterministic_decision_u64(&root, occurrence, "movement.tile_speech", index)
            .ok()?
            .checked_rem(limit)
    };
    let offset = |index| {
        i16::try_from(draw(index, 2 * u64::from(rule.radius) + 1)?)
            .ok()?
            .checked_sub(i16::from(rule.radius))
    };
    let position = TilePos {
        x: x.checked_add_signed(offset(0)?)?,
        y: y.checked_add_signed(offset(1)?)?,
        floor,
    };
    let line = usize::try_from(draw(2, rule.lines.len().try_into().ok()?)?).ok()?;
    let captured_name = owner
        .host
        .speaker_name(session)
        .and_then(|name| oteryn_protocol_oteryn::entity_names::EntityDisplayName::new(&name).ok());
    map.facts
        .emit_movement_speech(MovementSpeech {
            speaker: actor,
            position,
            talk_type: rule.talk_type,
            text: rule.lines.get(line)?.clone(),
            captured_name,
        })
        .then_some(())
}

#[test]
fn ambient_speech_rules_cover_distinct_tiles_and_have_draws() {
    assert!(!RULES.is_empty());
    let mut cells = std::collections::BTreeSet::new();
    for rule in RULES.iter() {
        assert!(!rule.lines.is_empty() && rule.lines.iter().all(|line| !line.is_empty()));
        assert!(!rule.columns.is_empty());
        for &[x, start, end] in &rule.columns {
            assert!(start <= end);
            for y in start..=end {
                assert!(cells.insert((x, y, rule.floor)));
            }
        }
    }
}
