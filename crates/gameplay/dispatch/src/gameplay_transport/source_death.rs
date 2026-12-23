//! Copied source death handlers run through the canonical FIFO cursor.
//! Invoke exactly one deferred task after the existing timer owner arbiter
//! selects it using the notice's actual committed enqueue owner clock.
use super::actor_spell;
use super::attack;
use super::soul_war_callbacks::megalomania::phases::CopiedDeath as MegalomaniaDeath;
use super::soul_war_malice;
use super::*;
use crate::content::bosses::activity_template::PinnedActivitySourceRoom;
use crate::movement::monster_map::CurrentMonsterMap;
use oteryn_gameplay_entities::carrier::native_source_death::{
    SourceCreatureDeathCompletion, SourceCreatureDeathSeal,
};

mod creature_step;
mod death_scripts;
mod heart;
mod prepare_reward;
mod rotten;
mod soul_war;
mod uncredited;
pub(super) use death_scripts::DeathScripts;
pub(super) use soul_war::SoulWarAction;
pub(super) use uncredited::PendingSourceCorpse;

// Static diagnostic tokens only; never include identities, payloads or raw errors.
/// Source death work crosses the spell lane and durable holder independently.
#[derive(Debug)]
pub(in crate::gameplay_transport) enum KillDrainError {
    Busy(super::HolderBusy),
    Unavailable(crate::durability::DurabilityError),
}

impl KillDrainError {
    pub(in crate::gameplay_transport) fn local((): ()) -> Self {
        Self::Unavailable(crate::durability::DurabilityError::Unavailable)
    }

    pub(super) fn into_durability(self) -> crate::durability::DurabilityError {
        match self {
            Self::Busy(busy) => crate::durability::DurabilityError::HolderBusy(busy),
            Self::Unavailable(error) => error,
        }
    }

    #[track_caller]
    pub(super) fn report(self) {
        super::report_checkout_failure(&self.into_durability());
    }
}

impl From<crate::durability::DurabilityError> for KillDrainError {
    fn from(error: crate::durability::DurabilityError) -> Self {
        match error.holder_busy() {
            Some(busy) => Self::Busy(busy),
            None => Self::Unavailable(error),
        }
    }
}

impl From<crate::durability::character_progression::CharacterProgressionError> for KillDrainError {
    fn from(error: crate::durability::character_progression::CharacterProgressionError) -> Self {
        super::kill_reward::progression_failure(error).into()
    }
}

impl From<crate::durability::item_mint::ItemMintError> for KillDrainError {
    fn from(error: crate::durability::item_mint::ItemMintError) -> Self {
        match error {
            crate::durability::item_mint::ItemMintError::Unavailable(error) => error.into(),
            _ => Self::local(()),
        }
    }
}

impl From<crate::durability::spell_item_transaction::SpellItemError> for KillDrainError {
    fn from(error: crate::durability::spell_item_transaction::SpellItemError) -> Self {
        super::spell_item_durability_error(error).into()
    }
}

impl From<()> for KillDrainError {
    fn from(error: ()) -> Self {
        Self::local(error)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::gameplay_transport) enum KillOutcome {
    Idle,
    Worked,
}

fn source_death_pending(phase: &'static str, class: &'static str) {
    #[cfg(test)]
    super::operator_event(&format!(
        "event=source_death_pending phase={phase} class={class}"
    ));
    #[cfg(not(test))]
    let _ = (phase, class);
}

/// Whether a ported handler owns this registered event of this creature. The arms
/// repeat the dispatch of the capture and consume functions; a new port adds its arm.
fn has_source_death_owner(
    creature: &str,
    event: &crate::content::QualifiedNativeDeathEvent,
) -> bool {
    use crate::content::bosses::activity_template::library;
    use oteryn_gameplay_encounters::bosses::goshnars_greed::{GreedMinion, SOUL_SPHERE};
    use oteryn_gameplay_quests::quest::soul_war::SoulWarBoss;
    match event.name() {
        "HeartBossDeath" => creature == "oteryn:creature.outburst",
        "SoulWarBossesDeath" => SoulWarBoss::from_creature(creature)
            .is_some_and(|boss| boss != SoulWarBoss::Megalomania),
        "MegalomaniaDeath" => {
            SoulWarBoss::from_creature(creature) == Some(SoulWarBoss::Megalomania)
        }
        "SoulWarAspectOfPowerDeath" => creature == "oteryn:creature.aspect_of_power",
        "NecromanticFocusDeath" => creature == "oteryn:creature.necromantic_focus",
        "SoulCageDeath" => creature == "oteryn:creature.soul_cage",
        "GreedMonsterDeath" => GreedMinion::from_creature_key(creature).is_some(),
        "SoulSphereDeath" => creature == SOUL_SPHERE,
        "VemiathMechanicsDeath" => creature == "oteryn:creature.vemiath",
        "ChagorzMechanicsDeath" => creature == "oteryn:creature.chagorz",
        "BakragoreMechanicsDeath" => creature == "oteryn:creature.bakragore",
        "MinionGazDeath" => creature == "oteryn:creature.minion_of_gaz_haragoth",
        "CorruptedSoul" => creature == "oteryn:creature.corrupted_soul",
        library::DEATH_CALLBACK => matches!(creature, library::BOOK | library::CONCENTRATED_DEATH),
        name => crate::content::prepare_death_reward::prepare_death_reward(creature)
            .is_some_and(|rule| rule.event == name && rule.source_sha256 == event.source_sha256()),
    }
}

/// The one boss room whose mechanics this event drives. Other owned handlers run in
/// every room, or check their own room without refusing the death.
fn source_death_room(event: &str) -> Option<PinnedActivitySourceRoom> {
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
fn next_owned_death_event(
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
fn source_death_unported(creature: &str, callback: &str) {
    super::operator_event(&format!(
        "event=source_death_unported creature={creature} callback={callback}"
    ));
}

/// The creature is a static content key.
fn source_death_corpse_unported(creature: &str, credited: bool) {
    super::operator_event(&format!(
        "event=source_death_corpse_unported creature={creature} credited={credited}"
    ));
}

/// Why a capture cannot run its event now. Only a named reason is reported.
#[derive(Debug, PartialEq, Eq)]
struct SourceDeathHold(Option<&'static str>);

impl From<()> for SourceDeathHold {
    fn from((): ()) -> Self {
        Self(None)
    }
}

/// Report a hold of the queue head once per death, not per tick, and return whether this
/// call did. A lethal reflection is recorded by a later pass, so its death only waits.
fn source_death_held(
    states: &mut actor_spell::ChannelSpellStates,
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
    super::operator_event(&format!(
        "event=source_death_held creature={} callback={callback} reason={reason}",
        begin.definition_key()
    ));
    true
}

/// Whether the kill of a credited death, which has no queued drop and no refusal, was
/// recorded and ended without either. `record_creature_kill` projects the death before it
/// admits a reward, so no entry can follow. Two copied handlers project their own death,
/// where a projection proves nothing.
fn kill_settlement_ended(runtime: &ChannelRuntimeV1, begin: &SourceCreatureDeathSeal) -> bool {
    begin.definition_key() != "oteryn:creature.outburst"
        && begin.prepare_players().is_empty()
        && runtime.retains_corpse_projection(begin.actor())
}

/// Whether a native callback can run its copied death event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SourceDeathPreparation {
    /// The callback owner is busy: the event waits for the next turn.
    Busy,
    Ready,
    /// This Channel or the death's own static tile can never run it.
    Unported,
}

type FinishSourceDeath =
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
fn finish_without_corpse(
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

/// Whether a ported handler owns this registered event of this creature. The arms
/// repeat the dispatch of the capture and consume functions; a new port adds its arm.
fn has_source_death_owner(
    creature: &str,
    event: &crate::content::QualifiedNativeDeathEvent,
) -> bool {
    use crate::content::bosses::activity_template::library;
    use oteryn_gameplay_encounters::bosses::goshnars_greed::{GreedMinion, SOUL_SPHERE};
    use oteryn_gameplay_quests::quest::soul_war::SoulWarBoss;
    match event.name() {
        "HeartBossDeath" => creature == "oteryn:creature.outburst",
        "SoulWarBossesDeath" => SoulWarBoss::from_creature(creature)
            .is_some_and(|boss| boss != SoulWarBoss::Megalomania),
        "MegalomaniaDeath" => {
            SoulWarBoss::from_creature(creature) == Some(SoulWarBoss::Megalomania)
        }
        "SoulWarAspectOfPowerDeath" => creature == "oteryn:creature.aspect_of_power",
        "NecromanticFocusDeath" => creature == "oteryn:creature.necromantic_focus",
        "SoulCageDeath" => creature == "oteryn:creature.soul_cage",
        "GreedMonsterDeath" => GreedMinion::from_creature_key(creature).is_some(),
        "SoulSphereDeath" => creature == SOUL_SPHERE,
        "VemiathMechanicsDeath" => creature == "oteryn:creature.vemiath",
        "ChagorzMechanicsDeath" => creature == "oteryn:creature.chagorz",
        "BakragoreMechanicsDeath" => creature == "oteryn:creature.bakragore",
        "ThornKnightDeath" => matches!(
            creature,
            "oteryn:creature.mounted_thorn_knight" | "oteryn:creature.the_shielded_thorn_knight"
        ),
        "ChargingOutDeath" => creature == "oteryn:creature.charging_outburst",
        "ChargedAnomalyDeath" => creature == "oteryn:creature.charged_anomaly",
        "DisgustingOozeDeath" => creature == "oteryn:creature.disgusting_ooze",
        "BoneCapsule" => creature == "oteryn:creature.bone_capsule",
        "PossessedTree" => creature == "oteryn:creature.possessed_tree",
        "MinionGazDeath" => creature == "oteryn:creature.minion_of_gaz_haragoth",
        "CorruptedSoul" => creature == "oteryn:creature.corrupted_soul",
        library::DEATH_CALLBACK => matches!(creature, library::BOOK | library::CONCENTRATED_DEATH),
        name => crate::content::prepare_death_reward::prepare_death_reward(creature)
            .is_some_and(|rule| rule.event == name && rule.source_sha256 == event.source_sha256()),
    }
}

/// The one boss room whose mechanics this event drives. Other owned handlers run in
/// every room, or check their own room without refusing the death.
fn source_death_room(event: &str) -> Option<PinnedActivitySourceRoom> {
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
fn next_owned_death_event(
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
fn source_death_unported(creature: &str, callback: &str) {
    super::operator_event(&format!(
        "event=source_death_unported creature={creature} callback={callback}"
    ));
}

/// The creature is a static content key.
fn source_death_corpse_unported(creature: &str, credited: bool) {
    super::operator_event(&format!(
        "event=source_death_corpse_unported creature={creature} credited={credited}"
    ));
}

/// Why a capture cannot run its event now. Only a named reason is reported.
#[derive(Debug, PartialEq, Eq)]
struct SourceDeathHold(Option<&'static str>);

impl From<()> for SourceDeathHold {
    fn from((): ()) -> Self {
        Self(None)
    }
}

/// Report a hold of the queue head once per death, not per tick, and return whether this
/// call did. A lethal reflection is recorded by a later pass, so its death only waits.
fn source_death_held(
    states: &mut actor_spell::ChannelSpellStates,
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
    super::operator_event(&format!(
        "event=source_death_held creature={} callback={callback} reason={reason}",
        begin.definition_key()
    ));
    true
}

/// Whether the kill of a credited death, which has no queued drop and no refusal, was
/// recorded and ended without either. `record_creature_kill` projects the death before it
/// admits a reward, so no entry can follow. Two copied handlers project their own death,
/// where a projection proves nothing.
fn kill_settlement_ended(runtime: &ChannelRuntimeV1, begin: &SourceCreatureDeathSeal) -> bool {
    begin.definition_key() != "oteryn:creature.outburst"
        && begin.prepare_players().is_empty()
        && runtime.retains_corpse_projection(begin.actor())
}

/// Whether a native callback can run its copied death event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SourceDeathPreparation {
    /// The callback owner is busy: the event waits for the next turn.
    Busy,
    Ready,
    /// This Channel or the death's own static tile can never run it.
    Unported,
}

type FinishSourceDeath =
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
fn finish_without_corpse(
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
pub(super) enum SourceWorkFamily {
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

/// Compare original causal deadlines. Scheduler retry wakes and busy-lock
/// sentinels must never become a source event's place before the death FIFO.
pub(super) fn next_source_work(
    runtime: &ChannelRuntimeV1,
    states: &actor_spell::ChannelSpellStates,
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
            super::soul_war_callbacks::greed::next_source_due_time(runtime, states)?,
        ),
        (
            SourceWorkFamily::Physical,
            super::monster_profile_cycle::physical_spell::next_source_due_time(runtime, states)?,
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
pub(super) fn source_work_cutoff(
    runtime: &ChannelRuntimeV1,
    states: &actor_spell::ChannelSpellStates,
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

/// One retained action payload for the canonical head's current copied event.
/// This carries no independent ordering: only the carrier's FIFO/cursor selects it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PreparedSourceDeathAction {
    begin: oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathSeal,
    index: usize,
    now_us: u64,
    heart: Option<heart::HeartAction>,
    prepare_reward: Option<prepare_reward::PrepareReward>,
    soul_war: Option<SoulWarAction>,
    megalomania: Option<MegalomaniaDeath>,
    rotten: Option<rotten::RottenDeathAction>,
}
impl PreparedSourceDeathAction {
    #[allow(clippy::too_many_arguments)]
    fn capture(
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        runtime: &mut ChannelRuntimeV1,
        states: &actor_spell::ChannelSpellStates,
        attack: &attack::ChannelAttackStates,
        native: &crate::content::native_gameplay::NativeGameplayState,
        begin: &oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathSeal,
        now_us: u64,
    ) -> Result<Self, SourceDeathHold> {
        let index = runtime
            .source_creature_death_event_index(begin)
            .map_err(|_| ())?
            .ok_or(())?;
        let heart = if begin.events().get(index).ok_or(())?.name() == "HeartBossDeath" {
            Some(heart::HeartAction::capture(owner, runtime, begin)?)
        } else {
            None
        };
        let prepare_reward =
            prepare_reward::PrepareReward::capture(runtime, native, begin, &begin.events()[index])?;
        let soul_war = SoulWarAction::capture(runtime, attack, begin, index, now_us)?;
        let megalomania = MegalomaniaDeath::capture(
            runtime,
            owner.effective_rooms().gate_monster_ai().ok_or(())?,
            begin,
            &begin.events()[index],
        )?;
        let rotten = rotten::RottenDeathAction::capture(runtime, states, native, begin, index)?;
        Ok(Self {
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
    pub(super) fn begin(
        &self,
    ) -> &oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathSeal {
        &self.begin
    }
    pub(super) fn event(&self) -> &crate::content::QualifiedNativeDeathEvent {
        &self.begin.events()[self.index]
    }
    pub(super) fn now_us(&self) -> u64 {
        self.now_us
    }
    pub(super) fn current_for(&self, runtime: &ChannelRuntimeV1) -> bool {
        self.begin.current_for(runtime)
            && runtime.source_creature_death_event_index(&self.begin).ok() == Some(Some(self.index))
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn source_profile_pass_can_resume(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &actor_spell::ChannelSpellStates,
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
    pub(super) async fn drain_detached_malice_before_source_death(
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
            let Some(timer) = soul_war_malice::prepare_due_timer(&states, cutoff, now) else {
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
                    super::monster_profile_cycle::physical_spell::next_source_due_time(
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
                &soul_war_malice::due_timer_cells(),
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
                    ).await.map_err(super::spell_item_durability_error)?;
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
                        soul_war_malice::publish_due_timer(&mut runtime, &mut states, room, native,
                            &view, timer, &names, *now)
                            .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
                    }
                    tx.rollback().await.map_err(|_| crate::durability::DurabilityError::Unavailable)?;
                    Ok(true)
                })
            }).await.map_err(Into::into)
    }

    /// Execute a retained copied action after the read Map transaction and all
    /// volatile guards have ended. Unknown outcomes keep the exact payload.
    pub(super) async fn finish_prepared_source_death_action(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    ) -> Result<(), KillDrainError> {
        let (action, callbacks) = {
            let runtime = self.runtime.lock().await;
            let Ok(states) = self.states.spell_states.try_lock() else {
                source_death_pending("prepare", "state_busy");
                return Err(KillDrainError::local(()));
            };
            let Some(action) = states.source_death_action.as_ref() else {
                return Ok(());
            };
            if !states.source_death_action_ready
                || !action.current_for(&runtime)
                || states
                    .source_death_action_reservation
                    .as_ref()
                    .is_none_or(|reservation| {
                        runtime
                            .validate_source_death_action_reservation(reservation)
                            .is_err()
                    })
            {
                source_death_pending("prepare", "not_ready_or_current");
                return Err(KillDrainError::local(()));
            }
            (action.clone(), states.native_callbacks.clone())
        };
        if let Some(reward) = &action.prepare_reward {
            reward.execute(self, &action).await?;
        } else if let Some(heart) = &action.heart {
            heart.execute(self, &action).await?;
        } else if let Some(soul_war) = &action.soul_war {
            soul_war.execute(self, permit).await?;
        } else if let Some(megalomania) = &action.megalomania {
            megalomania.execute(self, permit, &action).await?;
        } else if let Some(rotten) = &action.rotten {
            rotten.execute(self, &action).await?;
        } else {
            callbacks
                .finish_source_death_action(self, permit, &action)
                .await?;
        }
        let mut runtime = self.runtime.lock().await;
        let Ok(mut states) = self.states.spell_states.try_lock() else {
            source_death_pending("ack_lock", "state_busy");
            return Err(KillDrainError::local(()));
        };
        if states.source_death_action.as_ref() != Some(&action) || !action.current_for(&runtime) {
            source_death_pending("ack_current", "mismatch");
            return Err(KillDrainError::local(()));
        }
        let Some(reservation) = states.source_death_action_reservation.as_ref().cloned() else {
            source_death_pending("ack_reservation", "absent");
            return Err(KillDrainError::local(()));
        };
        if runtime
            .validate_source_death_action_reservation(&reservation)
            .is_err()
        {
            source_death_pending("ack_reservation", "mismatch");
            return Err(KillDrainError::local(()));
        }
        let publication_refused = if action.prepare_reward.is_some() {
            false
        } else if let Some(heart) = &action.heart {
            heart.publish_vortex(self).is_err()
        } else if let Some(soul_war) = &action.soul_war {
            !soul_war.current_for(&runtime)
        } else if let Some(megalomania) = &action.megalomania {
            !megalomania.completed(&states, &runtime, &action)
        } else if let Some(rotten) = &action.rotten {
            rotten.publish(&runtime, &mut states).is_err()
        } else {
            !matches!(
                callbacks.publish_source_death_action(&mut runtime, &action),
                Ok(true)
            )
        };
        if publication_refused {
            source_death_pending("ack_publish", "refused");
            return Err(KillDrainError::local(()));
        }
        if runtime
            .release_source_death_action_reservation(reservation)
            .is_err()
        {
            source_death_pending("ack_release", "refused");
            return Err(KillDrainError::local(()));
        }
        states.source_death_action_reservation = None;
        states.source_death_action_ready = false;
        if runtime
            .acknowledge_source_creature_death_event(action.begin(), action.event())
            .is_err()
        {
            source_death_pending("ack_cursor", "refused");
            return Err(KillDrainError::local(()));
        }
        states.source_death_action = None;
        states.source_death_action_ready = false;
        drop(states);
        drop(runtime);
        if let Some(heart) = &action.heart {
            heart.refresh_after_release(self).await;
        } else if let Some(soul_war) = &action.soul_war {
            soul_war.refresh_after_release(self).await;
        }
        Ok(())
    }

    /// Pure preparation needs no Map/SQL transaction when all older owners
    /// have already completed. Their timers remain selected by original due.
    pub(super) fn source_death_can_begin_without_timer_read(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &actor_spell::ChannelSpellStates,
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
    pub(super) fn prepare_source_death_head(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut actor_spell::ChannelSpellStates,
        attack: &mut attack::ChannelAttackStates,
        room: &crate::content::QualifiedNativeEntryRoom,
        native: &crate::content::native_gameplay::NativeGameplayState,
        now: u64,
    ) -> Result<bool, ()> {
        let Some(notice) = runtime.next_source_creature_death().map_err(|_| ())? else {
            return Ok(true);
        };
        let begin = runtime
            .begin_source_creature_death(&notice)
            .map_err(|_| ())?;
        attack
            .kills()
            .freeze_source_drop_profile(runtime, &begin, native)?;
        // Only the Channel's own room proves that an event is outside its boss room.
        // With other content the handler still runs and refuses the death as before.
        let own_room = runtime.content_pin().frame_binding_digest()
            == room.frame_binding().digest()
            && runtime.map_revision_digest() == room.map_revision_digest();
        let role = room.pinned_activity_source_room();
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
                    return Err(());
                }
            } else {
                let action = match PreparedSourceDeathAction::capture(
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
            let mut unported = false;
            let handled = if event.name() == "SoulCageDeath" {
                soul_war_malice::consume_cage_death(
                    runtime, states, room, native, &begin, event, action_now,
                )?
            } else if matches!(event.name(), "GreedMonsterDeath" | "SoulSphereDeath") {
                super::soul_war_callbacks::greed::consume_death(
                    runtime, states, room, native, &begin, event, action_now,
                )?
            } else if death_scripts::is_death_script(event.name()) {
                // Outside its qualified room a fixed donor tile has no place on this map.
                let fixed = death_scripts::donor_positions(begin.definition_key())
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
                    .unwrap_or_default();
                states
                    .native_callbacks
                    .run_death_script(runtime, room, native, &begin, &fixed, now)?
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
                        states.source_death_action_reservation = Some(
                            runtime
                                .reserve_source_death_action(
                                    action.begin(),
                                    action.event(),
                                    action.heart.as_ref().map_or_else(
                                        || {
                                            if let Some(reward) = &action.prepare_reward {
                                                reward.actors()
                                            } else {
                                                action.soul_war.as_ref().map_or(
                                                    &[] as &[ExactActorRef],
                                                    SoulWarAction::actors,
                                                )
                                            }
                                        },
                                        |heart| heart.actors(),
                                    ),
                                )
                                .map_err(|_| ())?,
                        );
                    }
                    states.source_death_action_ready = true;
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
        }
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
            if (begin.definition_key() == "oteryn:creature.bakragore") != rotten_loot.is_some()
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
    pub(super) async fn drive_one_source_creature_death(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut actor_spell::ChannelSpellStates,
        attack: &mut attack::ChannelAttackStates,
        room: &crate::content::QualifiedNativeEntryRoom,
        native: &crate::content::native_gameplay::NativeGameplayState,
        map: &mut CurrentMonsterMap<'_, '_>,
        parties: &super::monster_profile_cycle::physical_spell::ReferenceParties,
        now: u64,
        native_health_names: &crate::gameplay_transport::source_names::NativeHealthNamesData,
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
            super::soul_war_callbacks::refresh_taints(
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
                super::soul_war_callbacks::drive_taint_one_due_through(
                    runtime, states, room, native, map, due, now,
                )
                .await?;
            }
            Some((SourceWorkFamily::SoulWarAttack, due)) => {
                super::soul_war_callbacks::drive_attack_due_through(
                    runtime, states, room, native, map, due, now,
                )
                .await?;
            }
            Some((SourceWorkFamily::Greed, mut due)) => loop {
                super::soul_war_callbacks::greed::drive_due_through(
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
                super::monster_profile_cycle::physical_spell::drain_due_through(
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
                super::rotten_blood_callbacks::refresh_taints(self.root, runtime, states, map)
                    .await?;
                super::rotten_blood_callbacks::drive_due_before(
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

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests;
