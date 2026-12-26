//! PvP joins the existing exact-actor combat batch and source SQL owners.
use super::ComposedFreshAdmission;
use crate::content::QualifiedNativeEntryRoom;
use crate::durability::character_equipment;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::{DurabilityError, pvp_live as storage, spell_item_transaction as item_tx};
use crate::foundation::GameSessionId;
use crate::foundation::{CommandRef, ExactActorRef};
pub use oteryn_gameplay_dispatch_combat::gameplay_transport::pvp_live::PendingPvpHit;
#[cfg(test)]
#[cfg(any(test, feature = "test-support"))]
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::pvp_live::faults;
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::pvp_live::selected_player;
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::pvp_live::selection_refusal;
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::pvp_live::{
    PreparedPvpTarget, PvpRefusal,
};
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::pvp_live::{
    PvpSwingTarget, StagedPvpEquipment,
};
use sha2::Digest;

impl ComposedFreshAdmission<'_, '_, '_> {
    /// [`Self::read_pvp_target`] before a swing.
    pub(super) async fn read_swing_pvp_target<'a>(
        &self,
        permit: &SpellLanePermit,
        room: &QualifiedNativeEntryRoom,
        command: CommandRef,
        modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
        prepared: &PreparedPvpTarget,
        equipment: Option<&'a StagedPvpEquipment>,
    ) -> Result<Option<PvpSwingTarget<'a>>, DurabilityError> {
        self.read_pvp_target(
            permit,
            room,
            command,
            modes,
            prepared,
            equipment,
            #[cfg(test)]
            faults::EquipmentCheckpoint::PreSwing,
        )
        .await
    }

    /// [`Self::read_pvp_target`] before an impact.
    pub(super) async fn read_impact_pvp_target<'a>(
        &self,
        permit: &SpellLanePermit,
        room: &QualifiedNativeEntryRoom,
        command: CommandRef,
        modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
        prepared: &PreparedPvpTarget,
        equipment: Option<&'a StagedPvpEquipment>,
    ) -> Result<Option<PvpSwingTarget<'a>>, DurabilityError> {
        self.read_pvp_target(
            permit,
            room,
            command,
            modes,
            prepared,
            equipment,
            #[cfg(test)]
            faults::EquipmentCheckpoint::Impact,
        )
        .await
    }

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
