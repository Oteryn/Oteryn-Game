//! PARITY-PROGRESSION-QUERIES-1: Bestiary and charm progression (capability 67, command 84) on
//! the real admitted connection. The query and the three mutations go through the native charm
//! port: the same gameplay fence, revision slot and receipts as CHARM-3, and the gold fee owner
//! for a remove. The Bestiary races and their charm points are the canonical Bestiary source,
//! the catalogue is the resident imported one, and mutating commands read back their result.
#[path = "charm_progression/catalogue.rs"]
mod catalogue;
#[path = "charm_progression/charm_details.rs"]
mod charm_details;
#[path = "charm_progression/metadata.rs"]
mod metadata;

use super::charm::native::{
    CharmConnectionContent, CharmConnectionViews, NativeCharmProgressionPort, receipt_outcome,
};
use crate::durability::DurabilityError;
use crate::durability::charm_state::{
    CharacterCharmState, CharmCommandOccurrence, CharmRemoveFee, CharmStateError,
};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::host::GuildReply;
use crate::gameplay_transport::host::{
    AdmissionRetryBudget, AdmittedSession, OfferedCapability, ProgressionHost, ProgressionOwner,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::charm_progression::{
    Bestiary, GUARD_STAGE, bestiary, canonical_races, fee_change,
};
use oteryn_protocol_oteryn::charm::{
    CharmAssignDisposition, CharmAssignIntent, CharmUnlockDisposition, CharmUnlockStageIntent,
};
use oteryn_protocol_oteryn::charm_progression::{
    self as wire, CharmProgressionAction, CharmProgressionOutcome, CharmProgressionReply,
    CharmRemoveDisposition,
};

#[cfg(feature = "test-support")]
tokio::task_local! {
    pub static CHARM_READBACK_BUSY: ();
}

pub async fn observe_guard<T>(
    command_type: u32,
    stage: &'static str,
    guard: impl std::future::Future<Output = T>,
) -> T {
    if matches!(
        command_type,
        wire::COMMAND_TYPE_CHARM_PROGRESSION
            | wire::catalogue::COMMAND_TYPE_BESTIARY_ANIMUS_XP_QUERY
    ) {
        GUARD_STAGE.scope(stage, guard).await
    } else {
        guard.await
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn offered(base: &[OfferedCapability], available: bool) -> Vec<OfferedCapability> {
    offered_for_sources(base, (available, false))
}

pub fn offered_for_sources(
    base: &[OfferedCapability],
    (bestiary_available, item_index_available): (bool, bool),
) -> Vec<OfferedCapability> {
    let id = wire::CAPABILITY_BESTIARY_CHARM_PROGRESSION_V1;
    let drops = wire::catalogue::quick_loot::CAPABILITY;
    let loot = oteryn_protocol_oteryn::quick_loot::CAPABILITY_QUICK_LOOT_V1;
    let mut offers: Vec<_> = base
        .iter()
        .copied()
        .filter(|c| c.id != id && c.id != drops)
        .collect();
    if bestiary_available {
        let at = offers.partition_point(|c| c.id < id);
        offers.insert(at, OfferedCapability { id, requires: &[] });
        if item_index_available && offers.iter().any(|offer| offer.id == loot) {
            let at = offers.partition_point(|offer| offer.id < drops);
            offers.insert(
                at,
                OfferedCapability {
                    id: drops,
                    requires: &[
                        wire::CAPABILITY_BESTIARY_CHARM_PROGRESSION_V1,
                        oteryn_protocol_oteryn::quick_loot::CAPABILITY_QUICK_LOOT_V1,
                    ],
                },
            );
        }
    }
    offers
}

impl<H: ProgressionHost> ProgressionOwner<'_, '_, '_, '_, H> {
    pub fn charm_progression_ready(&self) -> bool {
        bestiary().is_some()
    }

    pub async fn charm_progression_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        kind: u32,
        payload: &[u8],
    ) -> GuildReply {
        if kind == wire::catalogue::COMMAND_TYPE_BESTIARY_ANIMUS_XP_QUERY {
            if CommandId::new(id).is_err() || payload.len() != 7 || !payload.starts_with(&[255, 1])
            {
                return GuildReply::Rejected;
            }
            return catalogue::dispatch(self, admitted, payload, true).await;
        }
        if kind != wire::COMMAND_TYPE_CHARM_PROGRESSION
            || !admitted
                .continuity
                .selected_capabilities
                .contains(wire::CAPABILITY_BESTIARY_CHARM_PROGRESSION_V1)
        {
            return GuildReply::Rejected;
        }
        let (Some(actor), Some(fence), Some(bestiary)) =
            (admitted.runtime_actor, admitted.item_fence, bestiary())
        else {
            return GuildReply::Rejected;
        };
        if matches!(payload.first().copied(), Some(254 | 255)) {
            if CommandId::new(id).is_err() {
                return GuildReply::Rejected;
            }
            return catalogue::dispatch(self, admitted, payload, false).await;
        }
        let Ok((action, totals)) = wire::decode_progression_options(payload) else {
            return GuildReply::Rejected;
        };
        let Ok(id) = CommandId::new(id) else {
            return GuildReply::Rejected;
        };
        let budget = AdmissionRetryBudget::for_command(self.root);
        let current = match budget
            .retry_durability("charm_session", || {
                crate::gameplay_transport::host::current_once(self, admitted.game_session_id, false)
            })
            .await
        {
            Ok(Some(current)) => current,
            Err(error) if error.is_holder_unavailable() => return busy_reply(),
            _ => return GuildReply::Rejected,
        };
        if current.item_fence() != fence
            || fence.game_session_id != admitted.game_session_id
            || fence.connection_generation.get() != admitted.continuity.connection_generation
        {
            return GuildReply::Rejected;
        }
        // Resume settles a lost command from this occurrence's receipt.
        self.host.bind_use_receipt(
            CommandRef::new(admitted.game_session_id, id),
            payload,
            crate::gameplay_transport::host::UseReceipt::Charm(fence),
        );
        let derive = |tag: &[u8]| {
            crate::gameplay_transport::host::derived(tag, admitted.game_session_id, id.get())
        };
        let backpack = if matches!(
            action,
            CharmProgressionAction::Remove { .. } | CharmProgressionAction::ResetAll
        ) {
            // Backpack reads can wait for root recovery themselves. Keep this read
            // inside the same command budget as the non-blocking checkouts.
            match budget
                .retry_durability("charm_fee_backpack", || async {
                    match tokio::time::timeout_at(
                        budget.deadline,
                        self.root
                            .read_character_backpack(self.character, fence.character_id),
                    )
                    .await
                    {
                        Err(_) => Err(DurabilityError::RootPassDeadlineExceeded),
                        Ok(Err(
                            crate::durability::item_transfer::ItemTransferError::Unavailable(error),
                        )) => Err(error),
                        Ok(result) => Ok(result),
                    }
                })
                .await
            {
                Ok(Ok(backpack)) => backpack,
                Err(error)
                    if error.is_holder_unavailable()
                        || matches!(error, DurabilityError::RootPassDeadlineExceeded) =>
                {
                    return busy_reply();
                }
                _ => return GuildReply::Unavailable,
            }
        } else {
            None
        };
        // Ownership and the fee facts under the Channel; released before the revision slot.
        let change = {
            let runtime = self.runtime.lock().await;
            let binding = runtime.binding();
            if admitted.world_id != binding.world_id()
                || Some(admitted.channel_id) != binding.channel_id()
                || fence.runtime_scope != binding.runtime_scope()
                || fence.scope_ownership_generation != binding.scope_generation()
                || runtime.owner_fence().is_err()
                || !runtime
                    .player_control_facts(actor, admitted.game_session_id)
                    .is_ok_and(|f| f.control_loss.is_none())
            {
                return GuildReply::Rejected;
            }
            if matches!(
                action,
                CharmProgressionAction::Remove { .. } | CharmProgressionAction::ResetAll
            ) {
                let ids = [
                    derive(b"charm-progression:change:0"),
                    derive(b"charm-progression:change:1"),
                ];
                let Some(change) = fee_change(self, &runtime, backpack.as_ref(), ids) else {
                    return GuildReply::Rejected;
                };
                Some(change)
            } else {
                None
            }
        };
        // The catalogue binds the Character's current content revision: the catalogue and the
        // Bestiary source are embedded in this build, so every content revision serves them.
        let revision = match budget.retry_durability("charm_progression", || async {
            match self.root.read_character_progression(self.character, fence.character_id).await {
                Err(crate::durability::character_progression::CharacterProgressionError::Unavailable(error)) => Err(error),
                result => Ok(result),
            }
        }).await {
            Ok(Ok(Some(state))) => state.context.content,
            Ok(Ok(None)) => return GuildReply::Rejected,
            Err(error) if error.is_holder_unavailable() => return busy_reply(),
            _ => return GuildReply::Unavailable,
        };
        let Some(content) = self.charm_content(revision, bestiary).await else {
            return GuildReply::Unavailable;
        };
        let facts = bestiary.facts.clone().with_premium_gate(
            self.host
                .session_premium_gate(admitted.game_session_id)
                .await,
        );
        let (port, before) = match budget
            .retry_durability("charm_snapshot", || async {
                match NativeCharmProgressionPort::bind_checked(
                    self.root,
                    self.character,
                    self.holder,
                    &self.revision_sequencer,
                    current,
                    &content,
                    facts.clone(),
                )
                .await
                {
                    Err(CharmStateError::Unavailable(error)) => Err(error),
                    result => Ok(result),
                }
            })
            .await
        {
            Ok(Ok(port)) => port,
            Err(error) if error.is_holder_unavailable() => return busy_reply(),
            _ => return GuildReply::Rejected,
        };
        let Some(occurrence) = command_occurrence(admitted.game_session_id, id) else {
            return GuildReply::Rejected;
        };
        // Only a failed holder checkout can re-enter the action. The same wire
        // occurrence fences receipts, and the post-action view has its own read retry.
        let stage = match action {
            CharmProgressionAction::Query => "charm_query",
            CharmProgressionAction::Unlock { .. } => "charm_unlock",
            CharmProgressionAction::Assign { .. } => "charm_assign",
            CharmProgressionAction::Remove { .. } => "charm_remove",
            CharmProgressionAction::ResetAll => "charm_reset_all",
        };
        let occurred_at_unix_ms = crate::gameplay_transport::host::unix_ms_now();
        let action_result = budget
            .retry_durability(stage, || {
                let port = &port;
                let change = change.clone();
                async move {
                    Ok(match action {
                        CharmProgressionAction::Query => (CharmProgressionOutcome::Query, 0),
                        CharmProgressionAction::Unlock {
                            charm,
                            expected_stage,
                        } => (
                            CharmProgressionOutcome::Unlock(
                                port.unlock_next_stage_checked(
                                    occurrence,
                                    CharmUnlockStageIntent {
                                        charm,
                                        expected_stage,
                                    },
                                )
                                .await?,
                            ),
                            0,
                        ),
                        CharmProgressionAction::Assign { charm, race } => (
                            CharmProgressionOutcome::Assign(
                                port.assign_checked(occurrence, CharmAssignIntent { charm, race })
                                    .await?,
                            ),
                            0,
                        ),
                        CharmProgressionAction::ResetAll
                        | CharmProgressionAction::Remove { .. } => {
                            let change = change.ok_or(DurabilityError::InvalidStoredState)?;
                            let fee = CharmRemoveFee {
                                transaction_id: derive(b"charm-progression:fee"),
                                event_id: derive(b"charm-progression:event"),
                                occurred_at_unix_ms,
                                change,
                            };
                            if let CharmProgressionAction::Remove { charm } = action {
                                let (d, gold) = port.remove_checked(occurrence, charm, fee).await?;
                                (CharmProgressionOutcome::Remove(d), gold)
                            } else {
                                let (d, gold) = port.reset_all_checked(occurrence, fee).await?;
                                (CharmProgressionOutcome::ResetAll(d), gold)
                            }
                        }
                    })
                }
            })
            .await;
        let (outcome, fee_gold) = match action_result {
            Ok(value) => value,
            Err(error) if error.is_holder_unavailable() => return busy_reply(),
            Err(DurabilityError::CommitOutcomeUnknown) => {
                // The write may have committed: neither a refusal nor busy is true. Keep the
                // original open for `recover_charm_progression` and stop its old assignments.
                crate::gameplay_transport::host::record_unresolved();
                self.install_charm_views(admitted, actor, fence.character_id, None)
                    .await;
                return GuildReply::Unavailable;
            }
            Err(_) => return GuildReply::Rejected,
        };
        if outcome == CharmProgressionOutcome::Query {
            let Ok(views) = content.project(before) else {
                return GuildReply::Unavailable;
            };
            self.install_charm_views(
                admitted,
                actor,
                fence.character_id,
                Some(views.combat_state.clone()),
            )
            .await;
            return progression_reply(
                CharmProgressionOutcome::Query,
                0,
                views,
                totals,
                payload.ends_with(&[0x38, 1]),
            );
        }
        let committed = matches!(
            outcome,
            CharmProgressionOutcome::Unlock(CharmUnlockDisposition::Unlocked)
                | CharmProgressionOutcome::Assign(CharmAssignDisposition::Assigned)
                | CharmProgressionOutcome::Remove(CharmRemoveDisposition::Removed)
                | CharmProgressionOutcome::ResetAll(CharmRemoveDisposition::Removed)
        );
        if committed {
            oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_committed();
        }
        let views = budget
            .retry_durability("charm_readback", || async {
                #[cfg(feature = "test-support")]
                if CHARM_READBACK_BUSY.try_with(|()| ()).is_ok() {
                    return Err(DurabilityError::HolderBusy(
                        crate::durability::HolderBusy::for_test(),
                    ));
                }
                match port.views_checked().await {
                    Err(CharmStateError::Unavailable(error)) => Err(error),
                    result => Ok(result),
                }
            })
            .await;
        let views = match views {
            Ok(Ok(views)) => {
                self.install_charm_views(
                    admitted,
                    actor,
                    fence.character_id,
                    Some(views.combat_state.clone()),
                )
                .await;
                views
            }
            _ if committed => {
                // The receipt owns the result. Stop stale effects and settle it on resume.
                self.install_charm_views(admitted, actor, fence.character_id, None)
                    .await;
                return GuildReply::Unavailable;
            }
            Err(error)
                if error.is_holder_unavailable()
                    && outcome
                        == CharmProgressionOutcome::Assign(CharmAssignDisposition::CharmLocked) =>
            {
                match content.project(before) {
                    Ok(views) => views,
                    Err(_) => return GuildReply::Unavailable,
                }
            }
            Err(error) if error.is_holder_unavailable() => return busy_reply(),
            _ => return GuildReply::Unavailable,
        };
        progression_reply(
            outcome,
            fee_gold,
            views,
            totals,
            payload.ends_with(&[0x38, 1]),
        )
    }

    async fn charm_content(
        &self,
        revision: String,
        bestiary: &Bestiary,
    ) -> Option<CharmConnectionContent> {
        let content = CharmConnectionContent::new(
            revision,
            self.imported_charms.catalogue().clone(),
            bestiary.races.clone(),
            self.imported_charms,
        )
        .ok()?;
        let ready = {
            let runtime = self.runtime.lock().await;
            crate::gameplay_transport::host::pinned_index(&runtime, self.active_generation)
                .is_some()
                && self
                    .active_generation
                    .and_then(|active| active.native_gameplay())
                    .is_some()
        };
        Some(content.with_runtime_consumers(ready))
    }

    async fn install_charm_views(
        &self,
        admitted: AdmittedSession,
        actor: crate::foundation::ExactActorRef,
        character: crate::domain::CharacterId,
        state: Option<CharacterCharmState>,
    ) {
        let runtime = self.runtime.lock().await;
        let mut states = self.host.spell_states().lock().await;
        states.charm_states.retain(|(present, held, _)| {
            (runtime.player_control_facts(*present, *held).is_ok()
                || runtime.house_player_control_facts(*present, *held).is_ok())
                && !(*present == actor && *held == admitted.game_session_id)
        });
        if let Some(state) = state {
            states.install_charm_state(
                &runtime,
                actor,
                admitted.game_session_id,
                crate::durability::charm_state::CombatCharmState::new(character, state),
            );
        }
    }

    /// Settle a lost command from its own receipt before the resumed stream opens. An absent
    /// receipt proves that nothing was written, so the original is refused.
    pub async fn recover_charm_progression(
        &self,
        lost: &AdmittedSession,
        reference: CommandRef,
        payload: &[u8],
    ) -> Option<()> {
        let (_, totals) = wire::decode_progression_options(payload).ok()?;
        let (actor, fence, bestiary) = (lost.runtime_actor?, lost.item_fence?, bestiary()?);
        let occurrence = command_occurrence(lost.game_session_id, reference.command_id())?;
        let budget = AdmissionRetryBudget::for_command(self.root);
        let revision = budget
            .retry_durability("charm_recovery_progression", || async {
                match self.root.read_character_progression(self.character, fence.character_id).await {
                    Err(crate::durability::character_progression::CharacterProgressionError::Unavailable(error)) => Err(error),
                    result => Ok(result),
                }
            })
            .await
            .ok()?
            .ok()??
            .context
            .content;
        let content = self.charm_content(revision, bestiary).await?;
        let facts = bestiary
            .facts
            .clone()
            .with_premium_gate(self.host.session_premium_gate(lost.game_session_id).await);
        let recovered = budget
            .retry_durability("charm_recovery_receipt", || async {
                match self
                    .root
                    .recover_charm_command(
                        self.character,
                        fence.character_id,
                        occurrence,
                        content.request(),
                        facts.clone(),
                    )
                    .await
                {
                    Err(CharmStateError::Unavailable(error)) => Err(error),
                    result => Ok(result),
                }
            })
            .await
            .ok()?
            .ok()?;
        let Some((receipt, snapshot)) = recovered else {
            // The unknown outcome stopped the assignments, and nothing changed them: put the
            // stored ones back.
            let state = budget
                .retry_durability("charm_recovery_state", || async {
                    match self
                        .root
                        .read_character_charm_state(self.character, fence.character_id)
                        .await
                    {
                        Err(CharmStateError::Unavailable(error)) => Err(error),
                        result => Ok(result),
                    }
                })
                .await
                .ok()
                .and_then(|state| state.ok());
            self.install_charm_views(*lost, actor, fence.character_id, state)
                .await;
            return self.host.complete_reconciled(reference, true, &[]);
        };
        let views = content.project(snapshot).ok()?;
        let state = views.combat_state.clone();
        self.install_charm_views(*lost, actor, fence.character_id, Some(state))
            .await;
        let (outcome, fee_gold) = receipt_outcome(receipt);
        let reply = wire::encode_charm_progression_reply(&CharmProgressionReply {
            totals: charm_totals(&views, totals, payload.ends_with(&[0x38, 1])),
            outcome,
            fee_gold,
            bestiary: views.bestiary,
            charms: views.charms,
        })
        .ok()?;
        self.host.complete_reconciled(reference, false, &reply)
    }
}

/// The receipt identity of one charm command of a session.
fn command_occurrence(
    session: crate::foundation::GameSessionId,
    command: CommandId,
) -> Option<CharmCommandOccurrence> {
    CharmCommandOccurrence::from_bytes(crate::gameplay_transport::host::derived(
        b"charm-progression:occurrence",
        session,
        command.get(),
    ))
    .ok()
}

fn charm_totals(
    views: &CharmConnectionViews,
    requested: bool,
    eligibility: bool,
) -> Option<wire::CharmTotals> {
    use crate::domain::charm::{MAJOR_STAGE_ECHOES, PROMOTION_ECHOES};
    if !requested {
        return None;
    }
    let majors = views
        .charms
        .charms
        .iter()
        .filter(|charm| charm.kind == oteryn_protocol_oteryn::charm::CharmKind::Major)
        .count();
    let per_major = MAJOR_STAGE_ECHOES.iter().sum::<u64>();
    let echoes_max = u64::try_from(majors)
        .ok()?
        .checked_mul(per_major)?
        .checked_add(PROMOTION_ECHOES)?;
    Some(wire::CharmTotals {
        first_reset_free: eligibility && views.first_reset_free,
        bestiary_max: bestiary()?.maximum_points,
        points_earned: u32::try_from(views.balance.points_earned).ok()?,
        echoes_earned: u32::try_from(views.balance.echoes_earned).ok()?,
        echoes_max: u32::try_from(echoes_max).ok()?,
    })
}

fn progression_reply(
    outcome: CharmProgressionOutcome,
    fee_gold: u64,
    views: CharmConnectionViews,
    totals: bool,
    eligibility: bool,
) -> GuildReply {
    match wire::encode_charm_progression_reply(&CharmProgressionReply {
        totals: charm_totals(&views, totals, eligibility),
        outcome,
        fee_gold,
        bestiary: views.bestiary,
        charms: views.charms,
    }) {
        Ok(bytes) => GuildReply::Payload(bytes),
        Err(_) => GuildReply::Unavailable,
    }
}

fn busy_reply() -> GuildReply {
    GuildReply::Payload(oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL.to_vec())
}

#[cfg(test)]
#[path = "charm_progression_tests.rs"]
mod tests;
