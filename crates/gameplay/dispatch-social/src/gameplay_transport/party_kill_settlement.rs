//! Composes the real kill drain with one atomic multi-Character XP transaction.

use crate::combat::{CombatDeathRewardXpError, RewardProgressionBinding};
use crate::content::character_progression_content::CHARACTER_EXPERIENCE_TABLE_LEVELS;
use crate::durability::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence, ExperienceAwardRequest,
    ExperienceCommitOutcome, ExperienceRewardOccurrence, ProgressionInitializationRequest,
};
use crate::durability::character_revision_sequencer::RevisionSlot;
use crate::durability::party_kill_xp::{PartyKillXpMember, PartyKillXpRequest};
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::{
    CheckoutOutcome, DurabilityError, IssuedSemanticPass, party_kill_xp,
    spell_item_transaction as item_tx,
};
use crate::foundation::{ChannelRuntimeV1, RuntimeScopeRefV1};
use crate::gameplay_transport::host::{SocialHost, SocialOwner};
use crate::gameplay_transport::party_xp::{PartyXpPlan, plan_shared_xp_in_transaction};
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::list_experience::ListedExperience;
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::{
    PendingKillSettlement, TaskBoardKillRecipient,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::party_kill_settlement::SharedLootRecipients;

pub struct SettledPartyXp {
    pub xp: Result<ExperienceCommitOutcome, CombatDeathRewardXpError>,
    pub slots: Vec<RevisionSlot>,
    /// LEVELUP-LIVE-1: every member whose award crossed a level boundary.
    pub leveled: Vec<crate::domain::CharacterId>,
    pub shared_loot: Option<SharedLootRecipients>,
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

pub fn rejected() -> CharacterProgressionError {
    CharacterProgressionError::AuthorityRejected
}

pub fn key(entry: &PendingKillSettlement) -> Vec<u8> {
    party_kill_xp::encode_death_key(entry.facts.death)
}

/// The Channel state one kill transaction reads, locked in its fixed order, and its pass.
pub struct KillPass<'g> {
    pub runtime: tokio::sync::MutexGuard<'g, ChannelRuntimeV1>,
    pub states: tokio::sync::MutexGuard<
        'g,
        oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates,
    >,
    pub attack: tokio::sync::MutexGuard<
        'g,
        oteryn_gameplay_dispatch_core::gameplay_transport::attack::ChannelAttackStates,
    >,
    pub pass: IssuedSemanticPass,
}

impl<H: SocialHost> SocialOwner<'_, '_, '_, '_, H> {
    /// Locks the state of a kill transaction and takes the holder for it. A busy holder is
    /// waited for only inside a combat refresh's turn (`DurabilityRoot::with_step_turns`) and
    /// never with a lock held. `current` must still hold under the lock.
    pub async fn kill_pass(
        &self,
        step: &'static std::panic::Location<'static>,
        current: impl Fn(&ChannelRuntimeV1) -> bool,
    ) -> Result<KillPass<'_>, CharacterProgressionError> {
        loop {
            let busy = {
                let runtime = self.runtime.lock().await;
                if !current(&runtime) {
                    return Err(rejected());
                }
                let states = self.states.spell_states.lock().await;
                let attack = self.states.attack.lock().await;
                match self.root.checkout_semantic_pass().checkout_outcome() {
                    CheckoutOutcome::Acquired(pass) => {
                        return Ok(KillPass {
                            runtime,
                            states,
                            attack,
                            pass,
                        });
                    }
                    CheckoutOutcome::Busy(busy) => busy,
                    CheckoutOutcome::Failed(error) => return Err(error.into()),
                }
            };
            if !self.root.wait_step_turn(step).await {
                oteryn_gameplay_dispatch_core::gameplay_transport::flag_busy(busy);
                return Err(DurabilityError::RootNotReady.into());
            }
        }
    }

    /// Task credit has the donor's party/contributor eligibility independently of
    /// whether XP has an admitted progression binding or a surviving loot owner.
    pub async fn freeze_task_board_recipients(
        &self,
        permit: &SpellLanePermit,
        entry: &PendingKillSettlement,
    ) -> Result<(), CharacterProgressionError> {
        if entry.task_board_recipients.get().is_some() {
            return Ok(());
        }
        let Ok(plan) = self.discover_party_xp_plan(permit, entry).await? else {
            // The shared-XP plan refused this captured death (for example a contributor with
            // no live player state). That refusal is a fact of the death, so a retry cannot
            // change it; party XP grants nothing in the same case. Freeze no recipient rather
            // than holding the kill queue on a retry that never settles.
            let _ = entry.task_board_recipients.set(Vec::new());
            return Ok(());
        };
        let mut recipients = Vec::new();
        for member in &plan.members {
            let Some(fence) = self.current_quest_fence_durable(member.session).await? else {
                continue;
            };
            if fence.character_id != member.character {
                return Err(rejected());
            }
            if !member.shared
                && !entry.damage_shares.iter().any(|damage| {
                    damage.total > 0
                        && damage.character.as_bytes() == member.character.as_bytes()
                        && damage.session == Some(member.session)
                        && damage.lease_generation == Some(fence.character_lease_generation)
                })
            {
                continue;
            }
            let occurrence =
                if member.character.as_bytes() == entry.facts.principal.character.as_bytes() {
                    entry.facts.occurrence
                } else {
                    let mut runtime = self.runtime.lock().await;
                    runtime
                        .borrow_combat_death()
                        .party_reward_occurrence(
                            entry.target,
                            crate::foundation::CharacterId::decode(member.character.as_bytes())
                                .map_err(|_| rejected())?,
                        )
                        .map_err(|_| rejected())?
                        .0
                };
            recipients.push(TaskBoardKillRecipient {
                fence,
                occurrence,
                unwanted: false,
            });
        }
        let KillPass {
            runtime,
            states,
            attack,
            pass,
        } = self
            .kill_pass(std::panic::Location::caller(), |_| true)
            .await?;
        let mut context = (
            self, &*runtime, &*states, &*attack, entry, &plan, recipients,
        );
        pass.run_with_context(&mut context, move |holder, deadline, context| {
            Box::pin(async move {
                let (owner, runtime, states, _attack, entry, previous, recipients) = context;
                let binding = runtime.binding();
                let mut tx = item_tx::begin_spell_owner_transaction(holder, deadline).await?;
                let scope = item_tx::assert_spell_item_scope_in_transaction(
                    &mut tx,
                    permit,
                    owner.root,
                    owner.character,
                    owner.holder,
                    binding.runtime_scope(),
                    binding.scope_generation().get(),
                )
                .await
                .map_err(|_| DurabilityError::Unavailable)?;
                let current = match plan_shared_xp_in_transaction(
                    &mut tx, owner.root, &scope, runtime, states, entry,
                )
                .await
                {
                    Ok(current) => current,
                    Err(item_tx::SpellItemError::Rejected(_)) => {
                        let _ = entry.task_board_recipients.set(Vec::new());
                        tx.rollback().await?;
                        return Ok(());
                    }
                    Err(_) => return Err(DurabilityError::Unavailable),
                };
                let identity = |member: &crate::gameplay_transport::party_xp::XpParticipant| {
                    (
                        member.character,
                        member.session,
                        member.shared,
                        member.party_id,
                        member.party_revision,
                    )
                };
                if current
                    .members
                    .iter()
                    .map(identity)
                    .ne(previous.members.iter().map(identity))
                {
                    return Err(DurabilityError::Unavailable);
                }
                for recipient in recipients.iter() {
                    let Some(member) = current
                        .members
                        .iter()
                        .find(|member| member.character == recipient.fence.character_id)
                    else {
                        return Err(DurabilityError::Unavailable);
                    };
                    if !runtime
                        .bound_attacker_lease(member.actor, member.session)
                        .is_ok_and(|lease| {
                            lease.character_id().as_bytes()
                                == recipient.fence.character_id.as_bytes()
                                && lease.generation() == recipient.fence.character_lease_generation
                        })
                    {
                        return Err(DurabilityError::Unavailable);
                    }
                }
                // Freeze while the World party rows and current actor proofs are still
                // held. A later join/leave cannot add or remove an original recipient.
                let _ = entry.task_board_recipients.set(recipients.clone());
                tx.rollback().await?;
                Ok(())
            })
        })
        .await
        .map_err(Into::into)
    }

    pub async fn discover_party_xp(
        &self,
        permit: &SpellLanePermit,
        entry: &PendingKillSettlement,
    ) -> Result<PartyXpPlan, CharacterProgressionError> {
        self.discover_party_xp_plan(permit, entry)
            .await?
            .map_err(|()| rejected())
    }

    /// `Ok(Err(()))` means the shared-XP plan itself refused this death
    /// (`SpellItemError::Rejected`); every other failure stays `Err` and is retried.
    #[allow(clippy::result_unit_err)]
    pub async fn discover_party_xp_plan(
        &self,
        permit: &SpellLanePermit,
        entry: &PendingKillSettlement,
    ) -> Result<Result<PartyXpPlan, ()>, CharacterProgressionError> {
        let KillPass {
            runtime,
            states,
            attack,
            pass,
        } = self
            .kill_pass(std::panic::Location::caller(), |_| true)
            .await?;
        let mut ctx = (self, &*runtime, &*states, &*attack, entry);
        pass.run_with_context(&mut ctx, move |holder, deadline, ctx| {
            Box::pin(async move {
                let (owner, runtime, states, _attack, entry) = ctx;
                let b = runtime.binding();
                let mut tx = item_tx::begin_spell_owner_transaction(holder, deadline).await?;
                let scope = item_tx::assert_spell_item_scope_in_transaction(
                    &mut tx,
                    permit,
                    owner.root,
                    owner.character,
                    owner.holder,
                    b.runtime_scope(),
                    b.scope_generation().get(),
                )
                .await
                .map_err(|_| DurabilityError::Unavailable)?;
                let plan = match plan_shared_xp_in_transaction(
                    &mut tx, owner.root, &scope, runtime, states, entry,
                )
                .await
                {
                    Ok(plan) => Ok(plan),
                    Err(item_tx::SpellItemError::Rejected(_)) => Err(()),
                    Err(_) => return Err(DurabilityError::Unavailable),
                };
                tx.rollback().await?;
                Ok(plan)
            })
        })
        .await
        .map_err(Into::into)
    }

    pub async fn current_boss_objective_fence(
        &self,
        character: crate::domain::CharacterId,
        session: crate::foundation::GameSessionId,
        lease: u64,
    ) -> Result<Option<CurrentCharacterGameplayFence>, CharacterProgressionError> {
        match self.current_quest_fence_durable(session).await {
            Ok(fence) => Ok(fence.filter(|fence| {
                fence.character_id == character && fence.character_lease_generation == lease
            })),
            Err(DurabilityError::CommitRejected) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    pub async fn settle_party_experience(
        &self,
        permit: &SpellLanePermit,
        entry: &PendingKillSettlement,
    ) -> Result<SettledPartyXp, CharacterProgressionError> {
        let settled = self
            .settle_party_experience_inner(permit, entry, None)
            .await;
        self.save_what_refused(&settled);
        settled
    }

    /// Experience is not written over kills in the list. They are saved now, and the caller tries
    /// again.
    pub fn save_what_refused(&self, settled: &Result<SettledPartyXp, CharacterProgressionError>) {
        if let Err(CharacterProgressionError::Unavailable(error)) = settled
            && error.is_holder_unavailable()
            && let Some(journal) = self.states.journal.get()
        {
            journal.save_early();
        }
    }

    pub async fn settle_source_soul_war_experience(
        &self,
        permit: &SpellLanePermit,
        entry: &PendingKillSettlement,
        source: &oteryn_gameplay_dispatch_core::gameplay_transport::source_death::soul_war::SoulWarAction,
    ) -> Result<SettledPartyXp, CharacterProgressionError> {
        if !source.matches_entry(entry) {
            return Err(rejected());
        }
        let settled = self
            .settle_party_experience_inner(permit, entry, Some(source))
            .await;
        self.save_what_refused(&settled);
        settled
    }

    pub async fn settle_party_experience_inner(
        &self,
        permit: &SpellLanePermit,
        entry: &PendingKillSettlement,
        source: Option<&oteryn_gameplay_dispatch_core::gameplay_transport::source_death::soul_war::SoulWarAction>,
    ) -> Result<SettledPartyXp, CharacterProgressionError> {
        if !entry.commits_experience() {
            return Err(rejected());
        }
        // Early/replayed XP settlement can enter before the outer kill drain freezes
        // task credit. Qualify once here as well, under the same lane and native fences.
        if entry.row.as_ref().is_some_and(|row| row.race.is_some()) {
            self.freeze_task_board_recipients(permit, entry).await?;
        }
        self.host.prepare_boss_rewards(entry).await?;
        let plan = self.discover_party_xp(permit, entry).await?;
        let analyser_receipts = self.analyser_receipts(entry.target).await;
        if let Ok(mut receipts) = analyser_receipts.lock() {
            receipts.recipients.get_or_insert_with(|| {
                plan.members
                    .iter()
                    .map(|m| (m.character, m.actor, m.session))
                    .collect()
            });
        }
        if !plan
            .members
            .iter()
            .any(|m| m.character.as_bytes() == entry.facts.principal.character.as_bytes())
        {
            return Err(rejected());
        }
        let mut recipients = std::collections::BTreeMap::new();
        for member in &plan.members {
            recipients.insert(member.character, (member.session, None));
        }
        for (character, session, lease) in self.host.boss_objective_recipients(entry) {
            // The current XP member keeps its own fence. Only an exact match
            // against the frozen quest recipient can earn BossStorage later.
            recipients
                .entry(character)
                .or_insert((session, Some(lease)));
        }
        let mut slots = Vec::with_capacity(recipients.len());
        let mut quest_fences = Vec::with_capacity(recipients.len());
        for (character, (session, lease)) in recipients {
            let mut slot = self.revision_sequencer.acquire(character).await;
            let mut fence = if let Some(lease) = lease {
                let Some(fence) = self
                    .current_boss_objective_fence(character, session, lease)
                    .await?
                else {
                    continue;
                };
                fence
            } else {
                self.current_quest_fence_durable(session)
                    .await?
                    .filter(|fence| fence.character_id == character)
                    .ok_or_else(rejected)?
            };
            if character.as_bytes() == entry.facts.principal.character.as_bytes()
                && (fence.game_session_id != entry.facts.principal.session
                    || fence.character_lease_generation != entry.facts.principal.lease_generation)
            {
                return Err(rejected());
            }
            fence.expected_character_revision = slot.cursor(self.root, self.character).await.map_err(|error| match error {
                crate::durability::character_authority::CharacterAuthorityError::Unavailable(error) => CharacterProgressionError::Unavailable(error),
                _ => rejected(),
            })?;
            quest_fences.push(fence);
            slots.push(slot);
        }
        let mut members = Vec::with_capacity(plan.members.len());
        for member in &plan.members {
            let fence = *quest_fences
                .iter()
                .find(|fence| fence.character_id == member.character)
                .ok_or_else(rejected)?;
            let binding = self
                .progression_binding(member.session)
                .ok_or(CharacterProgressionError::MissingProgressionState)?;
            initialize(self, fence, &binding).await?;
            // The carrier memoizes the occurrence per death and Character. This happens before
            // the final transaction; it creates no grant and writes no XP.
            let occurrence = {
                let mut runtime = self.runtime.lock().await;
                let (bytes, _) = runtime
                    .borrow_combat_death()
                    .party_reward_occurrence(
                        entry.target,
                        crate::foundation::CharacterId::decode(member.character.as_bytes())
                            .map_err(|_| rejected())?,
                    )
                    .map_err(|_| rejected())?;
                ExperienceRewardOccurrence::from_bytes(bytes)?
            };
            members.push(PartyKillXpMember {
                task_board_eligible: false,
                fence,
                request: ExperienceAwardRequest {
                    occurrence,
                    amount: oteryn_simulation_determinism::ExactI64::new(member.share),
                    context: binding.context.clone(),
                    policy_revision: binding.policy_revision.clone(),
                    reward_revision: binding.reward_revision.clone(),
                    policy: binding.policy.clone(),
                },
                // Filled from the current runtime under the final transaction's guards.
                live_stamina: None,
                premium: member.premium,
                forge_dust: None,
                shared: member.shared,
                party_id: member.party_id,
                party_revision: member.party_revision,
            });
        }
        let endgame_kill = entry.soulpit_experience.is_none()
            && self.host.tracks_native_progression(&entry.creature);
        let objective_kill = self.host.session(entry).is_some()
            || entry
                .objectives
                .as_ref()
                .is_some_and(|captured| !captured.is_empty());
        if endgame_kill || objective_kill {
            // The fences above retain the expected revisions. Invalidate the
            // cached cursors before the await so cancellation after an uncertain
            // composed XP/Quest commit cannot expose a stale cursor to a waiter.
            for slot in &mut slots {
                slot.observe_endgame_progression();
            }
        }
        let KillPass {
            mut runtime,
            mut states,
            attack,
            pass,
        } = self
            .kill_pass(std::panic::Location::caller(), |runtime| {
                source.is_none_or(|source| source.current_for(runtime))
            })
            .await?;
        let mut beregar_reward = false;
        let mut ctx = (
            self,
            &*runtime,
            &mut *states,
            &*attack,
            entry,
            Some(members),
            &plan,
            &quest_fences,
            &mut beregar_reward,
        );
        let result = pass.run_with_context(&mut ctx, move |holder, deadline, ctx| {
                Box::pin(async move {
                    let (owner, runtime, states, _attack, entry, members, previous, quest_fences, beregar_reward) = ctx;
                    let b = runtime.binding();
                    let mut tx = item_tx::begin_spell_owner_transaction(holder, deadline).await?;
                    let scope = item_tx::assert_spell_item_scope_in_transaction(
                        &mut tx,
                        permit,
                        owner.root,
                        owner.character,
                        owner.holder,
                        b.runtime_scope(),
                        b.scope_generation().get(),
                    )
                    .await
                    .map_err(|_| DurabilityError::Unavailable)?;
                    if let Some(plan) = entry.boss_reward_plan.get()
                        && !owner.root.settle_boss_death_atomic(&mut tx, owner.character, owner.holder,
                            entry.facts.death.runtime_scope(), entry.facts.death.scope_ownership_generation(), plan.clone()).await?
                    {
                        return Err(DurabilityError::Unavailable);
                    }
                    let death = key(entry);
                    if let Some(awards) = party_kill_xp::reconcile_in_transaction(
                        &mut tx,
                        &scope,
                        &death,
                        crate::domain::CharacterId::from_bytes(
                            *entry.facts.principal.character.as_bytes(),
                        )
                        .map_err(|_| DurabilityError::InvalidStoredState)?,
                        &entry.creature,
                        entry.base_experience().ok_or(DurabilityError::InvalidStoredState)?,
                        (
                            entry.facts.death_at_ms,
                            entry
                                .activity_observed_at
                                .ok_or(DurabilityError::InvalidStoredState)?
                                .get(),
                        ),
                    )
                    .await
                    .map_err(|_| DurabilityError::Unavailable)?
                    {
                        let participants = members.as_ref().ok_or(DurabilityError::InvalidStoredState)?
                            .iter().map(|member| (member.fence, entry.damage_shares.iter().any(|damage|
                                damage.total > 0 && damage.character.as_bytes() == member.fence.character_id.as_bytes()
                                && damage.session == Some(member.fence.game_session_id)
                                && damage.lease_generation == Some(member.fence.character_lease_generation))))
                            .collect::<Vec<_>>();
                        let objectives = match owner.host.apply_in_transaction(
                            &mut tx, owner.holder, entry, &participants, quest_fences, owner.quest_catalogue.as_deref()).await {
                            Ok(committed) => committed, Err(error) => return Ok(Err(error)),
                        };
                        entry.retain_boss_achievements(&mut tx, false).await?;
                        party_kill_xp::commit_party_kill_transaction(tx, deadline).await?;
                        owner.host.publish(_attack.kills(), &objectives);
                        publish_stamina(states, runtime, previous, entry, &awards);
                        return Ok(Ok((awards, None)));
                    }
                    let current = match plan_shared_xp_in_transaction(
                        &mut tx, owner.root, &scope, runtime, states, entry,
                    )
                    .await
                    {
                        Ok(current) => current,
                        Err(item_tx::SpellItemError::Rejected(_)) => return Ok(Err(rejected())),
                        Err(_) => return Err(DurabilityError::Unavailable),
                    };
                    if current.source.party_id != previous.source.party_id
                        || current.source.revision != previous.source.revision
                        || current
                            .members
                            .iter()
                            .map(|m| m.character)
                            .ne(previous.members.iter().map(|m| m.character))
                    {
                        return Err(DurabilityError::Unavailable);
                    }
                    let mut members = members.take().ok_or(DurabilityError::InvalidStoredState)?;
                    // Freeze original fences and true native damage participation before XP
                    // moves the member requests. A shared-XP bystander is not a boss killer.
                    let participants = members.iter().map(|member| {
                        let dealt_damage = source.map_or_else(|| entry.damage_shares.iter().any(|damage| {
                            damage.total > 0
                                && damage.character.as_bytes() == member.fence.character_id.as_bytes()
                                && damage.session == Some(member.fence.game_session_id)
                                && damage.lease_generation == Some(member.fence.character_lease_generation)
                                // Crystal201189f creature.lua219-240 getKillers(true),
                                // config.lua.dist40 pzLocked = 60 * 1000 milliseconds.
                                && damage.last_damage_at_ms.is_some_and(|at| {
                                    entry.facts.death_at_ms.checked_sub(at).is_some_and(|age| age <= 60_000)
                                })
                        }), |source| source.credits(&member.fence));
                        (member.fence, dealt_damage)
                    }).collect::<Vec<_>>();
                    if source.is_some_and(|source| !source.contains_all_killers(&participants)) {
                        return Err(DurabilityError::Unavailable);
                    }
                    let mut event_neutral_shares = Vec::with_capacity(members.len());
                    for (request, current) in members.iter_mut().zip(&current.members) {
                        let [amount, event_neutral_share] = match crate::durability::quest_state::soul_war::soul_war_experience_for_shares_in_transaction(
                            &mut tx, request.fence.character_id, &entry.creature,
                            [current.share, current.event_neutral_share],
                        ).await {
                            Ok(amount) => amount,
                            Err(error) => return Ok(Err(error)),
                        };
                        event_neutral_shares.push(event_neutral_share);
                        request.request.amount =
                            oteryn_simulation_determinism::ExactI64::new(amount);
                        request.live_stamina = if current.share > 0 || current.event_neutral_share > 0 {
                            states.stamina_after_experience(
                                current.actor,
                                current.session,
                                entry
                                    .activity_observed_at
                                    .ok_or(DurabilityError::InvalidStoredState)?
                                    .get(),
                            )
                        } else {
                            states.live_stamina(current.actor, current.session)
                        };
                        // Use the same frozen, generation-qualified recipients as task credit.
                        // The XP plan also retains zero-damage members for ordinary forge dust.
                        request.task_board_eligible = entry.task_board_recipients.get().is_some_and(|recipients| {
                            recipients.iter().any(|recipient| {
                                let frozen = recipient.fence;
                                let current = request.fence;
                                frozen.character_id == current.character_id
                                    && frozen.game_session_id == current.game_session_id
                                    && frozen.character_lease_generation == current.character_lease_generation
                                    && frozen.runtime_scope == current.runtime_scope
                                    && frozen.scope_ownership_generation == current.scope_ownership_generation
                            })
                        });
                        request.premium = current.premium;
                        request.forge_dust = forge_dust_for_member(entry, states, _attack, current);
                        request.shared = current.shared;
                        request.party_id = current.party_id;
                        request.party_revision = current.party_revision;
                        if !runtime
                            .bound_attacker_lease(current.actor, current.session)
                            .is_ok_and(|lease| {
                                lease.character_id().as_bytes()
                                    == request.fence.character_id.as_bytes()
                                    && lease.generation()
                                        == request.fence.character_lease_generation
                            })
                        {
                            return Err(DurabilityError::Unavailable);
                        }
                    }
                    let awards = match party_kill_xp::commit_in_transaction_at_rate(
                        &mut tx,
                        &scope,
                        owner.holder,
                        PartyKillXpRequest {
                            death_key: death.clone(),
                            principal: crate::domain::CharacterId::from_bytes(
                                *entry.facts.principal.character.as_bytes(),
                            )
                            .map_err(|_| DurabilityError::InvalidStoredState)?,
                            creature: entry.creature.clone(),
                            base_xp: entry.base_experience().ok_or(DurabilityError::InvalidStoredState)?,
                            death_at_ms: entry.facts.death_at_ms,
                            death_at_us: entry
                                .activity_observed_at
                                .ok_or(DurabilityError::InvalidStoredState)?
                                .get(),
                            died_at_unix_ms: entry.facts.died_at_unix_ms,
                            shared: current.shared,
                            party_id: current.source.party_id,
                            party_revision: current.source.revision,
                            members,
                        },
                        Some((entry.event_experience_rate(), &event_neutral_shares)),
                    )
                    .await
                    {
                        Ok(awards) => awards,
                        Err(error) => return Ok(Err(error)),
                    };
                    // A copied death callback settles XP before the ordinary reward
                    // drain. Record its same captured room victory here so the
                    // Quest gate observes it in this pre-taint XP transaction.
                    if source.is_some()
                        && let Some(captured) = &entry.activity_death
                        && !crate::durability::activity_handoff::boss_room::record_defeat_in_transaction(
                            &mut tx, entry.facts.death.runtime_scope(), entry.facts.death.scope_ownership_generation(),
                            &captured.creature, owner.host.personal_death_id(entry.facts.death),
                            entry.boss_reward.as_ref().map_or(Ok(captured.died_at_unix_ms), |reward|
                                i64::try_from(reward.died_at_unix_ms).map_err(|_| DurabilityError::InvalidStoredState))?,
                        ).await? {
                            return Err(DurabilityError::Unavailable);
                        }
                    if endgame_kill && crate::durability::activity_handoff::boss_room::record_native_defeat_earned_in_transaction(
                        &mut tx, entry.facts.death.runtime_scope(), entry.facts.death.scope_ownership_generation(),
                        &entry.creature, owner.host.personal_death_id(entry.facts.death),
                        // The chest owner uses its frozen wall clock; nonreward
                        // deaths use the separately retained activity occurrence.
                        entry.boss_reward.as_ref()
                            .map(|death| i64::try_from(death.died_at_unix_ms))
                            .transpose().map_err(|_| DurabilityError::InvalidStoredState)?
                            .or_else(|| entry.activity_death.as_ref().map(|death| death.died_at_unix_ms)),
                    ).await? {
                        let death = death.as_slice();
                        // Quest/Hazard gains observe pre-gain XP and commit in the same
                        // transaction. There is no post-XP logout/crash gap to lose a taint.
                        if let Err(error) = crate::durability::quest_state::soul_war::apply_soul_war_kill_in_transaction(
                            &mut tx, owner.holder, death, &entry.creature, &participants,
                        ).await { return Ok(Err(error)); }
                        if let Err(error) = crate::durability::quest_state::rotten_blood::apply_rotten_blood_kill_in_transaction(
                            &mut tx, owner.holder, death, &entry.creature, &participants,
                        ).await { return Ok(Err(error)); }
                        if let Err(error) = crate::durability::character_hazard::apply_hazard_kill_in_transaction(
                            &mut tx, owner.holder, death, &entry.creature, &participants,
                        ).await { return Ok(Err(error)); }
                    }
                    let objectives = match owner.host.apply_in_transaction(
                        &mut tx, owner.holder, entry, &participants, quest_fences, owner.quest_catalogue.as_deref()).await {
                        Ok(committed) => committed, Err(error) => return Ok(Err(error)),
                    };
                    entry.retain_boss_achievements(&mut tx, false).await?;
                        party_kill_xp::commit_party_kill_transaction(tx, deadline).await?;
                    owner.host.publish(_attack.kills(), &objectives);
                    let (defeated, ..) = owner.host.beregar_victory();
                    **beregar_reward = objectives.iter().any(|receipt| receipt.changes.iter().any(|change| {
                        change.track == defeated
                            && change.after == 1
                    }));
                    publish_stamina(states, runtime, &current, entry, &awards);
                    Ok(Ok((awards, Some(current))))
                })
            })
            .await;
        drop(attack);
        drop(states);
        if beregar_reward {
            self.deliver_beregar_victory(&mut runtime, entry);
        }
        drop(runtime);
        let result = result
            .map_err(CharacterProgressionError::from)
            .and_then(std::convert::identity);
        let (awards, committed_plan) = match result {
            Ok(committed) => committed,
            Err(error) => {
                for slot in &mut slots {
                    slot.observe_party_experience(&Err(CharacterProgressionError::Unavailable(
                        DurabilityError::Unavailable,
                    )));
                }
                return Err(error);
            }
        };
        let shared_loot = awards
            .iter()
            .find(|award| award.character.as_bytes() == entry.facts.principal.character.as_bytes())
            .and_then(|award| award.shared_party)
            .and_then(|party_id| {
                let mut receipts = analyser_receipts.lock().ok()?;
                if let Some(plan) = committed_plan {
                    // A failed attempt can discover a different cohort. Freeze only the exact
                    // actors from the plan that actually committed shared eligibility.
                    let members = plan
                        .members
                        .into_iter()
                        .filter(|member| member.shared && member.party_id == Some(party_id))
                        .map(|member| (member.actor, member.session))
                        .collect();
                    receipts.shared_loot = Some(SharedLootRecipients { party_id, members });
                }
                if let Some(shared_loot) = &receipts.shared_loot {
                    return Some(shared_loot.clone());
                }
                let members = receipts
                    .recipients
                    .as_ref()?
                    .iter()
                    .filter_map(|&(character, actor, session)| {
                        awards
                            .iter()
                            .any(|award| {
                                award.character == character && award.shared_party == Some(party_id)
                            })
                            .then_some((actor, session))
                    })
                    .collect();
                Some(SharedLootRecipients { party_id, members })
            });
        let mut principal = None;
        let mut leveled = Vec::new();
        for award in awards {
            if award.raw > 0
                && let Ok(mut receipts) = analyser_receipts.lock()
                && let Some((_, actor, session)) = receipts
                    .recipients
                    .as_ref()
                    .and_then(|recipients| {
                        recipients
                            .iter()
                            .find(|(character, _, _)| *character == award.character)
                    })
                    .copied()
                && receipts.xp.insert(award.character)
            {
                self.states.analyser.push(
                    actor,
                    session,
                    oteryn_protocol_oteryn::analyser::AnalyserFact::Experience {
                        raw: u64::try_from(award.raw).unwrap_or(0),
                        gained: u64::try_from(award.gained).unwrap_or(0),
                    },
                );
            }
            if let Some(xp) = award.xp {
                leveled.extend(self.host.leveled_character(&xp));
                if let Some(slot) = slots
                    .iter_mut()
                    .find(|s| s.character_id() == award.character)
                {
                    slot.observe_party_experience(&Ok(xp.clone()));
                }
                if award.character.as_bytes() == entry.facts.principal.character.as_bytes() {
                    principal = Some(xp);
                }
            }
        }
        if endgame_kill || objective_kill {
            // Returned XP revisions precede possible Quest/Hazard descendants.
            // Invalidate on replay too: a historical receipt is not a current cursor.
            for slot in &mut slots {
                slot.observe_endgame_progression();
            }
        }
        Ok(SettledPartyXp {
            xp: principal.ok_or(CombatDeathRewardXpError::NoExperienceAward),
            slots,
            leveled,
            shared_loot,
        })
    }
}

pub async fn initialize(
    owner: &SocialOwner<'_, '_, '_, '_, impl SocialHost>,
    fence: CurrentCharacterGameplayFence,
    binding: &RewardProgressionBinding<CHARACTER_EXPERIENCE_TABLE_LEVELS>,
) -> Result<(), CharacterProgressionError> {
    if matches!(fence.runtime_scope, RuntimeScopeRefV1::Instance { .. }) {
        // A fresh activity session carries an already initialized Character. Its
        // current gameplay fence is checked again by the atomic award transaction.
        return owner
            .root
            .read_character_progression(owner.character, fence.character_id)
            .await?
            .map(|_| ())
            .ok_or(CharacterProgressionError::MissingProgressionState);
    }
    owner
        .root
        .initialize_character_progression(
            owner.character,
            owner.holder,
            fence,
            ProgressionInitializationRequest {
                context: binding.context.clone(),
                policy_revision: binding.policy_revision.clone(),
                reward_revision: binding.reward_revision.clone(),
                policy: binding.policy.clone(),
            },
        )
        .await?;
    Ok(())
}

pub fn forge_dust_for_member(
    entry: &PendingKillSettlement,
    states: &oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates,
    attack: &oteryn_gameplay_dispatch_core::gameplay_transport::attack::ChannelAttackStates,
    member: &crate::gameplay_transport::party_xp::XpParticipant,
) -> Option<u32> {
    use crate::domain::forge_creature::ForgeRecipientFacts;
    use crate::domain::forge_creature::eligible_dust_recipient;
    let forge = entry.forge.as_ref()?;
    let now = entry.activity_observed_at?;
    let (_, _, position) = forge
        .recipients
        .iter()
        .find(|(actor, session, _)| *actor == member.actor && *session == member.session)?;
    let blocked = !states.is_dead(member.actor)
        && (attack
            .in_fight_until(member.actor, member.session, now)
            .is_some()
            || oteryn_gameplay_dispatch_core::gameplay_transport::pvp_live::locks::logout_blocked(
                states,
                member.actor,
                member.session,
                now,
            ));
    let eligible = eligible_dust_recipient(ForgeRecipientFacts {
        premium: member.premium,
        logout_blocked: blocked,
        delta_x: u16::try_from(position.x.abs_diff(forge.origin.x)).unwrap_or(u16::MAX),
        delta_y: u16::try_from(position.y.abs_diff(forge.origin.y)).unwrap_or(u16::MAX),
        floor_delta: u8::try_from(position.floor.abs_diff(forge.origin.floor)).unwrap_or(u8::MAX),
    });
    eligible.then(|| {
        use sha2::Digest;
        use sha2::Sha256;
        let draw = Sha256::new()
            .chain_update(b"oteryn:forge-dust-recipient:v1")
            .chain_update(entry.facts.death.native_bytes())
            .chain_update(member.character.as_bytes())
            .finalize();
        forge.kind.dust(draw[0])
    })
}

// All recipients (including shared party members) use the same committed kill timestamp.
pub fn publish_stamina(
    states: &mut oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates,
    runtime: &crate::foundation::ChannelRuntimeV1,
    plan: &PartyXpPlan,
    entry: &PendingKillSettlement,
    awards: &[party_kill_xp::PartyKillXpAward],
) {
    let Some(now) = entry.activity_observed_at else {
        return;
    };
    for member in &plan.members {
        if (member.share > 0 || member.event_neutral_share > 0)
            && awards
                .iter()
                .any(|award| award.character == member.character)
        {
            states.hunting_experience(runtime, member.actor, member.session, now.get());
        }
    }
}

impl<H: SocialHost> SocialOwner<'_, '_, '_, '_, H> {
    /// Crystal 201189f8, creaturescripts_pythius_the_rotten_kill.lua:5–8.
    /// Relocate the live top damager after the native credit has committed.
    pub fn deliver_beregar_victory(
        &self,
        runtime: &mut crate::foundation::ChannelRuntimeV1,
        entry: &PendingKillSettlement,
    ) {
        let principal = entry.facts.principal;
        if principal.character != entry.facts.top_damage_character {
            return;
        }
        let (Some(map), Ok(position)) = (
            self.bundle_map(),
            runtime.read_actor_position(principal.actor),
        ) else {
            return;
        };
        let at = position.position();
        let (_, room_x, room_y, reward) = self.host.beregar_victory();
        if at.floor != -i16::from(reward.2)
            || !(room_x.0..=room_x.1).contains(&at.x)
            || !(room_y.0..=room_y.1).contains(&at.y)
        {
            return;
        }
        let doors = crate::map::floor::BundleDoors(map.facts.doors());
        let destination = crate::foundation::MovementLocalPosition {
            x: i32::from(reward.0),
            y: i32::from(reward.1),
            floor: -i16::from(reward.2),
        };
        if let Ok(proof) = crate::map::floor::prepare_quest_callback_teleport(
            runtime,
            self.movement_cells(),
            principal.actor,
            principal.session,
            position,
            destination,
            false,
            &doors,
        ) {
            let _ = runtime.commit_source_step(proof);
        }
    }

    /// A departed top damager still refuses XP. The frozen personal rewards and
    /// remaining physical damagers' BossStorage share the same durable owner.
    pub async fn settle_boss_without_experience(
        &self,
        permit: &SpellLanePermit,
        entry: &PendingKillSettlement,
        skips_corpse: bool,
    ) -> Result<(), CharacterProgressionError> {
        if entry.boss_reward.is_none()
            && !self.host.has_grave_boss_credit(entry)
            && oteryn_gameplay_quests::quest::source_deaths::overlord(&entry.creature).is_none()
            && !entry.has_boss_achievement_work()
        {
            return Ok(());
        }
        self.host.prepare_boss_rewards(entry).await?;
        let mut recipients = std::collections::BTreeMap::new();
        for (character, session, lease) in self.host.boss_objective_recipients(entry) {
            recipients.insert(character, (session, lease));
        }
        let mut slots = Vec::new();
        let mut fences = Vec::new();
        for (character, (session, lease)) in recipients {
            let mut slot = self.revision_sequencer.acquire(character).await;
            let Some(mut fence) = self
                .current_boss_objective_fence(character, session, lease)
                .await?
            else {
                continue;
            };
            fence.expected_character_revision = slot.cursor(self.root, self.character).await.map_err(|error| match error {
                crate::durability::character_authority::CharacterAuthorityError::Unavailable(error) => CharacterProgressionError::Unavailable(error),
                _ => rejected(),
            })?;
            slot.observe_endgame_progression();
            slots.push(slot);
            fences.push(fence);
        }
        let KillPass {
            runtime,
            states: _states,
            attack,
            pass,
        } = self
            .kill_pass(std::panic::Location::caller(), |runtime| {
                runtime.owner_fence().is_ok()
            })
            .await?;
        let mut context = (self, &*runtime, &*attack, entry, &fences);
        let result = pass
            .run_with_context(&mut context, move |holder, deadline, context| {
                Box::pin(async move {
                    let (owner, runtime, attack, entry, fences) = context;
                    let binding = runtime.binding();
                    let mut tx = item_tx::begin_spell_owner_transaction(holder, deadline).await?;
                    let _scope = item_tx::assert_spell_item_scope_in_transaction(
                        &mut tx,
                        permit,
                        owner.root,
                        owner.character,
                        owner.holder,
                        binding.runtime_scope(),
                        binding.scope_generation().get(),
                    )
                    .await
                    .map_err(|_| DurabilityError::Unavailable)?;
                    let plan = entry.boss_reward_plan.get();
                    if plan.is_none() && !entry.has_boss_achievement_work() {
                        return Err(DurabilityError::InvalidStoredState);
                    }
                    if let Some(plan) = plan
                        && !owner
                            .root
                            .settle_boss_death_atomic(
                                &mut tx,
                                owner.character,
                                owner.holder,
                                entry.facts.death.runtime_scope(),
                                entry.facts.death.scope_ownership_generation(),
                                plan.clone(),
                            )
                            .await?
                    {
                        return Err(DurabilityError::Unavailable);
                    }
                    let objectives =
                        if oteryn_gameplay_quests::quest::source_deaths::overlord(&entry.creature)
                            .is_some()
                            || owner.host.has_grave_boss_credit(entry)
                        {
                            owner.host
                            .apply_in_transaction(
                                &mut tx,
                                owner.holder,
                                entry,
                                &[],
                                fences,
                                owner.quest_catalogue.as_deref(),
                            )
                            .await
                            .map_err(|error| {
                                oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                                    &format!("boss_quest_settle_deferred reason={error:?}"),
                                );
                                DurabilityError::Unavailable
                            })?
                        } else {
                            Vec::new()
                        };
                    entry
                        .retain_boss_achievements(&mut tx, skips_corpse)
                        .await?;
                    party_kill_xp::commit_party_kill_transaction(tx, deadline).await?;
                    owner.host.publish(attack.kills(), &objectives);
                    Ok(())
                })
            })
            .await;
        drop(attack);
        drop(runtime);
        drop(slots);
        result.map_err(CharacterProgressionError::Unavailable)
    }
}
