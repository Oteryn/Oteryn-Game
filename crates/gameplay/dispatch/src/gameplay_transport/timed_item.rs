//! ITEM-TIMED-1: real command, admitted content and server-owned duration cadence.
use super::furniture_catalog::WRAP_TRANSFORMS;
use super::item_ref_admission::{generation_item_facts, pinned_index};
pub(super) use super::timed_item_content::facts;
use super::{ComposedFreshAdmission, connection::UseCommand, item_view::ItemKey};
use crate::content::{
    ReferenceItemField as F, item_ref::ItemDefinitionIndex, native_gameplay::NativeGameplayState,
};
use crate::domain::hireling::catalogue::DECORATION_KIT_ITEM_ID;
use crate::durability::character_equipment::EquipmentSnapshot;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::item_fee_burn::FeeChangeFacts;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_timed_runtime::{TimedOperation, TimedRequest};
use crate::durability::item_timed_state::{
    TimedDefinitionFacts, TimedExpiryTarget, TimedWriteError,
};
use crate::durability::item_transfer::{CharacterBackpack, ItemTransferError};
use crate::foundation::{ExactActorRef, GameSessionId};
use oteryn_protocol_oteryn::timed_item::*;
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    num::NonZeroU32,
};

#[cfg(test)]
tokio::task_local! {
    pub(super) static TIMED_ITEM_LOST_ACK: ();
}

#[derive(Default)]
pub(super) struct TimedRuntime {
    imbuements: super::imbuement_clock::ImbuementClocks,
    imbuement_revision: std::sync::atomic::AtomicU64,
    pub(super) magic_converters: tokio::sync::Mutex<HashMap<GameSessionId, MagicConverterClock>>,
    pub(super) sessions: tokio::sync::Mutex<HashMap<GameSessionId, SessionClock>>,
    pub(super) next_tick_ms: std::sync::atomic::AtomicU64,
    refusal_rows: std::sync::Mutex<Option<TimedRowEligibility>>,
}

// Cache on the Channel owner and replace the set if its active generation changes.
struct TimedRowEligibility {
    digest: [u8; 32],
    without_timed_rows: HashSet<NonZeroU32>,
}

impl TimedRuntime {
    fn can_have_timed_row(
        &self,
        native: &NativeGameplayState,
        definition: &TypedDefinitionRef,
    ) -> bool {
        let Some(index) = native.item_index() else {
            return true;
        };
        let Some(reference) = index.definition_ref(
            &definition.family,
            &definition.production_key,
            &definition.revision_ref,
        ) else {
            return true;
        };
        let Ok(mut eligibility) = self.refusal_rows.lock() else {
            return true;
        };
        if eligibility
            .as_ref()
            .is_none_or(|cached| cached.digest != native.source_digest())
        {
            *eligibility = Some(TimedRowEligibility::from_native(native, index));
        }
        eligibility
            .as_ref()
            .is_none_or(|cached| !cached.without_timed_rows.contains(&reference))
    }
}

impl TimedRowEligibility {
    fn from_native(native: &NativeGameplayState, index: &ItemDefinitionIndex) -> Self {
        let mut without_timed_rows = HashSet::new();
        let mut transform_targets = HashSet::new();
        for profile in native.item_profiles() {
            let source = &profile.production_definition;
            let semantics = &profile.semantics;
            if semantics.temporal == F::NotApplicable
                && semantics.charges == F::NotApplicable
                && let Some(reference) = index.definition_ref(
                    &source.family,
                    &source.production_key,
                    &source.revision_ref,
                )
            {
                without_timed_rows.insert(reference);
            }
            // A same-instance transform can retain a timed row under an untimed definition.
            if let F::Known(temporal) = &semantics.temporal
                && let F::Known(target) = &temporal.decay_target
            {
                transform_targets.extend(index.definition_ref(
                    "Item",
                    &target.key,
                    &target.revision,
                ));
            }
            if let F::Known(transforms) = &semantics.use_transform {
                transform_targets.extend(transforms.targets.iter().filter_map(|entry| {
                    let F::Known(target) = &entry.target else {
                        return None;
                    };
                    index.definition_ref("Item", &target.key, &target.revision)
                }));
            }
        }
        // House wraps also change the definition in place. Their outputs come from the
        // furniture catalogue and the shared decoration kit used by the native wrap route.
        let wrap_targets: HashSet<_> = std::iter::once(DECORATION_KIT_ITEM_ID)
            .chain(WRAP_TRANSFORMS.iter().map(|&(_, _, target)| target))
            .collect();
        for target in wrap_targets {
            let key = format!("oteryn:item.tibia.i{target}");
            if let Some(revision) = index.revision(&key) {
                transform_targets.extend(index.definition_ref("Item", &key, revision));
            }
        }
        without_timed_rows.retain(|reference| !transform_targets.contains(reference));
        Self {
            digest: native.source_digest(),
            without_timed_rows,
        }
    }
}

impl TimedRuntime {
    /// The caller holds the same lane and runtime guard as the custody commit
    /// and has already acquired the equipment clocks without waiting on SQL.
    pub(super) fn transfer_house_clocks(
        &self,
        equipment: &mut HashMap<GameSessionId, SessionClock>,
        source: GameSessionId,
        destination: GameSessionId,
    ) {
        if let Some(clock) = equipment.remove(&source) {
            equipment.insert(destination, clock);
        }
        let mut imbuements = self.imbuement_clocks();
        if let Some(clock) = imbuements.remove(&source) {
            imbuements.insert(destination, clock);
        }
    }

    pub(super) fn imbuement_clocks(
        &self,
    ) -> std::sync::MutexGuard<'_, HashMap<GameSessionId, super::imbuement_clock::ImbuementClock>>
    {
        self.imbuements
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(super) fn imbuement_clock_handle(&self) -> super::imbuement_clock::ImbuementClocks {
        self.imbuements.clone()
    }

    #[cfg(test)]
    pub(super) fn imbuement_clocks_available(&self) -> bool {
        self.imbuements.try_lock().is_ok()
    }

    pub(super) fn next_imbuement_revision(&self) -> u64 {
        self.imbuement_revision
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    }
}

/// A session whose player switched a magic gold converter on (Canary keeps a per-player loop).
pub(super) struct MagicConverterClock {
    /// The switching transaction; a later switch-on never reuses an earlier tick command.
    pub(super) nonce: [u8; 16],
    pub(super) serial: u64,
    pub(super) refused: Option<([u8; 16], [u8; 16])>,
}
#[derive(Default)]
pub(super) struct SessionClock {
    recent: [Option<u64>; 5],
    pub(super) items: HashMap<[u8; 16], ItemClock>,
    pub(super) refresh_equipment: bool,
    pub(super) equipment_move_refresh_pending: bool,
    pub(super) serial: u64,
}
pub(super) struct ItemClock {
    pub(super) at_ms: u64,
    pub(super) pending: Option<(TimedRequest, u64)>,
}

impl SessionClock {
    pub(super) fn settle_pending_use(
        &mut self,
        transaction: [u8; 16],
        binding: [u8; 32],
        committed: bool,
    ) {
        for lane in self.items.values_mut() {
            if let Some((request, at)) = &lane.pending
                && request.transaction_id == transaction
                && request.binding == binding
            {
                if committed {
                    lane.at_ms = *at;
                }
                lane.pending = None;
            }
        }
    }
}

fn refusal(disposition: TimedDisposition) -> Option<Vec<u8>> {
    encode_timed_item_result(TimedItemResult::refused(disposition)).ok()
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn timed_item_command(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        payload: &[u8],
        target: Option<ItemKey>,
    ) -> Option<Vec<u8>> {
        self.timed_command(actor, command, payload, target, false)
            .await
    }

    pub(super) async fn timed_command(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        payload: &[u8],
        target: Option<ItemKey>,
        server_use: bool,
    ) -> Option<Vec<u8>> {
        let binding: [u8; 32] = if server_use {
            let Some(ItemKey::Instance(item)) = target else {
                return refusal(TimedDisposition::Rejected);
            };
            Sha256::new()
                .chain_update(b"oteryn:timed-standard-use:v1")
                .chain_update(item)
                .finalize()
                .into()
        } else {
            Sha256::digest(payload).into()
        };
        let id = |tag: &[u8]| {
            super::npc_trade_command::derived(tag, command.game_session_id, command.command_id)
        };
        let transaction_id = id(b"oteryn:timed-command:v1");
        let Ok(intent) = decode_timed_item_intent(payload) else {
            return refusal(TimedDisposition::Rejected);
        };
        if intent.action != TimedAction::Inspect {
            self.mark_use_receipt(
                command,
                Some(super::session_ingress::UseReceipt::TimedItem {
                    transaction: transaction_id,
                    binding,
                    reply: if server_use {
                        super::session_ingress::TimedReply::NativeUse
                    } else {
                        super::session_ingress::TimedReply::Standalone
                    },
                }),
            );
        }
        if intent.action != TimedAction::Inspect {
            let replay = match self
                .root
                .read_timed_command(
                    self.character,
                    command.game_session_id,
                    transaction_id,
                    binding,
                )
                .await
            {
                Ok(replay) => replay,
                Err(TimedWriteError::Unavailable(_)) => return None,
                Err(_) => return refusal(TimedDisposition::Rejected),
            };
            if let Some(result) = replay {
                let mut clocks = self.states.timed_items.sessions.lock().await;
                if let Some(clock) = clocks.get_mut(&command.game_session_id) {
                    clock.settle_pending_use(
                        transaction_id,
                        binding,
                        result.disposition == TimedDisposition::Ok,
                    );
                }
                return encode_timed_item_result_with_refusal_revision(result).ok();
            }
        }
        let Some(ItemKey::Instance(item)) = target else {
            return refusal(TimedDisposition::Stale);
        };
        let _lane = self.optional_spell_lane_permit().await?;
        if !self
            .states
            .player_trades
            .physical(command.game_session_id, Some(item))
        {
            return refusal(TimedDisposition::Rejected);
        }
        let fence = match self.current_quest_fence(command.game_session_id).await {
            Ok(Some(fence)) => fence,
            Ok(None) => return None,
            Err(()) => return refusal(TimedDisposition::Rejected),
        };
        if command.item_fence != Some(fence.item_fence()) {
            return refusal(TimedDisposition::Rejected);
        }
        let native = {
            let runtime = self.runtime.lock().await;
            if runtime.owner_fence().is_err()
                || runtime
                    .player_control_facts(actor, command.game_session_id)
                    .is_err()
                || self.states.spell_states.lock().await.is_dead(actor)
                || pinned_index(&runtime, self.active_generation).is_none()
            {
                return refusal(TimedDisposition::Rejected);
            }
            if let Some(npc) = intent.npc {
                let visible = runtime.visible_entities();
                let Some(speaker) = visible.players.iter().find(|p| p.actor == actor) else {
                    return refusal(TimedDisposition::Rejected);
                };
                let Some(placed) = visible.npcs.iter().find(|p| {
                    p.actor.placement_identity() == npc.identity && p.generation == npc.generation
                }) else {
                    return refusal(TimedDisposition::Stale);
                };
                if runtime.npc_key(placed.actor) != Some("oteryn:npc.aldo")
                    || speaker.position.floor != placed.position.floor
                    || speaker.position.x.abs_diff(placed.position.x) > 3
                    || speaker.position.y.abs_diff(placed.position.y) > 3
                {
                    return refusal(TimedDisposition::Rejected);
                }
            }
            self.active_generation?.native_gameplay()?
        };
        {
            let now = u64::try_from(self.clock_origin.elapsed().as_millis()).unwrap_or(u64::MAX);
            let mut clocks = self.states.timed_items.sessions.lock().await;
            let clock = clocks.entry(command.game_session_id).or_default();
            let Some(slot) = clock
                .recent
                .iter_mut()
                .find(|at| at.is_none_or(|at| now.saturating_sub(at) >= 1_000))
            else {
                return refusal(TimedDisposition::Rejected);
            };
            *slot = Some(now);
        }
        AdmittedTimedCommand {
            native,
            runtime: &self.states.timed_items,
            clock_origin: self.clock_origin,
            command,
            intent,
            item,
            binding,
            server_use,
            transaction_id,
        }
        .execute(&FencedTimedStore { owner: self, fence })
        .await
    }
}

struct FencedTimedStore<'a, 'b, 'f, 's> {
    owner: &'a ComposedFreshAdmission<'b, 'f, 's>,
    fence: CurrentCharacterGameplayFence,
}

trait TimedCommandStore {
    async fn backpack(&self) -> Result<Option<CharacterBackpack>, ItemTransferError>;
    async fn equipment(&self) -> Option<EquipmentSnapshot>;
    async fn revision(&self, item: [u8; 16]) -> Result<Option<u64>, TimedWriteError>;
    async fn commit(&self, request: TimedRequest) -> Result<TimedItemResult, TimedWriteError>;
}

impl TimedCommandStore for FencedTimedStore<'_, '_, '_, '_> {
    async fn backpack(&self) -> Result<Option<CharacterBackpack>, ItemTransferError> {
        self.owner
            .root
            .read_character_backpack(self.owner.character, self.fence.character_id)
            .await
    }

    async fn equipment(&self) -> Option<EquipmentSnapshot> {
        super::equipment_move::read_current_equipment(self.owner, self.fence.game_session_id).await
    }

    async fn revision(&self, item: [u8; 16]) -> Result<Option<u64>, TimedWriteError> {
        self.owner
            .root
            .read_timed_row(self.owner.character, self.owner.holder, self.fence, item)
            .await
            .map(|row| row.map(|row| row.revision))
    }

    async fn commit(&self, request: TimedRequest) -> Result<TimedItemResult, TimedWriteError> {
        self.owner
            .root
            .commit_timed_action(self.owner.character, self.owner.holder, self.fence, request)
            .await
    }
}

struct AdmittedTimedCommand<'a> {
    native: &'a NativeGameplayState,
    runtime: &'a TimedRuntime,
    clock_origin: std::time::Instant,
    command: UseCommand,
    intent: TimedItemIntent,
    item: [u8; 16],
    binding: [u8; 32],
    server_use: bool,
    transaction_id: [u8; 16],
}

impl AdmittedTimedCommand<'_> {
    async fn execute(self, store: &impl TimedCommandStore) -> Option<Vec<u8>> {
        let Self {
            native,
            runtime,
            clock_origin,
            command,
            intent,
            item,
            binding,
            server_use,
            transaction_id,
        } = self;
        let id = |tag: &[u8]| {
            super::npc_trade_command::derived(tag, command.game_session_id, command.command_id)
        };
        // Read only this Character's bounded carried tree. Item UUIDs and definitions never
        // come from the payload; the transaction revalidates ownership under its root lock.
        let Ok(inventory) = store.backpack().await else {
            return refusal(TimedDisposition::Rejected);
        };
        let equipment = store.equipment().await;
        let definition = inventory
            .as_ref()
            .and_then(|bag| {
                bag.entries
                    .iter()
                    .find(|entry| entry.item.item_instance_id == item)
                    .map(|entry| entry.item.definition.clone())
            })
            .or_else(|| {
                equipment.as_ref().and_then(|eq| {
                    eq.items
                        .iter()
                        .find(|entry| entry.item_instance_id == item)
                        .map(|entry| entry.definition.clone())
                })
            });
        let Some(definition) = definition else {
            return refusal(TimedDisposition::Rejected);
        };
        if intent.action == TimedAction::Use
            && (definition.production_key == crate::durability::item_craft::CRUSHER_KEY
                || definition
                    .production_key
                    .strip_prefix("oteryn:item.tibia.i")
                    .and_then(|id| id.parse().ok())
                    .is_some_and(oteryn_gameplay_items::remaining_consumables::is_dispenser))
        {
            return refusal(TimedDisposition::Rejected);
        }
        let (definition, target, operation) = if intent.action == TimedAction::Repair {
            if definition.production_key != "oteryn:item.tibia.i6530" {
                return refusal(TimedDisposition::Rejected);
            }
            let index = native.item_index()?;
            let def = |key: &str| {
                Some(TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: key.into(),
                    revision_ref: index.revision(key)?.into(),
                })
            };
            let repaired = def("oteryn:item.tibia.i6529")?;
            let (full, _) = facts(native, &repaired)?;
            let bag = inventory.as_ref()?;
            let coins = FeeChangeFacts {
                item_instance_ids: [id(b"oteryn:repair-change-0"), id(b"oteryn:repair-change-1")],
                gold: def("oteryn:item.tibia.i3031")?,
                platinum: def("oteryn:item.tibia.i3035")?,
                crystal: def("oteryn:item.tibia.i3043")?,
                backpack: generation_item_facts(native, &bag.backpack.definition).ok()?,
            };
            (
                TimedDefinitionFacts {
                    definition,
                    ..full.clone()
                },
                Some(TimedExpiryTarget {
                    definition: repaired,
                    full: Some(full.full),
                    lit_continuous: false,
                }),
                TimedOperation::Repair(Box::new(coins)),
            )
        } else {
            let Some((full, target)) = facts(native, &definition) else {
                if intent.action == TimedAction::Inspect
                    && super::timed_item_wire::refusal_revision_selected()
                    && runtime.can_have_timed_row(native, &definition)
                {
                    let revision = store.revision(item).await;
                    return inspect_refusal(revision);
                }
                return refusal(TimedDisposition::Rejected);
            };
            (
                full,
                target,
                if intent.action == TimedAction::Use {
                    TimedOperation::Use { elapsed_ms: 0 }
                } else {
                    TimedOperation::Inspect
                },
            )
        };
        // The same session clock lock serializes equipment stops, charge use and the owner tick.
        let mut clocks = runtime.sessions.lock().await;
        let now = u64::try_from(clock_origin.elapsed().as_millis()).unwrap_or(u64::MAX);
        let operation = if matches!(operation, TimedOperation::Use { .. }) {
            let elapsed = match clocks
                .get(&command.game_session_id)
                .and_then(|clock| clock.items.get(&item))
            {
                Some(clock) if clock.pending.is_some() => return None,
                Some(clock) => now.saturating_sub(clock.at_ms),
                None => 0,
            };
            TimedOperation::Use {
                elapsed_ms: elapsed,
            }
        } else {
            operation
        };
        let request = TimedRequest {
            transaction_id,
            content_digest: native.source_digest(),
            event_id: id(b"oteryn:timed-event:v1"),
            binding,
            item,
            expected_revision: if server_use {
                let Ok(revision) = store.revision(item).await else {
                    return refusal(TimedDisposition::Rejected);
                };
                revision.unwrap_or_default()
            } else {
                intent.expected_revision
            },
            definition,
            target,
            operation,
            occurred_at_unix_ms: super::npc_trade_command::unix_ms_now(),
        };
        let is_use = matches!(request.operation, TimedOperation::Use { .. });
        if is_use
            && let Some(lane) = clocks
                .get_mut(&command.game_session_id)
                .and_then(|clock| clock.items.get_mut(&item))
        {
            // Retain the elapsed debit before issuing: an ambiguous commit must replay
            // this exact request before any later owner tick can consume its interval.
            lane.pending = Some((request.clone(), now));
        }
        match store.commit(request).await {
            Ok(result) => {
                #[cfg(test)]
                if intent.action != TimedAction::Inspect
                    && TIMED_ITEM_LOST_ACK.try_with(|()| ()).is_ok()
                {
                    return None;
                }
                if is_use
                    && let Some(clock) = clocks
                        .get_mut(&command.game_session_id)
                        .and_then(|clock| clock.items.get_mut(&item))
                {
                    if result.disposition == TimedDisposition::Ok {
                        clock.at_ms = now;
                    }
                    clock.pending = None;
                }
                encode_timed_item_result_with_refusal_revision(result).ok()
            }
            Err(TimedWriteError::Unavailable(_)) => None,
            Err(error) => {
                if is_use
                    && let Some(clock) = clocks
                        .get_mut(&command.game_session_id)
                        .and_then(|clock| clock.items.get_mut(&item))
                {
                    clock.pending = None;
                }
                refusal(
                    if matches!(error, TimedWriteError::RevisionMismatch { .. }) {
                        TimedDisposition::Stale
                    } else {
                        TimedDisposition::Rejected
                    },
                )
            }
        }
    }
}

fn inspect_refusal<E>(revision: Result<Option<u64>, E>) -> Option<Vec<u8>> {
    let revision = revision.ok().flatten().unwrap_or_default();
    encode_timed_item_result_with_refusal_revision(TimedItemResult {
        revision,
        ..TimedItemResult::refused(TimedDisposition::Rejected)
    })
    .ok()
}

#[cfg(test)]
#[test]
fn inspect_refusal_returns_stored_revision_and_rejects_read_errors() -> Result<(), String> {
    for (read, revision) in [(Ok(Some(23)), 23), (Ok(None), 0), (Err("read failed"), 0)] {
        let bytes = inspect_refusal(read).ok_or("missing refusal")?;
        let reply = decode_timed_item_result_with_refusal_revision(&bytes)
            .map_err(|err| format!("{err:?}"))?;
        assert_eq!(reply.disposition, TimedDisposition::Rejected);
        assert_eq!(reply.revision, revision);
    }
    Ok(())
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "timed_item_command_tests.rs"]
mod command_tests;

#[cfg(test)]
mod pending_use_settlement_tests {
    use super::*;
    use crate::domain::timed_item::TimedValues;
    use crate::durability::item_mint::TypedDefinitionRef;
    use crate::durability::item_timed_state::TimedDefinitionFacts;

    fn request(
        transaction_id: [u8; 16],
        binding: [u8; 32],
        item: [u8; 16],
    ) -> Result<TimedRequest, crate::domain::timed_item::TimedItemError> {
        Ok(TimedRequest {
            transaction_id,
            content_digest: [3; 32],
            event_id: [4; 16],
            binding,
            item,
            expected_revision: 0,
            definition: TimedDefinitionFacts {
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i6529".into(),
                    revision_ref: "definition-r1".into(),
                },
                full: TimedValues::new(Some(1), Some(1))?,
                lit_continuous: false,
            },
            target: None,
            operation: TimedOperation::Use { elapsed_ms: 1 },
            occurred_at_unix_ms: 0,
        })
    }

    async fn checkpoint_retry_wins_before_recovery(still_equipped: bool) -> Result<(), String> {
        let transaction = [1; 16];
        let binding = [2; 32];
        let item = [5; 16];
        let mut clock = SessionClock::default();
        clock.items.insert(
            item,
            ItemClock {
                at_ms: 17,
                pending: Some((
                    request(transaction, binding, item).map_err(|error| format!("{error:?}"))?,
                    41,
                )),
            },
        );
        let clocks = std::sync::Arc::new(tokio::sync::Mutex::new(clock));
        let durable_commit = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let retry_entered = std::sync::Arc::new(tokio::sync::Notify::new());
        let finish_retry = std::sync::Arc::new(tokio::sync::Notify::new());

        let checkpoint = {
            let clocks = clocks.clone();
            let durable_commit = durable_commit.clone();
            let retry_entered = retry_entered.clone();
            let finish_retry = finish_retry.clone();
            async move {
                let mut clock = clocks.lock().await;
                // These are the two checkpoint outcomes: the equipped branch settles
                // its lane itself, while the custody branch leaves it for recovery.
                assert!(clock.items[&item].pending.is_some());
                retry_entered.notify_one();
                finish_retry.notified().await;
                durable_commit.store(true, std::sync::atomic::Ordering::Release);
                if still_equipped {
                    let lane = clock.items.get_mut(&item).ok_or("missing clock lane")?;
                    lane.at_ms = 41;
                    lane.pending = None;
                }
                Ok::<(), &'static str>(())
            }
        };
        let recovery = {
            let clocks = clocks.clone();
            let durable_commit = durable_commit.clone();
            async move {
                let mut clock = clocks.lock().await;
                let committed = durable_commit.load(std::sync::atomic::Ordering::Acquire);
                // This is the receipt settlement recovery performs while retaining
                // the same lock that serialized the checkpoint retry.
                clock.settle_pending_use(transaction, binding, committed);
                committed
            }
        };
        let ordered = async {
            let checkpoint = tokio::spawn(checkpoint);
            retry_entered.notified().await;
            let recovery = tokio::spawn(recovery);
            tokio::task::yield_now().await;
            finish_retry.notify_one();
            checkpoint.await.map_err(|_| "checkpoint join")??;
            let committed = recovery.await.map_err(|_| "recovery join")?;
            Ok::<bool, &'static str>(committed)
        };
        let committed = tokio::time::timeout(std::time::Duration::from_secs(1), ordered)
            .await
            .map_err(|_| "checkpoint ordering timed out".to_owned())?
            .map_err(str::to_owned)?;
        assert!(committed);
        let clock = clocks.lock().await;
        assert!(clock.items[&item].pending.is_none());
        assert_eq!(clock.items[&item].at_ms, 41);
        Ok(())
    }

    #[tokio::test]
    async fn recovery_reads_receipt_after_equipped_checkpoint_retry() -> Result<(), String> {
        checkpoint_retry_wins_before_recovery(true).await
    }

    #[tokio::test]
    async fn recovery_reads_receipt_after_custody_checkpoint_retry() -> Result<(), String> {
        checkpoint_retry_wins_before_recovery(false).await
    }

    #[test]
    fn successful_timed_receipt_recovery_advances_the_clock_once()
    -> Result<(), crate::domain::timed_item::TimedItemError> {
        let transaction = [1; 16];
        let binding = [2; 32];
        let item = [5; 16];
        let mut clock = SessionClock::default();
        clock.items.insert(
            item,
            ItemClock {
                at_ms: 17,
                pending: Some((request(transaction, binding, item)?, 41)),
            },
        );

        clock.settle_pending_use(transaction, binding, true);
        clock.settle_pending_use(transaction, binding, true);

        let lane = &clock.items[&item];
        assert_eq!(lane.at_ms, 41);
        assert!(lane.pending.is_none());
        Ok(())
    }
}
