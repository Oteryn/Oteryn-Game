//! Personal loot uses the frozen contribution census and the original immutable table.
//! The ordinary corpse carries no reward loot.

use crate::combat::{LootDefinitionRef, LootTableEntry};
use crate::content::creature_reward::CreatureRewardTable;
use crate::domain::item_definition::ItemDefinitionFacts;
use crate::durability::DurabilityError;
use crate::durability::boss_encounter::reward_chest::{
    BOSS_REWARD_CONTRIBUTORS_MAX, BOSS_REWARD_ITEMS_MAX, BossRewardChestPlan,
    BossRewardContributor, BossRewardDeath, BossRewardItem, scoped_death_id,
};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::foundation::CreatureDeathOccurrenceKey;
use crate::gameplay_transport::host::{MonsterHost, MonsterOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::gem_atelier_drops;
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::PendingKillSettlement;
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::boss_reward_contribution::{
    FrozenBossDeath, slot_bonus_rolls,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::operator_event;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_kill_objectives::has_grave_boss_credit;
use oteryn_gameplay_encounter_rules::boss::pity::{
    boosted_probability_ppm, is_pity_item, pity_boss_key,
};
use oteryn_gameplay_encounters::bosses::reward_chest::{
    FrozenBossContribution, contribution_loot_factors, freeze_personal_rewards, reward_expiry,
    top_contributor,
};
use oteryn_gameplay_foundation::scheduled_events::{NEUTRAL_RATE, rates_at};
use oteryn_gameplay_items::item_ref_admission::generation_item_facts;
use oteryn_gameplay_items::loot_plan::{
    LootPlan, LootPlanEntry, LootPlanError, LootTableDefinition, plan_boss_loot_with_bonus,
};

#[derive(Debug)]
pub enum PlanError {
    InvalidCensus,
    InvalidIdentity,
    ContentUnavailable,
    Loot(LootPlanError),
    TooManyItems,
    Overflow,
}

impl std::fmt::Display for PlanError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Loot(error) => write!(formatter, "loot: {error}"),
            Self::InvalidCensus => formatter.write_str("invalid contribution census"),
            Self::InvalidIdentity => formatter.write_str("invalid captured identity"),
            Self::ContentUnavailable => formatter.write_str("item content unavailable"),
            Self::TooManyItems => formatter.write_str("reward item bound exceeded"),
            Self::Overflow => formatter.write_str("quantity overflow"),
        }
    }
}

/// A scope-owned death has one identity shared by all its recipients. XP occurrences are
/// per-principal and must not be substituted for this sealed actor-generation identity.
pub fn personal_death_id(death: CreatureDeathOccurrenceKey) -> [u8; 16] {
    scoped_death_id(
        death.runtime_scope(),
        death.scope_ownership_generation().get(),
        death.actor_local_id(),
        death.actor_local_generation(),
    )
}

pub type RewardQuantity = (TypedDefinitionRef, u64);

pub struct RewardTotal {
    pub item: RewardQuantity,
    pub children: Vec<RewardQuantity>,
}

pub fn reward_quantity(entry: LootPlanEntry) -> Result<RewardQuantity, PlanError> {
    if entry.needs_subtype_state() {
        return Err(PlanError::Loot(LootPlanError::UnsupportedItemSubtype));
    }
    if entry.quantity == 0 {
        return Err(PlanError::ContentUnavailable);
    }
    Ok((
        TypedDefinitionRef {
            family: entry.item.family,
            production_key: entry.item.production_key,
            revision_ref: entry.item.revision_ref,
        },
        u64::from(entry.quantity),
    ))
}

#[cfg(any(test, feature = "test-support"))]
pub fn materialize_plan(
    plan: LootPlan,
    facts: &impl Fn(&TypedDefinitionRef) -> Option<ItemDefinitionFacts>,
) -> Result<Vec<BossRewardItem>, PlanError> {
    materialize_plan_with_gems(plan, facts, Vec::new())
}

/// Retain the first-seen stack order. Donor gems seed the personal loot before
/// the ordinary roll, and a child's stack only aggregates within its container.
pub fn materialize_plan_with_gems(
    plan: LootPlan,
    facts: &impl Fn(&TypedDefinitionRef) -> Option<ItemDefinitionFacts>,
    gems: Vec<(LootDefinitionRef, u32)>,
) -> Result<Vec<BossRewardItem>, PlanError> {
    let mut totals: Vec<_> = gems
        .into_iter()
        .map(|(gem, count)| RewardTotal {
            item: (
                TypedDefinitionRef {
                    family: gem.family,
                    production_key: gem.production_key,
                    revision_ref: gem.revision_ref,
                },
                u64::from(count),
            ),
            children: Vec::new(),
        })
        .collect();
    let mut entries = plan.entries.into_iter().enumerate().peekable();
    while let Some((index, entry)) = entries.next() {
        if entry.parent.is_some() {
            return Err(PlanError::ContentUnavailable);
        }
        let item = reward_quantity(entry)?;
        let mut children = Vec::<RewardQuantity>::new();
        while entries
            .peek()
            .is_some_and(|(_, entry)| entry.parent.is_some())
        {
            let (_, child) = entries.next().ok_or(PlanError::ContentUnavailable)?;
            if child.parent != Some(index) {
                return Err(PlanError::ContentUnavailable);
            }
            let (definition, quantity) = reward_quantity(child)?;
            if let Some((_, count)) = children.iter_mut().find(|(key, _)| *key == definition) {
                *count = count.checked_add(quantity).ok_or(PlanError::Overflow)?;
            } else {
                children.push((definition, quantity));
            }
        }
        if children.is_empty()
            && let Some(total) = totals
                .iter_mut()
                .find(|total| total.children.is_empty() && total.item.0 == item.0)
        {
            total.item.1 = total
                .item
                .1
                .checked_add(item.1)
                .ok_or(PlanError::Overflow)?;
        } else {
            totals.push(RewardTotal { item, children });
        }
    }
    let mut items = Vec::new();
    for total in totals {
        let start = items.len();
        let capacity = append_reward_stacks(&mut items, total.item, None, facts)?;
        if total.children.is_empty() {
            continue;
        }
        let capacity = capacity
            .filter(|_| items.len() == start + 1)
            .ok_or(PlanError::ContentUnavailable)?
            .min(crate::durability::item_transfer::GAMEITEM01_CONTAINER_ENTRIES_MAX);
        let parent = u16::try_from(start + 1).map_err(|_| PlanError::TooManyItems)?;
        for child in total.children {
            append_reward_stacks(&mut items, child, Some(parent), facts)?;
        }
        if items.len() - start - 1 > capacity as usize {
            return Err(PlanError::TooManyItems);
        }
    }
    Ok(items)
}

pub fn append_reward_stacks(
    items: &mut Vec<BossRewardItem>,
    (definition, mut quantity): RewardQuantity,
    parent_ordinal: Option<u16>,
    facts: &impl Fn(&TypedDefinitionRef) -> Option<ItemDefinitionFacts>,
) -> Result<Option<u32>, PlanError> {
    let item = facts(&definition).ok_or(PlanError::ContentUnavailable)?;
    if item.definition != definition {
        return Err(PlanError::ContentUnavailable);
    }
    // Use the same D82 admissibility as collection and its op4 audit.
    let (maximum, _) = oteryn_gameplay_items::stacking::stack_maximum(item.stack)
        .map_err(|_| PlanError::ContentUnavailable)?;
    if item.container_capacity.is_some() && maximum != 1 {
        return Err(PlanError::ContentUnavailable);
    }
    let stacks = quantity.div_ceil(u64::from(maximum));
    if stacks > BOSS_REWARD_ITEMS_MAX.saturating_sub(items.len()) as u64 {
        return Err(PlanError::TooManyItems);
    }
    while quantity > 0 {
        let count = quantity.min(u64::from(maximum)) as u32;
        items.push(BossRewardItem {
            definition: definition.clone(),
            quantity: count,
            parent_ordinal,
        });
        quantity -= u64::from(count);
    }
    Ok(item.container_capacity)
}

/// Capability 492: the recipient's own copy of the boss table with every Moonsilver
/// equipment entry's chance raised by its pity bonus. `None` keeps the shared table.
pub fn pity_loot_table(
    table: &LootTableDefinition,
    bonus_permille: u16,
) -> Option<LootTableDefinition> {
    if bonus_permille == 0
        || !table
            .entries
            .iter()
            .any(|entry| is_pity_item(&entry.item.production_key))
    {
        return None;
    }
    let mut boosted = table.clone();
    for entry in &mut boosted.entries {
        if is_pity_item(&entry.item.production_key) {
            entry.probability_ppm = entry
                .probability_ppm
                .map(|base| boosted_probability_ppm(base, bonus_permille));
        }
    }
    Some(boosted)
}

pub fn phosphorus_loot_table(
    table: &LootTableDefinition,
    level: u8,
) -> Option<LootTableDefinition> {
    if level < PHOSPHORUS.drops[0].1 {
        return None;
    }
    let mut table = table.clone();
    for (key, minimum, probability_ppm) in PHOSPHORUS.drops {
        if level >= minimum {
            table.entries.push(LootTableEntry {
                item: LootDefinitionRef::new("Item", key, "definition-r1"),
                min_count: 1,
                max_count: 1,
                probability_ppm: Some(probability_ppm),
                details: Default::default(),
            });
        }
    }
    Some(table)
}

pub fn roll_phosphorus_sigil(death: [u8; 16], character: [u8; 16], level: u8) -> bool {
    let chance = PHOSPHORUS.base_ppm
        + u64::from(level.saturating_sub(PHOSPHORUS.sigil_minimum)) * PHOSPHORUS.step_ppm;
    level >= PHOSPHORUS.sigil_minimum
        && oteryn_gameplay_items::reward_bag::reward_bag_bounded_draw(
            death, 0, character, b'A', 1_000_000,
        )
        .is_some_and(|roll| roll < chance)
}

pub struct GemLootContent<'a> {
    pub table: &'a CreatureRewardTable,
    pub digest: [u8; 32],
}

pub fn plan_personal_death_with_slots(
    death: [u8; 16],
    boss_key: &str,
    frozen: &FrozenBossDeath,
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
    // Lever proof is guaranteed even when a different player dealt every hit.
    let factors = if oteryn_gameplay_encounter_rules::boss::lever_census(boss_key) {
        vec![1.0; census.len()]
    } else {
        contribution_loot_factors(&census)
    };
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
    let guarantee = super::party_reward::Drop::prepare(boss_key, &census, &base_loot.entries)?;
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
            let rolls = slot_bonus_rolls(bonus, death, &character);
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
            if let Some(drop) = &guarantee {
                drop.apply(index, &mut items, &facts)?;
            }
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

impl<H: MonsterHost> MonsterOwner<'_, '_, '_, '_, H> {
    /// A false result terminally refuses the frozen reward plan. Durability errors can retry.
    pub async fn prepare_boss_rewards(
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

    /// No current recipient lease is needed to issue an earned entitlement. This call is
    /// authorized by the current scope owner and the frozen, retained participant admissions;
    /// collection later proves the recipient's current session independently.
    pub async fn prepare_personal_boss_rewards(
        &self,
        entry: &PendingKillSettlement,
    ) -> Result<bool, DurabilityError> {
        let Some(frozen) = &entry.boss_reward else {
            if oteryn_gameplay_quests::quest::source_deaths::overlord(&entry.creature).is_some()
                || has_grave_boss_credit(entry)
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
            |definition| generation_item_facts(native, definition).ok(),
            entry
                .boss_slot_bonuses
                .get()
                .map_or(&[][..], |v| v.as_slice()),
            entry.boss_pity.get().map_or(&[][..], |v| v.as_slice()),
            (
                |key: &str| admission.host.reward_table().is_daily_boss_equipment(key),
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

    /// The room's primary native death starts its authored after-kill return
    /// even when that creature creates no personal reward group. W03 keeps its
    /// existing atomic room decision and chest settlement in the transaction below.
    pub async fn settle_activity_boss_defeat(
        &self,
        entry: &PendingKillSettlement,
    ) -> Result<(), DurabilityError> {
        let Some(captured) = &entry.activity_death else {
            return Ok(());
        };
        if entry.boss_reward.is_some() {
            return Ok(());
        }
        let admission = self;
        let Some(native) = admission
            .active_generation
            .and_then(|generation| generation.native_gameplay())
        else {
            operator_event("activity_defeat_deferred reason=content_unavailable");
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
            operator_event("activity_defeat_deferred reason=scope_or_content_fenced");
            return Err(DurabilityError::Unavailable);
        }
        let owner =
            crate::durability::activity_handoff::ActivityHandoffOwner::new(admission.root.clone());
        match owner
            .record_boss_defeat(
                admission.character,
                admission.holder,
                entry.facts.death.runtime_scope(),
                entry.facts.death.scope_ownership_generation(),
                crate::durability::activity_handoff::boss_room::BossDefeatOccurrence {
                    boss_key: &captured.creature,
                    death: personal_death_id(entry.facts.death),
                    minted_unix_ms: captured.died_at_unix_ms,
                },
            )
            .await
        {
            Ok(
                crate::durability::activity_handoff::boss_room::BossRoomDefeatDecision::Recorded {
                    ..
                },
            ) if captured.creature == crate::content::bosses::activity_template::herald::HeraldFireFieldAttack::CREATURE => self
                .host.publish_source_death_portal(&captured.creature)
                .await
                .then_some(())
                .ok_or(DurabilityError::Unavailable),
            Ok(
                crate::durability::activity_handoff::boss_room::BossRoomDefeatDecision::Conflict,
            ) => {
                operator_event(&format!(
                    "activity_defeat_deferred creature={}",
                    captured.creature
                ));
                Err(DurabilityError::CommitRejected)
            }
            Ok(_) => Ok(()),
            Err(error) => Err(error),
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PhosphorusContent {
    #[serde(borrow)]
    pub drops: [(&'static str, u8, u32); 2],
    pub sigil_minimum: u8,
    pub base_ppm: u64,
    pub step_ppm: u64,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static PHOSPHORUS: std::sync::LazyLock<PhosphorusContent> = std::sync::LazyLock::new(|| {
    let content: PhosphorusContent = serde_json::from_str(include_str!(
        "../../../../../../content/loot/phosphorus-rewards.json"
    ))
    .expect("invalid loot/phosphorus-rewards content");
    assert!(content.drops[0].1 <= content.drops[1].1);
    content
});

#[test]
pub fn load_phosphorus_content() {
    assert!(PHOSPHORUS.drops.iter().all(|r| r.2 <= 1_000_000));
}
