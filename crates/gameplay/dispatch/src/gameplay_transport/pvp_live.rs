//! PvP joins the existing exact-actor combat batch and source SQL owners.
use super::ComposedFreshAdmission;
use super::actor_spell::native_combat_cast::CastReads;
use super::actor_spell::{ChannelSpellStates, PlayerBatchPreflight};
use super::owner_copy::{Part, Whose};
use crate::content::QualifiedNativeEntryRoom;
use crate::durability::character_equipment;
use crate::durability::spell_owner_commit::{SpellCommitWindow, SpellLanePermit};
use crate::durability::{DurabilityError, pvp_live as storage, spell_item_transaction as item_tx};
use crate::foundation::GameSessionId;
use crate::foundation::{ChannelRuntimeV1, CommandRef, ExactActorRef};
use crate::spell::combat_batch::OwnerCombatBatch;
use crate::world_runtime::LocalObjectRuntime;
pub use oteryn_gameplay_dispatch_combat::gameplay_transport::pvp_live::PendingPvpHit;
#[cfg(any(test, feature = "test-support"))]
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::pvp_live::faults;
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::pvp_live::selected_player;
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::pvp_live::selection_refusal;
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::pvp_live::{
    HitCopies, PvpPairReads, PvpSwingTarget, PvpSwingWrite, SpellChargeWrite, SpellHarm, SpellPvp,
    StagedPvpEquipment, black_skull_is_clear, harm_locks, open_pvp_window, skull_allows_spell,
    skull_permits_spell,
};
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::pvp_live::{
    PreparedPvpTarget, PvpRefusal,
};
use oteryn_protocol_oteryn::actor_spell::SpellCastDisposition;
use sha2::{Digest, Sha256};
use sqlx::{Postgres, Transaction};

#[allow(clippy::too_many_arguments)]
pub(super) async fn legal_player(
    tx: &mut Transaction<'_, Postgres>,
    root: &crate::durability::DurabilityRoot,
    authority: &item_tx::SpellItemAuthority,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    objects: &LocalObjectRuntime,
    actor: ExactActorRef,
    target: ExactActorRef,
    pvp: SpellPvp<'_>,
) -> Result<storage::LivePvpFacts, SpellCastDisposition> {
    let source = (actor, authority.game_session_id());
    let read = pvp
        .reads
        .legal(runtime, states, room, objects, source, target, pvp.modes);
    #[cfg(test)]
    super::rune_use_bridge::test_faults::count_pair_read(read.is_some());
    match read {
        Some(read) => read,
        None => match PreparedPvpTarget::capture(runtime, states, room, objects, source, target) {
            None => Err(PvpRefusal::Illegal),
            Some(_) if authority.note_missing_player() => Err(PvpRefusal::Illegal),
            Some(target) => {
                target
                    .legal_in_transaction(tx, root, authority, room, pvp.modes)
                    .await
            }
        },
    }
    .map_err(|_| SpellCastDisposition::TargetIllegal)
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// A source-fenced transaction is also used for target selection: no receipt or damage there.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn read_pvp_target<'a>(
        &self,
        permit: &SpellLanePermit,
        room: &QualifiedNativeEntryRoom,
        command: CommandRef,
        modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
        prepared: &PreparedPvpTarget,
        equipment: Option<&'a StagedPvpEquipment>,
        #[cfg(test)] checkpoint: faults::EquipmentCheckpoint,
    ) -> Result<Option<PvpSwingTarget<'a>>, DurabilityError> {
        #[cfg(test)]
        faults::equipment_read(checkpoint).await;
        let Some(fence) = self
            .root
            .with_periodic_lock_budget(self.current_quest_fence_durable(command.game_session_id()))
            .await
            .inspect_err(|error| {
                if let Some(busy) = super::checkout_outcome(error) {
                    super::flag_busy(busy);
                }
            })?
        else {
            return Ok(None);
        };
        let fence = fence.item_fence();
        #[cfg(test)]
        if faults::take(faults::Point::ImpactHolderBusy) {
            return Err(DurabilityError::RootNotReady);
        }
        let pass = (match self
            .root
            .checkout_players_pass(&prepared.actors.characters())
            .await
            .checkout_outcome()
        {
            crate::durability::CheckoutOutcome::Acquired(pass) => Ok(pass),
            crate::durability::CheckoutOutcome::Busy(busy) => {
                crate::gameplay_transport::flag_busy(busy);
                Err(crate::durability::DurabilityError::RootNotReady)
            }
            crate::durability::CheckoutOutcome::Failed(error) => Err(error),
        })?;
        let mut context = (self, permit, room, prepared, equipment);
        pass.run_with_context(&mut context, move |holder, deadline, ctx| {
            Box::pin(async move {
                let (owner, permit, room, prepared, equipment) = ctx;
                let mut tx = owner
                    .root
                    .with_periodic_lock_budget(item_tx::begin_spell_owner_transaction(
                        holder, deadline,
                    ))
                    .await?;
                let result = async {
                    let authority = item_tx::assert_spell_item_authority_in_transaction(
                        &mut tx,
                        permit,
                        owner.root,
                        owner.character,
                        owner.holder,
                        &fence,
                        command,
                        prepared.digest,
                    )
                    .await?;
                    // Tile reads also join game_item_instances. Acquire both
                    // relation locks without waiting before issuing those reads.
                    character_equipment::lock_combat_equipment_tables(&mut tx)
                        .await
                        .map_err(PvpRefusal::Unavailable)?;
                    let staged =
                        equipment.ok_or(PvpRefusal::Unavailable(DurabilityError::RootNotReady))?;
                    storage::lock_swing_guilds(
                        &mut tx,
                        authority.character_id_bytes(),
                        *staged.fence.character_id.as_bytes(),
                    )
                    .await
                    .map_err(PvpRefusal::Unavailable)?;
                    let facts = prepared
                        .legal_in_transaction(&mut tx, owner.root, &authority, room, modes)
                        .await?;
                    let equipment = staged;
                    if !facts.matches_equipment_fence(&equipment.fence) {
                        return Err(PvpRefusal::Unavailable(DurabilityError::RootNotReady));
                    }
                    character_equipment::check_combat_equipment_revisions(
                        &mut tx,
                        &equipment.equipment,
                    )
                    .await
                    .map_err(PvpRefusal::Unavailable)?;
                    if !equipment.equipment.items.is_empty() && equipment.charges.is_none() {
                        return Err(PvpRefusal::Illegal);
                    }
                    Ok(PvpSwingTarget {
                        black: facts.target_black,
                        fence,
                        equipment,
                    })
                }
                .await;
                tx.rollback().await?;
                match result {
                    Ok(target) => Ok(Some(target)),
                    Err(PvpRefusal::Illegal) => Ok(None),
                    Err(PvpRefusal::Unavailable(error)) => Err(error),
                }
            })
        })
        .await
    }

    pub(super) async fn stage_pvp_equipment(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        digest: [u8; 32],
    ) -> Result<Option<StagedPvpEquipment>, DurabilityError> {
        self.combat()
            .stage_pvp_equipment(actor, session, digest)
            .await
    }

    pub(super) fn commit_pvp_swing(
        &self,
        window: &mut SpellCommitWindow<'_, PendingPvpHit>,
        room: &QualifiedNativeEntryRoom,
        prepared: &PreparedPvpTarget,
        write: PvpSwingWrite<'_>,
    ) -> impl std::future::Future<Output = Result<bool, DurabilityError>> {
        async move {
            self.combat()
                .commit_pvp_swing(window, room, prepared, write)
                .await
        }
    }

    pub(super) fn settle_pvp_swing(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        window: SpellCommitWindow<'_, PendingPvpHit>,
        result: Result<bool, DurabilityError>,
    ) -> Result<bool, DurabilityError> {
        self.combat()
            .settle_pvp_swing(runtime, states, window, result)
    }

    /// The copies a hit makes stale: it writes both PvP rows and may spend or expire the
    /// target's worn charges. Held from the staging until the hit is settled.
    pub(super) fn pvp_swing_copies(&self, hit: &PendingPvpHit) -> HitCopies<'_> {
        let copies = &self.states.owner_copies;
        let target = crate::domain::CharacterId::from_bytes(hit.target_character).ok();
        let copies = HitCopies {
            _written: [
                copies.writing(
                    Whose::Session(hit.batch.command.game_session_id()),
                    Part::Pvp,
                ),
                copies.writing(Whose::Character(hit.target_character), Part::All),
            ],
            carried: self
                .states
                .journal
                .get()
                .zip(target)
                .map(|(journal, target)| (&**journal, target)),
        };
        copies.forget_carried();
        copies
    }

    pub(super) async fn resolve_pvp_hit(&self, permit: &mut SpellLanePermit, hit: PendingPvpHit) {
        self.combat().resolve_pvp_hit(permit, hit).await;
    }
}
impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn capture_spell_equipment(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        facts: &storage::LivePvpFacts,
        actor: ExactActorRef,
        session: GameSessionId,
        digest: [u8; 32],
    ) -> Result<Option<SpellTargetEquipment>, SpellCastDisposition> {
        self.combat()
            .capture_spell_equipment(tx, facts, actor, session, digest)
            .await
    }
}

/// Decides the harm of a native spell under the Channel guards and stages its combat locks.
#[allow(clippy::too_many_arguments)]
pub(super) async fn plan_spell_harm(
    reads: &mut CastReads<'_, '_>,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    authority: &item_tx::SpellItemAuthority,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    objects: &LocalObjectRuntime,
    batch: &OwnerCombatBatch,
    player: &mut PlayerBatchPreflight,
    pvp: SpellPvp<'_>,
    field_cast: bool,
) -> Result<Vec<SpellHarm>, SpellCastDisposition> {
    use crate::foundation::runtime_actor_spell_types::PlayerBatchProof;
    let mut pvp_locks = Vec::new();
    let mut harm = Vec::new();
    if field_cast {
        // The Item writer persists this block with the creating receipt. Cache
        // it in that same retained installation, including after an unknown
        // COMMIT, so disconnect handling cannot release the caster early.
        pvp_locks.push((batch.caster, batch.command.game_session_id(), true));
    }
    for effect in &batch.effects {
        let paralysis = matches!(&effect.change,
            crate::spell::combat_batch::OwnerCombatChange::PlayerConditions { expected, next }
                if next.instances().iter().any(|condition|
                    condition.definition().condition_type()
                        == oteryn_gameplay_domain::domain::condition::ConditionType::Paralysis
                        && !expected.instances().contains(condition)));
        if runtime.contains_live_creature(effect.target)
            || (!paralysis
                && !matches!(
                    effect.change,
                    crate::spell::combat_batch::OwnerCombatChange::Damage { .. }
                ))
        {
            continue;
        }
        let Some(tx) = reads.stored() else {
            return Err(SpellCastDisposition::Rejected);
        };
        let facts = legal_player(
            tx,
            owner.root,
            authority,
            runtime,
            states,
            room,
            objects,
            batch.caster,
            effect.target,
            pvp,
        )
        .await?;
        let capture: serde_json::Value =
            serde_json::from_slice(&batch.binding).map_err(|_| SpellCastDisposition::Rejected)?;
        let expected = serde_json::json!([
            crate::spell::combat_execution::actor_atom(effect.target),
            facts.target_black
        ]);
        if !capture["pvp_targets"]
            .as_array()
            .is_some_and(|targets| targets.contains(&expected))
        {
            return Err(SpellCastDisposition::TargetIllegal);
        }
        // Condition-only harm still records aggression and combat locks through
        // the same fenced transaction; it has no health receipt or damage.
        let damage = if paralysis {
            0
        } else {
            let receipt = player
                .health_receipt(effect.target, effect.sub_ordinal)
                .ok_or(SpellCastDisposition::Rejected)?;
            u32::try_from(receipt.health_before - receipt.health_after)
                .map_err(|_| SpellCastDisposition::Rejected)?
        };
        let binding = Sha256::digest(format!("{batch:?}").as_bytes()).into();
        let (_, target_session, target_state) = states
            .actors
            .iter()
            .find(|(a, _, _)| *a == effect.target)
            .ok_or(SpellCastDisposition::Rejected)?;
        let dodged = !paralysis
            && crate::spell::actor_conditions::ruse_dodges(
                runtime,
                effect.target,
                target_state,
                batch.occurrence.id.as_bytes(),
                u64::from(effect.sub_ordinal),
            );
        pvp_locks.extend(harm_locks(
            &facts,
            (batch.caster, batch.command.game_session_id()),
            (effect.target, *target_session),
        ));
        harm.push(SpellHarm {
            facts,
            ordinal: effect.sub_ordinal,
            binding,
            damage,
            paralysis,
            target: effect.target,
            target_session: *target_session,
            dodged,
        });
    }
    player.pvp_locks = pvp_locks;
    Ok(harm)
}

pub(super) async fn write_spell_harm(
    tx: &mut Transaction<'_, Postgres>,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    authority: &item_tx::SpellItemAuthority,
    command: CommandRef,
    harm: &[SpellHarm],
    protection: &SpellProtection,
) -> Result<Vec<SpellChargeWrite>, PvpRefusal> {
    oteryn_gameplay_dispatch_combat::gameplay_transport::pvp_live::write_spell_harm(
        tx,
        &owner.combat(),
        authority,
        command,
        harm,
        protection,
    )
    .await
}

#[path = "pvp_live_locks.rs"]
mod locks;
#[cfg(test)]
pub(super) use locks::lock_mut;
pub(super) use locks::tracked;
pub(super) use locks::{PvpBlocker, logout_blocked, logout_deadline, pz_blocked};

#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::pvp_live::SUMMON_HIT_CONDITION;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::pvp_live::summon_hit_condition;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::pvp_live::{
    SpellProtection, SpellTargetEquipment, retryable_pvp,
};

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod summon_hit_tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::foundation::{ConditionDefinition, ConditionValues, DotElement};

    /// Only damage over time is renamed for the owner of its ticks; agony, which that owner
    /// does not deal, is left out before it reaches a player.
    #[test]
    fn a_player_gets_the_poison_and_the_slowness_of_a_summon_but_no_agony() {
        let made =
            |values| summon_hit_condition(&ConditionDefinition::new("test:bite", 3, values)?);
        let values = ConditionValues::DamageOverTime {
            element: DotElement::Poison,
            total_min: 10,
            total_max: 10,
            per_tick: 1,
            interval_ms: 2_000,
            delayed: true,
        };
        let poison = made(values).unwrap();
        assert_eq!(
            (poison.key(), poison.revision(), poison.values()),
            (SUMMON_HIT_CONDITION, 3, values)
        );
        let slow = made(ConditionValues::Speed {
            paralysis: true,
            range: oteryn_gameplay_domain::domain::condition::SpeedRange {
                a_min: 0,
                b_min: -40,
                a_max: 0,
                b_max: -40,
            },
            duration_ms: 5_000,
        });
        assert_eq!(slow.unwrap().key(), "test:bite");
        let agony = ConditionValues::Agony {
            total_min: 10,
            total_max: 10,
            per_tick: 1,
            interval_ms: 2_000,
            delayed: true,
        };
        assert!(made(agony).is_none());
    }
}
