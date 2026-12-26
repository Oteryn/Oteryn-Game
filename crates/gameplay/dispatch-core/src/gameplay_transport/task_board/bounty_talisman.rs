//! Core part of `gameplay_transport::task_board::bounty_talisman`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::host::AdmissionOwners;
use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::task_board::BountyTalismanSnapshot;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::spell::combat_batch::OwnerCombatBatch;
use crate::spell::combat_batch::OwnerCombatChange;
use oteryn_gameplay_combat_rules::elite_bounty;
use oteryn_simulation_determinism::DecisionOccurrenceId;
use oteryn_simulation_determinism::GameplayDecisionRoot;
use oteryn_simulation_determinism::deterministic_decision_u64;

pub type SpellLeech = (ExactActorRef, u16, u16);

pub(in crate::gameplay_transport) fn damage_effect(change: &OwnerCombatChange) -> bool {
    matches!(
        change,
        OwnerCombatChange::Damage { .. } | OwnerCombatChange::DamageWithHealing { .. }
    )
}

pub fn activated(bonus: i64, roll: u64, chance: u64) -> u16 {
    if (1..=chance).contains(&roll) {
        u16::try_from(bonus.max(0)).unwrap_or(u16::MAX)
    } else {
        0
    }
}

/// Canary rules.lua:1215-1238: one uniform 1..=100 draw per effect. Each path
/// has its own deterministic stream and therefore shifts no combat/charm draw.
pub fn hit_bonuses(
    snapshot: &BountyTalismanSnapshot,
    race: &str,
    root: &GameplayDecisionRoot,
    occurrence: DecisionOccurrenceId,
    ordinal: u16,
) -> Option<[u16; 2]> {
    let levels = snapshot.bonuses(race);
    let mut result = [0; 2];
    for (path, (key, chance)) in [("bounty.talisman.damage", 15), ("bounty.talisman.life", 10)]
        .into_iter()
        .enumerate()
    {
        if levels[path] <= 0 {
            continue;
        }
        let mut attempt = 0_u64;
        loop {
            let index = (u64::from(ordinal) << 32) | attempt;
            let value = deterministic_decision_u64(root, occurrence, key, index).ok()?;
            if value < u64::MAX - u64::MAX % 100 {
                result[path] = activated(levels[path], value % 100 + 1, chance);
                break;
            }
            attempt = attempt.checked_add(1).filter(|v| *v < (1 << 32))?;
        }
    }
    Some(result)
}

/// Canary on_combat_taskboard.lua:17-20 and Crystal combat.cpp:918-923.
pub fn damage(amount: i64, bonus: u16) -> i64 {
    crate::spell::magnitude_owner::boost_creature_damage(amount, 0, bonus)
}

/// Scale retained leech damage beside its hit, excluding only the separate Prey
/// stage. Existing Talisman/elite policy and deterministic draws stay unchanged.
pub fn apply_spell_bonuses_with_leech(
    runtime: &ChannelRuntimeV1,
    batch: &mut OwnerCombatBatch,
    snapshot: &BountyTalismanSnapshot,
    root: &GameplayDecisionRoot,
    occurrence: DecisionOccurrenceId,
    leech_inputs: &mut [super::host::Target],
    (states, mut owner): (
        &super::host::ChannelSpellStates,
        Option<&mut crate::spell::magnitude_owner::PreparedMagnitudeOwner>,
    ),
) -> Option<Vec<SpellLeech>> {
    let mut leech = Vec::new();
    let mut cursor = 0;
    for effect in &mut batch.effects {
        let (magnitude, heals) = match &mut effect.change {
            OwnerCombatChange::Damage { magnitude, .. } => (magnitude, false),
            OwnerCombatChange::DamageWithHealing { damage, .. } => (damage, true),
            _ => continue,
        };
        let Ok(creature) = runtime.companion_snapshot(effect.target) else {
            continue;
        };
        let race = &creature.state.policy.definition_key;
        let [extra_damage, extra_life] =
            hit_bonuses(snapshot, race, root, occurrence, effect.sub_ordinal)?;
        let elite = snapshot.elite(race);
        let prey = states.prey_percent(
            runtime,
            batch.caster,
            batch.command.game_session_id(),
            race,
            1,
            batch
                .now_us
                .map_or_else(|| batch.now_ms.saturating_mul(1_000), |at| at.get()),
        );
        let parts = if let Some(owner) = owner.as_deref_mut() {
            owner
                .apply_creature_damage_modifiers(
                    &mut cursor,
                    effect.target,
                    effect.sub_ordinal,
                    *magnitude,
                    (prey, extra_damage, elite),
                )
                .ok()?
        } else {
            None
        };
        let finish = |amount| {
            let amount = damage(amount, extra_damage);
            if elite {
                elite_bounty::outgoing_component(amount)
            } else {
                amount
            }
        };
        *magnitude = parts.map_or_else(
            || {
                let base = if heals {
                    *magnitude
                } else {
                    crate::gameplay_transport::prey::damage(*magnitude, prey)
                };
                finish(base)
            },
            |(amount, _)| amount,
        );
        if let Some(input) = leech_inputs
            .iter_mut()
            .find(|input| input.target == effect.target && input.ordinal == effect.sub_ordinal)
            && let Some(basis) = input.damage.as_mut()
        {
            let scaled = parts.map_or_else(|| finish(i64::from(*basis)), |(_, leech)| leech);
            *basis = u32::try_from(scaled).unwrap_or(u32::MAX);
        }
        if extra_life > 0 {
            leech.push((effect.target, effect.sub_ordinal, extra_life));
        }
    }
    Some(leech)
}

impl super::host::ChannelSpellStates {
    pub fn set_elite_bounty(
        &mut self,
        runtime: &ChannelRuntimeV1,
        session: GameSessionId,
        race: Option<&str>,
    ) {
        // Another session's row ends when its reader finds no live state, or when a player joins.
        self.elite_bounties.remove(&session);
        if let Some(race) = race
            && let Ok(Some((actor, _))) = runtime.positioned_player_for_session(session)
            && runtime.player_control_facts(actor, session).is_ok()
        {
            self.elite_bounties
                .insert(session, (actor, race.to_owned()));
        }
    }
    /// The condition owner has already qualified the tick. Historical race facts
    /// identify its creature even after that exact source generation retires.
    pub(in crate::gameplay_transport) fn elite_condition_damage(
        &self,
        runtime: &ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        provenance: &crate::foundation::condition::ConditionProvenance<String>,
        amount: u32,
    ) -> u32 {
        use crate::foundation::condition::{ConditionHistoricalSource, ConditionSourceKind};
        if provenance.source_kind != ConditionSourceKind::Creature {
            return amount;
        }
        let race = match provenance.historical_source.as_ref() {
            Some(ConditionHistoricalSource::Creature { key, .. }) => Some(key.as_str()),
            Some(ConditionHistoricalSource::Unpublishable {
                creature_key: Some(key),
                ..
            }) => Some(key.as_str()),
            _ => None,
        };
        let elite = if let Some(race) = race {
            self.elite_bounty(runtime, target, session, race)
        } else {
            // Older live-source conditions have an exact placement label but no history.
            let named = provenance.source.as_deref().and_then(placement_label);
            named.is_some_and(|named| {
                runtime
                    .placed_actor_named(named)
                    .filter(|source| runtime.contains_live_creature(*source))
                    .and_then(|source| runtime.companion_snapshot(source).ok())
                    .is_some_and(|source| {
                        let race = &source.state.policy.definition_key;
                        self.elite_bounty(runtime, target, session, race)
                    })
            })
        };
        if elite {
            elite_bounty::incoming(amount)
        } else {
            amount
        }
    }
    pub fn elite_bounty(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        race: &str,
    ) -> bool {
        self.get(runtime, actor, session).is_some()
            && self
                .elite_bounties
                .get(&session)
                .is_some_and(|(present, key)| *present == actor && key == race)
    }
}

/// The placement identity in a `creature:<32 lowercase hex digits>` label.
pub fn placement_label(source: &str) -> Option<[u8; 16]> {
    let digits = source.strip_prefix("creature:")?;
    if digits.len() != 32
        || !digits
            .bytes()
            .all(|digit| matches!(digit, b'0'..=b'9' | b'a'..=b'f'))
    {
        return None;
    }
    let mut identity = [0; 16];
    for (byte, pair) in identity
        .iter_mut()
        .zip(digits.as_bytes().as_chunks::<2>().0)
    {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(identity)
}

impl AdmissionOwners<'_, '_, '_> {
    /// Read before taking Channel guards and while the caller owns the spell lane.
    /// Commands that change bounty/equipment use that same lane.
    pub async fn bounty_talisman_for_session(
        &self,
        session: GameSessionId,
    ) -> Result<BountyTalismanSnapshot, CharacterProgressionError> {
        let Some(fence) = self.current_quest_fence_durable(session).await? else {
            return Ok(BountyTalismanSnapshot::default());
        };
        let snapshot = self
            .root
            .read_bounty_talisman(self.character, self.holder, fence)
            .await?;
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        states.set_elite_bounty(&runtime, session, snapshot.elite_race());
        Ok(snapshot)
    }
}
