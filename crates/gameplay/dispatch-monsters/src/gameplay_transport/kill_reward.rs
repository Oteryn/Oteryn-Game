//! ARCH-KILL-REWARD-LOGOUT-1 §1.3: the Channel's unsettled creature kills. A lethal arm (auto
//! attack, committed cast, fired spell timer) projects the death, captures its facts under the
//! runtime lock and appends one entry; the production drain settles entries in death-admission
//! order after every channel guard is released (§1.2). Shared Task Board completion can affect
//! the next principal's talisman, so a later death cannot pass an unresolved earlier death.
//!
//! Lock order: `runtime → spell_states → attack`, then the queue's own mutex, which is never held
//! across an await. No channel guard is held while a revision slot is acquired or any durable
//! call runs, nor across a terminal release transaction.
//!
//! §1.3 release handshake: a terminal release drains earlier entries, seals its principal
//! identity `(GameSessionId, lease generation)` as `releasing` once the queue holds none, and
//! moves the mark to `committing` just before it sends the transaction. An append for a marked
//! principal is parked under the mark with the mark's phase at that moment.

pub mod boss_reward_settlement;
pub mod late_prey;
pub mod list_experience;
pub mod list_kill;
mod party_reward;
mod seasonal_experience;

use crate::combat::{
    CapturedRewardPrincipal, CombatDeathRewardBestiaryError, CombatDeathRewardLootError,
    CombatDeathRewardXpError, CombatResourceLimitError, CommittedCorpseLoot,
    CreatureDeathRewardAdmissionError, CreatureDeathRewardWithBestiaryOutcome, DeathGroundContext,
    DurabilitySession, animus_mastery_experience, capture_projected_death_facts,
};
use crate::content::bosses::activity_template::primal::PRIMAL_CREATURE;
use crate::content::creature_reward::CreatureRewardRow;
use crate::crystal_death_composition::DeathOutfitGrant;
use crate::durability::DurabilityError;
use crate::durability::account_achievement::{
    BossDeathAchievementRecipient, BossDeathAchievementWork, BossDeathAchievements,
};
use crate::durability::bestiary_progress::{BestiaryKillOutcome, BestiaryProgressError};
use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::item_mint::ItemMintError;
use crate::foundation::runtime_actor_spell_types::CombatBatchReceipt;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use crate::gameplay_transport::host::{MonsterHost, MonsterOwner};
#[cfg(any(test, feature = "test-support"))]
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ChannelAttackStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::creature_death::{
    DeathFlow, DeathScene, LethalHit, ProjectedDeath, RecognisedDeath,
};
#[cfg(any(test, feature = "test-support", feature = "qualification-clock"))]
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::QualificationEchoPortal;
#[cfg(any(test, feature = "test-support"))]
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::TakeOutcome;
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::{
    AppendOutcome, BossAchievementSettlement, CorpseBonusLoot, DeathOutfit, DrainOutcome,
    ForgeDeath, KILLRW_RL_01_UNSETTLED_ENTRIES_PER_CHANNEL_MAX, KillReleaseMark,
    KillSettlementQueue, KillSink, PendingKillSettlement, PreparedKillExperience, REWARDS,
    ReleaseEnd, Seal, SettleReport, SettleVerdict, cradle_boss, exclude_world_loot, refuse,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::operator_event;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::weapon_proficiency::daily_proficiency_points;
use oteryn_gameplay_domain::domain::carrier_values::CarrierError;
#[cfg(test)]
use oteryn_gameplay_encounters::bosses::rotten_blood::bakragore_think::BAKRAGORE_KEY;
use std::sync::{Arc, OnceLock};
#[cfg(any(test, feature = "test-support"))]
use tokio::sync::Mutex as AsyncMutex;

#[cfg(test)]
#[test]
fn loads_primal_entry() {
    assert!(!PRIMAL_CREATURE.is_empty());
}

#[cfg(test)]
#[test]
fn loads_death_creatures() {
    assert!(!BAKRAGORE_KEY.is_empty());
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpawnCohorts {
    pub mage: String,
    pub voice_prefix: String,
    pub wave_prefix: String,
    pub thornfire_prefix: String,
    pub waves: [u8; 2],
    #[serde(rename = "servant")]
    pub _servant: String,
    #[serde(rename = "voice_respawn_ms")]
    pub _voice_respawn_ms: u64,
    #[serde(rename = "mummy_respawn_ms")]
    pub _mummy_respawn_ms: u64,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
pub static COHORTS: std::sync::LazyLock<SpawnCohorts> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/encounters/raids/world-change-spawns.json"
    ))
    .expect("invalid embedded encounters/raids/world-change-spawns.json")
});

#[cfg(test)]
#[test]
fn loads_cohorts() {
    assert!(
        COHORTS.waves[0] <= COHORTS.waves[1] && COHORTS.mage.starts_with(&COHORTS.voice_prefix)
    );
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    static CAST_REWARD_CHECKOUT: std::cell::RefCell<Option<Arc<(tokio::sync::Notify, tokio::sync::Notify)>>>;
}

pub fn apply_hunting_stamina_to_loot(
    loot_table: &mut crate::combat::LootTableDefinition,
    stamina_minutes: Option<u16>,
) {
    if stamina_minutes
        .is_some_and(|minutes| !oteryn_gameplay_characters::stamina::hunting_loot_allowed(minutes))
    {
        loot_table.entries.clear();
        if matches!(
            loot_table.algorithm,
            crate::combat::LootSelectionAlgorithm::DailyBoosted { .. }
        ) {
            // The boosted prefix described the cleared entries, not later corpse drops.
            loot_table.algorithm = crate::combat::LootSelectionAlgorithm::IndependentBernoulliPpm;
        }
        // No ordinary roll remains; death guarantees are appended afterward.
        loot_table.algorithm = crate::combat::LootSelectionAlgorithm::IndependentBernoulliPpm;
    }
}

/// A completed Bestiary entry makes its Charm reward available immediately. Reconciled
/// receipts also mark the title projection, so recovery cannot lose Beastly/class unlocks.
pub fn bestiary_completion_affects_titles(outcome: &BestiaryKillOutcome) -> bool {
    match outcome {
        BestiaryKillOutcome::Committed(kill) | BestiaryKillOutcome::AlreadyCommitted(kill) => {
            kill.kill_count_before < kill.final_kill_threshold
                && kill.kill_count_after >= kill.final_kill_threshold
        }
        BestiaryKillOutcome::Saturated { .. } => false,
    }
}

/// How long the settlement steps of one combat refresh wait for a busy holder. One settlement
/// takes some twenty passes, so it must fit; a cast waits 1 s for the lane a settlement holds.
pub const KILL_REWARD_TURN: std::time::Duration = std::time::Duration::from_millis(750);

/// Carrier floors use the positive spawn-floor convention; map overlay floors are separate.
pub fn world_change_credits(
    creature: &str,
    position: crate::foundation::MovementLocalPosition,
) -> Vec<(
    crate::durability::world_event::changes::counters::CounterKind,
    crate::durability::world_event::changes::counters::Credit,
)> {
    crate::durability::world_event::changes::counters::bindings()
        .map(|bindings| bindings.credits(creature, (position.x, position.y, position.floor)))
        .unwrap_or_default()
}

/// Closed native progression consumers. Missing loot never admits arbitrary XP.
pub fn tracks_native_progression(creature: &str) -> bool {
    oteryn_gameplay_quests::quest::soul_war::SoulWarBoss::from_creature(creature).is_some()
        || oteryn_gameplay_quests::quest::rotten_blood::RottenBloodBoss::from_creature_key(creature)
            .is_some()
        || creature == PRIMAL_CREATURE
        || creature == oteryn_gameplay_quests::quest::source_deaths::ARBAZILOTH_ENRAGED
}

/// Both source onDeath and the later physical drain use this same captured amount.
/// An uncertain XP commit must not resample Animus masteries on retry.
pub async fn prepare_experience(
    owner: &MonsterOwner<'_, '_, '_, '_, impl MonsterHost>,
    entry: &mut PendingKillSettlement,
    rates: oteryn_gameplay_foundation::scheduled_events::EventRates,
) -> Result<Arc<CreatureRewardRow>, CharacterProgressionError> {
    let character = *entry.facts.principal.character.as_bytes();
    if entry.prepared_experience.get().is_none() {
        let principal = crate::domain::CharacterId::from_bytes(character)
            .map_err(|_| CharacterProgressionError::InvalidInput)?;
        let masteries = owner
            .root
            .read_animus_masteries(owner.character, principal)
            .await?;
        freeze_experience(entry, &masteries, rates)?;
    }
    let row = entry
        .row
        .as_mut()
        .ok_or(CharacterProgressionError::InvalidInput)?;
    let base = row.xp_amount.get();
    let prepared = entry
        .prepared_experience
        .get()
        .ok_or(CharacterProgressionError::InvalidInput)?;
    if prepared.creature != entry.creature
        || prepared.character != character
        || prepared.base != base
        || prepared.event_rate != rates.experience
    {
        return Err(CharacterProgressionError::InvalidInput);
    }
    Arc::make_mut(row).xp_amount = prepared.amount;
    entry.source_drop_rates.get_or_insert(rates);
    Ok(Arc::clone(row))
}

/// Freeze the experience of the death with the masteries that its principal has now.
pub fn freeze_experience(
    entry: &PendingKillSettlement,
    masteries: &[String],
    rates: oteryn_gameplay_foundation::scheduled_events::EventRates,
) -> Result<(), CharacterProgressionError> {
    let row = entry
        .row
        .as_ref()
        .ok_or(CharacterProgressionError::InvalidInput)?;
    let base = row.xp_amount.get();
    let mastered = masteries.iter().any(|key| key == &entry.creature);
    let animus =
        animus_mastery_experience(u64::try_from(base).unwrap_or(0), masteries.len(), mastered);
    let _ = entry.prepared_experience.set(PreparedKillExperience {
        creature: entry.creature.clone(),
        character: *entry.facts.principal.character.as_bytes(),
        base,
        event_rate: rates.experience,
        amount: oteryn_simulation_determinism::ExactI64::new(
            i64::try_from(animus).unwrap_or(i64::MAX),
        ),
    });
    Ok(())
}

/// The real lethal callback freezes the same contributors, equipment and party
/// dependencies as ordinary XP. Only the source stack-40 non-summon is admitted.
///
/// Project `target`'s committed death and append its settle (§1.1–§1.3). `lethal` is the
/// attacker whose committed hit was lethal; it is the principal only when no contributor was
/// tracked. Runs under the runtime lock and never awaits.
pub fn record_creature_kill<H: MonsterHost>(
    runtime: &mut ChannelRuntimeV1,
    sink: KillSink<'_>,
    target: ExactActorRef,
    lethal: CapturedRewardPrincipal,
    now_ms: u64,
    observed_at: Option<oteryn_simulation_determinism::SemanticTimeMicros>,
) {
    if runtime.operator_spawn_id(target).is_some() {
        runtime.remove_dead_operator_creature(target);
        return;
    }
    record_quest_encounter_kill::<H>(runtime, sink, target, lethal, now_ms, observed_at, false);
}

pub fn record_quest_encounter_kill<H: MonsterHost>(
    runtime: &mut ChannelRuntimeV1,
    sink: KillSink<'_>,
    target: ExactActorRef,
    lethal: CapturedRewardPrincipal,
    now_ms: u64,
    observed_at: Option<oteryn_simulation_determinism::SemanticTimeMicros>,
    linked: bool,
) {
    let lethal_unix_micros = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|at| i64::try_from(at.as_micros()).ok());
    // Physical statistics precede every reward/principal/Bestiary admission.
    // The owner-issued lethal receipt proves death even for a no-corpse arena
    // or Instance; projections and rewards retain their existing independent rules.
    let snapshot = runtime.companion_snapshot_including_dead(target);
    let soulpit = runtime.soulpit_variant(target);
    let mut defeated = None;
    if let Ok(snapshot) = &snapshot {
        if snapshot.state.master.is_none()
            && !snapshot.state.policy.is_familiar
            && !soulpit.is_some_and(|tag| tag.is_summon)
        {
            let creature = &snapshot.state.policy.definition_key;
            let boss = snapshot.state.policy.reward_boss == Some(true)
                || sink.rewards.boss(creature).is_some()
                || soulpit.is_some_and(|tag| tag.boss.is_some());
            if let Ok(receipt) = runtime
                .borrow_combat_death()
                .committed_lethal_receipt(target)
                && let Ok(death) = receipt.statistics_death_key()
            {
                sink.queue.statistics().capture(
                    runtime,
                    target,
                    death,
                    creature,
                    boss,
                    oteryn_gameplay_dispatch_core::gameplay_transport::npc_trade_command::unix_ms_now(),
                );
                if (boss
                    || runtime.is_raid_boss(target)
                    || runtime
                        .boss_spawns()
                        .iter()
                        .any(|spawn| spawn.actor == Some(target)))
                    && soulpit
                        .is_none_or(|tag| tag.stack == crate::domain::soulpit::SoulpitStack::Boss)
                {
                    defeated = Some(creature.clone());
                }
            }
        }
    } else {
        sink.queue.statistics().source_gap(
            oteryn_gameplay_dispatch_core::gameplay_transport::npc_trade_command::unix_ms_now(),
        );
    }
    let hit = LethalHit {
        target,
        lethal,
        now_ms,
        observed_at,
    };
    for subscriber in H::death_subscribers().lethal {
        match subscriber(&mut sink.scene(runtime), &hit) {
            DeathFlow::Next => {}
            DeathFlow::Linked(peer) => {
                record_quest_encounter_kill::<H>(
                    runtime,
                    sink,
                    peer,
                    lethal,
                    now_ms,
                    observed_at,
                    true,
                );
            }
            DeathFlow::Handled => return,
        }
    }
    let tibiadrome = runtime.is_tibiadrome(target);
    if tibiadrome || soulpit.is_some() {
        if (tibiadrome || defeated.is_some())
            && crate::combat::project_fixed_one_creature_death(
                &mut runtime.borrow_combat_death(),
                target,
            )
            .is_ok()
            && let Some(boss) = defeated
        {
            sink.queue
                .publish_boss_defeat(runtime, target, lethal, boss);
        }
        if !tibiadrome {
            // Soulpit owns its lifecycle and XP, separately from ordinary kill settlement.
            record_soulpit_kill::<H>(runtime, sink, target, lethal, now_ms, observed_at);
        }
        return;
    }
    let snapshot = runtime.companion_snapshot_including_dead(target);
    let wild = snapshot
        .as_ref()
        .is_ok_and(|view| view.state.master.is_none() && !view.state.policy.is_familiar);
    let personal_rewards = snapshot.as_ref().is_ok_and(|view| {
        view.state.master.is_none()
            && !view.state.policy.is_familiar
            && view.state.policy.reward_boss == Some(true)
    });
    let forge_kind = snapshot
        .as_ref()
        .ok()
        .filter(|s| s.state.master.is_none())
        .and_then(|s| s.forge.zip(s.state.policy.forge_difficulty));
    let creature = snapshot.map(|s| s.state.policy.definition_key.clone());
    let pin = runtime.content_pin();
    let hex = |bytes: [u8; 32]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let ground = DeathGroundContext {
        boss_spawn: runtime
            .boss_spawns()
            .iter()
            .find(|s| s.actor == Some(target))
            .map(|s| (s.key.clone(), s.cycle, s.policy)),
        map_revision: format!("sha256:{}", hex(pin.map_revision_digest())),
        content_revision: format!("sha256:{}", hex(pin.server_artifact_digest())),
        ruleset_revision: crate::interaction_chest_use::entry_chest::RULESET_REVISION.into(),
        sim_revision: crate::interaction_chest_use::entry_chest::SIM_REVISION.into(),
        native_room_placement_context: pin.frame_binding_digest().to_vec(),
    };
    let robbery = runtime
        .raid_identity_for_actor_including_dead(target)
        .ok()
        .flatten()
        .filter(|identity| {
            identity.wave == crate::durability::world_event::bank_robbery::RAID_WAVE
                && identity.entry == 0
        })
        .map(|identity| identity.firing_id);
    let daily_boost = runtime.daily_boost().cloned();
    // Freeze the principal's Prey boost on the death turn, before any command can reroll it.
    let first_projection = !runtime.retains_corpse_projection(target);
    if crate::combat::project_fixed_one_creature_death(&mut runtime.borrow_combat_death(), target)
        .is_err()
    {
        return;
    }
    let projected = ProjectedDeath {
        hit,
        first: first_projection,
        defeated: defeated.as_deref(),
    };
    for subscriber in H::death_subscribers().projected {
        match subscriber(&mut sink.scene(runtime), &projected) {
            DeathFlow::Next => {}
            DeathFlow::Linked(peer) => {
                record_quest_encounter_kill::<H>(
                    runtime,
                    sink,
                    peer,
                    lethal,
                    now_ms,
                    observed_at,
                    true,
                );
            }
            DeathFlow::Handled => return,
        }
    }
    let Ok(creature) = creature else {
        refuse("no_loot_binding", "unknown");
        return;
    };
    let recognised = RecognisedDeath {
        hit,
        first: first_projection,
        wild,
        creature: &creature,
    };
    for subscriber in H::death_subscribers().recognised {
        subscriber(&mut sink.scene(runtime), &recognised);
    }
    // Retain room victory independently of loot admission. If a personal reward
    // plan is admitted, its existing atomic settlement consumes the room death;
    // otherwise the nonreward descendant still needs this sealed occurrence.
    let in_instance = matches!(
        target.runtime_scope(),
        crate::foundation::RuntimeScopeRefV1::Instance { .. }
    );
    let overlord = oteryn_gameplay_quests::quest::source_deaths::overlord(&creature).is_some();
    let (activity_death, frozen_death_at, observed_at) = if in_instance || overlord {
        let Some(frozen) = sink
            .queue
            .freeze_death_clock(runtime, target, &creature, observed_at)
        else {
            refuse("death_clock_capture_unavailable", &creature);
            return;
        };
        let frozen_death_at = Some(frozen.died_at_unix_ms);
        // The XP receipt binds the original activity time to this exact death.
        let observed_at = if overlord {
            frozen.observed_at
        } else {
            observed_at
        };
        (in_instance.then_some(frozen), frozen_death_at, observed_at)
    } else {
        (None, None, observed_at)
    };
    let mut owner = runtime.borrow_combat_death();
    let Ok(top) = owner.top_damage_contributor(target) else {
        return;
    };
    if top.is_gone() {
        // The lethal session carries proficiency through the queue; XP keeps its refusal.
        refuse("principal_gone", &creature);
    }
    let (principal, last_damage_at_ms, untracked) = match top.present() {
        Some(winner) => (
            CapturedRewardPrincipal {
                character: winner.character,
                lease_generation: winner.lease_generation,
                session: winner.session,
                actor: winner.actor,
            },
            winner.last_damage_at_ms,
            false,
        ),
        None => (lethal, None, true),
    };
    // Runtime death mode gates copied callbacks independently. Admitted reward
    // bosses keep their private loot even when their deaths use the classic path.
    let full_reward = sink.rewards.row(&creature);
    let personal_reward_row = personal_rewards
        .then(|| full_reward.as_ref().ok().cloned())
        .flatten();
    // Crystal 201189f8 Creature::onDeath awards XP and monster credit before dropCorpse.
    let reward = full_reward.or_else(|reason| {
        sink.rewards
            .reward_boss_corpse(&creature)
            .or_else(|| sink.rewards.corpse_free_progression(&creature))
            .ok_or(reason)
    });
    let Ok(mut facts) =
        capture_projected_death_facts(&mut owner, target, principal, last_damage_at_ms, now_ms)
    else {
        return;
    };
    // Null-source linked damage does not turn the triggering player's hit into
    // damage credit for a boss they never attacked.
    if linked && untracked {
        let entry = PendingKillSettlement::without_materialization(
            facts,
            creature,
            None,
            ground,
            target,
            observed_at,
        );
        accept_encounter_kill::<H>(runtime, sink.queue, sink.prey, entry, lethal_unix_micros);
        return;
    }
    facts.bank_robbery = robbery;
    facts.died_at_unix_ms = u64::try_from(frozen_death_at.unwrap_or_else(|| {
        oteryn_gameplay_foundation::scheduled_events::current_unix_micros().div_euclid(1000)
    }))
    .unwrap_or(0);
    if untracked {
        // The lethal hit is the untracked principal's own clocked damage.
        facts.principal_last_damage_at_ms = Some(facts.death_at_ms);
    }
    let Ok(damage_shares) = owner.reward_damage_shares(target) else {
        refuse("damage_shares_unavailable", &creature);
        return;
    };
    // Crystal hazard_primal.lua:99-135 runs once per death, whatever the reward admission.
    #[cfg(any(test, feature = "test-support"))]
    let forced_hazard_draws = sink.queue.state().forced_hazard_draws;
    #[cfg(not(any(test, feature = "test-support")))]
    let forced_hazard_draws = None;
    if wild
        && first_projection
        && !personal_rewards
        && let Some(drop) = (H::death_subscribers().contributions.hazard_drop)(
            runtime,
            target,
            facts.occurrence,
            &damage_shares
                .iter()
                .map(|share| *share.character.as_bytes())
                .collect(),
            forced_hazard_draws,
        )
    {
        sink.queue.push_hazard_drop(drop);
    }
    let death_outfit_grant = if wild {
        match DeathOutfitGrant::capture(runtime, target) {
            Ok(grant) => grant,
            Err(_) => {
                refuse("death_outfit_capture_unavailable", &creature);
                None
            }
        }
    } else {
        None
    };
    let boss_achievements = if wild {
        capture_boss_achievements(runtime, target, &creature)
    } else {
        None
    };
    if !top.is_gone()
        && let Some(states) = sink.prey
    {
        let receipts = sink.queue.analyser_receipts(runtime, target);
        if let Ok(mut receipts) = receipts.lock()
            && !receipts.kill
        {
            states.analyser.push(
                principal.actor,
                principal.session,
                oteryn_protocol_oteryn::analyser::AnalyserFact::Kill {
                    race: oteryn_gameplay_dispatch_core::gameplay_transport::analyser::race(
                        &creature,
                    ),
                },
            );
            receipts.kill = true;
        }
    }
    let world_encounter = if wild && top.present().is_some() {
        crate::durability::world_event::changes::encounters::EncounterDeath::capture(
            runtime,
            target,
            &creature,
            principal.actor,
            principal.session,
        )
    } else {
        None
    };
    let mummy_death = if wild {
        use oteryn_gameplay_world_change::counter::ordered_use::mummy;
        let cohort = runtime.world_spawn_cohort(target);
        runtime.world_change_cycles().and_then(|(epoch, _)| {
            let (key, generation, home) = cohort?;
            if key != mummy::KEY || epoch.checked_add(1)? != generation {
                return None;
            }
            Some(
                crate::durability::world_event::changes::counters::ordered_use::MummyDeath {
                    epoch: *epoch,
                    at_ms: facts.died_at_unix_ms,
                    member: mummy::bindings()?.death((home.x, home.y, home.floor), &creature)?,
                },
            )
        })
    } else {
        None
    };
    let seasonal_boss = runtime
        .world_spawn_cohort(target)
        .and_then(|(cohort, year, _)| {
            let (key, phase) = cohort.split_once('@')?;
            let season = oteryn_gameplay_world_change::owner::seasonal::seasons()
                .iter()
                .find(|season| season.key == key)?;
            let at_ms = i64::try_from(facts.died_at_unix_ms).ok()?;
            let participants = damage_shares
                .iter()
                .filter(|share| {
                    share.total > 0
                        && share.last_damage_at_ms.is_some_and(|at| {
                            at <= facts.death_at_ms
                                && facts.death_at_ms - at <= season.recent_damage_ms
                        })
                })
                .map(|share| share.character)
                .collect();
            Some(
                crate::durability::world_event::changes::seasonal::BossDeath {
                    season,
                    cohort_year: year,
                    phase: phase.parse().ok()?,
                    boss: creature.clone(),
                    at_ms,
                    participants,
                },
            )
        });
    let spider_death =
        if wild && creature == crate::durability::world_event::changes::variants::SPIDER_BOSS {
            runtime
                .world_change_cycles()
                .map(|(epoch, _)| *epoch)
                .and_then(|epoch| {
                    crate::durability::world_event::changes::variants::SpiderDeath::capture(
                        runtime,
                        target,
                        principal.character,
                        epoch,
                    )
                })
        } else {
            None
        };
    let world_change = if wild {
        runtime.world_change_cycles().and_then(|(epoch, cycles)| {
            let mut credits = world_change_credits(&creature, facts.corpse);
            let cohort = runtime.world_spawn_cohort(target);
            use crate::durability::world_event::changes::counters;
            use crate::durability::world_event::changes::counters::COUNTER_COUNT;
            use crate::durability::world_event::changes::counters::CounterKind;
            use crate::durability::world_event::changes::counters::Credit;
            if let Some((key, _, home)) = cohort {
                credits.extend(counters::bindings().ok().and_then(|bindings| {
                    bindings.cohort_credit(key, &creature, (home.x, home.y, home.floor))
                }));
                if let Some(wave) = key
                    .strip_prefix(&COHORTS.wave_prefix)
                    .and_then(|wave| wave.parse::<u8>().ok())
                    && let Some(ordinal) =
                        oteryn_gameplay_world::terrain_tools::voice_servant_ordinal((
                            home.x, home.y, home.floor,
                        ))
                    && (COHORTS.waves[0]..=COHORTS.waves[1]).contains(&wave)
                {
                    credits.push((
                        CounterKind::TheirMastersVoice,
                        Credit::VoiceServant { wave, ordinal },
                    ));
                } else if let Some(ordinal) =
                    oteryn_gameplay_world_change::phase::home_credit(key, &creature)
                {
                    credits.push((CounterKind::Thornfire, Credit::Kill(ordinal)));
                } else if key == COHORTS.mage {
                    credits.push((CounterKind::TheirMastersVoice, Credit::VoiceMage));
                }
            }
            if credits.is_empty() {
                return None;
            }
            let mut generations = [0; COUNTER_COUNT];
            for kind in crate::durability::world_event::changes::counters::CounterKind::ALL {
                generations[kind.index()] = match cycles.get(kind.key()) {
                    Some(generation) => *generation,
                    None if kind == CounterKind::Thornfire => 0,
                    None => return None,
                };
            }
            if let Some((key, generation, _)) = cohort {
                let kind = if key.starts_with(&COHORTS.voice_prefix) {
                    Some(CounterKind::TheirMastersVoice)
                } else if key.starts_with(&COHORTS.thornfire_prefix) {
                    Some(CounterKind::Thornfire)
                } else {
                    CounterKind::from_key(key)
                };
                if let Some(kind) = kind {
                    generations[kind.index()] = generation;
                }
            }
            Some((
                *epoch,
                crate::durability::world_event::changes::counters::CreditEvent {
                    source_kind: 1,
                    occurrence: crate::durability::party_kill_xp::encode_death_key(facts.death),
                    credits,
                    counter_generations: generations,
                    occurred_at_ms: facts.died_at_unix_ms,
                    character: Some(principal.character),
                },
            ))
        })
    } else {
        None
    };
    let source = sink.rewards.encounter_facts(&creature);
    let prey_checkpoint = sink.prey.and_then(|states| {
        states.prey_kill_checkpoint(
            runtime,
            principal.actor,
            principal.session,
            &creature,
            observed_at.map_or(now_ms.saturating_mul(1000), |at| at.get()),
        )
    });
    let prey_is_late = sink
        .prey
        .is_some_and(|states| states.prey_is_late(principal.session));
    let portal_draw = || {
        (H::death_subscribers().contributions.echo_draw)(
            runtime,
            facts.occurrence,
            "ECHO_WARDEN_PORTAL",
            REWARDS.portal_roll[0],
            REWARDS.portal_roll[1],
        )
    };
    #[cfg(any(test, feature = "test-support", feature = "qualification-clock"))]
    let forced = sink.queue.state().qualification_echo_portal == QualificationEchoPortal::Armed;
    #[cfg(not(any(test, feature = "test-support", feature = "qualification-clock")))]
    let forced = false;
    let echo_effect = (if forced { Some(1) } else { portal_draw() }).and_then(|draw| {
        runtime
            .record_echo_death(
                oteryn_gameplay_entities::carrier::echo_warden::EchoDeathInput {
                    death: facts.death,
                    occurrence: facts.occurrence,
                    bestiary_stars: source.and_then(|source| source.bestiary_stars),
                    has_boss_race: source.is_some_and(|source| source.has_boss_race),
                    draw,
                    now_ms,
                },
            )
            .ok()
    });
    #[cfg(any(test, feature = "test-support", feature = "qualification-clock"))]
    if forced && echo_effect == Some(crate::domain::echo_warden::EchoDeathEffect::SchedulePortal) {
        sink.queue.state().qualification_echo_portal =
            QualificationEchoPortal::Scheduled(facts.occurrence);
    }
    let echo = (echo_effect
        == Some(crate::domain::echo_warden::EchoDeathEffect::FirstSpeciesReward))
    .then(|| {
        (H::death_subscribers().contributions.echo_recipients)(
            runtime,
            source
                .and_then(|source| source.bestiary_stars)
                .unwrap_or(u8::MAX),
            &damage_shares,
        )
    });
    facts.boosted_boss = daily_boost
        .as_ref()
        .is_some_and(|choice| choice.boss == creature);
    let mut row = match reward {
        Ok(row) => row,
        Err(reason) => {
            // Ordinary reward admission remains closed. A recognised native quest
            // death with a present principal may carry its separately sourced work;
            // no fallback invents XP, a loot table, corpse Item or Bestiary race.
            let boss = sink.rewards.boss(&creature);
            if death_outfit_key(&creature).is_none()
                && !overlord
                && death_outfit_grant.is_none()
                && boss_achievements.is_none()
                && boss.is_none()
                && (top.present().is_none()
                    || !(H::death_subscribers().contributions.quest_tracks)(sink.queue, &creature)
                        && !tracks_native_progression(&creature)
                        && !sink.prey.is_some_and(|states| {
                            states.encounter_phases.has_terminal(runtime, target)
                        })
                        && !oteryn_gameplay_quests::quest::source_deaths::tracks_creature(
                            &creature,
                        ))
            {
                refuse(reason.as_str(), &creature);
                // Echo's first-species callback precedes ordinary loot admission in the
                // donor. Missing a native corpse row must not lose these points.
                // A missing native corpse cannot erase the independently frozen
                // Prey kill counter. Its actual settled loot value remains zero.
                if echo.is_some()
                    || prey_checkpoint.is_some()
                    || prey_is_late
                    || spider_death.is_some()
                    || world_change.is_some()
                    || ground.boss_spawn.is_some()
                    || world_encounter.is_some()
                    || seasonal_boss.is_some()
                    || mummy_death.is_some()
                {
                    accept_encounter_kill::<H>(
                        runtime,
                        sink.queue,
                        sink.prey,
                        PendingKillSettlement {
                            facts,
                            creature,
                            row: None,
                            world_loot_exclusion: None,
                            soulpit_experience: None,
                            encounter_experience: None,
                            bosstiary_only: None,
                            boss_slot_bonuses: Arc::new(OnceLock::new()),
                            boss_pity: Arc::new(OnceLock::new()),
                            boss_reward_plan: Arc::default(),
                            ground,
                            target,
                            activity_observed_at: observed_at,
                            activity_at_death: None,
                            damage_shares,
                            death_outfit_grant: None,
                            boss_achievements: None,
                            death_outfit: None,
                            mummy_death,
                            seasonal_boss,
                            spider_death,
                            world_change,
                            world_encounter,
                            prey_checkpoint,
                            late_prey: prey_is_late.then(oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::late_prey::LatePrey::default),
                            forge: None,
                            corpse_bonus_loot: None,
                            echo,
                            callback_loot: Vec::new(),
                            tutorial_loot: Arc::default(),
                            source_callback_loot: None,
                            task_board_recipients: Arc::default(),
                            talisman: Arc::default(),
                            boss_reward: None,
                            activity_death: None,
                            grizzly: None,
                            objectives: None,
                            source_death_pending: false,
                            source_drop_rates: None,
                            prepared_experience: Arc::default(),
                            prepared_loot: Arc::default(),
                            loot_words: Arc::default(),
                            experience_route: Arc::default(),
                            recorded_corpse: Arc::default(),
                            boss_clock_settled: Arc::default(),
                            boss_clock_only: false,
                            source_completion: None,
                            no_progression_logged: false,
                        },
                        lethal_unix_micros,
                    );
                }
                return;
            }
            let entry = if let Some(boss) = boss {
                PendingKillSettlement::for_bosstiary(
                    facts,
                    boss.clone(),
                    ground,
                    target,
                    observed_at,
                )
            } else {
                PendingKillSettlement::without_materialization(
                    facts,
                    creature.clone(),
                    None,
                    ground,
                    target,
                    observed_at,
                )
            };
            let mut entry = entry;
            // Keep source-qualified quest XP independent of ordinary corpse/loot
            // admission. The same native death, bounded frozen census and atomic
            // party XP writer own its eventual progression; no synthetic reward row.
            let personal_objective =
                oteryn_gameplay_quests::quest::native_kill_goals::load().is_ok_and(|goals| {
                    goals.iter().any(|goal| {
                        goal.origins
                            .iter()
                            .any(|origin| origin.creature == creature)
                    })
                }) || oteryn_gameplay_quests::quest::kill_objectives::OBJECTIVES
                    .iter()
                    .any(|objective| objective.creature == creature);
            if top.present().is_some()
                && (tracks_native_progression(&creature) || personal_objective)
            {
                let amount = if tracks_native_progression(&creature) {
                    let Some(amount) = source
                        .and_then(|facts| facts.experience)
                        .and_then(|amount| i64::try_from(amount).ok())
                    else {
                        refuse("encounter_experience_unavailable", &creature);
                        return;
                    };
                    amount
                } else {
                    // Personal objectives still need the exact native death audit
                    // when the corpse is unqualified. This grants no ordinary XP.
                    0
                };
                let Some(amount) = seasonal_experience::apply(runtime, &creature, amount) else {
                    refuse("seasonal_xp_overflow", &creature);
                    return;
                };
                let amount = if daily_boost
                    .as_ref()
                    .is_some_and(|choice| choice.creature == creature)
                {
                    let Some(amount) = amount.checked_mul(2) else {
                        return;
                    };
                    amount
                } else {
                    amount
                };
                let Ok(activity) = (H::death_subscribers().contributions.party_activity)(
                    runtime,
                    principal.character,
                    &damage_shares,
                    sink.activity,
                ) else {
                    refuse("activity_census_unavailable", &creature);
                    return;
                };
                entry.encounter_experience =
                    Some(oteryn_simulation_determinism::ExactI64::new(amount));
                entry.activity_at_death = activity;
            }
            // Crystal creaturescripts_magma_bubble_death.lua:12-23 and M24 kill
            // steps use actual damaging players independently of corpse MINT
            // qualification. Preserve the native lethal ledger on the rowless path.
            entry.damage_shares = damage_shares;
            entry.death_outfit_grant = death_outfit_grant;
            entry.boss_achievements = boss_achievements;
            // Only the actual lethal producer supplies the retained Instance clock.
            entry.activity_death = activity_death;
            entry.spider_death = spider_death;
            entry.world_change = world_change;
            entry.mummy_death = mummy_death;
            entry.seasonal_boss = seasonal_boss;
            refuse(reason.as_str(), &creature);
            entry.prey_checkpoint = prey_checkpoint;
            entry.late_prey = prey_is_late.then(oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::late_prey::LatePrey::default);
            accept_encounter_kill::<H>(runtime, sink.queue, sink.prey, entry, lethal_unix_micros);
            return;
        }
    };
    let Some(amount) = seasonal_experience::apply(runtime, &creature, row.xp_amount.get()) else {
        refuse("seasonal_xp_overflow", &creature);
        return;
    };
    if amount != row.xp_amount.get() {
        Arc::make_mut(&mut row).xp_amount = oteryn_simulation_determinism::ExactI64::new(amount);
    }
    let world_loot_exclusion = runtime.world_loot_exclusion(&creature);
    exclude_world_loot(&mut row, world_loot_exclusion);
    let mut loot_reasons = oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::loot_notice::LootReasons::default();
    if let Some(choice) = daily_boost {
        let boosted_creature = creature == choice.creature;
        let boosted_boss = creature == choice.boss;
        if boosted_creature {
            let Ok(base) = u64::try_from(row.xp_amount.get()) else {
                return;
            };
            let Ok(amount) = crate::content::daily_boost::apply_daily_boost(
                base,
                &creature,
                &choice.creature,
                (2, 1),
            )
            .and_then(|v| {
                i64::try_from(v).map_err(|_| crate::content::daily_boost::DailyBoostError::Overflow)
            }) else {
                refuse("daily_boost_xp_overflow", &creature);
                return;
            };
            Arc::make_mut(&mut row).xp_amount =
                oteryn_simulation_determinism::ExactI64::new(amount);
        }
        if boosted_creature || boosted_boss {
            let row = Arc::make_mut(&mut row);
            if row.loot_table.algorithm
                == crate::combat::LootSelectionAlgorithm::IndependentBernoulliPpm
            {
                // Canary's default boss bonus is +250%: two additional rolls and a
                // deterministic third using the Reference inclusive 0..=100 draw.
                let extra_rolls = if boosted_boss {
                    use sha2::Digest;
                    use sha2::Sha256;
                    let mut hash = Sha256::new();
                    hash.update(b"oteryn:daily-boost:boss-roll:v1");
                    hash.update(facts.occurrence);
                    let digest = hash.finalize();
                    let draw = u64::from_be_bytes([
                        digest[0], digest[1], digest[2], digest[3], digest[4], digest[5],
                        digest[6], digest[7],
                    ]);
                    2 + u8::from(draw % 101 < 50)
                } else {
                    1
                };
                let boosted_entries = if boosted_boss {
                    // Boss bonus rerolls equipment only, never gold, creature products, other
                    // consumables or a unique entry (W13). Stable partition keeps replay
                    // ordinals deterministic.
                    oteryn_gameplay_items::loot_plan::partition_daily_boss_bonus_entries(
                        &mut row.loot_table.entries,
                        |key| sink.rewards.is_daily_boss_equipment(key),
                    )
                } else {
                    row.loot_table.entries.len()
                };
                row.loot_table.algorithm = crate::combat::LootSelectionAlgorithm::DailyBoosted {
                    extra_rolls,
                    boosted_entries,
                };
                loot_reasons.boosted = boosted_creature;
            }
        }
    }
    let fiendish_sliver = if !top.is_gone()
        && personal_reward_row.is_none()
        && row.corpse_item.is_some()
        && matches!(
            forge_kind,
            Some((crate::domain::forge_creature::ForgeCreature::Fiendish, _))
        ) {
        let Some(sliver) = sink.rewards.forge_sliver() else {
            refuse("forge_sliver_inadmissible", &creature);
            return;
        };
        let count = u32::from(crate::domain::forge_creature::slivers(facts.occurrence[14]));
        Some(crate::combat::LootTableEntry {
            min_count: count,
            max_count: count,
            ..sliver.clone()
        })
    } else {
        None
    };
    if let Some((kind, _)) = forge_kind {
        let amount = if oteryn_gameplay_foundation::scheduled_events::current_rates()
            .overload_profile
            .is_some()
        {
            kind.overload_experience(row.xp_amount.get())
        } else {
            kind.experience(row.xp_amount.get())
        };
        let Some(amount) = amount else {
            refuse("forge_xp_overflow", &creature);
            return;
        };
        Arc::make_mut(&mut row).xp_amount = oteryn_simulation_determinism::ExactI64::new(amount);
    }
    sink.queue.freeze_proficiency(
        runtime,
        target,
        facts.occurrence,
        &damage_shares,
        top.is_gone(),
    );
    // The hazard and Prey rolls below come after these entries.
    let base_entries = row.loot_table.entries.len();
    if let Some(effects) = (H::death_subscribers().contributions.hazard_effects)(
        runtime,
        principal.actor,
        principal.session,
        target,
    ) {
        let Ok(base) = u64::try_from(row.xp_amount.get()) else {
            return;
        };
        let Ok(amount) = effects.experience(base).and_then(|value| {
            i64::try_from(value).map_err(|_| {
                oteryn_gameplay_encounters::bosses::hazard_primal::HazardError::Overflow
            })
        }) else {
            return;
        };
        Arc::make_mut(&mut row).xp_amount = oteryn_simulation_determinism::ExactI64::new(amount);
        let entropy = u64::from_be_bytes(facts.occurrence[..8].try_into().unwrap_or_default());
        let draw = crate::domain::uniform_draw::uniform_draw(entropy, 0, 100) as u32;
        let extra_rolls = effects.extra_loot_rolls(draw);
        // `ondroploot_hazard.lua:33-37`: with `partyShareLootBoosts = false` only one roll is named.
        loot_reasons.hazard = extra_rolls == 1;
        for _ in 0..extra_rolls {
            let extra: Vec<_> =
                oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::orc_sam_backpack::ordinary_entries(&creature, &row.loot_table.entries)
                    .cloned()
                    .collect();
            Arc::make_mut(&mut row).loot_table.entries.extend(extra);
        }
    }
    let percent = sink.prey.map_or(0, |states| {
        states.prey_percent(
            runtime,
            principal.actor,
            principal.session,
            &creature,
            4,
            now_ms * 1000,
        )
    });
    let percent = sink.queue.prey_at_death(runtime, target, percent);
    // One independent trigger plus two <=7-entry rolls stay within PREY-0 R4's 29 draws.
    let base = sink
        .rewards
        .row(&creature)
        .ok()
        .filter(|base| base.loot_table.entries.len() <= 7);
    let late_prey = prey_is_late.then(|| {
        oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::late_prey::LatePrey::new(
            &creature,
            base.as_deref(),
        )
    });
    if let Some(base) = base
        && oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::late_prey::loot_draw(
            facts.occurrence,
        ) < percent
    {
        loot_reasons.prey = true;
        Arc::make_mut(&mut row).loot_table.entries.extend(
            oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::orc_sam_backpack::ordinary_entries(&creature, &base.loot_table.entries).cloned(),
        );
    }
    let activity_at_death = match (H::death_subscribers().contributions.party_activity)(
        runtime,
        principal.character,
        &damage_shares,
        sink.activity,
    ) {
        Ok(cells) => cells,
        Err(_) => {
            refuse("activity_census_unavailable", &creature);
            return;
        }
    };
    let forge = forge_kind.and_then(|(kind, _difficulty)| {
        let origin = runtime.read_actor_position(target).ok()?.position();
        let census = runtime.positioned_player_census().ok()?;
        let mut involved = std::collections::BTreeSet::new();
        involved.insert(*principal.character.as_bytes());
        involved.extend(damage_shares.iter().map(|d| *d.character.as_bytes()));
        for (actor, _, session) in &census {
            if runtime
                .bound_attacker_lease(*actor, *session)
                .is_ok_and(|lease| involved.contains(lease.character_id().as_bytes()))
                && let Ok(Some(party)) = runtime.cached_world_party(*actor, *session)
                && party.is_well_formed()
            {
                involved.extend(party.members.iter().map(|m| m.character));
            }
        }
        let recipients: Vec<_> = census
            .into_iter()
            .filter_map(|(actor, at, session)| {
                let lease = runtime.bound_attacker_lease(actor, session).ok()?;
                involved
                    .contains(lease.character_id().as_bytes())
                    .then_some((actor, session, at.position()))
            })
            .take(51)
            .collect();
        if recipients.len() > 50 {
            return None;
        }
        Some(ForgeDeath {
            kind,
            origin,
            recipients,
        })
    });
    // W22b: the loot owner's Gut Charm on this race widens the creature products of the base
    // roll. Crystal `ondroploot__base.lua:18-21` alone passes it; the Prey, hazard, boost and
    // Wealth Duplex rolls have `gut = false`.
    let gut = sink.prey.zip(sink.charms).map_or(0, |(states, charms)| {
        (H::death_subscribers().contributions.gut_bonus)(
            states,
            runtime,
            charms,
            principal.actor,
            principal.session,
            &creature,
            &oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes(
                runtime.content_pin().server_artifact_digest(),
            ),
            oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes(facts.occurrence),
        )
    });
    if gut > 0 {
        apply_gut_to_base_roll(&mut Arc::make_mut(&mut row).loot_table, base_entries, gut);
    }
    if top.is_gone() {
        // A proficiency-only entry reserves no loot MINT capacity.
        Arc::make_mut(&mut row).loot_table.entries.clear();
    }
    let mut callback_loot = Vec::new();
    let mut corpse_gems = Vec::new();
    if row.corpse_item.is_some() && !top.is_gone() {
        if echo.is_some() {
            if let Some(scroll) = (H::death_subscribers().contributions.echo_scroll)(
                runtime,
                sink.rewards,
                facts.occurrence,
            ) {
                callback_loot.push(scroll);
            } else {
                refuse("echo_warden_scroll_inadmissible", &creature);
            }
            if let Some(catalyst) = (H::death_subscribers().contributions.echo_catalyst)(
                runtime,
                sink.rewards,
                facts.occurrence,
            ) {
                callback_loot.push(catalyst);
            } else {
                refuse("echo_warden_catalyst_inadmissible", &creature);
            }
        }
        let can_receive_loot = sink
            .prey
            .and_then(|states| states.live_stamina(principal.actor, principal.session))
            .is_none_or(oteryn_gameplay_characters::stamina::hunting_loot_allowed);
        if can_receive_loot
            && personal_reward_row.is_none()
            && row.corpse_item.is_some()
            && let Some((kind, _)) = forge_kind
            && let Some(gems) = (H::death_subscribers().contributions.atelier_gems)(
                sink.rewards,
                runtime.content_pin().server_artifact_digest(),
                crate::gameplay_transport::kill_reward::boss_reward_settlement::personal_death_id(
                    facts.death,
                ),
                *principal.character.as_bytes(),
                kind,
            )
        {
            corpse_gems = gems;
        }
        if let Some(items) = (H::death_subscribers().contributions.soul_cores)(
            runtime,
            sink.rewards,
            &creature,
            facts.occurrence,
            matches!(
                forge_kind,
                Some((crate::domain::forge_creature::ForgeCreature::Fiendish, _))
            ),
            can_receive_loot,
        ) {
            callback_loot.extend(items);
        }
    }
    let boss_reward = if let Some(reward) = personal_reward_row {
        let Some(mut frozen) =
            sink.queue
                .freeze_boss_death(runtime, target, &damage_shares, reward, |member| {
                    creature != cradle_boss()
                        || sink.prey.is_none_or(|states| {
                            states
                                .encounter_phases
                                .cradle_reward_participant(runtime, target, member)
                        })
                })
        else {
            refuse("boss_contribution_unavailable", &creature);
            return;
        };
        if !party_reward::capture(runtime, sink.prey, target, &creature, &mut frozen) {
            refuse("boss_party_unavailable", &creature);
            return;
        }
        // A reward boss has exactly one loot route: the private chests. XP/Bosstiary and
        // the empty physical corpse keep their existing independent owner paths.
        Arc::make_mut(&mut row).loot_table.entries.clear();
        loot_reasons = oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::loot_notice::LootReasons::default();
        Some(frozen)
    } else {
        None
    };
    let entry = PendingKillSettlement {
        mummy_death,
        seasonal_boss,
        spider_death,
        world_change,
        world_encounter,
        boss_reward,
        activity_death,
        forge,
        corpse_bonus_loot: (fiendish_sliver.is_some() || !corpse_gems.is_empty()).then(|| {
            Arc::new(CorpseBonusLoot {
                sliver: fiendish_sliver,
                gems: corpse_gems,
                prepared: OnceLock::new(),
            })
        }),
        echo,
        callback_loot,
        tutorial_loot: Arc::default(),
        source_callback_loot: None,
        task_board_recipients: Arc::default(),
        talisman: Arc::default(),
        grizzly: None,
        objectives: None,
        activity_observed_at: observed_at.filter(|at| at.get() / 1000 == facts.death_at_ms),
        activity_at_death,
        damage_shares,
        death_outfit_grant,
        boss_achievements,
        death_outfit: None,
        prey_checkpoint,
        late_prey,
        facts,
        creature,
        row: Some(row),
        world_loot_exclusion,
        soulpit_experience: None,
        encounter_experience: None,
        bosstiary_only: None,
        boss_slot_bonuses: Arc::new(OnceLock::new()),
        boss_pity: Arc::new(OnceLock::new()),
        boss_reward_plan: Arc::default(),
        ground,
        target,
        source_death_pending: false,
        source_drop_rates: None,
        prepared_experience: Arc::default(),
        prepared_loot: Arc::default(),
        loot_words: Arc::new(oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::loot_notice::LootWords::new(loot_reasons)),
        experience_route: Arc::default(),
        recorded_corpse: Arc::default(),
        boss_clock_settled: Arc::default(),
        boss_clock_only: false,
        source_completion: None,
        no_progression_logged: false,
    };
    accept_encounter_kill::<H>(runtime, sink.queue, sink.prey, entry, lethal_unix_micros);
}

/// Crystal 201189f player.cpp:6584-6607,12932-12936: only the non-summon stack-40
/// death grants XP and weapon points. No ordinary corpse Item or progression callback.
pub fn record_soulpit_kill<H: MonsterHost>(
    runtime: &mut ChannelRuntimeV1,
    sink: KillSink<'_>,
    target: ExactActorRef,
    lethal: CapturedRewardPrincipal,
    now_ms: u64,
    observed_at: Option<oteryn_simulation_determinism::SemanticTimeMicros>,
) {
    let Some(tag) = runtime.soulpit_variant(target) else {
        return;
    };
    if tag.stack != crate::domain::soulpit::SoulpitStack::Boss || tag.is_summon {
        return;
    }
    let Ok(snapshot) = runtime.companion_snapshot_including_dead(target) else {
        return;
    };
    let creature = snapshot.state.policy.definition_key.clone();
    let Some(amount) = sink
        .rewards
        .encounter_facts(&creature)
        .and_then(|facts| facts.experience)
        .and_then(|base| tag.experience(base).ok())
        .and_then(|amount| i64::try_from(amount).ok())
    else {
        return;
    };
    let pin = runtime.content_pin();
    let hex = |bytes: [u8; 32]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let ground = DeathGroundContext {
        boss_spawn: None,
        map_revision: format!("sha256:{}", hex(pin.map_revision_digest())),
        content_revision: format!("sha256:{}", hex(pin.server_artifact_digest())),
        ruleset_revision: crate::interaction_chest_use::entry_chest::RULESET_REVISION.into(),
        sim_revision: crate::interaction_chest_use::entry_chest::SIM_REVISION.into(),
        native_room_placement_context: pin.frame_binding_digest().to_vec(),
    };
    let mut death = runtime.borrow_combat_death();
    let Ok(top) = death.top_damage_contributor(target) else {
        return;
    };
    let (principal, last_damage) = top.present().map_or((lethal, Some(now_ms)), |winner| {
        (
            CapturedRewardPrincipal {
                character: winner.character,
                lease_generation: winner.lease_generation,
                session: winner.session,
                actor: winner.actor,
            },
            winner.last_damage_at_ms,
        )
    });
    if crate::combat::project_fixed_one_creature_death(&mut death, target).is_err() {
        return;
    }
    let Ok(mut facts) =
        capture_projected_death_facts(&mut death, target, principal, last_damage, now_ms)
    else {
        return;
    };
    facts.died_at_unix_ms = u64::try_from(
        oteryn_gameplay_foundation::scheduled_events::current_unix_micros().div_euclid(1000),
    )
    .unwrap_or(0);
    let Ok(shares) = death.reward_damage_shares(target) else {
        return;
    };
    sink.queue
        .freeze_proficiency(runtime, target, facts.occurrence, &shares, top.is_gone());
    let mut entry = PendingKillSettlement::without_materialization(
        facts,
        creature,
        None,
        ground,
        target,
        Some(observed_at.unwrap_or_else(|| {
            oteryn_simulation_determinism::SemanticTimeMicros::from_micros(
                now_ms.saturating_mul(1000),
            )
        })),
    );
    entry.soulpit_experience = Some(oteryn_simulation_determinism::ExactI64::new(amount));
    entry.activity_at_death = Some(sink.activity.to_vec());
    entry.damage_shares = shares;
    accept_encounter_kill::<H>(runtime, sink.queue, sink.prey, entry, None);
}

/// Append `entry` to `queue`. Once the queue accepts it (queued or parked), pin its killed
/// actor's corpse projection, so no later death evicts it before the settle binds the committed
/// corpse (Codex 4248192466). A duplicate keeps the pin its first append took; a kill the full
/// queue refuses pins nothing. Runs under the runtime lock and the `attack` guard.
#[cfg(any(test, feature = "test-support"))]
pub fn accept_kill<H: MonsterHost>(
    runtime: &mut ChannelRuntimeV1,
    queue: &KillSettlementQueue,
    entry: PendingKillSettlement,
) -> AppendOutcome {
    accept_encounter_kill::<H>(runtime, queue, None, entry, None)
}

pub fn accept_encounter_kill<H: MonsterHost>(
    runtime: &mut ChannelRuntimeV1,
    queue: &KillSettlementQueue,
    states: Option<
        &oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates,
    >,
    mut entry: PendingKillSettlement,
    lethal_unix_micros: Option<i64>,
) -> AppendOutcome {
    queue.state().prune_source_refusals(runtime);
    // A source-controlled lethal publication already reserved its deferred
    // task in the canonical carrier FIFO. Hold the ordinary reward entry
    // before append/take can reserve capacity from the pre-BEGIN profile.
    // Rowless source deaths remain in that FIFO independently of this queue.
    entry.source_death_pending = match runtime.source_creature_death_pending(entry.target) {
        Ok(pending) => pending,
        Err(_) => {
            refuse("source_death_owner_unavailable", &entry.creature);
            return AppendOutcome::Full;
        }
    };
    for subscriber in H::death_subscribers().entry {
        subscriber(
            &mut DeathScene {
                runtime,
                queue,
                states,
            },
            &mut entry,
            lethal_unix_micros,
        );
    }

    let target = entry.target;
    let creature = entry.creature.clone();
    let sequence_death = entry
        .grizzly
        .as_ref()
        .filter(|frozen| frozen.sequence_terminal)
        .map(|_| entry.facts.death);
    let outcome = queue.append(entry);
    if let (AppendOutcome::Full, Some(states), Some(death)) = (&outcome, states, sequence_death) {
        states
            .encounter_phases
            .finish_sequence_death(target, death, false);
    }
    match &outcome {
        AppendOutcome::Queued | AppendOutcome::Parked(_) => {
            // The pins become those of the held entries, at most KILLRW-RL-01, so this one
            // fits: an entry freed without a settle (`principal_gone`) loses its pin, and one
            // requeued after its final settle released it (a cancelled drain) regains it.
            let held = queue.held_targets();
            runtime.retain_corpse_projection_pins(&held);
            for actor in held {
                if let Err(error) = runtime.pin_corpse_projection(actor)
                    && actor == target
                {
                    operator_event(&format!(
                        "kill_reward_corpse_unpinned creature={creature} reason={error:?}"
                    ));
                }
            }
        }
        AppendOutcome::Duplicate => {}
        AppendOutcome::Full => refuse("queue_full", &creature),
    }
    outcome
}

/// Codex 4248192466: a final settle releases the pin its acceptance took, after its corpse bind.
/// A Retry requeues the entry, which keeps the pin.
pub fn release_settled_corpse(
    runtime: &mut ChannelRuntimeV1,
    entry: &PendingKillSettlement,
    verdict: SettleVerdict,
) {
    if verdict == SettleVerdict::Final {
        runtime.unpin_corpse_projection(entry.target);
    }
}

/// §1.4: every lethal effect of a committed or replayed spell batch.
pub fn record_batch_kills<H: MonsterHost>(
    runtime: &mut ChannelRuntimeV1,
    sink: KillSink<'_>,
    receipt: &CombatBatchReceipt,
    now_ms: u64,
) {
    sink.queue.boss_spell_contribution(runtime, receipt);
    let observed_at = runtime.committed_spell_batch_time(receipt).ok().flatten();
    let now_ms = observed_at.map_or(now_ms, |at| at.get() / 1_000);
    let session = receipt.command.game_session_id();
    for effect in &receipt.effects {
        if effect.health.is_none_or(|health| health.health_after > 0) {
            continue;
        }
        let Ok(lease) = runtime.bound_attacker_lease(receipt.caster, session) else {
            continue;
        };
        let lethal = CapturedRewardPrincipal {
            character: lease.character_id(),
            lease_generation: lease.generation(),
            session,
            actor: receipt.caster,
        };
        record_creature_kill::<H>(runtime, sink, effect.target, lethal, now_ms, observed_at);
    }
}

/// The durable half of a drain. Called with no channel guard held.
#[allow(
    async_fn_in_trait,
    reason = "every caller names its settler, so the compiler sees whether the future is Send"
)]
pub trait KillSettle {
    async fn settle(
        &self,
        entry: &PendingKillSettlement,
        inflight_before: usize,
    ) -> Result<SettleReport, DurabilityError>;
}

/// Settle `session`'s entries at `lease_generation` one at a time. The `attack` guard is held
/// only to take and to finish or requeue an entry, never across `settler`.
#[cfg(any(test, feature = "test-support"))]
pub async fn drain_session_kills(
    attack: &AsyncMutex<ChannelAttackStates>,
    session: GameSessionId,
    lease_generation: u64,
    settler: &impl KillSettle,
) -> DrainOutcome {
    loop {
        let taken = attack.lock().await.kills().take(session, lease_generation);
        let mut taken = match taken {
            TakeOutcome::Empty => return DrainOutcome::Drained,
            TakeOutcome::CapacityWait => return DrainOutcome::Deferred,
            TakeOutcome::Taken(taken) => taken,
        };
        let Some(entry) = taken.entry() else {
            return DrainOutcome::Drained;
        };
        let report = match settler.settle(entry, taken.inflight_before()).await {
            Ok(report) => report,
            Err(_) => {
                taken.requeue();
                return DrainOutcome::Deferred;
            }
        };
        if report.no_progression
            && let Some(creature) = taken.mark_no_progression_logged()
        {
            refuse("no_progression_binding", &creature);
        }
        let _attack = attack.lock().await;
        match report.verdict {
            SettleVerdict::Final => taken.finish(),
            SettleVerdict::Retry => {
                taken.requeue();
                return DrainOutcome::Deferred;
            }
        }
    }
}

/// The end of a release handshake's steps 1–4 (§1.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KillRelease {
    /// Send the transaction, then report its outcome with [`KillReleaseMark::settle`]. No mark
    /// is held when the session is already terminal.
    Send(Option<KillReleaseMark>),
    /// Step 1 met an unknown outcome or a `capacity_wait`: nothing is marked and the
    /// transaction must not be sent.
    Deferred,
}

/// §1.3 steps 1–4: drain, seal, then move the mark to `committing`, returning to the drain
/// while the seal finds a queued entry or a park in phase `sealed` aborts the commit point.
/// Each return needs a new kill for this principal, so the loop advances with the game. An
/// entry another drain is settling defers the release, which the caller retries behind its
/// backoff instead of waiting on that settle. No guard is held across a settle or on return.
#[cfg(any(test, feature = "test-support"))]
pub async fn release_handshake(
    attack: &AsyncMutex<ChannelAttackStates>,
    session: GameSessionId,
    lease_generation: u64,
    settler: &impl KillSettle,
) -> KillRelease {
    let principal = (session, lease_generation);
    loop {
        if drain_session_kills(attack, session, lease_generation, settler).await
            == DrainOutcome::Deferred
        {
            return KillRelease::Deferred;
        }
        let hold = match attack.lock().await.kills().seal(principal) {
            Seal::Sealed(hold) => hold,
            Seal::Queued => continue,
            Seal::InFlight => return KillRelease::Deferred,
        };
        if attack.lock().await.kills().commit_point(hold) {
            return KillRelease::Send(Some(hold));
        }
    }
}

/// An unknown durable outcome: the write may or may not have committed, or capacity freed later
/// may admit it. An exhausted MINT work budget is terminal, and so is a corpse with more entries
/// than any corpse holds: no later attempt makes room for it.
pub fn loot_waits_for_capacity(error: &CombatDeathRewardLootError) -> bool {
    matches!(
        error,
        CombatDeathRewardLootError::Capacity(
            CombatResourceLimitError::InflightLootMintsPerScopeExceeded
        ) | CombatDeathRewardLootError::Corpse(ItemMintError::CapacityExceeded)
    )
}

/// The result of [`bind_settled_corpse`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CorpseBind {
    /// The projected corpse names the committed corpse Item (or already did).
    Bound,
    /// The settle committed no corpse (its plan, capacity or corpse MINT was refused), so there
    /// is nothing to bind.
    NoCorpse,
    /// The Channel refused the binding; the durable Items are unchanged.
    Refused(CarrierError),
}

/// MAP-ITEM-REF-1 Part B (D607): after the settle commits the corpse Ground MINT, bind that Item
/// to the killed actor's committed corpse projection, so domain 1 shows the corpse and USE and
/// command 9 reach its contents. Runtime memory only: it writes nothing durable, and a replayed
/// settle carries the same committed Item, which binds idempotently. The projection is per
/// generation (D52), so a corpse of another world, Channel or scope generation is refused.
pub fn bind_settled_corpse(
    runtime: &mut ChannelRuntimeV1,
    entry: &PendingKillSettlement,
    loot: &Result<Option<CommittedCorpseLoot>, CombatDeathRewardLootError>,
) -> CorpseBind {
    // A loot entry's refused MINT still leaves the corpse committed (D52).
    let committed = match loot {
        Ok(Some(loot)) => &loot.corpse,
        Err(CombatDeathRewardLootError::Mint(_, corpse)) => corpse,
        Ok(None) | Err(_) => return CorpseBind::NoCorpse,
    };
    let Some(row) = &entry.row else {
        return CorpseBind::NoCorpse;
    };
    let Some(corpse) = &row.corpse_item else {
        return CorpseBind::NoCorpse;
    };
    match runtime.bind_corpse_item(
        entry.target,
        committed.item_instance_id,
        &corpse.family,
        &corpse.production_key,
        &corpse.revision_ref,
    ) {
        Ok(()) => CorpseBind::Bound,
        Err(error) => CorpseBind::Refused(error),
    }
}

pub fn xp_retryable(
    xp: &Result<
        crate::durability::character_progression::ExperienceCommitOutcome,
        CombatDeathRewardXpError,
    >,
) -> bool {
    matches!(
        xp,
        Err(CombatDeathRewardXpError::Progression(
            CharacterProgressionError::Unavailable(_)
        ))
    )
}

pub fn classify(
    creature: &str,
    outcome: &mut Result<CreatureDeathRewardWithBestiaryOutcome, CreatureDeathRewardAdmissionError>,
) -> Result<SettleReport, DurabilityError> {
    let report = |verdict, no_progression| {
        Ok(SettleReport {
            verdict,
            no_progression,
        })
    };
    let outcome = match outcome {
        Ok(outcome) => outcome,
        Err(CreatureDeathRewardAdmissionError::PrincipalMismatch) => {
            refuse("principal_gone", creature);
            return report(SettleVerdict::Final, false);
        }
        Err(CreatureDeathRewardAdmissionError::Limit(error)) => {
            refuse(&format!("limit:{error}"), creature);
            return report(SettleVerdict::Final, false);
        }
    };
    let rewards = &mut outcome.rewards;
    // Leave the committed part of a partial MINT available for local corpse binding.
    let failures = [
        match &mut rewards.loot {
            Err(
                CombatDeathRewardLootError::Corpse(ItemMintError::Unavailable(error))
                | CombatDeathRewardLootError::Mint(ItemMintError::Unavailable(error), _),
            ) => Some(error),
            _ => None,
        },
        match &mut rewards.xp {
            Err(CombatDeathRewardXpError::Progression(CharacterProgressionError::Unavailable(
                error,
            ))) => Some(error),
            _ => None,
        },
        match &mut outcome.bestiary {
            Err(CombatDeathRewardBestiaryError::Progress(BestiaryProgressError::Unavailable(
                error,
            ))) => Some(error),
            _ => None,
        },
        match &mut outcome.bosstiary {
            Err(CharacterProgressionError::Unavailable(error)) => Some(error),
            _ => None,
        },
    ];
    if let Some(error) = failures
        .into_iter()
        .flatten()
        .min_by_key(|error| !error.is_holder_unavailable())
    {
        return Err(std::mem::replace(error, DurabilityError::Unavailable));
    }
    let no_progression = matches!(
        rewards.xp,
        Err(CombatDeathRewardXpError::NoProgressionBinding)
    );
    if let Err(error) = &rewards.loot
        && loot_waits_for_capacity(error)
    {
        operator_event(&format!(
            "event=kill_reward_loot_waits creature={creature} reason={error:?}"
        ));
        return report(SettleVerdict::Retry, no_progression);
    }
    if let Err(error) = &rewards.loot {
        operator_event(&format!(
            "kill_reward_loot_failed creature={creature} reason={error:?}"
        ));
    }
    if let Err(error) = &rewards.xp
        && !no_progression
        && !matches!(error, CombatDeathRewardXpError::NoExperienceAward)
    {
        operator_event(&format!(
            "kill_reward_xp_failed creature={creature} reason={error:?}"
        ));
    }
    if let Err(error) = &outcome.bosstiary {
        operator_event(&format!(
            "kill_reward_bosstiary_failed creature={creature} reason={error:?}"
        ));
    }
    if let Err(error) = &outcome.bestiary
        && !matches!(error, CombatDeathRewardBestiaryError::NoProgressionBinding)
    {
        operator_event(&format!(
            "kill_reward_bestiary_failed creature={creature} reason={error:?}"
        ));
    }
    report(SettleVerdict::Final, no_progression)
}

impl<H: MonsterHost> MonsterOwner<'_, '_, '_, '_, H> {
    pub fn kill_reward_deferred(&self, stage: &str, target: Option<ExactActorRef>) -> DrainOutcome {
        let corpse_pinned = target.and_then(|target| {
            self.runtime
                .try_lock()
                .ok()
                .map(|runtime| runtime.corpse_projection_pinned(target))
        });
        operator_event(&format!(
            "event=kill_reward_deferred stage={stage} corpse_pinned={corpse_pinned:?}"
        ));
        DrainOutcome::Deferred
    }

    /// Drain once what the kill queue still holds, for whichever session it is. How many
    /// players still wait for a reward.
    pub async fn drain_held_rewards(&self) -> usize {
        let held = {
            let attack = self.states.attack.lock().await;
            attack.kills().pending_principals()
        };
        if let Some(session) = held.and_then(|held| held.into_iter().next()) {
            let _ = self.host.drain_kill_rewards(session).await;
        }
        let attack = self.states.attack.lock().await;
        attack
            .kills()
            .pending_principals()
            .map_or(1, |held| held.len())
    }

    /// Runs under the kill queue's holder place. The error names why the place is still needed.
    pub async fn settle_kills_in_turn(
        &self,
        session: GameSessionId,
        turn_by: tokio::time::Instant,
    ) -> Result<(), std::borrow::Cow<'static, str>> {
        use tokio::time::Instant;
        let _demand = self.root.foreground_demand().ok();
        if !self.wait_kill_turn(Instant::now(), turn_by).await {
            return Err("no_holder".into());
        }
        if Instant::now() >= turn_by {
            return Err("holder_wait".into());
        }
        let until = Instant::now() + KILL_REWARD_TURN;
        loop {
            let ((outcome, busy), refused) = crate::durability::DurabilityRoot::with_step_turns(
                until,
                oteryn_gameplay_dispatch_core::gameplay_transport::observe_parking(
                    crate::durability::with_holder_deadline(
                        until,
                        self.host.drain_kill_rewards(session),
                    ),
                ),
            )
            .await;
            if let Some(step) = refused {
                return Err(format!("{}:{}", step.file(), step.line()).into());
            }
            if busy.is_none() || outcome == DrainOutcome::Drained {
                return Ok(());
            }
            let now = Instant::now();
            let latest = (now
                + oteryn_gameplay_dispatch_core::gameplay_transport::RECONCILE_BACKOFF)
                .min(until);
            if !self
                .wait_kill_turn(
                    now + oteryn_gameplay_dispatch_core::gameplay_transport::HOLDER_RETRY_FLOOR,
                    latest,
                )
                .await
            {
                return Err("no_holder".into());
            }
            if Instant::now() >= until {
                return Err("turn_over".into());
            }
        }
    }

    /// `false` when the root has no live holder and does not get one before `latest`.
    pub async fn wait_kill_turn(
        &self,
        earliest: tokio::time::Instant,
        latest: tokio::time::Instant,
    ) -> bool {
        self.root.wait_holder_turn(earliest, latest).await
            || matches!(
                tokio::time::timeout_at(latest, self.root.await_ready()).await,
                Ok(Ok(()))
            )
    }

    pub async fn drain_committed_cast_rewards(&self, session: GameSessionId) {
        oteryn_gameplay_dispatch_core::gameplay_transport::without_command_parking(async {
            #[cfg(any(test, feature = "test-support"))]
            if let Ok(Some(barrier)) =
                CAST_REWARD_CHECKOUT.try_with(|barrier| barrier.borrow_mut().take())
            {
                barrier.0.notify_one();
                barrier.1.notified().await;
                let checkout = self.root.checkout_semantic_pass().checkout_outcome();
                assert!(
                    matches!(checkout, crate::durability::CheckoutOutcome::Busy(_)),
                    "the post-cast reward checkout must see the held pass"
                );
                if let crate::durability::CheckoutOutcome::Busy(busy) = checkout {
                    oteryn_gameplay_dispatch_core::gameplay_transport::flag_busy(busy);
                }
                return;
            }
            let _ = self.host.drain_kill_rewards(session).await;
        })
        .await;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub async fn with_cast_reward_holder_busy_for_test<F: std::future::Future>(
        &self,
        operation: F,
    ) -> Result<F::Output, crate::durability::DurabilityError> {
        use crate::durability::DurabilityError;
        let barrier = Arc::new((tokio::sync::Notify::new(), tokio::sync::Notify::new()));
        let operation = CAST_REWARD_CHECKOUT.scope(
            std::cell::RefCell::new(Some(Arc::clone(&barrier))),
            operation,
        );
        let contention = async {
            barrier.0.notified().await;
            let held = self.root.issue_ready_semantic_pass().await?;
            barrier.1.notify_one();
            tokio::time::sleep(
                oteryn_gameplay_dispatch_core::gameplay_transport::COMMAND_HOLDER_WINDOW,
            )
            .await;
            held.run(|_, _| Box::pin(async { Ok(()) })).await
        };
        let (result, returned) = tokio::time::timeout(std::time::Duration::from_secs(12), async {
            tokio::join!(operation, contention)
        })
        .await
        .map_err(|_| DurabilityError::RootPassDeadlineExceeded)?;
        returned?;
        Ok(result)
    }

    pub async fn reconcile_boss_achievement_queue(&self) -> DrainOutcome {
        self.reconcile_boss_achievement_queue_typed()
            .await
            .unwrap_or(DrainOutcome::Deferred)
    }

    pub async fn reconcile_boss_achievement_queue_typed(
        &self,
    ) -> Result<DrainOutcome, crate::durability::HolderBusy> {
        use std::sync::atomic::Ordering;
        let reconciled = &self.states.boss_achievement_reconciled;
        if reconciled.load(Ordering::Acquire) {
            return Ok(DrainOutcome::Drained);
        }
        let binding = self.runtime.lock().await.binding();
        let budget =
            oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(
                self.root,
            );
        for _ in 0..KILLRW_RL_01_UNSETTLED_ENTRIES_PER_CHANNEL_MAX {
            // One lane turn per pass: casts and swings run between two passes, and a kill
            // they make settles first.
            let permit = match self.host.queued_spell_lane().await {
                Ok(permit) => permit,
                Err(error) => {
                    return error.holder_busy().map_or(
                        Ok(self.kill_reward_deferred("boss_achievement_lane", None)),
                        Err,
                    );
                }
            };
            if reconciled.load(Ordering::Acquire) {
                return Ok(DrainOutcome::Drained);
            }
            if self.states.attack.lock().await.kills().has_pending() {
                return Ok(self.kill_reward_deferred("boss_achievement_pending_kill", None));
            }
            match self
                .root
                .reconcile_boss_death_achievement(
                    self.character,
                    self.holder,
                    binding.runtime_scope(),
                    binding.scope_generation(),
                )
                .await
            {
                Ok(true) => {
                    reconciled.store(true, Ordering::Release);
                    return Ok(DrainOutcome::Drained);
                }
                Ok(false) => {}
                Err(error) => {
                    let Some(busy) = error.holder_busy() else {
                        return Ok(self.kill_reward_deferred("boss_achievement_reconcile", None));
                    };
                    // Under the lane the pass is one attempt. The place in the queue is waited
                    // for without it; background work may take none and ends here.
                    drop(permit);
                    if !budget
                        .retries_unavailable(oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal::Unavailable)
                        .await
                    {
                        return Err(busy);
                    }
                }
            }
        }
        Ok(self.kill_reward_deferred("boss_achievement_drain_limit", None))
    }

    pub async fn drain_released_boss_clocks(&self) {
        let session = self
            .states
            .attack
            .lock()
            .await
            .kills()
            .state()
            .queued
            .iter()
            .find(|entry| entry.boss_clock_only)
            .map(|entry| entry.facts.principal.session);
        if let Some(session) = session {
            let _ = Box::pin(self.host.drain_kill_rewards(session)).await;
        }
    }

    pub async fn settle_boss_clock_without_rewards(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        entry: &PendingKillSettlement,
    ) -> bool {
        let Some(boss) = entry.pending_boss_clock() else {
            return true;
        };
        if boss.0.starts_with("qn1.elemental:") {
            let Some((body, race)) = entry.row.as_ref().and_then(|row| {
                row.corpse_item
                    .as_ref()
                    .map(|body| (body, row.race.clone()))
            }) else {
                refuse("elemental_boss_corpse_unavailable", &entry.creature);
                return false;
            };
            let session = DurabilitySession {
                root: self.root,
                authority: self.character,
                node: self.holder,
            };
            match crate::combat::settle_boss_death_corpse(
                permit,
                &session,
                entry.facts,
                &entry.ground,
                body,
                race,
            )
            .await
            {
                Ok(corpse) => {
                    self.states.loop_ground.corpse_laid(
                        self.active_generation
                            .and_then(|active| active.native_gameplay()),
                        Some((&body.production_key, &body.revision_ref)),
                    );
                    let loot = Ok(Some(CommittedCorpseLoot {
                        corpse,
                        entries: Vec::new(),
                    }));
                    if let CorpseBind::Refused(error) =
                        bind_settled_corpse(&mut *self.runtime.lock().await, entry, &loot)
                    {
                        operator_event(&format!(
                            "elemental_boss_corpse_unbound creature={} reason={error:?}",
                            entry.creature
                        ));
                    }
                }
                Err(error) => {
                    operator_event(&format!("elemental_boss_death_deferred reason={error:?}"));
                    return false;
                }
            }
        } else if let Err(error) = self
            .root
            .settle_open_world_boss_clock(
                permit,
                self.character,
                self.holder,
                entry.facts.death,
                boss.clone(),
            )
            .await
        {
            operator_event(&format!("boss_clock_death_deferred reason={error:?}"));
            return false;
        }
        let _ = entry.boss_clock_settled.set(());
        true
    }

    /// Drain earlier deaths even for a non-damaging shared member before its
    /// terminal release. A prior committing mark only reconciles its own outcome.
    pub async fn seal_kill_rewards(&self, session: GameSessionId) -> KillRelease {
        let fence = match self.current_quest_fence_durable(session).await {
            Ok(Some(fence)) => fence,
            Ok(None) => {
                let clock_pending = self
                    .states
                    .attack
                    .lock()
                    .await
                    .kills()
                    .discard_gone(session, None);
                return if clock_pending
                    && self.host.drain_kill_rewards(session).await != DrainOutcome::Drained
                {
                    KillRelease::Deferred
                } else {
                    KillRelease::Send(None)
                };
            }
            Err(error) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::flag_checkout(error);
                return KillRelease::Deferred;
            }
        };
        let principal = (session, fence.character_lease_generation);
        for _ in 0..=KILLRW_RL_01_UNSETTLED_ENTRIES_PER_CHANNEL_MAX {
            {
                // This guard covers the empty global queue check, seal and commit
                // point together; another death cannot slip between them.
                let attack = self.states.attack.lock().await;
                let queue = attack.kills();
                queue.discard_gone(session, Some(principal.1));
                let reconciling = queue.prepare_ordered_release(principal);
                if reconciling || !queue.has_pending() {
                    match queue.seal(principal) {
                        Seal::Sealed(hold) => {
                            if queue.commit_point(hold) {
                                return KillRelease::Send(Some(hold));
                            }
                        }
                        Seal::Queued => {}
                        Seal::InFlight => return KillRelease::Deferred,
                    }
                }
            }
            if self.host.drain_kill_rewards(session).await != DrainOutcome::Drained {
                return KillRelease::Deferred;
            }
        }
        KillRelease::Deferred
    }

    /// §1.3 step 5 for a release that sent its transaction.
    pub async fn settle_kill_release(&self, mark: Option<KillReleaseMark>, end: ReleaseEnd) {
        if let Some(mark) = mark {
            mark.settle(self.states.attack.lock().await.kills(), end);
        }
    }

    /// Step 5 of a durable reconcile after an unknown outcome gave up the hold.
    pub async fn reconcile_kill_release(&self, mark: Option<KillReleaseMark>, end: ReleaseEnd) {
        if let Some(mark) = mark {
            mark.reconcile(self.states.attack.lock().await.kills(), end);
        }
    }

    /// The lost epoch was resumed: clear `session`'s marks left by unknown outcomes.
    pub async fn release_orphaned_kills(&self, session: GameSessionId) {
        self.states
            .attack
            .lock()
            .await
            .kills()
            .release_orphaned(session);
    }

    /// The released actor slot is removed: its mark goes.
    pub async fn forget_kill_release(&self, mark: Option<KillReleaseMark>) {
        if let Some(mark) = mark {
            mark.forget(self.states.attack.lock().await.kills());
        }
    }
}

pub fn record_settled_boss_rewards(
    entry: &PendingKillSettlement,
    report: SettleReport,
) -> SettleReport {
    if report.verdict == SettleVerdict::Final
        && let Some(achievement) = &entry.boss_achievements
    {
        let _ = achievement.settled_rewards.set(report);
    }
    report
}

pub fn boss_xp_settled(
    xp: &Result<
        crate::durability::character_progression::ExperienceCommitOutcome,
        CombatDeathRewardXpError,
    >,
) -> bool {
    matches!(
        xp,
        Ok(_)
            | Err(CombatDeathRewardXpError::NoProgressionBinding
                | CombatDeathRewardXpError::NoExperienceAward)
    )
}

pub fn death_outfit_key(creature: &str) -> Option<&'static str> {
    (creature == REWARDS.outfit_grant[0]).then_some(REWARDS.outfit_grant[1].as_str())
}

/// The outfit a death gives every damager present, frozen with the entry.
pub fn freeze_death_outfit(
    scene: &mut DeathScene<'_>,
    entry: &mut PendingKillSettlement,
    _: Option<i64>,
) {
    if let Some(outfit) = death_outfit_key(&entry.creature) {
        let recipients = capture_present_damagers(scene.runtime, entry.target);
        if !recipients.is_empty() {
            entry.death_outfit = Some(Arc::new(DeathOutfit { outfit, recipients }));
        }
    }
}

pub fn capture_present_damagers(
    runtime: &ChannelRuntimeV1,
    target: ExactActorRef,
) -> Vec<BossDeathAchievementRecipient> {
    runtime
        .all_source_player_damage_shares(target)
        .into_iter()
        .flatten()
        .filter_map(|share| {
            let (session, lease) = runtime.present_player_lease(share.actor).ok()?;
            if share.total == 0 || lease.character_id() != share.character {
                return None;
            }
            Some(BossDeathAchievementRecipient {
                character_id: crate::domain::CharacterId::from_bytes(*share.character.as_bytes())
                    .ok()?,
                lease_generation: lease.generation(),
                session,
            })
        })
        .collect()
}

/// Crystal's killingLibrary event reads Player IDs from the physical damage map.
pub fn capture_boss_achievements(
    runtime: &ChannelRuntimeV1,
    target: ExactActorRef,
    creature: &str,
) -> Option<Arc<BossAchievementSettlement>> {
    let boss = BossDeathAchievements::for_creature(creature)?;
    let recipients = capture_present_damagers(runtime, target);
    (!recipients.is_empty()).then(|| {
        Arc::new(BossAchievementSettlement {
            work: BossDeathAchievementWork { boss, recipients },
            settled_rewards: OnceLock::new(),
        })
    })
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static FORGE_LOOT_CHECKOUT: Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static SOULPIT_ANIMUS_CHECKOUT: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

impl<H: MonsterHost> MonsterOwner<'_, '_, '_, '_, H> {
    pub async fn credit_weapon_proficiency_kill(&self, entry: &PendingKillSettlement) {
        self.credit_weapon_proficiency_points(entry, proficiency_points(self, entry))
            .await;
    }

    pub async fn credit_weapon_proficiency_points(
        &self,
        entry: &PendingKillSettlement,
        points: Option<u32>,
    ) {
        let contributors = self
            .states
            .attack
            .lock()
            .await
            .kills()
            .state()
            .proficiency_deaths
            .iter()
            .find(|death| death.occurrence == entry.facts.occurrence)
            .map(|death| death.contributors.clone())
            .unwrap_or_default();
        let mut checkpoints = Vec::new();
        {
            let runtime = self.runtime.lock().await;
            if runtime.owner_fence().is_err() {
                return;
            }
            let Ok(mut sessions) = self.states.proficiencies.lock() else {
                return;
            };
            for contributor in &contributors {
                // A transition fence blocks new attacks, not the acknowledgement of death
                // facts frozen under the contributor's bound lease. The exact actor/session
                // must still exist; the checkpoint independently resolves current DB fences.
                let in_channel = runtime
                    .player_control_facts(contributor.actor, contributor.session)
                    .is_ok();
                let Some(owner) = sessions.get_mut(&contributor.session) else {
                    continue;
                };
                use sha2::Digest;
                use sha2::Sha256;
                let roll = Sha256::new()
                    .chain_update(b"oteryn:daily-proficiency:v2\0")
                    .chain_update(entry.facts.occurrence)
                    .chain_update(contributor.session.as_bytes())
                    .finalize();
                let roll = u16::from_be_bytes([roll[0], roll[1]]) % 100;
                let streak = self
                    .states
                    .resting_areas
                    .streak(contributor.session, contributor.actor)
                    .unwrap_or(0);
                let points = daily_proficiency_points(points, streak, roll as u8);
                if credit_proficiency(
                    owner,
                    entry.facts.occurrence,
                    entry.facts.death_at_ms,
                    points,
                    in_channel,
                    contributor.last_damage_at_ms,
                    &contributor.weapon,
                )
                .is_some()
                    && owner.checkpoint_due(self.owner_now().get(), false)
                {
                    checkpoints.push((contributor.actor, contributor.session));
                }
            }
        }
        for (actor, session) in checkpoints {
            let _ = self
                .host
                .save_weapon_proficiency(actor, session, false)
                .await;
        }
    }
}

pub fn proficiency_points(
    admission: &MonsterOwner<'_, '_, '_, '_, impl MonsterHost>,
    entry: &PendingKillSettlement,
) -> Option<u32> {
    if entry.soulpit_experience.is_some() {
        return Some(1500);
    }
    use crate::domain::weapon_proficiency::BossCategory;
    use crate::domain::weapon_proficiency::CreatureDifficulty;
    use crate::domain::weapon_proficiency::CreatureInfluence;
    use crate::domain::weapon_proficiency::boss_points;
    use crate::domain::weapon_proficiency::creature_points;
    let native = admission.active_generation?.native_gameplay()?;
    let profile = native
        .creature_profiles()
        .records
        .iter()
        .find(|row| row.profile.target.key == entry.creature)?;
    let oteryn_gameplay_content::content::ProjectV2AuthoringProfileData::Creature(creature) =
        &profile.profile.data
    else {
        return None;
    };
    if let Some(boss) = &creature.bosstiary {
        return Some(boss_points(match boss.category.as_str() {
            "bane" => BossCategory::Bane,
            "archfoe" => BossCategory::Archfoe,
            "nemesis" => BossCategory::Nemesis,
            _ => return None,
        }));
    }
    let difficulty = match creature.bestiary.as_ref()?.difficulty.as_str() {
        "harmless" => CreatureDifficulty::Harmless,
        "trivial" => CreatureDifficulty::Trivial,
        "easy" => CreatureDifficulty::Easy,
        "medium" => CreatureDifficulty::Medium,
        "hard" => CreatureDifficulty::Hard,
        "challenging" => CreatureDifficulty::Challenging,
        _ => return None,
    };
    let influence = match entry.forge.as_ref().map(|forge| forge.kind) {
        Some(crate::domain::forge_creature::ForgeCreature::Fiendish) => CreatureInfluence::Fiendish,
        Some(crate::domain::forge_creature::ForgeCreature::Influenced(stacks)) => {
            CreatureInfluence::Stacks(stacks)
        }
        None => CreatureInfluence::Stacks(0),
    };
    creature_points(difficulty, influence).ok()
}

#[allow(
    clippy::too_many_arguments,
    reason = "the frozen death and contributor facts are independently validated"
)]
pub fn credit_proficiency(
    owner: &mut oteryn_gameplay_dispatch_core::gameplay_transport::weapon_proficiency::WeaponProficiencyDispatch,
    occurrence: [u8; 16],
    death_at_ms: u64,
    points: Option<u32>,
    in_channel: bool,
    last_damage_at_ms: u64,
    weapon: &str,
) -> Option<u32> {
    owner.dispatch_kill(
        oteryn_gameplay_dispatch_core::gameplay_transport::weapon_proficiency::KillDispatch {
            death_occurrence: occurrence,
            death_at_ms,
            creature_is_summon: false,
            points,
            contributor: crate::domain::weapon_proficiency::ProficiencyKillContributor {
                character_in_channel: in_channel,
                last_damage_at_ms,
                equipped_weapon_item_key: Some(weapon),
                weapon_has_promoted_proficiency: true,
            },
        },
    )
}

/// Spoils increases every independent loot chance by its hundredths-of-percent bonus. The
/// multiplication rounds up, matching Global's combat bonus rounding, and guaranteed drops cap
/// at the planner's one-million ppm scale.
pub fn apply_gut_to_loot(entries: &mut [crate::combat::LootTableEntry], gut_bonus_hundredths: u32) {
    for entry in entries {
        if entry.details.creature_product {
            entry.details.gut_bonus_hundredths = gut_bonus_hundredths;
        }
        apply_gut_to_loot(&mut entry.details.children, gut_bonus_hundredths);
    }
}

/// Gives the Gut Charm to the first `base_entries` of `table`: what follows them are further
/// rolls of the same monster.
pub fn apply_gut_to_base_roll(
    table: &mut oteryn_gameplay_items::loot_plan::LootTableDefinition,
    base_entries: usize,
    gut_bonus_hundredths: u32,
) {
    let base = base_entries.min(table.entries.len());
    apply_gut_to_loot(&mut table.entries[..base], gut_bonus_hundredths);
}

pub fn apply_talisman_loot_bonus(
    table: &mut oteryn_gameplay_items::loot_plan::LootTableDefinition,
    bonus_hundredths: i64,
) {
    let Ok(bonus) = u64::try_from(bonus_hundredths) else {
        return;
    };
    if bonus == 0 {
        return;
    }
    for entry in &mut table.entries {
        if let Some(chance) = entry.probability_ppm {
            let scaled = u64::from(chance)
                .saturating_mul(10_000_u64.saturating_add(bonus))
                .saturating_add(9_999)
                / 10_000;
            entry.probability_ppm = Some(u32::try_from(scaled.min(1_000_000)).unwrap_or(1_000_000));
        }
    }
}

impl<H: MonsterHost> MonsterOwner<'_, '_, '_, '_, H> {
    /// [`record_creature_kill`] for the turns of the combat package.
    pub fn record_creature_kill(
        &self,
        runtime: &mut ChannelRuntimeV1,
        sink: KillSink<'_>,
        target: ExactActorRef,
        lethal: CapturedRewardPrincipal,
        now_ms: u64,
        observed_at: Option<oteryn_simulation_determinism::SemanticTimeMicros>,
    ) {
        record_creature_kill::<H>(runtime, sink, target, lethal, now_ms, observed_at);
    }
}

#[cfg(test)]
#[test]
fn native_death_outfit_binds_magma_bubble_to_the_existing_base() {
    use oteryn_gameplay_quests::quest::reward_callbacks::OutfitReward;

    assert_eq!(death_outfit_key("oteryn:boss.magma_bubble"), None);
    assert_eq!(death_outfit_key("oteryn:creature.the_primal_menace"), None);
    let reward = death_outfit_key("oteryn:creature.magma_bubble").map(|outfit| OutfitReward {
        outfit: outfit.into(),
        addons: 0,
        sex: None,
    });
    assert_eq!(
        reward.map(|reward| reward.grant_key(0)).as_deref(),
        Some("oteryn:outfit.fire_fighter/quest-grant/0")
    );
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static BEFORE_ORDINARY_KILL_LANE:
        Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}
