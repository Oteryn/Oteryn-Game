//! A spell without items, or the charge of a carried rune, cast from the memory of the Channel
//! (channel memory save design 8.3).
//!
//! The caster is what its last stored cast or a read in the background found
//! ([`OwnerCopies::caster`]), brought to this command; the Ground, the parties and the taints are
//! the copy that monster turns decide from. Soul, mana, cooldowns, conditions and training change
//! in the memory that every other action of the Character already plays from, so the cast makes no
//! holder pass, takes no lane and writes no receipt. A repeated command finds the receipt of the runtime.
//!
//! The rune is the one item a cast may take here. Its charge is one entry of the list, recorded
//! under the same guards as the last step before the cast is installed ([`CarriedRune`]).
//!
//! Only a cast whose whole result is known here is answered. A cast that needs another item, harms a
//! player, starts a delayed strike or a field, summons, stores training, or asks for a fact that
//! no copy holds changes nothing here and is cast by its transaction, as every cast is while the
//! list of the Channel is off.
//!
//! [`OwnerCopies::caster`]: crate::gameplay_transport::owner_copy::OwnerCopies::caster

use crate::ability::AbilityOccurrence;
use crate::content::QualifiedNativeEntryRoom;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::DurabilityError;
use crate::durability::character_build::BuildOccurrence;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::monster_turn_facts::MonsterTurnFacts;
use crate::durability::spell_item_transaction::SpellItemAuthority;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::{CharacterId, CommandRef, ExactActorRef, GameSessionId};
use crate::gameplay_transport::actor_spell::native_combat_cast::cast_reads::CastReads;
use crate::gameplay_transport::actor_spell::native_combat_cast::preparation::prepare_from_owners;
use crate::gameplay_transport::actor_spell::native_combat_cast::replay;
use crate::gameplay_transport::actor_spell::native_combat_cast::{
    cast_occurrence_bytes, cast_occurrence_id, nonce, prepare_source_self_from_owners, reject,
    source_cost_request,
};
use crate::gameplay_transport::actor_spell::native_combat_cast::{
    monk_equipment, native_companion_item_cast, native_world_item_cast, ordinary_combat,
};
use crate::gameplay_transport::actor_spell::observe_vitals;
use crate::gameplay_transport::host::{CombatHost, CombatOwner};
use crate::gameplay_transport::spell_access_facts::CurrentSpellAccessOwner;
use crate::gameplay_transport::spell_access_facts::qualify_owned_cast_read;
use crate::spell::cast::PlayerSpellState;
use crate::spell::combat_batch::CombatBatchReceipt;
use crate::spell::{Execution, SpellDefinition};
use crate::world_runtime::LocalObjectRuntime;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::SpellCastOutcome;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::native_combat_cast::PreparedNativeCombatCast;
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ChannelAttackStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::composed_admission::current_item_actor;
use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::memory_turn::reads_memory;
use oteryn_gameplay_dispatch_core::gameplay_transport::owner_copy::KeptCaster;
use oteryn_gameplay_dispatch_core::gameplay_transport::rune_use_bridge::LegacyRuneUse;
use oteryn_gameplay_durability::durability::native_world_read::PreparedProjectileMap;
use oteryn_gameplay_spell_rules::dispatch_plans::ordinary_combat::is_source_self;
use oteryn_protocol_oteryn::actor_spell::SpellCastDisposition;
use oteryn_protocol_oteryn::actor_spell::SpellCastIntent;
use oteryn_protocol_oteryn::actor_spell_item_v2::ItemSpellCastIntent;
use std::sync::Arc;

/// A cast is not decided from a copy of the Ground older than this. The copy is read again at
/// least once per second while players are here.
pub const GROUND_FOR: std::time::Duration = std::time::Duration::from_secs(3);

/// The copy of the Ground, the parties and the taints that a cast or a shot may decide from.
pub fn ground_in_memory(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
) -> Option<Arc<MonsterTurnFacts>> {
    if !reads_memory(states, room) {
        return None;
    }
    states
        .native_profile_pass
        .turn_facts()
        .filter(|facts| facts.matches(runtime) && !facts.database_required())
        .filter(|facts| facts.age() <= GROUND_FOR)
}

/// The guards of a cast, in lock order.
pub type CastGuards<'a> = (
    &'a mut ChannelRuntimeV1,
    &'a mut ChannelSpellStates,
    &'a mut ChannelAttackStates,
);

/// The rune that pays for a cast from memory, and the USE it answers.
pub struct CarriedRune<'a> {
    pub intent: ItemSpellCastIntent,
    pub legacy: LegacyRuneUse,
    /// Puts the used charge into the list. Called once at most, when nothing else can refuse the
    /// cast; `false` undoes the cast.
    pub pay: &'a mut (dyn FnMut() -> bool + Send),
}

/// A new cast in memory: installed, refused for a live reason, or absent when the stored route
/// decides.
pub type MemoryCast = Option<
    Result<
        (),
        (
            SpellCastDisposition,
            Option<oteryn_protocol_oteryn::actor_spell::SpellCastRefusalDetail>,
        ),
    >,
>;

pub fn native_key(spell: &SpellDefinition) -> Option<&str> {
    match &spell.execution {
        Execution::NativeProfile(profile) => {
            profile.spell()["execution"]["native_behavior"]["key"].as_str()
        }
        _ => None,
    }
}

/// Whether the native combat cast owns this spell, apart from the item and companion families.
pub fn is_combat_cast(spell: &SpellDefinition) -> bool {
    monk_equipment::applies(spell)
        || matches!(
            native_key(spell),
            Some(
                "wheel_combat"
                    | "avatar_state"
                    | "monster_ai_override"
                    | "mass_spirit_mend"
                    | "mana_shield_capacity"
                    | "delayed_strike"
                    | "owned_field_buff"
            )
        )
        || is_source_self(spell)
        || ordinary_combat::applicable(spell)
}

/// Whether a cast of this spell can be decided without items. The spells that another owner
/// claims first stay with it.
pub fn needs_no_item(spell: &SpellDefinition) -> bool {
    matches!(spell.carrier, crate::spell::Carrier::Instant { .. }) && changes_no_item(spell)
}

/// Whether a cast of this rune can be decided from the carried copy: its charge is the only item
/// it changes. A rune that makes a field, takes a corpse or a creature, or works on an object
/// belongs to its transaction.
pub fn casts_from_the_bag(spell: &SpellDefinition) -> bool {
    matches!(spell.carrier, crate::spell::Carrier::Rune { .. })
        && changes_no_item(spell)
        && !matches!(&spell.execution, Execution::Effects(effects)
            if effects.iter().any(|effect| matches!(effect,
                crate::spell::SpellEffect::ResolvedOther { profile, .. }
                    if profile.operation == "create_item")))
}

pub fn changes_no_item(spell: &SpellDefinition) -> bool {
    !matches!(spell.execution, Execution::Conjure { .. })
        && !matches!(
            native_key(spell),
            Some(
                "familiar_summon"
                    | "random_item_grant"
                    | "tile_item_operation"
                    | "delayed_strike"
                    | "owned_field_buff"
            )
        )
        && !native_world_item_cast::applicable(spell)
        && !native_companion_item_cast::applicable(spell)
        && !native_companion_item_cast::direct_applicable(spell)
        && is_combat_cast(spell)
}

/// A refusal that the actor's own live state decides. The stored rows cannot answer otherwise.
pub const fn is_own_refusal(disposition: SpellCastDisposition) -> bool {
    matches!(
        disposition,
        SpellCastDisposition::CoolingDown
            | SpellCastDisposition::NotEnoughMana
            | SpellCastDisposition::NotEnoughSoul
    )
}

/// Whether the hit of a rune advances a quest of its caster. Such a hit is captured with the
/// commit of a stored cast. Absent when that cannot be told.
pub fn counts_for_a_quest(
    (runtime, attack): (&ChannelRuntimeV1, &ChannelAttackStates),
    content: &NativeGameplayState,
    spell: &SpellDefinition,
    prepared: &PreparedNativeCombatCast,
) -> Option<bool> {
    use oteryn_gameplay_dispatch_core::gameplay_transport::quest_hits::queue::DamageTarget;
    use oteryn_gameplay_dispatch_core::gameplay_transport::quest_hits::queue::direct_damage_target;
    let crate::spell::Carrier::Rune { item, .. } = spell.carrier else {
        return Some(false);
    };
    let batch = prepared.batch();
    let Some((target, ordinal)) = direct_damage_target(&batch.effects) else {
        return Some(false);
    };
    let Ok(snapshot) = runtime.companion_snapshot(target) else {
        return Some(false);
    };
    let rune = content.item_policy_for_source_id(item)?;
    let mut cache = attack.kills().1.lock().ok()?;
    let hits = cache
        .hits
        .prepare(
            runtime,
            batch.caster,
            batch.command,
            &[DamageTarget {
                actor: target,
                ordinal,
                creature: &snapshot.state.policy.definition_key,
                item: rune.record().production_definition.production_key.as_str(),
                spell: Some(spell.key.as_str()),
            }],
        )
        .ok()?;
    let counts = hits.is_armed();
    drop(hits);
    Some(counts)
}

/// Undo a staged cast. Nothing of it was shown or stored.
pub fn release(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    prepared: &PreparedNativeCombatCast,
) {
    if let Some(installation) = &prepared.installation {
        // The guards were not given up since the batch was staged, so the release finds its own
        // reservation.
        let _released = runtime.release_definitely_uncommitted_spell_batch(&installation.physical);
    }
    if let (Some(proof), Some(presentations)) =
        (&prepared.presentation, states.presentations.as_mut())
    {
        presentations.release_definitely_uncommitted(proof);
    }
}

/// The revisions that name the draws of a native cast.
pub fn cast_revisions(
    content: &NativeGameplayState,
) -> Result<crate::ability::RevisionSet, DurabilityError> {
    let digest: String = content
        .source_digest()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    crate::ability::RevisionSet::new(
        "ruleset:spell-native-r20",
        &format!("content:{digest}"),
        "world:spell-pve-candidate-r21",
        "formula:spell-p2-r20",
        "simulation:v1",
    )
    .map_err(|_| DurabilityError::Unavailable)
}

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    /// Whether casts of this Channel may run without the database.
    pub fn casts_from_memory(&self) -> bool {
        self.states
            .journal
            .get()
            .is_some_and(|journal| journal.is_on())
    }

    /// Whether [`Self::cast_from_memory`] may answer a cast of `intent`. It asks no lock of the
    /// Channel. A yes promises nothing: the cast may still need its transaction.
    pub fn may_cast_from_memory(&self, session: GameSessionId, intent: &SpellCastIntent) -> bool {
        self.casts_from_memory()
            && self
                .spells
                .source_indexed(intent.spell)
                .is_some_and(|(spell, active)| active && needs_no_item(spell))
            && self.knows_caster(session)
    }

    /// Whether memory holds what a cast asks about its caster. Only a cast asks this, so the
    /// caster is read again in the background for the next ones.
    pub fn knows_caster(&self, session: GameSessionId) -> bool {
        self.states.owner_copies.expect_casts(session);
        self.states.owner_copies.caster(session).is_some()
            // Without this copy the access of the caster is read.
            && (self.premium_coordinator.is_none()
                || self.states.owner_copies.access(session).is_some())
    }

    /// Whether a rune of this caster may be cast without its transaction. As
    /// [`Self::may_cast_from_memory`].
    pub fn may_use_rune_from_memory(&self, session: GameSessionId) -> bool {
        self.casts_from_memory() && self.knows_caster(session)
    }

    /// Cast a rune of the carried copy under the guards of its USE.
    pub async fn cast_carried_rune<A: CurrentSpellAccessOwner + Sync>(
        &self,
        (actor, command, spell): (ExactActorRef, CommandRef, &SpellDefinition),
        access: &A,
        guards: CastGuards<'_>,
        objects: &LocalObjectRuntime,
        rune: CarriedRune<'_>,
    ) -> MemoryCast {
        let session = command.game_session_id();
        let (runtime, states, attack) = guards;
        let content = self.active_generation?.native_gameplay()?;
        let room = self.host.rooms().gate_native_combat_cast()?;
        let kept = self.states.owner_copies.caster(session)?;
        let fence = *kept.copy.read.fence();
        if fence != rune.legacy.fence
            || runtime.content_pin().server_artifact_digest() != content.source_digest()
            || crate::gameplay_transport::actor_spell::native_combat_cast::rune_item_cast::source_context(session, runtime, room, content, spell).is_err()
        {
            return None;
        }
        // The stored route answers a command that is cast already.
        let attacker = CharacterId::decode(fence.character_id.as_bytes()).ok()?;
        if runtime
            .retained_spell_batch(actor, attacker, fence.character_lease_generation, command)
            .ok()?
            .is_some()
        {
            return None;
        }
        let intent = rune.intent.intent;
        self.cast_new_from_memory(
            (actor, command, spell, &intent),
            (kept, fence),
            access,
            (runtime, states, attack),
            objects,
            Some(rune),
        )
        .await
    }

    /// Cast without a holder pass. `None` when the stored route decides: nothing has happened
    /// then but the clock of the caster.
    pub async fn cast_from_memory<A: CurrentSpellAccessOwner + Sync>(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: &SpellCastIntent,
        access: &A,
    ) -> Option<SpellCastOutcome> {
        let (spell, _) = self.spells.source_indexed(intent.spell)?;
        let command = crate::foundation::CommandId::new(command_id)
            .map(|id| CommandRef::new(session, id))
            .ok()?;
        let content = self.active_generation?.native_gameplay()?;
        let kept = self.states.owner_copies.caster(session)?;
        let fence = *kept.copy.read.fence();
        let attacker = CharacterId::decode(fence.character_id.as_bytes()).ok()?;

        // The order of the stored cast (ARCH-SPELL-LOCK-2 §1.2) without its lane: a cast that
        // holds the lane has reserved every actor it changes.
        let (mut runtime, mut states) = self.runtime_with_spell_states().await;
        let objects = self.door.lock().await;
        let mut attack = self.states.attack.lock().await;
        let (runtime, states, attack) = (&mut *runtime, &mut *states, &mut *attack);
        if !current_item_actor(runtime, states, actor, fence)
            || runtime.content_pin().server_artifact_digest() != content.source_digest()
            || !states.spell_idle(runtime, actor, session)
        {
            return None;
        }
        let replayed = replay(
            runtime,
            states,
            actor,
            attacker,
            fence.character_lease_generation,
            command,
            intent,
        );
        if let Some(replayed) = replayed.ok()? {
            self.host.record_spell_kills_locked(
                attack,
                states,
                runtime,
                std::iter::once(&replayed),
            );
        } else {
            let answer = self
                .cast_new_from_memory(
                    (actor, command, spell, intent),
                    (kept, fence),
                    access,
                    (&mut *runtime, &mut *states, &mut *attack),
                    &objects,
                    None,
                )
                .await?;
            if let Err((disposition, refusal_detail)) = answer {
                self.states.owner_copies.keep_after_command(session);
                return Some(SpellCastOutcome {
                    refusal_detail,
                    disposition,
                    vitals: observe_vitals(runtime, states, actor, session),
                });
            }
        }
        self.states.owner_copies.keep_after_command(session);
        Some(SpellCastOutcome {
            refusal_detail: None,
            disposition: SpellCastDisposition::Cast,
            vitals: observe_vitals(runtime, states, actor, session),
        })
    }

    /// What follows an installed cast in the memory of the Channel, under the guards of its
    /// installation: the shared experience, the fight, the prey and the kills of the batch.
    pub fn record_installed_cast(
        &self,
        (runtime, states, attack): CastGuards<'_>,
        spell: &SpellDefinition,
        prepared: &PreparedNativeCombatCast,
        batch: &CombatBatchReceipt,
    ) {
        let (actor, session) = (batch.caster, batch.command.game_session_id());
        // Only this actual applied receipt can credit a positive attack/heal. The
        // retained original batch supplies event time; a retry never renews it.
        if let Some(content) = self
            .active_generation
            .and_then(|active| active.native_gameplay())
        {
            attack.record_committed_shared_experience_batch(
                runtime,
                content,
                prepared.batch(),
                batch,
                prepared.party.as_ref(),
            );
        }
        if let Some(at) = prepared.batch().now_us
            && batch.applied
        {
            if oteryn_gameplay_dispatch_core::gameplay_transport::weapon_charge::spell_uses_a_charge(
                spell.key.as_str(),
            ) {
                self.host.spend_weapon_charge(session);
            }
            if spell.aggressive {
                attack.record_aggressive_spell(runtime, actor, session, at);
            }
            for effect in &batch.effects {
                if effect
                    .health
                    .is_some_and(|health| health.committed_health_loss().is_some())
                    && let Ok(snapshot) = runtime.companion_snapshot_including_dead(effect.target)
                    && snapshot.state.master.is_none()
                    && !snapshot.state.policy.is_familiar
                {
                    states.prey_activity(
                        runtime,
                        actor,
                        session,
                        oteryn_gameplay_dispatch_core::gameplay_transport::prey::live::PreyActivity {
                            creature: &snapshot.state.policy.definition_key,
                            kind: oteryn_gameplay_progression::prey::difficulty::PreyActivityKind::DealtDamage,
                            now: at.get(),
                        },
                    );
                }
            }
        }
        // §1.4: the committed batch's kills, under the same runtime turn, after installation.
        self.host
            .record_spell_kills_locked(attack, states, runtime, std::iter::once(batch));
    }
}

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    /// Prepare, check and install a new cast in one turn of the Channel guards.
    pub async fn cast_new_from_memory<A: CurrentSpellAccessOwner + Sync>(
        &self,
        (actor, command, spell, intent): (
            ExactActorRef,
            CommandRef,
            &SpellDefinition,
            &SpellCastIntent,
        ),
        (kept, fence): (KeptCaster, CurrentCharacterItemFence),
        access: &A,
        (runtime, states, attack): CastGuards<'_>,
        objects: &LocalObjectRuntime,
        rune: Option<CarriedRune<'_>>,
    ) -> MemoryCast {
        let session = command.game_session_id();
        let active = self.active_generation?;
        let content = active.native_gameplay()?;
        let room = self.host.rooms().gate_native_combat_cast()?;
        let facts = ground_in_memory(runtime, states, room)?;
        let map = PreparedProjectileMap::new(room, runtime, objects).ok()?;
        let mut reads = CastReads::kept(&facts, map);
        // A hit that counts for a raid quest is prepared with the database cast.
        if attack
            .kills()
            .1
            .lock()
            .ok()?
            .hits
            .wants_raid_damage(actor, session)
        {
            return None;
        }
        let names = self.host.capture_native_health_names(runtime).ok()?;
        if names.requires_sql() {
            return None;
        }
        let names = self
            .host
            .seal_native_health_names(runtime, names.unread())
            .ok()?;

        attack.prepare_shared_experience_record(runtime, actor, session);
        attack.settle_pacified_target(runtime, states, actor, session);
        attack.settle_invisible_target(runtime, states, actor, session, self.host.owner_now());
        let held = rune
            .as_ref()
            .and_then(|rune| rune.legacy.creature)
            .or(attack
                .combat_state(actor, session, self.host.owner_now())
                .target);
        let modes = attack.expert_modes(actor, session);
        if !kept.unskulled
            && !crate::gameplay_transport::pvp_live::skull_permits_spell(spell, held.is_some())
        {
            return None;
        }

        // The caster of this command: its paid mana trains in the list.
        states
            .get_mut(runtime, actor, session)?
            .train_through_the_list();
        let level = states.get(runtime, actor, session)?.character_facts().level;
        let quiver = kept.quiver.as_ref().map(|quiver| quiver.as_slice());
        let read = kept.copy.read.for_command(command, level, quiver, active)?;
        let qualify = |runtime: &ChannelRuntimeV1, state: &PlayerSpellState, now: u64| {
            let mut owned = qualify_owned_cast_read(
                &read, command, &fence, runtime, actor, state, active, access, now,
            )
            .ok()?;
            self.host.install_cast_proficiency(spell, &mut owned);
            Some(owned)
        };
        let now = self.host.owner_now();
        let mut owned = qualify(runtime, states.get(runtime, actor, session)?, now.get())?;
        if states
            .apply_current_premium(
                runtime,
                actor,
                session,
                &owned,
                now.get(),
                kept.copy.promoted,
            )
            .ok()?
        {
            owned = qualify(runtime, states.get(runtime, actor, session)?, now.get())?;
        }
        let authority = SpellItemAuthority::without_transaction(
            self.root,
            &fence,
            command,
            content.source_digest(),
        )?;
        if matches!(
            states.get(runtime, actor, session)?.source_party_vocation(),
            crate::spell::Vocation::Monk | crate::spell::Vocation::ExaltedMonk
        ) {
            let world = crate::gameplay_transport::party_spell_owner::cast_party_world(
                &mut reads, self.root, &authority, runtime, states, actor, session,
            )
            .await
            .ok()?;
            if states
                .get_mut(runtime, actor, session)?
                .tick_with_world(now, &world)
                .ok()?
            {
                owned = qualify(runtime, states.get(runtime, actor, session)?, now.get())?;
            }
        }

        let command_id = command.command_id().get();
        let bytes = cast_occurrence_bytes(actor, session, command_id);
        let occurrence =
            AbilityOccurrence::new(&cast_occurrence_id(bytes), cast_revisions(content).ok()?)
                .ok()?;
        let decision = oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes(bytes);
        let stream = oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes(
            content.source_digest(),
        );
        let mut ordinal = 0_u64;
        let mut invalid_draw = false;
        let mut draw = |minimum: i64, maximum: i64| {
            let value = oteryn_simulation_determinism::deterministic_decision_u64(
                &stream,
                decision,
                "spell.cast.draw",
                ordinal,
            );
            if let (Ok(value), Some(next)) = (value, ordinal.checked_add(1)) {
                ordinal = next;
                crate::spell::uniform_draw(value, minimum, maximum)
            } else {
                invalid_draw = true;
                minimum
            }
        };
        let training = BuildOccurrence::from_bytes(nonce(
            b"oteryn:native-cast-training:v1",
            actor,
            session,
            command_id,
            &[],
        ))
        .ok()?;
        owned.set_native_health_observations(names.observations(runtime).ok()?);
        crate::gameplay_transport::soul_war_callbacks::player_source::publish_command_source(
            &mut reads,
            &authority,
            active,
            room,
            runtime,
            states,
            actor,
            now.get(),
        )
        .await
        .ok()?;
        let mut refusal_detail = None;
        let charge = rune.as_ref().map(|rune| &rune.intent);
        let prepared = if is_source_self(spell)
            && !crate::gameplay_transport::item_spell_augments::alters_base(&owned, spell)
        {
            prepare_source_self_from_owners(
                &mut reads,
                self.root,
                &authority,
                runtime,
                states,
                room,
                objects,
                content,
                &owned,
                self.spells,
                spell,
                intent,
                command,
                occurrence,
                training,
                now,
                charge,
                &mut draw,
            )
            .await
        } else if oteryn_gameplay_spell_rules::dispatch_plans::ordinary_combat::applicable(spell) {
            crate::gameplay_transport::actor_spell::native_combat_cast::ordinary_combat::prepare(
                &mut reads,
                self,
                &authority,
                runtime,
                states,
                room,
                objects,
                content,
                self.imported_charms,
                &owned,
                self.spells,
                spell,
                intent,
                command,
                occurrence,
                training,
                now,
                charge,
                rune.as_ref().map(|rune| &rune.legacy),
                held,
                crate::gameplay_transport::pvp_live::SpellPvp {
                    modes,
                    reads: &crate::gameplay_transport::pvp_live::PvpPairReads::default(),
                },
                &mut oteryn_gameplay_dispatch_core::gameplay_transport::pvp_live::SpellProtection::default(),
                &mut refusal_detail,
                &mut draw,
            )
            .await
        } else {
            prepare_from_owners(
                &mut reads,
                self.root,
                &authority,
                runtime,
                states,
                room,
                objects,
                content,
                self.imported_charms,
                &owned,
                self.spells,
                spell,
                intent,
                command,
                occurrence,
                training,
                now,
                charge,
                held,
                &mut refusal_detail,
                &mut draw,
            )
            .await
        };
        if invalid_draw || reads.missed() {
            return None;
        }
        let mut prepared = match prepared {
            Ok(prepared) if prepared.stores_nothing() => prepared,
            Ok(_) => return None,
            Err(disposition) => {
                return is_own_refusal(disposition).then_some(Err((disposition, refusal_detail)));
            }
        };
        prepared.leech_inputs =
            crate::gameplay_transport::item_spell_augments::leech_projection::capture(
                runtime,
                states,
                self.imported_charms,
                &prepared.batch,
                prepared.item_spell_leech,
                prepared.magnitude.as_deref(),
                &stream,
                decision,
            )
            .ok()?;
        let bounty_leech = oteryn_gameplay_dispatch_core::gameplay_transport::task_board::bounty_talisman::apply_spell_bonuses_with_leech(
            runtime,
            &mut prepared.batch,
            &kept.copy.talisman,
            &stream,
            decision,
            &mut prepared.leech_inputs,
            (states, prepared.magnitude.as_deref_mut()),
        )?;
        // The cost that the receipt of a stored cast would state must be a possible one.
        source_cost_request(&prepared, spell).ok()?;
        prepared
            .prepare_outgoing_charms(
                runtime,
                states,
                content,
                self.imported_charms,
                &kept.copy.talisman,
            )
            .ok()?;
        if Some(&prepared.before) != states.get(runtime, actor, session) {
            return None;
        }
        let staged = prepared
            .stage_installation(runtime, states, &bounty_leech)
            .is_ok();
        let checked = if staged {
            let harm = match prepared.installation.as_mut() {
                Some(installation) => {
                    crate::gameplay_transport::pvp_live::plan_spell_harm(
                        &mut reads,
                        self,
                        &authority,
                        runtime,
                        states,
                        room,
                        objects,
                        &prepared.batch,
                        &mut installation.player,
                        crate::gameplay_transport::pvp_live::SpellPvp {
                            modes,
                            reads: &crate::gameplay_transport::pvp_live::PvpPairReads::default(),
                        },
                        false,
                    )
                    .await
                }
                None => reject(),
            };
            let harmless = harm.is_ok_and(|harm| harm.is_empty()) && !reads.missed();
            let valid = harmless
                && prepared
                    .validate_new_write(runtime, states, &owned, &owned, spell, now.get(), None)
                    .is_ok();
            if valid {
                prepared
                    .check_commit(runtime, states, &owned, None, None, None, None)
                    .ok()
            } else {
                None
            }
        } else {
            None
        };
        let Some(checked) = checked else {
            release(runtime, states, &prepared);
            return None;
        };
        // From here to the installation nothing waits and nothing can refuse the cast.
        if let Some(rune) = rune
            && (counts_for_a_quest((runtime, attack), content, spell, &prepared) != Some(false)
                || !(rune.pay)())
        {
            release(runtime, states, &prepared);
            return None;
        }
        let batch = prepared.install_commit(runtime, states, checked, None, None);
        self.record_installed_cast((runtime, states, attack), spell, &prepared, &batch);
        Some(Ok(()))
    }
}
