//! Session-owned expert fight modes. World and skull facts come from fenced SQL reads, or from
//! the proven copies of the Channel when these decide the choice alone.

use crate::durability::DurabilityError;
use crate::durability::{pvp_live, spell_item_transaction as item_tx};
use crate::foundation::{CommandId, CommandRef};
use crate::foundation::{ExactActorRef, GameSessionId};
use crate::gameplay_transport::host::{CombatHost, CombatOwner};
use oteryn_gameplay_combat_rules::pvp::ExpertMode as RuleMode;
use oteryn_gameplay_combat_rules::pvp::WorldPvpType;
use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
use oteryn_protocol_oteryn::pvp_expert::ExpertFightModes;
use oteryn_protocol_oteryn::pvp_expert::ExpertMode;
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;

pub fn effective_mode(mode: ExpertMode, black: bool) -> RuleMode {
    match mode {
        ExpertMode::Dove => RuleMode::Dove,
        ExpertMode::WhiteHand => RuleMode::WhiteHand,
        ExpertMode::YellowHand => RuleMode::YellowHand,
        ExpertMode::RedFist if black => RuleMode::Dove,
        ExpertMode::RedFist => RuleMode::RedFist,
    }
}

pub fn root_refusal(error: &DurabilityError) -> RefusalDetail {
    if error.is_holder_unavailable() || matches!(error, DurabilityError::RootPassDeadlineExceeded) {
        RefusalDetail::Busy
    } else {
        RefusalDetail::Unavailable
    }
}

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    pub async fn set_expert_fight_modes(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        modes: ExpertFightModes,
    ) -> Result<AttackIntentDisposition, DurabilityError> {
        self.set_expert_fight_modes_with_refusal(actor, session, command_id, modes)
            .await
            .map(|outcome| outcome.unwrap_or(AttackIntentDisposition::Rejected))
    }

    pub async fn set_expert_fight_modes_with_refusal(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        modes: ExpertFightModes,
    ) -> Result<Result<AttackIntentDisposition, RefusalDetail>, DurabilityError> {
        if self
            .expert_modes_from_memory(actor, session, modes)
            .await
            .is_some()
        {
            return Ok(Ok(AttackIntentDisposition::Ok));
        }
        let permit = match self.try_spell_lane_permit().await.checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(permit) => permit,
            crate::durability::CheckoutOutcome::Busy(busy) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::flag_busy(busy);
                return Err(DurabilityError::RootNotReady);
            }
            crate::durability::CheckoutOutcome::Failed(error) => return Err(error),
        };
        self.publish_expert_modes(actor, session, command_id, Some(modes), &permit)
            .await
            .map(|r| r.map(|_| AttackIntentDisposition::Ok))
    }

    /// Sets the modes when the proven copies alone decide them: nothing of this is stored, so
    /// neither the spell lane nor the database is needed. `None` changes nothing and leaves the
    /// answer to the fenced read.
    async fn expert_modes_from_memory(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        requested: ExpertFightModes,
    ) -> Option<()> {
        let (runtime, states) =
            oteryn_gameplay_dispatch_core::gameplay_transport::lock_runtime_and_spell_states(
                &self.runtime,
                &self.states.spell_states,
            )
            .await;
        // Never waits behind an attack owner with both guards held; the fenced path answers then.
        let mut attack = self.states.attack.try_lock().ok()?;
        let (identity, optional_pvp, unskulled) = {
            let copies = self.states.owner_copies.proven()?;
            let entry = copies.sessions.get(&session)?;
            (
                entry.identity?,
                copies.world.field_mode?
                    == crate::durability::spell_field_policy::FieldWorldType::NoPvp,
                entry.unskulled,
            )
        };
        let mut modes = requested;
        if optional_pvp {
            // Expert controls are disabled outside Open PvP; ignore the requested choice.
            modes.expert = ExpertMode::Dove;
        } else if !unskulled || modes.expert != ExpertMode::RedFist || modes.modes.secure {
            // This decision uses only the Optional PvP flag. Without a black skull
            // they agree only on Red Fist with the secure mode off.
            return None;
        }
        states.get(&runtime, actor, session)?;
        let binding = runtime.binding();
        let current = runtime
            .player_control_facts(actor, session)
            .is_ok_and(|facts| facts.control_loss.is_none())
            && runtime.owner_fence().is_ok()
            && states.current_cooldown_transport(actor, session, identity.connection_generation)
            && runtime
                .bound_attacker_lease(actor, session)
                .is_ok_and(|lease| {
                    *lease.character_id().as_bytes() == identity.character
                        && lease.generation() == identity.character_lease_generation
                })
            && binding.scope_generation().get() == identity.scope_ownership_generation;
        (current && attack.set_expert_modes(&runtime, actor, session, modes)).then_some(())
    }

    pub async fn observe_expert_fight_modes(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<ExpertFightModes> {
        let permit = self.optional_spell_lane_permit().await?;
        self.publish_expert_modes(actor, session, 1, None, &permit)
            .await
            .ok()?
            .ok()
    }
}

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    pub async fn publish_expert_modes(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        requested: Option<ExpertFightModes>,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    ) -> Result<Result<ExpertFightModes, RefusalDetail>, DurabilityError> {
        let unavailable = || DurabilityError::Unavailable;
        let (control, pin, state_revision, before) = {
            let runtime = self.runtime.lock().await;
            // A competing owner should get its turn even if its second lock is busy.
            let states = self
                .states
                .spell_states
                .try_lock()
                .map_err(|_| unavailable())?;
            let attack = self.states.attack.try_lock().map_err(|_| unavailable())?;
            let Some(state) = states.get(&runtime, actor, session) else {
                return Ok(Err(RefusalDetail::AuthorityChanged));
            };
            let control = runtime
                .player_control_facts(actor, session)
                .map_err(|_| unavailable())?;
            if control.control_loss.is_some() {
                return Ok(Err(RefusalDetail::AuthorityChanged));
            }
            (
                control,
                runtime.content_pin().server_artifact_digest(),
                state.revision(),
                attack.expert_modes(actor, session),
            )
        };
        let fence = self
            .current_quest_fence_durable(session)
            .await
            .inspect_err(|error| {
                if let Some(busy) =
                    oteryn_gameplay_dispatch_core::gameplay_transport::checkout_outcome(error)
                {
                    oteryn_gameplay_dispatch_core::gameplay_transport::flag_busy(busy);
                }
            })?
            .ok_or(DurabilityError::Unavailable)?;
        let command = CommandRef::new(
            session,
            CommandId::new(command_id).map_err(|_| unavailable())?,
        );
        let pass = (match self.root.checkout_semantic_pass().checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(pass) => Ok(pass),
            crate::durability::CheckoutOutcome::Busy(busy) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::flag_busy(busy);
                Err(crate::durability::DurabilityError::RootNotReady)
            }
            crate::durability::CheckoutOutcome::Failed(error) => Err(error),
        })?;
        let mut owner = self;
        pass.run_with_context(&mut owner, move |holder, deadline, owner| {
            Box::pin(async move {
                let mut tx = item_tx::begin_spell_owner_transaction(holder, deadline).await?;
                sqlx::query("SET LOCAL lock_timeout = '1ms'")
                    .execute(&mut *tx)
                    .await?;
                let authority = item_tx::assert_spell_item_authority_in_transaction(
                    &mut tx,
                    permit,
                    owner.root,
                    owner.character,
                    owner.holder,
                    &fence.item_fence(),
                    command,
                    pin,
                )
                .await
                .map_err(|_| DurabilityError::Unavailable)?;
                let (world, black) = pvp_live::read_expert_pvp_context_in_transaction(
                    &mut tx, owner.root, &authority,
                )
                .await
                .map_err(|_| DurabilityError::Unavailable)?;
                #[cfg(any(test, feature = "test-support"))]
                if requested.is_some() {
                    crate::gameplay_transport::rune_use_bridge::test_faults::after_read(
                        crate::gameplay_transport::rune_use_bridge::test_faults::Read::Expert,
                    )
                    .await;
                }
                let result = {
                    let runtime = owner.runtime.try_lock().map_err(|_| unavailable())?;
                    let states = owner
                        .states
                        .spell_states
                        .try_lock()
                        .map_err(|_| unavailable())?;
                    let mut attack = owner.states.attack.try_lock().map_err(|_| unavailable())?;
                    let binding = runtime.binding();
                    if runtime.player_control_facts(actor, session) != Ok(control)
                        || runtime.owner_fence().is_err()
                        || runtime.content_pin().server_artifact_digest() != pin
                        || !states.current_cooldown_transport(
                            actor,
                            session,
                            fence.connection_generation.get(),
                        )
                        || !runtime
                            .bound_attacker_lease(actor, session)
                            .is_ok_and(|lease| {
                                lease.character_id().as_bytes() == fence.character_id.as_bytes()
                                    && lease.generation() == fence.character_lease_generation
                            })
                        || binding.runtime_scope() != fence.runtime_scope
                        || binding.scope_generation() != fence.scope_ownership_generation
                        || states
                            .get(&runtime, actor, session)
                            .map(|state| state.revision())
                            != Some(state_revision)
                        || attack.expert_modes(actor, session) != before
                    {
                        return Err(unavailable());
                    }
                    let mut modes = requested.unwrap_or(before);
                    // Global fixes Hardcore to Red Fist; ignore the requested expert choice there.
                    if world.is_hardcore() {
                        modes.expert = ExpertMode::RedFist;
                        modes.modes.secure = false;
                    } else if world == WorldPvpType::Optional {
                        // Expert controls are disabled outside Open PvP; ignore the requested choice.
                        modes.expert = ExpertMode::Dove;
                    } else if world == WorldPvpType::RetroOpen {
                        modes.expert = ExpertMode::RedFist;
                    } else if black && modes.expert == ExpertMode::RedFist {
                        if requested.is_some() {
                            return Ok(Err(RefusalDetail::BlackSkullModeRestricted));
                        }
                        modes.expert = ExpertMode::Dove;
                    }
                    attack
                        .set_expert_modes(&runtime, actor, session, modes)
                        .then_some(modes)
                        .ok_or(RefusalDetail::AuthorityChanged)
                };
                // This was a read transaction. Returning its locks cannot undo publication.
                drop(tx);
                Ok(result)
            })
        })
        .await
    }
}
