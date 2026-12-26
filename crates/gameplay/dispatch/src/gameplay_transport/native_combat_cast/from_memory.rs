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
use super::super::super::ComposedFreshAdmission;
use super::super::{SpellCastOutcome, observe_vitals};
use super::*;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::gameplay_transport::composed_admission::current_item_actor;
use crate::gameplay_transport::owner_copy::KeptCaster;
use crate::gameplay_transport::pvp_live;
use crate::gameplay_transport::spell_access_facts::{
    CurrentSpellAccessOwner, qualify_owned_cast_read,
};
use crate::gameplay_transport::task_board::bounty_talisman;
use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::from_memory::{counts_for_a_quest, is_own_refusal, needs_no_item, release};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::from_memory::{CarriedRune, CastGuards, MemoryCast, casts_from_the_bag, ground_in_memory};
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::from_memory::cast_revisions;
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::from_memory::is_combat_cast;

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Whether casts of this Channel may run without the database.
    pub(in crate::gameplay_transport) fn casts_from_memory(&self) -> bool {
        self.states
            .journal
            .get()
            .is_some_and(|journal| journal.is_on())
    }

    /// Whether [`Self::cast_from_memory`] may answer a cast of `intent`. It asks no lock of the
    /// Channel. A yes promises nothing: the cast may still need its transaction.
    pub(in crate::gameplay_transport) fn may_cast_from_memory(
        &self,
        session: GameSessionId,
        intent: &SpellCastIntent,
    ) -> bool {
        self.casts_from_memory()
            && self
                .spells
                .source_indexed(intent.spell)
                .is_some_and(|(spell, active)| active && needs_no_item(spell))
            && self.knows_caster(session)
    }

    /// Whether memory holds what a cast asks about its caster. Only a cast asks this, so the
    /// caster is read again in the background for the next ones.
    fn knows_caster(&self, session: GameSessionId) -> bool {
        self.states.owner_copies.expect_casts(session);
        self.states.owner_copies.caster(session).is_some()
            // Without this copy the access of the caster is read.
            && (self.premium_coordinator.is_none()
                || self.states.owner_copies.access(session).is_some())
    }

    /// Whether a rune of this caster may be cast without its transaction. As
    /// [`Self::may_cast_from_memory`].
    pub(in crate::gameplay_transport) fn may_use_rune_from_memory(
        &self,
        session: GameSessionId,
    ) -> bool {
        self.casts_from_memory() && self.knows_caster(session)
    }

    /// Cast a rune of the carried copy under the guards of its USE.
    pub(in crate::gameplay_transport) async fn cast_carried_rune<
        A: CurrentSpellAccessOwner + Sync,
    >(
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
        let room = self.rooms().gate_native_combat_cast()?;
        let kept = self.states.owner_copies.caster(session)?;
        let fence = *kept.copy.read.fence();
        if fence != rune.legacy.fence
            || runtime.content_pin().server_artifact_digest() != content.source_digest()
            || rune_item_cast::source_context(session, runtime, room, content, spell).is_err()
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
    pub(in crate::gameplay_transport) async fn cast_from_memory<
        A: CurrentSpellAccessOwner + Sync,
    >(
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
            self.record_spell_kills_locked(attack, states, runtime, std::iter::once(&replayed));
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

    /// Prepare, check and install a new cast in one turn of the Channel guards.
    async fn cast_new_from_memory<A: CurrentSpellAccessOwner + Sync>(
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
        let room = self.rooms().gate_native_combat_cast()?;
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
        let names = self.capture_native_health_names(runtime).ok()?;
        if names.requires_sql() {
            return None;
        }
        let names = self
            .seal_native_health_names(runtime, names.unread())
            .ok()?;

        attack.prepare_shared_experience_record(runtime, actor, session);
        attack.settle_pacified_target(runtime, states, actor, session);
        attack.settle_invisible_target(runtime, states, actor, session, self.owner_now());
        let held = rune
            .as_ref()
            .and_then(|rune| rune.legacy.creature)
            .or(attack.combat_state(actor, session, self.owner_now()).target);
        let modes = attack.expert_modes(actor, session);
        if !kept.unskulled && !pvp_live::skull_permits_spell(spell, held.is_some()) {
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
            self.install_cast_proficiency(spell, &mut owned);
            Some(owned)
        };
        let now = self.owner_now();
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
        crate::gameplay_transport::soul_war_callbacks::publish_command_source(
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
        let prepared = if is_source_self(spell) && !item_spell_augments::alters_base(&owned, spell)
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
        } else if ordinary_combat::applicable(spell) {
            ordinary_combat::prepare(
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
                pvp_live::SpellPvp {
                    modes,
                    reads: &pvp_live::PvpPairReads::default(),
                },
                &mut pvp_live::SpellProtection::default(),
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
        prepared.leech_inputs = item_spell_augments::leech_projection::capture(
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
        let bounty_leech = bounty_talisman::apply_spell_bonuses_with_leech(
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
                    pvp_live::plan_spell_harm(
                        &mut reads,
                        self,
                        &authority,
                        runtime,
                        states,
                        room,
                        objects,
                        &prepared.batch,
                        &mut installation.player,
                        pvp_live::SpellPvp {
                            modes,
                            reads: &pvp_live::PvpPairReads::default(),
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

    /// What follows an installed cast in the memory of the Channel, under the guards of its
    /// installation: the shared experience, the fight, the prey and the kills of the batch.
    pub(super) fn record_installed_cast(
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
            if crate::gameplay_transport::weapon_charge::spell_uses_a_charge(spell.key.as_str()) {
                self.spend_weapon_charge(session);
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
                        crate::gameplay_transport::prey::PreyActivity {
                            creature: &snapshot.state.policy.definition_key,
                            kind: oteryn_gameplay_progression::prey::difficulty::PreyActivityKind::DealtDamage,
                            now: at.get(),
                        },
                    );
                }
            }
        }
        // §1.4: the committed batch's kills, under the same runtime turn, after installation.
        self.record_spell_kills_locked(attack, states, runtime, std::iter::once(batch));
    }
}
