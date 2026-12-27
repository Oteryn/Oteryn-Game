//! Durable callback commit followed by its prepared map effects.

use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::quest_state::QuestCause;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementPositionSnapshot};
use crate::map::boot::BundleMap;
use crate::map::facts::QuestCallbackProjection;
use crate::map::view::MapFacts;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_protocol_oteryn::world_object::UseDisposition;

// Project only the fields used here. The quest owner validates both complete records.
#[derive(serde::Deserialize)]
pub struct MeadStages {
    pub drinking: i64,
    pub passed: i64,
}

#[derive(serde::Deserialize)]
pub struct FairyRelease<'a> {
    pub fairy_appearance: u16,
    pub fairy_effect: u16,
    pub fairy_release: &'a str,
}

#[allow(clippy::expect_used)]
pub static MEAD: std::sync::LazyLock<MeadStages> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/barbarian-mead.json"
    ))
    .expect("invalid mead stages")
});

#[allow(clippy::expect_used)]
pub static FAIRY: std::sync::LazyLock<FairyRelease<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/mechanic-facts/threatened-dreams.json"
    ))
    .expect("invalid fairy release")
});

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CallbackEffects<'a> {
    pub nest: &'a str,
    pub nest_creatures: Vec<(u8, u8, &'a str)>,
    pub nest_outfit: u32,
    pub pythius_portal: u16,
    pub restored_tree: u16,
    pub smithhammer: &'a str,
    pub mechanism_prefix: &'a str,
    pub mechanism_source: &'a str,
    pub asura: &'a str,
    pub library_door: &'a str,
    pub mead_reply: &'a str,
    pub flame_reply: &'a str,
    pub public_travel: [u16; 2],
    pub first_mechanism: u16,
    pub last_mechanism: u16,
    pub door_suffixes: Vec<&'a str>,
    pub flame_effect: u16,
    pub observations: Vec<&'a str>,
    pub garden: Vec<&'a str>,
    pub loot_effect: u16,
    pub fairy_transform: u16,
    pub merchant_effect: u16,
    pub tree_effect: u16,
    pub speech: Vec<&'a str>,
}

// Malformed embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static EFFECTS: std::sync::LazyLock<CallbackEffects<'static>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../content/quests/callback-effects.json"
        ))
        .expect("invalid embedded callback-effects")
    });

#[test]
pub fn loads_callback_effects() {
    assert!(
        MEAD.drinking != MEAD.passed
            && FAIRY.fairy_effect > 0
            && !EFFECTS.nest_creatures.is_empty()
            && EFFECTS
                .nest_creatures
                .iter()
                .all(|&(lo, hi, key)| lo <= hi && hi <= 100 && !key.is_empty())
    );
}

pub fn nest_creature(draw: u8) -> Option<&'static str> {
    EFFECTS
        .nest_creatures
        .iter()
        .find_map(|&(low, high, creature)| (low..=high).contains(&draw).then_some(creature))
}

pub fn shared_projection_target(
    projection: Option<&QuestCallbackProjection>,
    source: u64,
) -> Result<Option<u64>, UseDisposition> {
    // An unknown acknowledgement keeps the affected placement reserved for replay.
    Ok(match projection {
        Some(QuestCallbackProjection::MerchantTrap { barricade, .. }) => match barricade {
            Some((at, _)) => {
                Some(crate::map::view::placement_key(*at, 0).ok_or(UseDisposition::Rejected)?)
            }
            None => Some(source),
        },
        Some(
            QuestCallbackProjection::ReleaseMerchant { .. }
            | QuestCallbackProjection::TimedRemoval { .. },
        ) => Some(source),
        Some(QuestCallbackProjection::TimedTransform { .. }) => Some(source),
        Some(QuestCallbackProjection::TimedTargetTransform { key, .. }) => Some(*key),
        Some(QuestCallbackProjection::ReadsetTransforms { entries, .. }) if entries.len() == 1 => {
            entries.first().map(|(key, _, _)| *key)
        }
        Some(QuestCallbackProjection::TimedPassages { entries, .. }) if entries.len() == 1 => {
            entries.first().map(|entry| entry.key)
        }
        _ => None,
    })
}

pub fn refresh_source_reset(projection: Option<&mut QuestCallbackProjection>, published_due: u64) {
    if let Some(
        QuestCallbackProjection::TimedTransform { due, .. }
        | QuestCallbackProjection::TimedRemoval { due, .. }
        | QuestCallbackProjection::TimedAmphoras { due, .. }
        | QuestCallbackProjection::Scene {
            source_reset: Some((due, _)),
            ..
        }
        | QuestCallbackProjection::ReadsetTransforms {
            reset: Some((due, _)),
            ..
        },
    ) = projection
    {
        *due = published_due;
    }
}

pub struct CallbackFence {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub position: MovementPositionSnapshot,
    pub key: u64,
    pub revision: u64,
    pub character: CurrentCharacterGameplayFence,
    pub lease: Option<crate::foundation::CharacterLease>,
}

impl CallbackFence {
    pub fn current(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        map: &BundleMap,
    ) -> bool {
        let f = self.character;
        runtime.owner_fence().is_ok()
            && runtime.binding().runtime_scope() == f.runtime_scope
            && runtime.binding().scope_generation() == f.scope_ownership_generation
            && runtime.read_actor_position(self.actor) == Ok(self.position)
            && map.facts.object_revision(self.key) == self.revision
            && runtime
                .player_control_facts(self.actor, self.session)
                .is_ok_and(|facts| facts.control_loss.is_none())
            && !states.is_dead(self.actor)
            && states.spell_idle(runtime, self.actor, self.session)
            && states.current_cooldown_transport(
                self.actor,
                self.session,
                f.connection_generation.get(),
            )
            && self.lease_current(runtime)
    }

    pub fn lease_current(&self, runtime: &ChannelRuntimeV1) -> bool {
        runtime.unfenced_player_lease(self.actor, self.session) == Ok(self.lease)
    }
}

/// The command identity fixes the outcome across retries of the same ingress.
pub fn roll_world_tool(
    runtime: &ChannelRuntimeV1,
    cause: &QuestCause,
    key: &str,
    percent: u8,
) -> bool {
    use oteryn_simulation_determinism::DecisionOccurrenceId;
    use oteryn_simulation_determinism::GameplayDecisionRoot;
    use oteryn_simulation_determinism::deterministic_decision_u64;
    use sha2::Digest;
    use sha2::Sha256;

    let QuestCause::Use(command) = cause else {
        return false;
    };
    let digest = Sha256::new()
        .chain_update(b"oteryn:quest-tool-success:v1")
        .chain_update(command.game_session_id().as_bytes())
        .chain_update(command.command_id().get().to_be_bytes())
        .chain_update(key.as_bytes())
        .finalize();
    let mut occurrence = [0; 16];
    occurrence.copy_from_slice(&digest[..16]);
    let root = GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
    deterministic_decision_u64(
        &root,
        DecisionOccurrenceId::from_bytes(occurrence),
        "quest.tool.success",
        0,
    )
    .is_ok_and(|draw| crate::spell::uniform_draw(draw, 1, 100) <= i64::from(percent))
}
