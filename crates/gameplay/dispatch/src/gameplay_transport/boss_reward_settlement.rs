//! Personal loot uses the frozen contribution census and the original immutable table.
//! The ordinary corpse carries no reward loot.
use super::*;
use crate::domain::item_definition::ItemDefinitionFacts;
#[cfg(test)]
use crate::durability::boss_encounter::reward_chest::scoped_death_id;
use crate::durability::boss_encounter::reward_chest::{
    BOSS_REWARD_CONTRIBUTORS_MAX, BossRewardChestPlan, BossRewardContributor, BossRewardDeath,
};
use crate::durability::{DurabilityError, item_mint::TypedDefinitionRef};
use crate::gameplay_transport::gem_atelier_drops;
use oteryn_gameplay_encounter_rules::boss::pity::pity_boss_key;
use oteryn_gameplay_encounters::bosses::reward_chest::{
    FrozenBossContribution, contribution_loot_factors, freeze_personal_rewards, reward_expiry,
    top_contributor,
};
use oteryn_gameplay_foundation::scheduled_events::{NEUTRAL_RATE, rates_at};
#[cfg(test)]
use oteryn_gameplay_items::loot_plan::LootPlan;
use oteryn_gameplay_items::loot_plan::plan_boss_loot_with_bonus;
#[cfg(test)]
use oteryn_gameplay_dispatch_monsters::gameplay_transport::kill_reward::boss_reward_settlement::materialize_plan;
use oteryn_gameplay_dispatch_monsters::gameplay_transport::kill_reward::boss_reward_settlement::{
    GemLootContent, PlanError, append_reward_stacks, materialize_plan_with_gems,
    phosphorus_loot_table, pity_loot_table, roll_phosphorus_sigil,
};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_monsters::gameplay_transport::kill_reward::boss_reward_settlement::{personal_death_id};

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[allow(clippy::expect_used, reason = "bounded owner settlement test fixtures")]
#[path = "boss_reward_settlement_tests.rs"]
mod tests;

#[cfg(test)]
fn plan_personal_death(
    death: [u8; 16],
    boss_key: &str,
    frozen: &boss_reward_contribution::FrozenBossDeath,
    facts: impl Fn(&TypedDefinitionRef) -> Option<ItemDefinitionFacts>,
) -> Result<BossRewardDeath, PlanError> {
    plan_personal_death_with_slots(
        death,
        boss_key,
        frozen,
        facts,
        &[],
        &[],
        (|_: &str| false, None),
    )
}

fn plan_personal_death_with_slots(
    death: [u8; 16],
    boss_key: &str,
    frozen: &boss_reward_contribution::FrozenBossDeath,
    facts: impl Fn(&TypedDefinitionRef) -> Option<ItemDefinitionFacts>,
    bonuses: &[([u8; 16], u16)],
    pity: &[([u8; 16], u16)],
    content: (impl Fn(&str) -> bool, Option<GemLootContent<'_>>),
) -> Result<BossRewardDeath, PlanError> {
    let (equipment, gem_content) = content;
    let archfoe = frozen
        .reward
        .boss
        .as_ref()
        .is_some_and(|boss| boss.category.eq_ignore_ascii_case("archfoe"));
    if frozen.participants.len() > BOSS_REWARD_CONTRIBUTORS_MAX {
        return Err(PlanError::InvalidCensus);
    }
    let mut participants = frozen.participants.iter().collect::<Vec<_>>();
    participants.sort_by_key(|participant| *participant.character.as_bytes());
    if participants
        .windows(2)
        .any(|pair| pair[0].character == pair[1].character)
        || participants
            .iter()
            .any(|participant| participant.lease_generation == 0)
    {
        return Err(PlanError::InvalidCensus);
    }
    let census = participants
        .iter()
        .map(|participant| FrozenBossContribution {
            character: *participant.character.as_bytes(),
            contribution: participant.contribution,
        })
        .collect::<Vec<_>>();
    let factors = contribution_loot_factors(&census);
    let top = top_contributor(&census);
    let mut contributors = Vec::with_capacity(participants.len());
    for participant in participants {
        let character_id =
            crate::domain::CharacterId::from_bytes(*participant.character.as_bytes())
                .map_err(|_| PlanError::InvalidIdentity)?;
        contributors.push(BossRewardContributor {
            character_id,
            session_id: participant.session,
            lease_generation: participant.lease_generation,
            contribution: participant.contribution,
        });
    }
    let expires = reward_expiry(frozen.died_at_unix_ms).ok_or(PlanError::Overflow)?;
    // Crystal monstertype.lua:12-15 multiplies the contribution factor for reward bosses.
    // The frozen lethal timestamp keeps the rate stable across a deferred drain or replay.
    let death_second =
        i64::try_from(frozen.died_at_unix_ms / 1_000).map_err(|_| PlanError::Overflow)?;
    let scheduled_factor = f64::from(rates_at(death_second).boss_loot) / f64::from(NEUTRAL_RATE);
    let level = frozen.phosphorus_difficulty.map_or(0, |(_, level)| level);
    let difficulty_factor = f64::from(100 + u16::from(level) * 2) / 100.0;
    let difficulty_table = phosphorus_loot_table(&frozen.reward.loot_table, level);
    let base_loot = difficulty_table
        .as_ref()
        .unwrap_or(&frozen.reward.loot_table);
    let mut failure = None;
    // The existing personal-container owner freezes eligibility before invoking the loot
    // callback. A fallible roll rejects the entire death plan; its empty temporary result
    // cannot escape this function as an earned-but-empty durable entitlement.
    let personal = freeze_personal_rewards(boss_key, death, expires, &census, |character, _| {
        let planned = (|| {
            let index = census
                .iter()
                .position(|row| row.character == character)
                .ok_or(PlanError::InvalidCensus)?;
            let bonus = bonuses
                .iter()
                .find(|(c, _)| *c == character)
                .map_or(0, |(_, b)| *b);
            let rolls = crate::gameplay_transport::boss_encounter::slot_bonus_rolls(
                bonus, death, &character,
            );
            let pity_bonus = pity
                .iter()
                .find(|(c, _)| *c == character)
                .map_or(0, |(_, b)| *b);
            let boosted = pity_loot_table(base_loot, pity_bonus);
            let loot = plan_boss_loot_with_bonus(
                death,
                character,
                frozen
                    .reward
                    .loot_table_ref
                    .as_ref()
                    .ok_or(PlanError::ContentUnavailable)?,
                boosted.as_ref().unwrap_or(base_loot),
                factors[index] * scheduled_factor * difficulty_factor,
                top == Some(character),
                rolls,
                &equipment,
            )
            .map_err(PlanError::Loot)?;
            let gems = match &gem_content {
                Some(content) if archfoe => gem_atelier_drops::roll(
                    content.table,
                    content.digest,
                    death,
                    character,
                    gem_atelier_drops::Source::Archfoe,
                )
                .ok_or(PlanError::ContentUnavailable)?,
                _ => Vec::new(),
            };
            let mut items = materialize_plan_with_gems(loot, &facts, gems)?;
            if roll_phosphorus_sigil(death, character, level) {
                let definition = TypedDefinitionRef {
                    family: "Item".into(),
                    production_key:
                        crate::durability::quest_world_callback::phosphorus_world::AURIC_MOON_SIGIL
                            .into(),
                    revision_ref: "definition-r1".into(),
                };
                append_reward_stacks(&mut items, (definition, 1), None, &facts)?;
            }
            Ok(items)
        })();
        match planned {
            Ok(items) => items,
            Err(error) => {
                failure.get_or_insert(error);
                Vec::new()
            }
        }
    });
    if let Some(error) = failure {
        return Err(error);
    }
    let mut chests = Vec::with_capacity(personal.len());
    for chest in personal {
        let participant = contributors
            .iter()
            .find(|row| row.character_id.as_bytes() == &chest.character)
            .ok_or(PlanError::InvalidCensus)?;
        chests.push(BossRewardChestPlan {
            character_id: participant.character_id,
            session_id: participant.session_id,
            lease_generation: participant.lease_generation,
            contribution: chest.contribution,
            items: chest.items().to_vec(),
        });
    }
    Ok(BossRewardDeath {
        death,
        boss_key: boss_key.to_owned(),
        minted_at_unix_ms: frozen.died_at_unix_ms,
        contributors,
        chests,
    })
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// A false result terminally refuses the frozen reward plan. Durability errors can retry.
    pub(in crate::gameplay_transport) async fn prepare_boss_rewards(
        &self,
        entry: &PendingKillSettlement,
    ) -> Result<bool, DurabilityError> {
        let admission = self;
        // W03 entitlement creation is independent of the top-damage principal's
        // current presence and must precede the proficiency-only early return.
        if entry.boss_slot_bonuses.get().is_none() {
            if let Some(boss) = entry.row.as_ref().and_then(|row| row.boss.as_ref()) {
                let participants = entry.boss_reward.as_ref().map_or_else(
                    || vec![*entry.facts.principal.character.as_bytes()],
                    |death| {
                        death
                            .participants
                            .iter()
                            .map(|p| *p.character.as_bytes())
                            .collect()
                    },
                );
                let bonuses = admission
                    .root
                    .boss_slot_loot_bonuses(
                        admission.character,
                        admission.holder,
                        entry.facts.death.runtime_scope(),
                        entry.facts.death.scope_ownership_generation(),
                        boss.clone(),
                        participants,
                        entry.facts.died_at_unix_ms,
                        entry.facts.boosted_boss,
                    )
                    .await?;
                let _ = entry.boss_slot_bonuses.set(bonuses);
            } else {
                let _ = entry.boss_slot_bonuses.set(Vec::new());
            }
        }
        self.prepare_personal_boss_rewards(entry).await
    }

    pub(super) async fn settle_activity_boss_defeat(
        &self,
        entry: &PendingKillSettlement,
    ) -> Result<(), DurabilityError> {
        self.monsters().settle_activity_boss_defeat(entry).await
    }

    /// No current recipient lease is needed to issue an earned entitlement. This call is
    /// authorized by the current scope owner and the frozen, retained participant admissions;
    /// collection later proves the recipient's current session independently.
    pub(super) async fn prepare_personal_boss_rewards(
        &self,
        entry: &PendingKillSettlement,
    ) -> Result<bool, DurabilityError> {
        let Some(frozen) = &entry.boss_reward else {
            if oteryn_gameplay_quests::quest::source_deaths::overlord(&entry.creature).is_some()
                || crate::gameplay_transport::quest_kill_objectives::has_grave_boss_credit(entry)
            {
                let plan = crate::durability::boss_encounter::reward_chest::BossDeathAtomicPlan {
                    death: personal_death_id(entry.facts.death),
                    boss_key: entry.creature.clone(),
                    minted_at_unix_ms: entry.facts.died_at_unix_ms,
                    rewards: None,
                    phosphorus_difficulty: None,
                };
                let _ = entry.boss_reward_plan.set(plan);
            }
            return Ok(true);
        };
        let admission = self;
        let Some(native) = admission
            .active_generation
            .and_then(|generation| generation.native_gameplay())
        else {
            operator_event("boss_reward_settlement_deferred reason=content_unavailable");
            return Err(DurabilityError::Unavailable);
        };
        let digest = native.source_digest();
        let revision = format!(
            "sha256:{}",
            digest
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        );
        let current_pin = {
            let runtime = admission.runtime.lock().await;
            runtime.owner_fence().is_ok()
                && runtime.binding().runtime_scope() == entry.facts.death.runtime_scope()
                && runtime.binding().scope_generation()
                    == entry.facts.death.scope_ownership_generation()
                && runtime.content_pin().server_artifact_digest() == digest
                && entry.ground.content_revision == revision
        };
        if !current_pin {
            operator_event("boss_reward_settlement_deferred reason=scope_or_content_fenced");
            return Err(DurabilityError::Unavailable);
        }
        if entry.boss_reward_plan.get().is_some() {
            return Ok(true);
        }
        // Use the authored boss identity when present, otherwise the qualified creature key.
        // reward_boss is the native classification; Bosstiary membership is not required.
        let key = if frozen.phosphorus_difficulty.is_some() {
            crate::durability::quest_world_callback::phosphorus_world::FINAL_CREATURE
        } else {
            frozen
                .reward
                .boss
                .as_ref()
                .map_or(entry.creature.as_str(), |boss| boss.key.as_str())
        };
        // Capability 492: read each recipient's Moonsilver pity once, before the roll, so
        // a retry re-plans identical items; the settlement below records the victory.
        if entry.boss_pity.get().is_none() {
            let bonuses = match pity_boss_key(key) {
                None => Vec::new(),
                Some(pity_key) => match admission
                    .root
                    .boss_pity_bonuses(
                        admission.character,
                        admission.holder,
                        entry.facts.death.runtime_scope(),
                        entry.facts.death.scope_ownership_generation(),
                        pity_key,
                        frozen
                            .participants
                            .iter()
                            .map(|participant| *participant.character.as_bytes())
                            .collect(),
                    )
                    .await
                {
                    Ok(bonuses) => bonuses,
                    Err(error) => {
                        operator_event(&format!(
                            "boss_reward_settlement_deferred creature={} reason=pity {error:?}",
                            entry.creature
                        ));
                        return Err(error);
                    }
                },
            };
            let _ = entry.boss_pity.set(bonuses);
        }
        let plan = match plan_personal_death_with_slots(
            personal_death_id(entry.facts.death),
            key,
            frozen,
            |definition| {
                super::super::item_ref_admission::generation_item_facts(native, definition).ok()
            },
            entry
                .boss_slot_bonuses
                .get()
                .map_or(&[][..], |v| v.as_slice()),
            entry.boss_pity.get().map_or(&[][..], |v| v.as_slice()),
            (
                |key: &str| admission.reward_table().is_daily_boss_equipment(key),
                Some(GemLootContent {
                    table: native.reward_table(),
                    digest,
                }),
            ),
        ) {
            Ok(plan) => plan,
            Err(error) => {
                operator_event(&format!(
                    "boss_reward_settlement_refused creature={} reason={error}",
                    entry.creature
                ));
                return Ok(false);
            }
        };
        let mut plan: crate::durability::boss_encounter::reward_chest::BossDeathAtomicPlan =
            plan.into();
        plan.phosphorus_difficulty = frozen.phosphorus_difficulty;
        let _ = entry.boss_reward_plan.set(plan);
        Ok(true)
    }
}
