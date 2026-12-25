//! The experience and the Bestiary count of an ordinary kill, decided in memory and saved later (channel memory save
//! design 8.2).
//!
//! The plan is the one of the transaction: the same split of the damage, the same bonuses and the
//! same amount. Only the facts come from memory: pictures of the stored rows that are at most
//! three seconds old, and the level and total of the experience gate. Whatever this route is not
//! sure about keeps the route of today. The route of a death is chosen once, so its experience is
//! never in the list and in a transaction of its own.
use super::super::channel_journal::NotRecorded;
use super::super::party_kill_settlement::{SettledPartyXp, SharedLootRecipients};
use super::super::party_xp::{PartyXpPlan, plan_shared_xp_from_memory, reward_candidates};
use super::super::soul_kill_live::kill_hook;
use super::super::{actor_spell::ChannelSpellStates, quest_kill_objectives};
use super::{
    DurabilityError, DurableKillSettle, PendingKillSettlement, TaskBoardKillRecipient,
    freeze_experience, prepare_experience, tracks_native_progression,
};
use crate::combat::{CombatDeathRewardXpError, bestiary_kill_is_credited};
use crate::domain::CharacterId;
use crate::durability::bestiary_progress::{
    BestiaryCredit, BestiaryKillOccurrence, CapturedBountyTalismanKill,
};
use crate::durability::channel_batch::{
    ExperiencePoint, ExperienceRules, KillFacts, KillMember, SaveSession,
};
use crate::durability::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence, ExperienceRewardOccurrence,
};
use crate::durability::experience_gate::ExperienceGate;
use crate::durability::kill_picture::{KillGroup, KillPicture, PictureQuestion};
use crate::durability::party_kill_xp::{encode_death_key, member_experience};
use crate::foundation::{ChannelRuntimeV1, GameSessionId};
use oteryn_gameplay_quests::quest::{soul_war, source_deaths};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Where the experience of a death goes. Chosen once.
#[derive(Debug)]
pub(super) enum ExperienceRoute {
    /// A transaction of the settle writes it, as without the list. It may have done so already.
    Commit,
    /// It is in the list.
    Listed(ListedExperience),
}

/// What the rest of the settle needs to know of experience that is in the list.
#[derive(Debug, Clone, Default)]
pub(super) struct ListedExperience {
    leveled: Vec<CharacterId>,
    shared_loot: Option<SharedLootRecipients>,
    /// The Bestiary kill is in the same entry.
    bestiary: bool,
}

impl PendingKillSettlement {
    /// The Bestiary kill of this death is in the list, so the settle writes none.
    pub(super) fn lists_bestiary(&self) -> bool {
        matches!(
            self.experience_route.get(),
            Some(ExperienceRoute::Listed(listed)) if listed.bestiary
        )
    }
}

impl From<&ListedExperience> for SettledPartyXp {
    fn from(listed: &ListedExperience) -> Self {
        Self {
            // No award of this settle: the list has it, and nobody may wait for it here.
            xp: Err(CombatDeathRewardXpError::NoExperienceAward),
            slots: Vec::new(),
            leveled: listed.leveled.clone(),
            shared_loot: listed.shared_loot.clone(),
        }
    }
}

/// What happened to the experience of a kill before the settle takes the lane.
pub(super) enum FromMemory {
    /// Not in the list: the transaction writes it.
    No,
    /// The Channel stands still. The kill is settled later.
    Wait,
    Listed(SettledPartyXp),
}

/// One kill as the list takes it.
struct PlannedKill {
    plan: PartyXpPlan,
    facts: KillFacts,
    recipients: Vec<TaskBoardKillRecipient>,
}

impl DurableKillSettle<'_, '_, '_, '_> {
    /// Count the experience of `entry` in memory if that is safe, and freeze with it who gets the
    /// credit and the talisman bonus of this death. The caller holds no lock and no lane.
    pub(super) async fn experience_from_memory(
        &self,
        entry: &PendingKillSettlement,
    ) -> Result<FromMemory, DurabilityError> {
        match entry.experience_route.get() {
            Some(ExperienceRoute::Listed(listed)) => return Ok(FromMemory::Listed(listed.into())),
            Some(ExperienceRoute::Commit) => return Ok(FromMemory::No),
            None => {}
        }
        let admission = self.admission;
        let (Some(journal), Some(binding)) = (
            self.early_journal(entry),
            admission.progression_binding(self.fence.game_session_id),
        ) else {
            return Ok(FromMemory::No);
        };
        if !only_experience(entry) || self.principal_is_gone(entry).await {
            return Ok(FromMemory::No);
        }
        let offered: Arc<dyn ExperienceRules> = binding;
        let Some(rules) = journal.rules_like(&offered) else {
            return Ok(FromMemory::No);
        };
        let Some(group) = self.kill_group(entry, rules).await? else {
            return Ok(FromMemory::No);
        };
        let own = group.pictures.get(&self.fence.character_id);
        let Some(own) = own.filter(|_| group.world.leaves_alone(&entry.creature)) else {
            return Ok(FromMemory::No);
        };
        let mut prepared = entry.clone();
        let frozen = freeze_experience(&prepared, own.masteries(), self.event_rates);
        if frozen.is_err()
            || prepare_experience(admission, &mut prepared, self.event_rates)
                .await
                .is_err()
        {
            return Ok(FromMemory::No);
        }
        let receipts = admission.analyser_receipts(entry.target).await;
        let (mut runtime, mut states) = admission.runtime_with_spell_states().await;
        if runtime.owner_fence().is_err() {
            return Ok(FromMemory::Wait);
        }
        // From here to the end nothing waits, so the kill is in the list with everything that
        // belongs to it or not at all.
        let gate = ExperienceGate::of(admission.holder);
        let points: BTreeMap<_, _> = group
            .pictures
            .keys()
            .filter_map(|character| Some((*character, gate.point(*character)?)))
            .collect();
        let same_rules = |session: GameSessionId| {
            admission.progression_binding(session).is_some_and(|other| {
                let other: Arc<dyn ExperienceRules> = other;
                journal.rules_like(&other).is_some()
            })
        };
        let Some(PlannedKill {
            plan,
            mut facts,
            recipients,
        }) = self.plan_kill(
            &prepared,
            (&mut *runtime, &*states),
            &group.pictures,
            &points,
        )
        else {
            return Ok(FromMemory::No);
        };
        if !plan.members.iter().all(|member| same_rules(member.session)) {
            return Ok(FromMemory::No);
        }
        let Some(observed) = prepared.activity_observed_at else {
            return Ok(FromMemory::No);
        };
        let race = entry.row.as_ref().and_then(|row| row.race.as_ref());
        let race = race.zip(BestiaryKillOccurrence::from_bytes(entry.facts.occurrence).ok());
        // A death with evidence that contradicts itself is left to the settle, which reports it.
        if let Some((race, occurrence)) = race
            && bestiary_kill_is_credited(&entry.facts).unwrap_or(false)
        {
            facts.bestiary = Some(BestiaryCredit::of(occurrence, race, own.talisman()));
        }
        let bestiary = facts.bestiary.is_some();
        let base = facts.base_xp;
        let amounts: BTreeMap<_, _> = facts
            .members
            .iter()
            .filter_map(|member| Some((member.session.character, member.reward?.1)))
            .collect();
        let starts: Vec<_> = points.into_iter().collect();
        let steps = match journal.record_kill(facts, &starts, Some(gate)) {
            Ok(steps) => steps,
            Err(NotRecorded::Held | NotRecorded::Full) => return Ok(FromMemory::Wait),
            Err(_) => return Ok(FromMemory::No),
        };
        let _ = entry.task_board_recipients.set(recipients);
        if let Some((race, occurrence)) = race {
            let _ = entry.talisman.set(CapturedBountyTalismanKill::from_picture(
                self.fence,
                occurrence,
                race,
                own.talisman(),
            ));
        }
        for member in &plan.members {
            if member.share > 0 || member.event_neutral_share > 0 {
                states.hunting_experience(&runtime, member.actor, member.session, observed.get());
            }
        }
        admission.states.soul_kills.mark(
            steps
                .iter()
                .filter_map(|step| kill_hook(step.character, step.before.level, step.amount)),
        );
        let shared_loot = shared_loot(&plan, self.fence.character_id);
        if let Ok(mut receipts) = receipts.lock() {
            receipts.recipients.get_or_insert_with(|| {
                plan.members
                    .iter()
                    .map(|member| (member.character, member.actor, member.session))
                    .collect()
            });
            receipts.shared_loot.clone_from(&shared_loot);
            for member in plan.members.iter().filter(|_| base > 0) {
                if !receipts.xp.insert(member.character) {
                    continue;
                }
                let gained = amounts.get(&member.character).copied().unwrap_or(0);
                admission.states.analyser.push(
                    member.actor,
                    member.session,
                    oteryn_protocol_oteryn::analyser::AnalyserFact::Experience {
                        raw: u64::try_from(base).unwrap_or(0),
                        gained: u64::try_from(gained).unwrap_or(0),
                    },
                );
            }
        }
        let listed = ListedExperience {
            leveled: steps
                .iter()
                .filter(|step| step.after.level > step.before.level)
                .map(|step| step.character)
                .collect(),
            shared_loot,
            bestiary,
        };
        let settled = SettledPartyXp::from(&listed);
        let _ = entry.experience_route.set(ExperienceRoute::Listed(listed));
        Ok(FromMemory::Listed(settled))
    }

    /// The killer left before the settle, which then pays no experience.
    async fn principal_is_gone(&self, entry: &PendingKillSettlement) -> bool {
        self.admission
            .states
            .attack
            .lock()
            .await
            .kills()
            .state()
            .proficiency_deaths
            .iter()
            .any(|death| death.occurrence == entry.facts.occurrence && death.reward_principal_gone)
    }

    /// The pictures of everybody whom this kill may reward, read again when they are old. `None`:
    /// they cannot be known now.
    async fn kill_group(
        &self,
        entry: &PendingKillSettlement,
        rules: Arc<dyn ExperienceRules>,
    ) -> Result<Option<KillGroup>, DurabilityError> {
        let admission = self.admission;
        let copies = &admission.states.kill_copies;
        let (local, wanted) = {
            let runtime = admission.runtime.lock().await;
            (
                local_characters(&runtime),
                reward_candidates(&runtime, entry),
            )
        };
        let Some(local) = local.filter(|_| !wanted.is_empty()) else {
            return Ok(None);
        };
        if let Some(group) = copies.group(&wanted, &local) {
            return Ok(Some(group));
        }
        let read = copies.begin_read();
        let question = PictureQuestion {
            world: entry.facts.death.runtime_scope().world_id(),
            wanted: wanted.clone(),
            local: local.keys().copied().collect(),
        };
        match admission
            .root
            .read_kill_pictures(admission.character, admission.holder, rules, question)
            .await
        {
            Ok((pictures, world)) => read.keep(pictures, world, &local),
            Err(CharacterProgressionError::Unavailable(error)) if error.is_holder_unavailable() => {
                return Err(error);
            }
            // The transaction of today says what is wrong.
            Err(_) => return Ok(None),
        }
        Ok(copies.group(&wanted, &local))
    }

    fn plan_kill(
        &self,
        entry: &PendingKillSettlement,
        (runtime, states): (&mut ChannelRuntimeV1, &ChannelSpellStates),
        pictures: &BTreeMap<CharacterId, Arc<KillPicture>>,
        points: &BTreeMap<CharacterId, ExperiencePoint>,
    ) -> Option<PlannedKill> {
        let levels = points
            .iter()
            .map(|(character, point)| (*character, point.level))
            .collect();
        let plan = plan_shared_xp_from_memory(runtime, states, entry, pictures, &levels).ok()?;
        let observed = entry.activity_observed_at?.get();
        let rate = entry.event_experience_rate();
        let race = entry.row.as_ref().and_then(|row| row.race.as_ref());
        let race = race.map(|race| race.key());
        let mut members = Vec::with_capacity(plan.members.len());
        let mut recipients = Vec::new();
        for member in &plan.members {
            let lease = runtime
                .bound_attacker_lease(member.actor, member.session)
                .ok()?
                .generation();
            let point = points.get(&member.character)?;
            let live_stamina = if member.share > 0 || member.event_neutral_share > 0 {
                states.stamina_after_experience(member.actor, member.session, observed)
            } else {
                states.live_stamina(member.actor, member.session)
            };
            let picture = pictures.get(&member.character)?;
            let modifiers =
                picture.modifiers(&entry.creature, member.premium, live_stamina, point.level)?;
            let shares = [member.share, member.event_neutral_share];
            let amount = member_experience(shares, 0, rate, &modifiers, member.premium).ok()?;
            let (occurrence, _) = runtime
                .borrow_combat_death()
                .party_reward_occurrence(
                    entry.target,
                    crate::foundation::CharacterId::decode(member.character.as_bytes()).ok()?,
                )
                .ok()?;
            members.push(KillMember {
                session: SaveSession {
                    character: member.character,
                    game_session: member.session,
                    lease_generation: lease,
                },
                raw_share: member.share,
                shared: member.shared,
                party: member.party_id.zip(member.party_revision),
                modifiers,
                reward: if amount > 0 {
                    Some((
                        ExperienceRewardOccurrence::from_bytes(occurrence).ok()?,
                        amount,
                    ))
                } else {
                    None
                },
            });
            let hurt = entry.damage_shares.iter().any(|damage| {
                damage.total > 0
                    && damage.character.as_bytes() == member.character.as_bytes()
                    && damage.session == Some(member.session)
                    && damage.lease_generation == Some(lease)
            });
            if member.shared || hurt {
                recipients.push(TaskBoardKillRecipient {
                    // Who and where, as captured. The credit takes the connection and the revision
                    // of its own moment and compares only these.
                    fence: CurrentCharacterGameplayFence {
                        character_id: member.character,
                        game_session_id: member.session,
                        character_lease_generation: lease,
                        ..self.fence
                    },
                    occurrence,
                    unwanted: race.is_some_and(|race| !picture.wants(race)),
                });
            }
        }
        let facts = KillFacts {
            death_key: encode_death_key(entry.facts.death),
            principal: self.fence.character_id,
            creature: entry.creature.clone(),
            base_xp: entry.base_experience()?,
            death_at_us: observed,
            shared: plan.shared,
            party: plan.source.party_id.zip(plan.source.revision),
            members,
            bestiary: None,
        };
        Some(PlannedKill {
            plan,
            facts,
            recipients,
        })
    }
}

/// Nothing but experience is written with the experience of this kill. The rest of what makes a
/// kill ordinary is asked by [`DurableKillSettle::early_journal`].
fn only_experience(entry: &PendingKillSettlement) -> bool {
    entry.row.is_some()
        && entry.forge.is_none()
        && !tracks_native_progression(&entry.creature)
        && !soul_war::qualifies_for_taint_experience(&entry.creature)
        && source_deaths::overlord(&entry.creature).is_none()
        && !quest_kill_objectives::has_grave_boss_credit(entry)
}

/// Every Character with a body here, and its session.
fn local_characters(runtime: &ChannelRuntimeV1) -> Option<BTreeMap<CharacterId, GameSessionId>> {
    let mut local = BTreeMap::new();
    for (actor, _, session) in runtime.positioned_actor_census().ok()? {
        let Some(session) = session else { continue };
        let Ok(lease) = runtime.bound_attacker_lease(actor, session) else {
            continue;
        };
        local.insert(
            CharacterId::from_bytes(*lease.character_id().as_bytes()).ok()?,
            session,
        );
    }
    Some(local)
}

/// Who may loot with `principal`: the members of the party that shared this kill.
fn shared_loot(plan: &PartyXpPlan, principal: CharacterId) -> Option<SharedLootRecipients> {
    let party_id = plan
        .members
        .iter()
        .find(|member| member.character == principal && member.shared)?
        .party_id?;
    Some(SharedLootRecipients {
        party_id,
        members: plan
            .members
            .iter()
            .filter(|member| member.shared && member.party_id == Some(party_id))
            .map(|member| (member.actor, member.session))
            .collect(),
    })
}

#[cfg(test)]
impl PendingKillSettlement {
    /// The same death as a process meets it that has settled nothing of it.
    pub(in crate::gameplay_transport) fn unsettled(&self) -> Self {
        Self {
            prepared_experience: Arc::default(),
            experience_route: Arc::default(),
            prepared_loot: Arc::default(),
            recorded_corpse: Arc::default(),
            task_board_recipients: Arc::default(),
            talisman: Arc::default(),
            ..self.clone()
        }
    }
}
