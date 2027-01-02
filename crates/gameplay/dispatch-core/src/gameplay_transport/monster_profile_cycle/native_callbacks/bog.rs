//! Core part of `gameplay_transport::monster_profile_cycle::native_callbacks::bog`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::Digest;
use super::*;
use oteryn_gameplay_encounters::bosses::source_callbacks::source_callback_cast::SourceCallbackCast;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutfitContent {
    pub creature: &'static str,
    pub look_type: u32,
    pub duration_ms: u32,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static OUTFIT: std::sync::LazyLock<OutfitContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../../content/encounters/plagirath-bog.json"
    ))
    .expect("invalid encounters/plagirath-bog content")
});

#[test]
fn load_outfit_content() {
    assert!(!OUTFIT.creature.is_empty());
}

pub const BOG: &str = "oteryn:ability.spell.plagirath_bog";

pub fn apply(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    native: &NativeGameplayState,
    source: &SourceCallbackCast,
    proposal: &ProfileAbilityProposal,
    now: u64,
) -> Option<bool> {
    let parent = source.native_parent()?;
    if parent.entry().ability.key != BOG
        || source.parent().key != BOG
        || parent.content() != native.source_digest()
        || native.source_digest() != runtime.content_pin().server_artifact_digest()
        || !source.validates_current_native_proposal(runtime, proposal)
    {
        return None;
    }
    use crate::player_lethal::PlayerLethalVitals;
    let session = runtime
        .positioned_actor_census()
        .ok()?
        .into_iter()
        .find(|(actor, _, _)| *actor == proposal.target)?
        .2;
    let (speed, immunities) = if let Some(session) = session {
        if runtime
            .player_control_facts(proposal.target, session)
            .ok()?
            .control_loss
            .is_some()
        {
            return None;
        }
        (
            u16::try_from(
                states
                    .get(runtime, proposal.target, session)?
                    .owned_base_speed(),
            )
            .ok()?,
            vec![],
        )
    } else {
        let current = runtime.companion_snapshot(proposal.target).ok()?;
        if current.health <= 0 {
            return None;
        }
        (
            u16::try_from(current.state.policy.base_speed).ok()?,
            current.state.policy.condition_immunities.clone(),
        )
    };
    let appearance = native
        .spell_appearances()?
        .for_creature(OUTFIT.creature, "definition-r1")
        .filter(|appearance| appearance.look_type() == OUTFIT.look_type)?;
    let definition = crate::foundation::ConditionDefinition::new(
        "source:plagirath:bog-target-outfit",
        1,
        crate::foundation::ConditionValues::Outfit {
            duration_ms: OUTFIT.duration_ms,
            look_type: OUTFIT.look_type,
        },
    )?
    .with_appearance(appearance.selection())?;
    let digest: [u8; 32] = Sha256::new()
        .chain_update(native.source_digest())
        .chain_update(proposal.occurrence.id().as_str().as_bytes())
        .finalize()
        .into();
    let root = oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes(digest);
    let mut occurrence = [0; 16];
    occurrence.copy_from_slice(&digest[..16]);
    let stamp = runtime.issue_owner_work().ok()?;
    states
        .apply_source_appearance_batch_current(
            runtime,
            stamp,
            proposal.issuer,
            &[definition],
            &[crate::player_lethal::SourceAppearanceTarget {
                actor: proposal.target,
                session,
                immunities,
                facts: crate::foundation::ApplicationFacts {
                    now,
                    base_speed: speed,
                    mana_shield_capacity: 0,
                    target_reentry_protected: false,
                    source_reentry_protected: false,
                    target_is_player: session.is_some(),
                    decision_root: &root,
                    occurrence: DecisionOccurrenceId::from_bytes(occurrence),
                },
            }],
        )
        .map(|_| true)
}
