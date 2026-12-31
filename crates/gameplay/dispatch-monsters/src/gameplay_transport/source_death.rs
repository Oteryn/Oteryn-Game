//! Copied source death handlers run through the canonical FIFO cursor.
//! Invoke exactly one deferred task after the existing timer owner arbiter
//! selects it using the notice's actual committed enqueue owner clock.

pub mod creature_step;
pub mod death_scripts;
pub mod heart;
pub mod prepare_reward;
pub mod rotten;
pub mod uncredited;

use crate::content::bosses::activity_template::PinnedActivitySourceRoom;
use crate::content::native_soul_war_callbacks::realm;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef};
use crate::gameplay_transport::host::{MonsterHost, MonsterOwner};
use crate::movement::monster_map::CurrentMonsterMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::creature_death::CopiedDeathEvent;
use oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::megalomania::phases::death::CopiedDeath as MegalomaniaDeath;
use oteryn_gameplay_dispatch_core::gameplay_transport::source_death::{DEATH_SOURCES, KillDrainError, PreparedSourceDeathAction, SourceDeathHold, SourceDeathPreparation, kill_settlement_ended};
use oteryn_gameplay_dispatch_core::gameplay_transport::source_death::soul_war::SoulWarAction;
use oteryn_gameplay_dispatch_core::gameplay_transport::source_death::uncredited::PendingSourceCorpse;
use oteryn_gameplay_encounters::bosses::rotten_blood::bakragore_think::BAKRAGORE_KEY;
use oteryn_gameplay_encounters::bosses::rotten_blood::chagorz_think::CHAGORZ_KEY;
use oteryn_gameplay_encounters::bosses::rotten_blood::vemiath_think::VEMIATH_KEY;
use oteryn_gameplay_entities::carrier::native_source_death::{SourceCreatureDeathCompletion, SourceCreatureDeathSeal};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KillOutcome {
    Idle,
    Worked,
}

pub fn source_death_pending(phase: &'static str, class: &'static str) {
    #[cfg(any(test, feature = "test-support"))]
    oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
        "event=source_death_pending phase={phase} class={class}"
    ));
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = (phase, class);
}

/// Whether a ported handler owns this registered event of this creature. The arms
/// repeat the dispatch of the capture and consume functions; a new port adds its arm.
pub fn has_source_death_owner(
    creature: &str,
    event: &crate::content::QualifiedNativeDeathEvent,
) -> bool {
    use crate::content::bosses::activity_template::library;
    use oteryn_gameplay_encounters::bosses::goshnars_greed::GreedMinion;
    use oteryn_gameplay_encounters::bosses::goshnars_greed::SOUL_SPHERE;
    use oteryn_gameplay_quests::quest::soul_war::SoulWarBoss;
    match event.name() {
        "HeartBossDeath" => creature == DEATH_SOURCES.outburst,
        "SoulWarBossesDeath" => SoulWarBoss::from_creature(creature)
            .is_some_and(|boss| boss != SoulWarBoss::Megalomania),
        "MegalomaniaDeath" => {
            SoulWarBoss::from_creature(creature) == Some(SoulWarBoss::Megalomania)
        }
        "SoulWarAspectOfPowerDeath" => creature == realm::ASPECT,
        "NecromanticFocusDeath" => creature == DEATH_SOURCES.necromantic_focus,
        "SoulCageDeath" => creature == realm::CAGE,
        "GreedMonsterDeath" => GreedMinion::from_creature_key(creature).is_some(),
        "SoulSphereDeath" => creature == SOUL_SPHERE,
        "VemiathMechanicsDeath" => creature == VEMIATH_KEY,
        "ChagorzMechanicsDeath" => creature == CHAGORZ_KEY,
        "BakragoreMechanicsDeath" => creature == BAKRAGORE_KEY,
        "ThornKnightDeath" => [
            DEATH_SOURCES.mounted_thorn_knight,
            DEATH_SOURCES.the_shielded_thorn_knight,
        ]
        .contains(&creature),
        "ChargingOutDeath" => creature == DEATH_SOURCES.charging_outburst,
        "ChargedAnomalyDeath" => creature == DEATH_SOURCES.charged_anomaly,
        "DisgustingOozeDeath" => creature == DEATH_SOURCES.disgusting_ooze,
        "BoneCapsule" => creature == DEATH_SOURCES.bone_capsule,
        "PossessedTree" => creature == DEATH_SOURCES.possessed_tree,
        "MinionGazDeath" => creature == DEATH_SOURCES.minion_of_gaz_haragoth,
        "CorruptedSoul" => creature == DEATH_SOURCES.corrupted_soul,
        library::DEATH_CALLBACK => matches!(creature, library::BOOK | library::CONCENTRATED_DEATH),
        name => crate::content::prepare_death_reward::prepare_death_reward(creature)
            .is_some_and(|rule| rule.event == name && rule.source_sha256 == event.source_sha256()),
    }
}

/// The one boss room whose mechanics this event drives. Other owned handlers run in
/// every room, or check their own room without refusing the death.
pub fn source_death_room(event: &str) -> Option<PinnedActivitySourceRoom> {
    match event {
        "SoulCageDeath" => Some(PinnedActivitySourceRoom::GoshnarsMalice),
        "GreedMonsterDeath" | "SoulSphereDeath" => Some(PinnedActivitySourceRoom::GoshnarsGreed),
        _ => None,
    }
}

/// The next copied event that a ported handler owns and can still run. An event before
/// it has no owner, or `outside` proves that this Channel is not the room it belongs to.
/// Neither changes while the Channel lives, so the event is acknowledged here, once per
/// kill: holding it would keep this kill's reward and corpse and every later source death
/// of the Channel waiting. An owned event that is only not ready stays at the cursor.
#[allow(clippy::result_unit_err)]
pub fn next_owned_death_event(
    runtime: &mut ChannelRuntimeV1,
    begin: &SourceCreatureDeathSeal,
    outside: impl Fn(PinnedActivitySourceRoom) -> bool,
) -> Result<Option<usize>, ()> {
    while let Some(index) = runtime
        .source_creature_death_event_index(begin)
        .map_err(|_| ())?
    {
        let event = &begin.events()[index];
        if has_source_death_owner(begin.definition_key(), event)
            && !source_death_room(event.name()).is_some_and(&outside)
        {
            return Ok(Some(index));
        }
        runtime
            .acknowledge_source_creature_death_event(begin, event)
            .map_err(|_| ())?;
        source_death_unported(begin.definition_key(), event.name());
    }
    Ok(None)
}

/// Both values are static content keys.
pub fn source_death_unported(creature: &str, callback: &str) {
    oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
        "event=source_death_unported creature={creature} callback={callback}"
    ));
}

/// The creature is a static content key.
pub fn source_death_corpse_unported(creature: &str, credited: bool) {
    oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
        "event=source_death_corpse_unported creature={creature} credited={credited}"
    ));
}

/// Report a hold of the queue head once per death, not per tick, and return whether this
/// call did. A lethal reflection is recorded by a later pass, so its death only waits.
pub fn source_death_held(
    states: &mut oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates,
    begin: &SourceCreatureDeathSeal,
    callback: &str,
    reason: &'static str,
) -> bool {
    if states.source_death_held == Some(begin.death_key())
        || states
            .equipment_reflection_kills
            .iter()
            .any(|(actor, _, _)| *actor == begin.actor())
    {
        return false;
    }
    states.source_death_held = Some(begin.death_key());
    oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
        "event=source_death_held creature={} callback={callback} reason={reason}",
        begin.definition_key()
    ));
    true
}

/// Report once per death that its owner turns ended without an error and left it queued. A held
/// death has its own line. `head` is that of the queue.
pub fn source_death_silent(
    runtime: &ChannelRuntimeV1,
    states: &mut oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates,
    native: Option<&crate::content::native_gameplay::NativeGameplayState>,
    head: &oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathNotice,
) {
    let death = Some(head.death_key());
    if states.source_death_held == death || states.source_death_silent == death {
        return;
    }
    states.source_death_silent = death;
    let cause = match states.source_death_stop {
        // Name the family whose work comes first.
        None | Some("earlier_work") => native
            .and_then(|native| next_source_work(runtime, states, native).ok().flatten())
            .filter(|(_, due)| head.enqueued_at_us().is_some_and(|death| *due <= death))
            .map(|(family, _)| family.earlier()),
        stop => stop,
    };
    let creature = runtime
        .companion_snapshot_including_dead(head.actor())
        .map_or_else(
            |_| "unknown".to_owned(),
            |snapshot| snapshot.state.policy.definition_key.clone(),
        );
    oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
        "event=source_death_silent creature={creature} cause={}",
        cause.or(states.source_death_stop).unwrap_or("not_reached")
    ));
}

pub type FinishSourceDeath =
    fn(
        &mut ChannelRuntimeV1,
        &SourceCreatureDeathSeal,
    ) -> Result<SourceCreatureDeathCompletion, crate::foundation::CarrierError>;

/// Finish a death of a corpse species that no corpse owner can take: a native summon or a
/// Soulpit creature below its boss, an uncredited death outside the closed corpse port, or
/// a credited one whose settlement ended without a drop. `None` leaves every other
/// death, and each of its errors, to the corpse path. The begin seal was already checked
/// against the current content by `freeze_source_drop_profile`, so a digest mismatch
/// never reaches this. Nothing pins the projection here: the bounded FIFO evicts it.
#[allow(clippy::result_unit_err)]
pub fn finish_without_corpse(
    runtime: &mut ChannelRuntimeV1,
    begin: &SourceCreatureDeathSeal,
    finish: FinishSourceDeath,
) -> Result<Option<SourceCreatureDeathCompletion>, ()> {
    // Neither has rewards or a projection, whoever killed it.
    let rewardless = runtime.native_summon_master(begin.actor()).is_some()
        || runtime.soulpit_variant(begin.actor()).is_some_and(|tag| {
            tag.is_summon || tag.stack != crate::domain::soulpit::SoulpitStack::Boss
        });
    let credited = begin.has_reward_damage_credit();
    if !rewardless {
        if begin.uncredited_corpse_item_key().is_some()
            || (credited && !kill_settlement_ended(runtime, begin))
        {
            return Ok(None);
        }
        // No ordinary kill settlement has projected an uncredited lethal receipt. For a
        // credited one this returns the projection of its record.
        crate::combat::project_fixed_one_creature_death(
            &mut runtime.borrow_combat_death(),
            begin.actor(),
        )
        .map_err(|_| ())?;
    }
    let completed = finish(runtime, begin).map_err(|_| ())?;
    if !rewardless {
        source_death_corpse_unported(begin.definition_key(), credited);
    }
    Ok(Some(completed))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceWorkFamily {
    Native,
    TaintOne,
    SoulWarAttack,
    Greed,
    Physical,
    RottenBlood,
    CreatureStep,
    Detached,
    Profile,
}

impl SourceWorkFamily {
    /// The word of the log for work of this family that comes before a death.
    const fn earlier(self) -> &'static str {
        match self {
            Self::Native => "earlier_native",
            Self::TaintOne => "earlier_taint_one",
            Self::SoulWarAttack => "earlier_soul_war_attack",
            Self::Greed => "earlier_greed",
            Self::Physical => "earlier_physical",
            Self::RottenBlood => "earlier_rotten_blood",
            Self::CreatureStep => "earlier_creature_step",
            Self::Detached => "earlier_detached",
            Self::Profile => "earlier_profile",
        }
    }
}

/// Compare original causal deadlines. Scheduler retry wakes and busy-lock
/// sentinels must never become a source event's place before the death FIFO.
#[allow(clippy::result_unit_err)]
pub fn next_source_work(
    runtime: &ChannelRuntimeV1,
    states: &oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates,
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> Result<Option<(SourceWorkFamily, u64)>, ()> {
    let detached = states
        .soul_war_callbacks
        .next_native_due_without_inline_callbacks()
        .into_iter()
        .chain(
            states
                .soul_war_callbacks
                .next_splinter_due(runtime, native)?,
        )
        .chain(states.spite_global.next_due_us())
        .chain(states.primal_callbacks.next_source_due_time()?)
        .min();
    Ok([
        (
            SourceWorkFamily::Native,
            states.native_callbacks.next_source_due_time()?,
        ),
        (
            SourceWorkFamily::TaintOne,
            states.soul_war_callbacks.next_taint_one_due(),
        ),
        (
            SourceWorkFamily::SoulWarAttack,
            states.soul_war_callbacks.next_attack_due(),
        ),
        (
            SourceWorkFamily::Greed,
            crate::gameplay_transport::soul_war_callbacks::greed::next_source_due_time(
                runtime, states,
            )?,
        ),
        (
            SourceWorkFamily::Physical,
            crate::gameplay_transport::monster_profile_cycle::physical_spell::next_source_due_time(
                runtime, states,
            )?,
        ),
        (
            SourceWorkFamily::RottenBlood,
            states
                .rotten_blood_callbacks
                .next_source_due_time(runtime)?,
        ),
        (
            SourceWorkFamily::CreatureStep,
            states
                .spite_steps
                .creatures
                .next_due_us(runtime)
                .map_err(|_| ())?,
        ),
        (SourceWorkFamily::Detached, detached),
        (
            SourceWorkFamily::Profile,
            states.native_profile_pass.next_due(runtime)?,
        ),
    ]
    .into_iter()
    .filter_map(|(family, due)| due.map(|due| (family, due)))
    .min_by_key(|(_, due)| *due))
}

/// Original boundaries come from the existing death, native-pass and physical
/// movement owners. No scheduler retry wake supplies a new causal deadline.
#[allow(clippy::result_unit_err)]
pub fn source_work_cutoff(
    runtime: &ChannelRuntimeV1,
    states: &oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates,
) -> Result<Option<u64>, ()> {
    let death = runtime
        .next_source_creature_death()
        .map_err(|_| ())?
        .map(|notice| notice.enqueued_at_us().ok_or(()))
        .transpose()?;
    Ok(death
        .into_iter()
        .chain(states.native_profile_pass.next_due(runtime)?)
        .chain(
            states
                .spite_steps
                .creatures
                .next_due_us(runtime)
                .map_err(|_| ())?,
        )
        .min())
}

#[allow(clippy::too_many_arguments)]
pub fn capture_source_death_action(
    owner: &MonsterOwner<'_, '_, '_, '_, impl MonsterHost>,
    runtime: &mut ChannelRuntimeV1,
    states: &oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates,
    attack: &oteryn_gameplay_dispatch_core::gameplay_transport::attack::ChannelAttackStates,
    native: &crate::content::native_gameplay::NativeGameplayState,
    begin: &oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathSeal,
    now_us: u64,
) -> Result<PreparedSourceDeathAction, SourceDeathHold> {
    let index = runtime
        .source_creature_death_event_index(begin)
        .map_err(|_| ())?
        .ok_or(())?;
    let heart = if begin.events().get(index).ok_or(())?.name() == "HeartBossDeath" {
        Some(crate::gameplay_transport::source_death::heart::capture(
            owner, runtime, begin,
        )?)
    } else {
        None
    };
    let prepare_reward =
        oteryn_gameplay_dispatch_core::gameplay_transport::source_death::prepare_reward::PrepareReward::capture(runtime, native, begin, &begin.events()[index])?;
    let soul_war = SoulWarAction::capture(runtime, attack, begin, index, now_us)?;
    let megalomania = MegalomaniaDeath::capture(
        runtime,
        owner.effective_rooms().gate_monster_ai().ok_or(())?,
        begin,
        &begin.events()[index],
    )?;
    let rotten = oteryn_gameplay_dispatch_core::gameplay_transport::source_death::rotten::RottenDeathAction::capture(runtime, states, native, begin, index)?;
    Ok(PreparedSourceDeathAction {
        begin: begin.clone(),
        index,
        now_us,
        heart,
        prepare_reward,
        soul_war,
        megalomania,
        rotten,
    })
}

impl<H: MonsterHost> MonsterOwner<'_, '_, '_, '_, H> {
    #[allow(clippy::result_unit_err)]
    pub fn source_profile_pass_can_resume(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates,
        native: &crate::content::native_gameplay::NativeGameplayState,
        now: u64,
    ) -> Result<bool, ()> {
        let Some(due) = states.native_profile_pass.next_due(runtime)? else {
            return Ok(false);
        };
        if due > now {
            return Ok(false);
        }
        if let Some(notice) = runtime.next_source_creature_death().map_err(|_| ())?
            && due > notice.enqueued_at_us().ok_or(())?
        {
            return Ok(false);
        }
        Ok(next_source_work(runtime, states, native)? == Some((SourceWorkFamily::Profile, due)))
    }

    /// Drain one genuinely older Malice callback without retaining any volatile
    /// owner guard across SQL. Other timer families retain their own FIFO gate.
    pub async fn drain_detached_malice_before_source_death(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        now: u64,
    ) -> Result<bool, KillDrainError> {
        if self.drain_detached_megalomania_timer(permit, now).await? {
            return Ok(true);
        }
        let room = self.effective_rooms().gate_monster_ai().ok_or(())?;
        let native = self
            .active_generation
            .and_then(|active| active.native_gameplay())
            .ok_or(())?;
        let (notice, profile, step, timer, map_plan, names_plan, scope, generation) = {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.try_lock().map_err(|_| ())?;
            let notice = runtime.next_source_creature_death().map_err(|_| ())?;
            let profile = if notice.is_none() {
                states.native_profile_pass.pending()
            } else {
                None
            };
            let step = if notice.is_none() && profile.is_none() {
                states.spite_steps.creatures.front().map_err(|_| ())?
            } else {
                None
            };
            let cutoff = source_work_cutoff(&runtime, &states)?.unwrap_or(now);
            let Some(timer) =
                crate::gameplay_transport::soul_war_malice::prepare_due_timer(&states, cutoff, now)
            else {
                return Ok(false);
            };
            let due = states
                .soul_war_callbacks
                .malice
                .as_ref()
                .ok_or(())?
                .next_due_ms()
                .and_then(|due| due.checked_mul(1_000))
                .ok_or(())?;
            if states
                .native_callbacks
                .next_source_due_time()?
                .into_iter()
                .chain(states.soul_war_callbacks.next_native_due_without_malice())
                .chain(
                    states
                        .soul_war_callbacks
                        .next_splinter_due(&runtime, native)?,
                )
                .chain(states.primal_callbacks.next_source_due_time()?)
                .chain(
                    states
                        .spite_steps
                        .creatures
                        .next_due_us(&runtime)
                        .map_err(|_| ())?,
                )
                .chain(
                    crate::gameplay_transport::monster_profile_cycle::physical_spell::next_source_due_time(
                        &runtime, &states,
                    )?,
                )
                .chain(states.spite_global.next_due_us())
                .chain(
                    states
                        .rotten_blood_callbacks
                        .next_source_due_time(&runtime)?,
                )
                .any(|other| other <= due && other <= now)
                || states
                    .native_profile_pass
                    .next_due(&runtime)?
                    .is_some_and(|other| other < due && other <= now)
            {
                return Ok(false);
            }
            let objects = self.door.try_lock().map_err(|_| ())?;
            let map_plan = crate::movement::monster_map::PreparedMonsterMapRead::prepare(
                &runtime,
                room,
                &objects,
                &crate::gameplay_transport::soul_war_malice::due_timer_cells(),
            )
            .ok_or(())?;
            let names = self.prepare_source_names(&runtime, &["Soul Cage", "Goshnar's Malice"])?;
            (
                notice,
                profile,
                step,
                timer,
                map_plan,
                names,
                runtime.binding().runtime_scope(),
                runtime.binding().scope_generation().get(),
            )
        };
        let names = self.read_source_names_durable(permit, &names_plan).await?;
        let mut context = (
            self,
            permit,
            map_plan,
            Some(names),
            notice,
            profile,
            step,
            timer,
            room,
            native,
            scope,
            generation,
            now,
        );
        let pass = match self.root.checkout_semantic_pass().checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(pass) => pass,
            crate::durability::CheckoutOutcome::Busy(busy) => {
                return Err(KillDrainError::Busy(busy));
            }
            crate::durability::CheckoutOutcome::Failed(error) => return Err(error.into()),
        };
        pass
            .run_with_context(&mut context, |holder, deadline, context| {
                Box::pin(async move {
                    let (owner, permit, map_plan, names, notice, profile, step, timer, room, native, scope, generation, now) = context;
                    let mut tx = crate::durability::spell_item_transaction::begin_spell_owner_transaction(holder, deadline).await?;
                    let authority = crate::durability::spell_item_transaction::assert_spell_item_scope_in_transaction(
                        &mut tx, permit, owner.root, owner.character, owner.holder, *scope, *generation,
                    ).await.map_err(oteryn_gameplay_dispatch_core::gameplay_transport::spell_item_durability_error)?;
                    let read = map_plan.read(&mut tx, &authority).await
                        .ok_or(crate::durability::DurabilityError::Unavailable)?;
                    {
                        let mut runtime = owner.runtime.lock().await;
                        let mut states = owner.states.spell_states.try_lock()
                            .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
                        let objects = owner.door.try_lock()
                            .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
                        if runtime.next_source_creature_death()
                            .map_err(|_| crate::durability::DurabilityError::Unavailable)?.as_ref() != notice.as_ref()
                            || profile.as_ref().is_some_and(|original| states.native_profile_pass.pending()
                                .as_ref().is_none_or(|current| !std::sync::Arc::ptr_eq(original,current)))
                            || step.as_ref().is_some_and(|original| !states.spite_steps.creatures
                                .retains_head(&runtime, original).unwrap_or(false)) {
                            return Err(crate::durability::DurabilityError::Unavailable);
                        }
                        let view = read.into_current_view(&runtime, room, &objects, native)
                            .ok_or(crate::durability::DurabilityError::Unavailable)?;
                        let names = owner.seal_source_names(&runtime, names.take().ok_or(crate::durability::DurabilityError::Unavailable)?)
                            .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
                        crate::gameplay_transport::soul_war_malice::publish_due_timer(&mut runtime, &mut states, room, native,
                            &view, timer, &names, *now)
                            .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
                    }
                    tx.rollback().await.map_err(|_| crate::durability::DurabilityError::Unavailable)?;
                    Ok(true)
                })
            }).await.map_err(Into::into)
    }

    /// Pure preparation needs no Map/SQL transaction when all older owners
    /// have already completed. Their timers remain selected by original due.
    #[allow(clippy::result_unit_err)]
    pub fn source_death_can_begin_without_timer_read(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates,
        now: u64,
    ) -> Result<bool, ()> {
        let Some(notice) = runtime.next_source_creature_death().map_err(|_| ())? else {
            return Ok(false);
        };
        let cutoff = notice.enqueued_at_us().ok_or(())?;
        let native = self
            .active_generation
            .and_then(|active| active.native_gameplay())
            .ok_or(())?;
        Ok(next_source_work(runtime, states, native)?
            .is_none_or(|(_, due)| due > cutoff || due > now))
    }

    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::result_unit_err)]
    pub fn prepare_source_death_head(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates,
        attack: &mut oteryn_gameplay_dispatch_core::gameplay_transport::attack::ChannelAttackStates,
        room: &crate::content::QualifiedNativeEntryRoom,
        native: &crate::content::native_gameplay::NativeGameplayState,
        now: u64,
    ) -> Result<bool, ()> {
        let Some(notice) = runtime.next_source_creature_death().map_err(|_| ())? else {
            return Ok(true);
        };
        let Ok(begin) = runtime.begin_source_creature_death(&notice) else {
            let holder = runtime.actor_reservation_holder(notice.actor());
            states.source_death_stop = Some(holder.unwrap_or("begin"));
            return Err(());
        };
        states.source_death_stop = Some("drop_profile");
        attack
            .kills()
            .freeze_source_drop_profile(runtime, &begin, native)?;
        // Only the Channel's own room proves that an event is outside its boss room.
        // With other content the handler still runs and refuses the death as before.
        let own_room = runtime.content_pin().frame_binding_digest()
            == room.frame_binding().digest()
            && runtime.map_revision_digest() == room.map_revision_digest();
        let role = room.pinned_activity_source_room();
        states.source_death_stop = Some("callback");
        while let Some(index) =
            next_owned_death_event(runtime, &begin, |home| own_room && role != Some(home))?
        {
            let event = &begin.events()[index];
            if event.name() == crate::content::bosses::activity_template::library::DEATH_CALLBACK {
                let enqueued_us = notice.enqueued_at_us().ok_or(())?;
                let tracked =
                    states
                        .native_callbacks
                        .ghulosh_death(runtime, room, &begin, enqueued_us)?;
                runtime
                    .acknowledge_source_creature_death_event(&begin, event)
                    .map_err(|_| ())?;
                if !tracked {
                    // No running Ghulosh activity holds this helper, and none can later.
                    source_death_unported(begin.definition_key(), event.name());
                }
                continue;
            }
            if let Some(action) = &states.source_death_action {
                if !action.current_for(runtime) {
                    states.source_death_stop = Some("action_stale");
                    return Err(());
                }
            } else {
                states.source_death_stop = Some("capture");
                let action = match capture_source_death_action(
                    self, runtime, states, attack, native, &begin, now,
                ) {
                    Ok(action) => action,
                    Err(SourceDeathHold(reason)) => {
                        if let Some(reason) = reason {
                            source_death_held(states, &begin, event.name(), reason);
                        }
                        return Err(());
                    }
                };
                if (action.heart.is_some() || action.rotten.is_some())
                    && !begin.has_reward_damage_credit()
                    && !attack.kills().has_source_drop(&begin)
                    && attack
                        .kills()
                        .source_drop_refusal(runtime, &begin)?
                        .is_none()
                {
                    // Keep the projected death and its per-player occurrences through
                    // asynchronous copied effects, before any durable side effect runs.
                    PendingSourceCorpse::request(native, &begin)?;
                    crate::combat::project_fixed_one_creature_death(
                        &mut runtime.borrow_combat_death(),
                        begin.actor(),
                    )
                    .map_err(|_| ())?;
                    runtime
                        .pin_uncredited_source_corpse_projection(&begin)
                        .map_err(|_| ())?;
                }
                states.source_death_action = Some(action);
            }
            let action_now = states.source_death_action.as_ref().ok_or(())?.now_us();
            // Source clocks/Quest player eligibility are captured at this
            // SPECIFIC copied handler, after all previous handler effects.
            // Retain the chosen values in the same canonical event state before
            // any async side effect; replay must never resample them.
            states.source_death_stop = Some("script");
            let mut unported = false;
            let handled = if let Some(subscriber) = H::death_subscribers()
                .copied
                .iter()
                .find(|subscriber| (subscriber.handles)(event.name()))
            {
                // Outside its qualified room a fixed donor tile has no place on this map.
                let fixed_tiles = |runtime: &ChannelRuntimeV1| {
                    crate::gameplay_transport::source_death::death_scripts::donor_positions(
                        begin.definition_key(),
                    )
                    .and_then(|(source, tiles)| {
                        let context = self.active_generation?.qualify_callback_source_context(
                            room,
                            runtime.content_pin(),
                            source,
                        )?;
                        tiles
                            .iter()
                            .map(|&tile| {
                                let (x, y, floor) =
                                    context.source_frame().physical_position(tile)?;
                                Some(crate::foundation::MovementLocalPosition { x, y, floor })
                            })
                            .collect::<Option<Vec<_>>>()
                    })
                    .unwrap_or_default()
                };
                (subscriber.run)(
                    runtime,
                    states,
                    &CopiedDeathEvent {
                        room,
                        native,
                        begin: &begin,
                        event,
                        action_now_us: action_now,
                        now_us: now,
                        fixed_tiles: &fixed_tiles,
                    },
                )?
            } else {
                let callbacks = states.native_callbacks.clone();
                let action = states.source_death_action.as_ref().ok_or(())?;
                let prepared = if action.heart.is_some()
                    || action.soul_war.is_some()
                    || action.megalomania.is_some()
                    || action.rotten.is_some()
                    || action.prepare_reward.is_some()
                {
                    SourceDeathPreparation::Ready
                } else {
                    callbacks.prepare_source_death_action(runtime, room, native, action)?
                };
                if prepared == SourceDeathPreparation::Ready {
                    if states.source_death_action_reservation.is_none() {
                        let affected = action.heart.as_ref().map_or_else(
                            || {
                                if let Some(reward) = &action.prepare_reward {
                                    reward.actors()
                                } else {
                                    action
                                        .soul_war
                                        .as_ref()
                                        .map_or(&[] as &[ExactActorRef], SoulWarAction::actors)
                                }
                            },
                            |heart| heart.actors(),
                        );
                        let Ok(reservation) = runtime.reserve_source_death_action(
                            action.begin(),
                            action.event(),
                            affected,
                        ) else {
                            let holder = std::iter::once(begin.actor())
                                .chain(affected.iter().copied())
                                .find_map(|actor| runtime.actor_reservation_holder(actor));
                            states.source_death_stop = Some(holder.unwrap_or("reserve"));
                            return Err(());
                        };
                        states.source_death_action_reservation = Some(reservation);
                    }
                    states.source_death_action_ready = true;
                    states.source_death_stop = Some("action_ready");
                }
                // Preparation never acknowledges a copied event. Its physical
                // writer runs only in the detached outer phase above.
                unported = prepared == SourceDeathPreparation::Unported;
                unported
            };
            if !handled {
                return Ok(false);
            }
            runtime
                .acknowledge_source_creature_death_event(&begin, event)
                .map_err(|_| ())?;
            states.source_death_action = None;
            states.source_death_action_ready = false;
            if unported {
                source_death_unported(begin.definition_key(), event.name());
            }
            states.source_death_stop = Some("callback");
        }
        states.source_death_stop = Some("finish");
        let queued_drop = attack.kills().has_source_drop(&begin);
        // The Ghulosh activity installs this vector only on its transient
        // helpers. Keep their completed death evidence for the corpse owner,
        // then let the next helper use the freed physical slot.
        let finish = if begin.events().iter().any(|event| {
            event.name() == crate::content::bosses::activity_template::library::DEATH_CALLBACK
        }) {
            ChannelRuntimeV1::finish_source_creature_death_task_and_retire
        } else {
            ChannelRuntimeV1::finish_source_creature_death_task
        };
        let mut refused = attack
            .kills()
            .source_drop_refusal(runtime, &begin)?
            .is_some();
        if !queued_drop
            && !refused
            && begin.has_reward_damage_credit()
            && begin.definition_key()
                == crate::content::bosses::activity_template::library::CONCENTRATED_DEATH
            && matches!(
                runtime
                    .borrow_combat_death()
                    .top_damage_contributor(begin.actor()),
                Ok(oteryn_gameplay_entities::carrier::TopDamagePrincipal::Gone)
            )
        {
            // The beam had no live reward principal. A retired exact session cannot
            // return to this ledger entry, so finish without a reward or corpse MINT.
            refused = true;
        }
        // A rowless corpse needs the closed uncredited physical port. Do not
        // discard its only completion capability before that pending work is
        // retained; ordinary credited entries retain it in their existing queue.
        // An original terminal reward refusal instead finishes without a MINT.
        if !queued_drop
            && !refused
            && native
                .reward_table()
                .row(begin.definition_key())
                .ok()
                .is_some_and(|row| row.corpse_item.is_some())
        {
            if let Some(completed) = finish_without_corpse(runtime, &begin, finish)? {
                attack.kills().complete_source_drop(runtime, &completed)?;
                return Ok(true);
            }
            if begin.has_reward_damage_credit() {
                // The uncredited corpse port refuses it, and its kill can still be recorded.
                source_death_held(states, &begin, "-", "kill_record_absent");
                return Err(());
            }
            if states.source_death_corpse.is_some() {
                return Err(());
            }
            let request = PendingSourceCorpse::request(native, &begin)?;
            let rotten_loot = states
                .rotten_blood_callbacks
                .pending_bakragore_death_loot(&begin)?;
            if (begin.definition_key() == BAKRAGORE_KEY) != rotten_loot.is_some()
                || rotten_loot
                    .as_ref()
                    .is_some_and(|source| !source.matches_source(&begin))
            {
                return Err(());
            }
            // Source damage can be uncredited, so no ordinary kill settlement
            // has projected its already committed lethal receipt yet.
            crate::combat::project_fixed_one_creature_death(
                &mut runtime.borrow_combat_death(),
                begin.actor(),
            )
            .map_err(|_| ())?;
            runtime
                .pin_uncredited_source_corpse_projection(&begin)
                .map_err(|_| ())?;
            let completed = finish(runtime, &begin).map_err(|_| ())?;
            let mut pending = PendingSourceCorpse::new(completed, request);
            if let Some(source) = rotten_loot {
                pending = pending.with_rotten_loot(source);
            }
            states.source_death_corpse =
                Some(std::sync::Arc::new(tokio::sync::Mutex::new(pending)));
            states
                .rotten_blood_callbacks
                .clear_bakragore_death_loot(&begin)?;
            return Ok(true);
        }
        let completed = finish(runtime, &begin).map_err(|_| ())?;
        attack.kills().complete_source_drop(runtime, &completed)?;
        if refused {
            runtime.unpin_corpse_projection(begin.actor());
        }
        Ok(true)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn drive_one_source_creature_death(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates,
        attack: &mut oteryn_gameplay_dispatch_core::gameplay_transport::attack::ChannelAttackStates,
        room: &crate::content::QualifiedNativeEntryRoom,
        native: &crate::content::native_gameplay::NativeGameplayState,
        map: &mut CurrentMonsterMap<'_, '_>,
        parties: &oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::physical_spell::ReferenceParties,
        now: u64,
        native_health_names: &oteryn_gameplay_dispatch_core::gameplay_transport::source_names::NativeHealthNamesData,
    ) -> Result<bool, KillDrainError> {
        let notice = runtime.next_source_creature_death().map_err(|_| ())?;
        let cutoff = source_work_cutoff(runtime, states)?.unwrap_or(now);
        let selected = next_source_work(runtime, states, native)?
            .filter(|(_, due)| *due <= cutoff && *due <= now);
        let active = self.active_generation.ok_or(())?;
        if matches!(
            selected,
            Some((
                SourceWorkFamily::Native
                    | SourceWorkFamily::TaintOne
                    | SourceWorkFamily::SoulWarAttack
                    | SourceWorkFamily::Greed
                    | SourceWorkFamily::Physical,
                _
            ))
        ) {
            let published = active.qualify_published_world_context(room, runtime.content_pin());
            self.host
                .refresh(
                    self.root,
                    runtime,
                    states,
                    room,
                    native,
                    map,
                    now,
                    published.as_ref(),
                )
                .await?;
        }
        match selected {
            Some((SourceWorkFamily::Native, due)) => {
                let callbacks = states.native_callbacks.clone();
                callbacks
                    .drain_due_through(
                        active,
                        runtime,
                        states,
                        attack,
                        room,
                        native,
                        map,
                        parties,
                        due,
                        now,
                        native_health_names,
                    )
                    .await?;
            }
            Some((SourceWorkFamily::TaintOne, due)) => {
                crate::gameplay_transport::soul_war_callbacks::drive_taint_one_due_through(
                    runtime, states, room, native, map, due, now,
                )
                .await?;
            }
            Some((SourceWorkFamily::SoulWarAttack, due)) => {
                crate::gameplay_transport::soul_war_callbacks::drive_attack_due_through(
                    runtime, states, room, native, map, due, now,
                )
                .await?;
            }
            Some((SourceWorkFamily::Greed, mut due)) => loop {
                crate::gameplay_transport::soul_war_callbacks::greed::drive_due_through(
                    runtime, states, room, native, map, due, now,
                )
                .await?;
                // Later Greed addEvent deadlines continue in this turn while
                // they remain the earliest source work before the cutoff.
                let cutoff = source_work_cutoff(runtime, states)?.unwrap_or(now);
                match next_source_work(runtime, states, native)? {
                    Some((SourceWorkFamily::Greed, next)) if next <= cutoff && next <= now => {
                        due = next;
                    }
                    _ => break,
                }
            },
            Some((SourceWorkFamily::Physical, due)) => {
                crate::gameplay_transport::monster_profile_cycle::physical_spell::drain_due_through(
                    runtime,
                    states,
                    attack,
                    room,
                    native,
                    map,
                    parties,
                    due,
                    now,
                    self.imported_charms,
                )
                .await?;
            }
            Some((SourceWorkFamily::RottenBlood, due)) => {
                self.host
                    .refresh_taints(self.root, runtime, states, map)
                    .await?;
                crate::gameplay_transport::rotten_blood_callbacks::drive_due_before(
                    runtime,
                    states,
                    attack,
                    &self.states.server_messages,
                    room,
                    native,
                    map,
                    due,
                    now,
                )
                .await?;
            }
            // Detached source owners keep their exact head and reservation;
            // their qualified consumer must run before beginning this death.
            Some(_) => return Ok(false),
            None => {}
        }
        if !map.validate_transaction(runtime).await {
            return Err(KillDrainError::local(()));
        }
        // A retained native pass also has an original causal deadline when no
        // death notice exists. Yield after its selected predecessor; the same
        // pass and its Item tail remain owned until the next selected turn.
        if notice.is_none() {
            return Ok(true);
        }
        if !self.source_death_can_begin_without_timer_read(runtime, states, now)? {
            return Ok(false);
        }
        self.prepare_source_death_head(runtime, states, attack, room, native, now)
            .map_err(Into::into)
    }
}
