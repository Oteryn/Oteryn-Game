//! NPC greeting hazards have no PvP attacker. Use the ordinary fire condition
//! for delayed damage, conflict resolution, cleansing and logout persistence.
use super::ChannelSpellStates;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use oteryn_gameplay_domain::domain::condition::{ConditionValues, DotElement};
use oteryn_gameplay_foundation::foundation::condition::{
    ApplicationFacts, ConditionDefinition, ConditionProvenance, ConditionSourceKind,
};
use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};
use std::sync::LazyLock;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GreetingPenalty {
    npc: String,
    greetings: Vec<String>,
    pub reply: String,
    condition: String,
    damage: u32,
    ticks: u32,
    interval_ms: u32,
    #[serde(rename = "sources")]
    _sources: Vec<String>,
}

#[allow(
    clippy::expect_used,
    reason = "invalid embedded content is a build defect"
)]
static RULES: LazyLock<Vec<GreetingPenalty>> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/npcs/greeting-penalties.json"
    ))
    .expect("invalid NPC greeting penalties")
});

pub fn penalty(npc: &str, words: &[String]) -> Option<&'static GreetingPenalty> {
    RULES
        .iter()
        .find(|rule| rule.npc == npc && words.iter().any(|word| rule.greetings.contains(word)))
}

pub fn is_greeting_damage(provenance: &ConditionProvenance<String>) -> bool {
    provenance.source_kind == ConditionSourceKind::Field
        && provenance.lineage.is_none()
        && RULES.iter().any(|rule| {
            provenance.source.as_deref() == Some(rule.npc.as_str())
                && provenance.definition_key == rule.condition
        })
}

impl GreetingPenalty {
    fn definition(&self) -> Option<ConditionDefinition> {
        let total = self.damage.checked_mul(self.ticks)?;
        ConditionDefinition::new(
            &self.condition,
            1,
            ConditionValues::DamageOverTime {
                element: DotElement::Fire,
                total_min: total,
                total_max: total,
                per_tick: self.damage,
                interval_ms: self.interval_ms,
                delayed: true,
            },
        )
    }

    pub fn apply(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        now: u64,
    ) -> bool {
        if states.is_dead(actor) || !states.spell_idle(runtime, actor, session) {
            return false;
        }
        let Some(state) = states.get(runtime, actor, session) else {
            return false;
        };
        let (Some(definition), Ok(base_speed), Ok(protected)) = (
            self.definition(),
            u16::try_from(state.owned_base_speed()),
            runtime.current_player_reentry_protection(actor, session, now),
        ) else {
            return false;
        };
        let mut occurrence = *session.as_bytes();
        for (byte, id) in occurrence.iter_mut().zip(command_id.to_be_bytes()) {
            *byte ^= id;
        }
        let root = GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
        let facts = ApplicationFacts {
            now,
            base_speed,
            mana_shield_capacity: 0,
            target_reentry_protected: protected,
            source_reentry_protected: false,
            target_is_player: true,
            decision_root: &root,
            occurrence: DecisionOccurrenceId::from_bytes(occurrence),
        };
        let expected = state.owned_conditions();
        let mut conditions = expected.clone();
        if conditions
            .apply(
                &definition,
                Some(self.npc.clone()),
                ConditionSourceKind::Field,
                &[],
                &facts,
            )
            .is_err()
        {
            return false;
        }
        let mut next = state.clone();
        next.apply_batch_conditions(expected, &conditions).is_ok()
            && next.advance_batch_revision().is_ok()
            && states.commit(runtime, actor, session, next)
    }
}

#[test]
fn embedded_greeting_penalties_have_valid_delayed_damage() {
    assert!(!RULES.is_empty());
    for rule in RULES.iter() {
        assert!(rule.definition().is_some());
        assert!(!rule.greetings.is_empty());
        assert!(penalty(&rule.npc, &rule.greetings).is_some());
        assert!(penalty(&rule.npc, &[]).is_none());
    }
}
