//! PARITY-PROGRESSION-QUERIES-1: Bestiary and charm progression (capability 67, command 84) on
//! the real admitted connection. The query and the three mutations go through the native charm
//! port: the same gameplay fence, revision slot and receipts as CHARM-3, and the gold fee owner
//! for a remove. The Bestiary races and their charm points are the canonical Bestiary source,
//! the catalogue is the resident imported one, and both views are read after the command.
#[path = "charm_progression/charm_details.rs"]
mod charm_details;
#[path = "charm_progression/catalogue.rs"]
mod catalogue;
#[path = "charm_progression/metadata.rs"]
mod metadata;
use std::sync::LazyLock;

use super::charm::native::{CharmConnectionContent, NativeCharmProgressionPort, receipt_outcome};
use super::task_board::host::GuildReply;
use super::task_board::host::{
    AdmissionRetryBudget, AdmittedSession, ComposedFreshAdmission, OfferedCapability,
};
use crate::content::ProjectEvidenceLimits;
use crate::domain::bestiary::BestiaryRace;
use crate::durability::DurabilityError;
use crate::durability::charm_state::{
    BestiaryCharmEntry, BestiaryCharmFacts, CharacterCharmState, CharmCommandOccurrence,
    CharmRemoveFee, CharmStateError,
};
use crate::durability::item_fee_burn::FeeChangeFacts;
use crate::foundation::{CommandId, CommandRef};
use oteryn_protocol_oteryn::charm::{
    CharmAssignDisposition, CharmAssignIntent, CharmUnlockStageIntent,
};
use oteryn_protocol_oteryn::charm_progression::{
    self as wire, CharmProgressionAction, CharmProgressionOutcome, CharmProgressionReply,
};

pub(super) async fn observe_guard<T>(
    command_type: u32,
    stage: &'static str,
    guard: impl std::future::Future<Output = T>,
) -> T {
    if matches!(
        command_type,
        wire::COMMAND_TYPE_CHARM_PROGRESSION | wire::catalogue::COMMAND_TYPE_BESTIARY_ANIMUS_XP_QUERY
    ) {
        GUARD_STAGE.scope(stage, guard).await
    } else {
        guard.await
    }
}

<<<<<<< ours
pub(super) fn guard_recovered(error: &crate::durability::DurabilityError, attempts: u32) {
    let (Ok(stage), Some(trace)) = (
        GUARD_STAGE.try_with(|stage| *stage),
        super::task_board::host::diagnostic_connection_trace(),
    ) else {
        return;
    };
    let session = super::task_board::host::format_connection_trace(trace);
    oteryn_error_codes::emit(
        "oteryn-game-server",
        &oteryn_error_codes::Line::new(
            oteryn_error_codes::Level::Warn,
            "gameplay_transport",
            "charm_guard_recovered",
        )
        .trace(&session)
        .field("session", oteryn_error_codes::FieldValue::Token(&session))
        .field("stage", oteryn_error_codes::FieldValue::Token(stage))
        .field("error", oteryn_error_codes::FieldValue::Token(&format!("{error:?}")))
        .field("attempts", oteryn_error_codes::FieldValue::U64(u64::from(attempts))),
    );
}

||||||| base
pub(super) fn guard_recovered(error: &crate::durability::DurabilityError, attempts: u32) {
    let (Ok(stage), Some(trace)) = (
        GUARD_STAGE.try_with(|stage| *stage),
        super::connection::diagnostic_connection_trace(),
    ) else {
        return;
    };
    let session = super::format_connection_trace(trace);
    oteryn_error_codes::emit(
        "oteryn-game-server",
        &oteryn_error_codes::Line::new(
            oteryn_error_codes::Level::Warn,
            "gameplay_transport",
            "charm_guard_recovered",
        )
        .trace(&session)
        .field("session", oteryn_error_codes::FieldValue::Token(&session))
        .field("stage", oteryn_error_codes::FieldValue::Token(stage))
        .field("error", oteryn_error_codes::FieldValue::Token(&format!("{error:?}")))
        .field("attempts", oteryn_error_codes::FieldValue::U64(u64::from(attempts))),
    );
}

=======
>>>>>>> incoming
/// The canonical Bestiary races and the charm facts over them; `None` when the source does not
/// decode, and the capability is then not offered.
struct Bestiary {
    races: Vec<BestiaryRace>,
    facts: BestiaryCharmFacts,
    bosses: Vec<crate::domain::bosstiary::BosstiaryBoss>,
}

/// W18: the finished Bestiary entry required to select a Tenacity display.
pub(super) fn bestiary_race_completion_threshold(key: &str) -> Option<u32> {
    bestiary()?.races.iter().find(|race| race.key() == key).map(BestiaryRace::final_kill_threshold)
}

fn bestiary() -> Option<&'static Bestiary> {
    static BESTIARY: LazyLock<Option<Bestiary>> = LazyLock::new(|| {
        // The creature reward table's evidence limits for the same source.
        let rows = crate::content::canonical_bestiary_rows(ProjectEvidenceLimits {
            max_documents: 6,
            max_document_bytes: 2_500_000,
            max_total_bytes: 8_000_000,
            max_json_depth: 10,
            max_decoded_fields: 65_000,
            max_string_bytes: 1_000_000,
            max_locator_bytes: 128,
            max_locator_segments: 5,
            max_reference_records: 4096,
            max_import_records: 1,
            max_reimport_states: 1,
        })
        .ok()?;
        let facts =
            BestiaryCharmFacts::new(rows.iter().map(|(race, charm_points)| BestiaryCharmEntry {
                race: race.clone(),
                charm_points: *charm_points,
            }))
            .ok()?;
        let bosses = crate::content::canonical_title_catalogue(ProjectEvidenceLimits {
            max_documents: 6,
            max_document_bytes: 2_500_000,
            max_total_bytes: 8_000_000,
            max_json_depth: 10,
            max_decoded_fields: 65_000,
            max_string_bytes: 1_000_000,
            max_locator_bytes: 128,
            max_locator_segments: 5,
            max_reference_records: 4096,
            max_import_records: 1,
            max_reimport_states: 1,
        })
        .ok()?
        .bosstiary;
        Some(Bestiary {
            bosses,
            races: rows.into_iter().map(|(race, _)| race).collect(),
            facts,
        })
    });
    BESTIARY.as_ref()
}

/// The canonical Bestiary races in wire index order (index = position + 1).
pub(super) fn canonical_races() -> Option<&'static [BestiaryRace]> {
    bestiary().map(|b| b.races.as_slice())
}

#[cfg(test)]
pub(super) fn offered(base: &[OfferedCapability], available: bool) -> Vec<OfferedCapability> {
    offered_for_sources(base, (available, false))
}

pub(super) fn offered_for_sources(
    base: &[OfferedCapability],
    (bestiary_available, item_index_available): (bool, bool),
) -> Vec<OfferedCapability> {
    let id = wire::CAPABILITY_BESTIARY_CHARM_PROGRESSION_V1;
    let drops = wire::catalogue::quick_loot::CAPABILITY;
    let loot = oteryn_protocol_oteryn::quick_loot::CAPABILITY_QUICK_LOOT_V1;
    let mut offers: Vec<_> = base.iter().copied().filter(|c| c.id != id && c.id != drops).collect();
    if bestiary_available {
        let at = offers.partition_point(|c| c.id < id);
        offers.insert(at, OfferedCapability { id, requires: &[] });
        if item_index_available && offers.iter().any(|offer| offer.id == loot) {
            let at = offers.partition_point(|offer| offer.id < drops);
            offers.insert(at, OfferedCapability {
                id: drops,
                requires: &[wire::CAPABILITY_BESTIARY_CHARM_PROGRESSION_V1,
                    oteryn_protocol_oteryn::quick_loot::CAPABILITY_QUICK_LOOT_V1],
            });
        }
    }
    offers
}

/// The remove's coin facts: the current coin definitions and the main backpack's.
pub(super) fn fee_change(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &crate::foundation::ChannelRuntimeV1,
    backpack: Option<&crate::durability::item_transfer::CharacterBackpack>,
    item_instance_ids: [[u8; 16]; 2],
) -> Option<FeeChangeFacts> {
    let (gold, platinum, crystal) =
        super::task_board::host::bank_coin_definitions(admission, runtime)?;
    let index = super::task_board::host::pinned_index(runtime, admission.active_generation)?;
    let fallback = crate::durability::item_mint::TypedDefinitionRef {
        family: "Item".into(),
        production_key: "oteryn:item.tibia.i2854".into(),
        revision_ref: index.revision("oteryn:item.tibia.i2854")?.into(),
    };
    let native = admission
        .active_generation
        .and_then(crate::content::ActiveGeneration::native_gameplay)?;
    let definition = backpack.map_or(&fallback, |b| &b.backpack.definition);
    let backpack = super::task_board::host::generation_item_facts(native, definition).ok()?;
    Some(FeeChangeFacts {
        item_instance_ids,
        gold,
        platinum,
        crystal,
        backpack,
    })
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn charm_progression_ready(&self) -> bool {
        bestiary().is_some()
    }

    pub(super) async fn charm_progression_wire(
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
        let Ok(action) = wire::decode_charm_progression_request(payload) else {
            return GuildReply::Rejected;
        };
        let Ok(id) = CommandId::new(id) else {
            return GuildReply::Rejected;
        };
        let budget = AdmissionRetryBudget::for_command(self.root);
        let current = match budget
            .retry_durability("charm_session", || {
                super::task_board::host::current_once(self, admitted.game_session_id, false)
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
        self.states.command_ingress.bind_use_receipt(
            CommandRef::new(admitted.game_session_id, id),
            payload,
            super::task_board::host::UseReceipt::Charm(fence),
        );
        let derive =
            |tag: &[u8]| super::task_board::host::derived(tag, admitted.game_session_id, id.get());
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
        let facts = bestiary
            .facts
            .clone()
            .with_premium_gate(self.session_premium_gate(admitted.game_session_id).await);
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
        let occurred_at_unix_ms = super::task_board::host::unix_ms_now();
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
                super::task_board::host::record_unresolved();
                self.install_charm_views(admitted, actor, fence.character_id, None)
                    .await;
                return GuildReply::Unavailable;
            }
            Err(_) => return GuildReply::Rejected,
        };
        let views = budget
            .retry_durability("charm_readback", || async {
                match port.views_checked().await {
                    Err(CharmStateError::Unavailable(error)) => Err(error),
                    result => Ok(result),
                }
            })
            .await;
        // Read after CHARM-3's commit/reconciliation, then install only on the same live session.
        // If the read failed, discard the old assignment rather than continuing a removed effect.
        let combat = match &views {
            Ok(Ok(views)) => Some(views.combat_state.clone()),
            _ => None,
        };
        self.install_charm_views(admitted, actor, fence.character_id, combat)
            .await;
        let views = match views {
            Ok(Ok(views)) => views,
            Err(error)
                if error.is_holder_unavailable()
                    && outcome
                        == CharmProgressionOutcome::Assign(CharmAssignDisposition::CharmLocked) =>
            {
                // The authority already refused this assignment. The validated
                // pre-command snapshot can accompany that refusal if the final
                // view is busy. It never replaces the live combat state.
                match content.project(before) {
                    Ok(views) => views,
                    Err(_) => return GuildReply::Unavailable,
                }
            }
            // A busy view after a write can be refreshed with Query. The writer
            // has already resolved and is never rerun by this read retry.
            Err(error) if error.is_holder_unavailable() => return busy_reply(),
            _ => return GuildReply::Unavailable,
        };
        match wire::encode_charm_progression_reply(&CharmProgressionReply {
            outcome,
            fee_gold,
            bestiary: views.bestiary,
            charms: views.charms,
        }) {
            Ok(bytes) => GuildReply::Payload(bytes),
            Err(_) => GuildReply::Unavailable,
        }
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
            super::task_board::host::pinned_index(&runtime, self.active_generation).is_some()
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
        let mut states = self.states.spell_states.lock().await;
        states.charm_states.retain(|(present, held, _)| {
            runtime.player_control_facts(*present, *held).is_ok()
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
    pub(super) async fn recover_charm_progression(
        &self,
        lost: &AdmittedSession,
        reference: CommandRef,
        payload: &[u8],
    ) -> Option<()> {
        wire::decode_charm_progression_request(payload).ok()?;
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
            .with_premium_gate(self.session_premium_gate(lost.game_session_id).await);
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
        let ingress = &self.states.command_ingress;
        let Some((receipt, snapshot)) = recovered else {
            // The unknown outcome stopped the assignments, and nothing changed them: put the
            // stored ones back. A failed read leaves them stopped, as at admission.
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
            return ingress.complete_reconciled(reference, true, &[]);
        };
        let views = content.project(snapshot).ok()?;
        let state = views.combat_state.clone();
        self.install_charm_views(*lost, actor, fence.character_id, Some(state))
            .await;
        let (outcome, fee_gold) = receipt_outcome(receipt);
        let reply = wire::encode_charm_progression_reply(&CharmProgressionReply {
            outcome,
            fee_gold,
            bestiary: views.bestiary,
            charms: views.charms,
        })
        .ok()?;
        ingress.complete_reconciled(reference, false, &reply)
    }
}

/// The receipt identity of one charm command of a session.
fn command_occurrence(
    session: crate::foundation::GameSessionId,
    command: CommandId,
) -> Option<CharmCommandOccurrence> {
    CharmCommandOccurrence::from_bytes(super::task_board::host::derived(
        b"charm-progression:occurrence",
        session,
        command.get(),
    ))
    .ok()
}

fn busy_reply() -> GuildReply {
    GuildReply::Payload(oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL.to_vec())
}

macro_rules! authority_methods {
    () => {
        fn charm_progression_available(&self) -> bool {
            false
        }
        fn charm_progression_offers_available(&self) -> (bool, bool) {
            (self.charm_progression_available(), false)
        }
        fn charm_progression_command(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _id: u64,
            _kind: u32,
            _payload: &[u8],
        ) -> impl std::future::Future<Output = $crate::gameplay_transport::guild_intent::GuildReply>
        {
            async { $crate::gameplay_transport::guild_intent::GuildReply::Rejected }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        fn charm_progression_available(&self) -> bool {
            self.charm_progression_ready()
        }
        fn charm_progression_offers_available(&self) -> (bool, bool) {
            let item_index_available = self.active_generation
                .and_then(crate::content::ActiveGeneration::native_gameplay)
                .and_then(|native| native.item_index())
                .is_some_and(|index| !index.is_empty());
            (self.charm_progression_available(), item_index_available)
        }
        async fn charm_progression_command(
            &self,
            admitted: connection::AdmittedSession,
            id: u64,
            kind: u32,
            payload: &[u8],
        ) -> guild_intent::GuildReply {
            self.charm_progression_wire(admitted, id, kind, payload)
                .await
        }
    };
}
pub(super) use composed_methods;

use oteryn_gameplay_dispatch_core::gameplay_transport::charm_progression::GUARD_STAGE;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "charm_progression_tests.rs"]
mod tests;

pub(super) fn canonical_bosses() -> Option<&'static [crate::domain::bosstiary::BosstiaryBoss]> {
    bestiary().map(|b| b.bosses.as_slice())
}
