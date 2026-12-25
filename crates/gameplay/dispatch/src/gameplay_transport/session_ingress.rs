//! One command stream per GameSession, retained by the Channel across transport loss.
//!
//! Family writers still own their atomic durable effects. An uncertain pending command
//! is never re-executed here: without terminal truth that session cannot resume.
use super::capabilities::SelectedCapabilities;
use super::connection::AdmittedSession;
use super::item_look::LookWindow;
use crate::durability::command_replay::{CommittedCommandKey, CommittedCommandProof};
use crate::foundation::{
    CommandId, CommandIngress, CommandSemanticIdentity, DuplicateDisposition, ExactActorRef,
    FoundationProtocolError, GameSessionId, IngressDecision, NormalizedSemanticIntentIdentity,
    RetainedBindingIdentity, TerminalSemanticOutcome,
};
use base64::Engine;
use oteryn_protocol_oteryn::command_replay::{MAX_RETAINED_RESULT_BYTES, encode_duplicate_replay};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeSet, HashMap},
    sync::{Arc, Mutex},
};

#[path = "session_ingress/buffered_step.rs"]
mod buffered_step;
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "session_ingress/buffered_step_tests.rs"]
mod buffered_step_tests;
#[path = "session_ingress/native.rs"]
mod native;
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "session_ingress/native_tests.rs"]
mod native_tests;
#[path = "session_ingress/replay_visibility.rs"]
mod replay_visibility;
pub(super) use replay_visibility::RetainedCommand;
#[path = "session_ingress/pending_use.rs"]
mod pending_use;
#[path = "session_ingress/receipt_recovery.rs"]
mod receipt_recovery;
pub(super) use pending_use::{
    ItemMutationReceipt, MapPickupReply, RotationReply, TerrainQuestController, TimedReply,
    UseReceipt,
};

#[derive(Default)]
struct SessionIngress {
    ingress: CommandIngress,
    market_statistics: Option<LookWindow>,
    retained: Option<Vec<u8>>,
    retained_command: Option<RetainedReply>,
    result_sequence_floor: u64,
    active: bool,
    activity_recovery: bool,
    pending_delivery: Option<PendingDelivery>,
    team_finder_notice: Option<super::team_finder_leader::TeamFinderNotice>,
    pending_owner_receipt: Option<PendingOwnerReceipt>,
    pending_use: Option<pending_use::PendingUseReceipt>,
    // The terminal USE can precede restoration of the controller needed by its quest.
    recovered_terrain_quests: BTreeSet<CommandId>,
    terrain_quest_controller: Option<pending_use::TerrainQuestController>,
    reconciled_sequence: Option<u64>,
    reconciled_receipt: Option<Arc<CommittedCommandProof>>,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct PendingOwnerReceipt {
    pub(super) command: CommandId,
    pub(super) command_type: u32,
    pub(super) payload: Vec<u8>,
    pub(super) fence: crate::durability::item_transfer::CurrentCharacterItemFence,
}

/// Once a writer may have committed, only that owner's receipt can settle an
/// interrupted delivery. A failed guard on a later turn is no such proof.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub(super) enum WriteState {
    #[default]
    NotIssued,
    IssuedUnknown,
    Committed,
}

#[derive(Clone, Copy)]
struct PendingDelivery {
    generation: u64,
    sequence: u64,
    command: u64,
    selected: SelectedCapabilities,
    proven_native: Option<ProvenNativeReply>,
    reply_receipt: Option<crate::durability::command_receipt::ReplyReceipt>,
    committed_receipt: Option<CommittedCommandKey>,
    buffered_step: bool,
    bed_use: bool,
    buffered_guard: Option<BufferedGuard>,
    chat: bool,
    binding: RetainedCommand,
    write: WriteState,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct BufferedGuard {
    command_type: u32,
    stash_page: Option<u32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ProvenNativeReply {
    ItemUse(oteryn_protocol_oteryn::world_object::UseDisposition),
    HirelingSummon(bool),
    NpcDialogue(oteryn_protocol_oteryn::npc_service::NpcIntentDisposition),
    LocalGreeting(bool),
    PlayerTrade(oteryn_protocol_oteryn::player_trade::ResultCode),
}

impl ProvenNativeReply {
    fn payload(self, selected: SelectedCapabilities) -> Option<(bool, Vec<u8>)> {
        match self {
            Self::ItemUse(disposition) => {
                use oteryn_protocol_oteryn::world_object::{
                    CAPABILITY_ITEM_USE_V1, CAPABILITY_RUNE_USE_V1, CAPABILITY_WORLD_INTERACTION_V1,
                };
                let (disposition, _) = super::connection::negotiated_use_disposition(
                    super::connection::UseCapabilities {
                        item_use: selected.contains(CAPABILITY_ITEM_USE_V1),
                        world_interaction: selected.contains(CAPABILITY_WORLD_INTERACTION_V1),
                        rune_use: selected.contains(CAPABILITY_RUNE_USE_V1),
                    },
                    disposition,
                    None,
                );
                let mut payload =
                    oteryn_protocol_oteryn::world_object::encode_use_result(disposition).ok()?;
                oteryn_protocol_oteryn::refusal_detail::append_refusal_detail(
                    &mut payload,
                    &selected.to_vec(),
                    oteryn_protocol_oteryn::refusal_detail::RefusalDetail::of_use(disposition),
                );
                Some((
                    disposition == oteryn_protocol_oteryn::world_object::UseDisposition::Rejected,
                    payload,
                ))
            }
            Self::NpcDialogue(disposition) => Some((
                disposition == oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::Rejected,
                oteryn_protocol_oteryn::npc_service::encode_npc_intent_result(disposition),
            )),
            Self::LocalGreeting(committed) => {
                use oteryn_protocol_oteryn::chat::{
                    ChatDisposition, ChatIntentResult, encode_chat_intent_result,
                };
                let disposition = if committed {
                    ChatDisposition::Ok
                } else {
                    ChatDisposition::ChatUnavailable
                };
                Some((
                    false,
                    encode_chat_intent_result(&ChatIntentResult {
                        disposition,
                        wait_seconds: 0,
                    })
                    .ok()?,
                ))
            }
            Self::HirelingSummon(active) => Some((false, vec![u8::from(active)])),
            Self::PlayerTrade(code) => Some((
                code == oteryn_protocol_oteryn::player_trade::ResultCode::Rejected,
                code.payload(),
            )),
        }
    }
}

/// Owned alongside the Channel's admitted sessions, forgotten only at retirement.
#[derive(Default)]
pub struct SessionCommands(Mutex<HashMap<GameSessionId, Arc<Mutex<SessionIngress>>>>);

/// Excludes an old socket's late stream-open while its unused activity
/// destination is being adopted. The durable first-input marker remains the
/// authority fence; this token never resets counters or retained results.
pub(super) struct ActivityStreamReservation(Arc<Mutex<SessionIngress>>);
impl Drop for ActivityStreamReservation {
    fn drop(&mut self) {
        if let Ok(mut state) = self.0.lock() {
            state.activity_recovery = false;
        }
    }
}

impl SessionCommands {
    pub(super) fn reserve_activity_recovery(
        &self,
        admitted: &AdmittedSession,
    ) -> Option<ActivityStreamReservation> {
        if admitted.continuity.next_command_id != 1 {
            return None;
        }
        let commands = self.0.lock().ok()?;
        // Absent owner state is not evidence of an unused command stream.
        let entry = Arc::clone(commands.get(&admitted.game_session_id)?);
        let mut state = entry.lock().ok()?;
        if state.active
            || state.activity_recovery
            || state.ingress.outstanding() != 0
            || state.ingress.next_command_id().map(CommandId::get) != Some(1)
            || state.ingress.retained_count() != 0
            || state.retained.is_some()
            || state.pending_delivery.is_some()
            || state.reconciled_sequence.is_some()
            || state.result_sequence_floor != 0
        {
            return None;
        }
        state.activity_recovery = true;
        drop(state);
        Some(ActivityStreamReservation(entry))
    }

    pub(super) fn admit(&self, session: GameSessionId) {
        if let Ok(mut commands) = self.0.lock() {
            commands.entry(session).or_default();
        }
    }
    pub(super) fn forget(&self, session: GameSessionId) {
        if let Ok(mut commands) = self.0.lock() {
            commands.remove(&session);
        }
    }

    /// Reserve `command` on the live stream, as the serve loop does, for a test that
    /// drives a route directly.
    #[cfg(test)]
    pub(super) fn reserve_for_test(&self, admitted: &AdmittedSession, command: u64) -> Option<()> {
        let entry = Arc::clone(self.0.lock().ok()?.get(&admitted.game_session_id)?);
        let mut stream = SessionCommandStream {
            state: Some(entry),
            next: command,
            selected: admitted.continuity.selected_capabilities,
        };
        let reserved = stream.begin(
            command,
            admitted.continuity.connection_generation,
            admitted.continuity.server_sequence,
            false,
        );
        // The live connection still owns the stream; dropping this view must not close it.
        stream.state = None;
        matches!(reserved, Ok(CommandAction::Execute)).then_some(())
    }

    /// Continue the session at `next`, as after earlier answered commands, for a test that
    /// needs a later command without the time the earlier ones take.
    #[cfg(test)]
    pub(super) fn start_at_for_test(&self, session: GameSessionId, next: u64) -> Option<()> {
        let mut commands = self.0.lock().ok()?;
        let mut state = commands.entry(session).or_default().lock().ok()?;
        for command in state.ingress.next_command_id()?.get()..next {
            let id = CommandId::new(command).ok()?;
            if state.ingress.reserve(id, semantic(id)?) != IngressDecision::Reserved(id) {
                return None;
            }
            let outcome = TerminalSemanticOutcome::new("command-result", "answered", 0).ok()?;
            state.ingress.terminalize(id, outcome, || {}).ok()?;
            state.retained = Some(Vec::new());
        }
        Some(())
    }

    #[cfg(test)]
    pub(super) fn retain_for_test(
        &self,
        session: GameSessionId,
    ) -> Option<impl FnOnce() -> Option<()> + '_> {
        let retained = Arc::clone(self.0.lock().ok()?.get(&session)?);
        Some(move || {
            let mut commands = self.0.lock().ok()?;
            let std::collections::hash_map::Entry::Vacant(entry) = commands.entry(session) else {
                return None;
            };
            entry.insert(retained);
            Some(())
        })
    }

    pub(super) fn record_write(&self, command: crate::foundation::CommandRef, write: WriteState) {
        if let Ok(commands) = self.0.lock()
            && let Some(entry) = commands.get(&command.game_session_id())
            && let Ok(mut state) = entry.lock()
            && state.active
            && let Some(pending) = state.pending_delivery.as_mut()
            && pending.command == command.command_id().get()
        {
            pending.write = pending.write.max(write);
        }
    }

    /// The live stream dispatches this reserved command for the first time and no writer has
    /// started for it, so no receipt of it can exist. A reconnect, a replay or a caller that
    /// reserved nothing answers `false` and proves the receipt.
    pub(super) fn first_dispatch(&self, command: crate::foundation::CommandRef) -> bool {
        self.0.lock().is_ok_and(|commands| {
            commands
                .get(&command.game_session_id())
                .is_some_and(|entry| {
                    entry.lock().is_ok_and(|state| {
                        state.active
                            && state.pending_delivery.is_some_and(|pending| {
                                pending.command == command.command_id().get()
                                    && pending.write == WriteState::NotIssued
                            })
                    })
                })
        })
    }

    pub(super) fn pending(&self, command: crate::foundation::CommandRef) -> bool {
        self.0.lock().is_ok_and(|commands| {
            commands
                .get(&command.game_session_id())
                .is_some_and(|entry| {
                    entry.lock().is_ok_and(|state| {
                        state.active
                            && state.ingress.outstanding() == 1
                            && semantic(command.command_id()).is_some_and(|identity| {
                                matches!(
                                    state
                                        .ingress
                                        .classify_duplicate(command.command_id(), &identity),
                                    DuplicateDisposition::PendingOriginal
                                )
                            })
                    })
                })
        })
    }

    /// A family may forget its retained request only after this owner has terminalized
    /// the original reservation. Expired terminal results are not replayed here.
    pub(super) fn original_terminalized(&self, command: crate::foundation::CommandRef) -> bool {
        self.0.lock().is_ok_and(|commands| {
            commands
                .get(&command.game_session_id())
                .is_some_and(|entry| {
                    entry.lock().is_ok_and(|state| {
                        semantic(command.command_id()).is_some_and(|identity| {
                            matches!(
                                state
                                    .ingress
                                    .classify_duplicate(command.command_id(), &identity),
                                DuplicateDisposition::ReplayRetainedOutcome(_)
                                    | DuplicateDisposition::OutcomeExpired
                            )
                        })
                    })
                })
        })
    }

    /// Only the inactive stream's exact original command may be reconciled before open.
    /// This does not release its reservation or authorize any gameplay mutation.
    pub(super) fn reconcilable(&self, command: crate::foundation::CommandRef) -> bool {
        self.0.lock().is_ok_and(|commands| {
            commands
                .get(&command.game_session_id())
                .is_some_and(|entry| {
                    entry.lock().is_ok_and(|state| {
                        !state.active
                            && state.ingress.outstanding() == 1
                            && state.pending_delivery.is_some_and(|pending| {
                                pending.command == command.command_id().get()
                            })
                            && semantic(command.command_id()).is_some_and(|identity| {
                                matches!(
                                    state
                                        .ingress
                                        .classify_duplicate(command.command_id(), &identity),
                                    DuplicateDisposition::PendingOriginal
                                )
                            })
                    })
                })
        })
    }

    /// The NPC owner has resolved its frozen actions using their original durable keys.
    pub(super) fn complete_npc(
        &self,
        command: crate::foundation::CommandRef,
        disposition: oteryn_protocol_oteryn::npc_service::NpcIntentDisposition,
    ) -> Option<()> {
        if !self.reconcilable(command) {
            return None;
        }
        let commands = self.0.lock().ok()?;
        let mut state = commands.get(&command.game_session_id())?.lock().ok()?;
        if state.active {
            return None;
        }
        if state.pending_delivery?.chat {
            use oteryn_protocol_oteryn::chat::{
                ChatDisposition, ChatIntentResult, encode_chat_intent_result,
            };
            let disposition =
                if disposition == oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::Ok {
                    ChatDisposition::Ok
                } else {
                    ChatDisposition::ChatUnavailable
                };
            let payload = encode_chat_intent_result(&ChatIntentResult {
                disposition,
                wait_seconds: 0,
            })
            .ok()?;
            return state.complete_reconciled(command.command_id(), false, &payload);
        }
        state.complete_reconciled(
            command.command_id(),
            disposition == oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::Rejected,
            &oteryn_protocol_oteryn::npc_service::encode_npc_intent_result(disposition),
        )
    }

    /// A disconnected stream retains its exact outstanding original. Family
    /// recovery may resolve that occurrence; a caller counter is never proof.
    pub(super) fn pending_reconciliation(&self, command: crate::foundation::CommandRef) -> bool {
        self.0.lock().is_ok_and(|commands| {
            commands
                .get(&command.game_session_id())
                .is_some_and(|entry| {
                    entry.lock().is_ok_and(|state| {
                        !state.active
                            && state.ingress.outstanding() == 1
                            && state.pending_delivery.is_some_and(|pending| {
                                pending.command == command.command_id().get()
                            })
                            && semantic(command.command_id()).is_some_and(|identity| {
                                matches!(
                                    state
                                        .ingress
                                        .classify_duplicate(command.command_id(), &identity),
                                    DuplicateDisposition::PendingOriginal
                                )
                            })
                    })
                })
        })
    }

    /// Only the frozen trade's verified durable verdict can complete this reserved command.
    /// An active stream terminalizes it at once. A disconnected stream keeps the verified
    /// verdict on its pending original; `recover_trade_continuity` completes it at resume.
    pub(super) fn complete_trade(
        &self,
        command: crate::foundation::CommandRef,
        code: oteryn_protocol_oteryn::player_trade::ResultCode,
    ) -> Option<()> {
        let commands = self.0.lock().ok()?;
        let mut state = commands.get(&command.game_session_id())?.lock().ok()?;
        if state.active {
            return state.complete_reconciled(
                command.command_id(),
                code == oteryn_protocol_oteryn::player_trade::ResultCode::Rejected,
                &code.payload(),
            );
        }
        let result = ProvenNativeReply::PlayerTrade(code);
        let pending = state.pending_delivery?;
        if pending.command != command.command_id().get()
            || state.ingress.outstanding() != 1
            || !matches!(
                state
                    .ingress
                    .classify_duplicate(command.command_id(), &semantic(command.command_id())?),
                DuplicateDisposition::PendingOriginal
            )
            || pending.proven_native.is_some_and(|known| known != result)
        {
            return None;
        }
        state.pending_delivery.as_mut()?.proven_native = Some(result);
        Some(())
    }

    /// The callback owner has reconciled this exact original USE against its durable receipt.
    pub(super) fn complete_quest_callback(
        &self,
        command: crate::foundation::CommandRef,
        disposition: oteryn_protocol_oteryn::world_object::UseDisposition,
    ) -> Option<()> {
        let commands = self.0.lock().ok()?;
        let mut state = commands.get(&command.game_session_id())?.lock().ok()?;
        if state.active {
            return None;
        }
        let (rejected, payload) =
            ProvenNativeReply::ItemUse(disposition).payload(state.pending_delivery?.selected)?;
        state.complete_reconciled(command.command_id(), rejected, &payload)
    }

    /// Remember the family of the native operation before it can write a receipt.
    pub(super) fn mark_bed_use(&self, command: crate::foundation::CommandRef) {
        if let Ok(commands) = self.0.lock()
            && let Some(entry) = commands.get(&command.game_session_id())
            && let Ok(mut state) = entry.lock()
            && state.active
            && let Some(pending) = state.pending_delivery.as_mut()
            && pending.command == command.command_id().get()
        {
            pending.bed_use = true;
        }
    }

    /// A parked checkout reuses the admission of its original bed USE.
    pub(super) fn bed_use_admitted(&self, admitted: &AdmittedSession, ordinal: u64) -> bool {
        self.0.lock().is_ok_and(|commands| {
            commands
                .get(&admitted.game_session_id)
                .is_some_and(|entry| {
                    entry.lock().is_ok_and(|state| {
                        state.active
                            && state.pending_delivery.is_some_and(|pending| {
                                pending.bed_use
                                    && pending.command == ordinal
                                    && pending.generation
                                        == admitted.continuity.connection_generation
                            })
                    })
                })
        })
    }

    /// Recover the exact inactive reservation from the lost transport.
    pub(super) fn pending_bed_use(
        &self,
        lost: &AdmittedSession,
    ) -> Option<crate::foundation::CommandRef> {
        let commands = self.0.lock().ok()?;
        let state = commands.get(&lost.game_session_id)?.lock().ok()?;
        let pending = state.pending_delivery?;
        if state.active
            || !pending.bed_use
            || pending.generation != lost.continuity.connection_generation
            || state.ingress.outstanding() != 1
        {
            return None;
        }
        Some(crate::foundation::CommandRef::new(
            lost.game_session_id,
            CommandId::new(pending.command).ok()?,
        ))
    }

    /// A native USE without a gate message has a proven durable outcome. The
    /// active connection still owns its normal reply; disconnected recovery
    /// completes only this exact reservation through the same retained ledger.
    pub(super) fn complete_item_use(
        &self,
        command: crate::foundation::CommandRef,
        disposition: oteryn_protocol_oteryn::world_object::UseDisposition,
    ) -> Option<()> {
        self.retain_native_result(command, ProvenNativeReply::ItemUse(disposition))
    }

    pub(super) fn complete_timed_item(
        &self,
        command: crate::foundation::CommandRef,
        result: oteryn_protocol_oteryn::timed_item::TimedItemResult,
    ) -> Option<()> {
        let commands = self.0.lock().ok()?;
        let mut state = commands.get(&command.game_session_id())?.lock().ok()?;
        let selected = state.pending_delivery?.selected;
        let encoded =
            oteryn_protocol_oteryn::timed_item::encode_timed_item_result_with_refusal_revision(
                result,
            )
            .ok()?;
        let (status, payload) = super::timed_item_wire::reply(
            encoded,
            selected.contains(
                oteryn_protocol_oteryn::timed_item::CAPABILITY_TIMED_ITEM_REFUSAL_REVISION_V1,
            ),
        )?;
        state.complete_reconciled(
            command.command_id(),
            status == crate::foundation::CommandStatus::Rejected,
            &payload,
        )
    }

    pub(super) fn complete_imbuement(
        &self,
        command: crate::foundation::CommandRef,
        result: Option<oteryn_protocol_oteryn::imbuement::ImbuementResult>,
    ) -> Option<()> {
        let commands = self.0.lock().ok()?;
        let mut state = commands.get(&command.game_session_id())?.lock().ok()?;
        let Some(result) = result else {
            return state.complete_reconciled(command.command_id(), true, &[]);
        };
        let selected = state.pending_delivery?.selected;
        let reply = oteryn_protocol_oteryn::imbuement::ImbuementReply {
            result,
            window: None,
        };
        let payload = if selected
            .contains(oteryn_protocol_oteryn::imbuement::CAPABILITY_IMBUEMENT_SUCCESS_CHANCE_V1)
        {
            oteryn_protocol_oteryn::imbuement::encode_imbuement_reply_with_success(&reply, &[])
                .ok()?
        } else {
            oteryn_protocol_oteryn::imbuement::encode_imbuement_reply(&reply).ok()?
        };
        state.complete_reconciled(command.command_id(), false, &payload)
    }

    pub(super) fn complete_quick_loot(
        &self,
        command: crate::foundation::CommandRef,
        rejected: bool,
        payload: &[u8],
    ) -> Option<()> {
        let commands = self.0.lock().ok()?;
        let mut state = commands.get(&command.game_session_id())?.lock().ok()?;
        let pending = state.pending_use.as_ref()?;
        if state.active
            || pending.command != command
            || !matches!(pending.receipt, Some(UseReceipt::QuickLoot { .. }))
        {
            return None;
        }
        state.complete_reconciled(command.command_id(), rejected, payload)
    }

    pub(super) fn complete_task_board(
        &self,
        command: crate::foundation::CommandRef,
        rejected: bool,
        payload: &[u8],
    ) -> Option<()> {
        let commands = self.0.lock().ok()?;
        let mut state = commands.get(&command.game_session_id())?.lock().ok()?;
        let pending = state.pending_use.as_ref()?;
        if state.active
            || pending.command != command
            || !matches!(pending.receipt, Some(UseReceipt::TaskBoard))
        {
            return None;
        }
        state.complete_reconciled(command.command_id(), rejected, payload)
    }

    pub(super) fn complete_rotation(
        &self,
        command: crate::foundation::CommandRef,
        disposition: oteryn_protocol_oteryn::world_object::UseDisposition,
        reply: RotationReply,
    ) -> Option<()> {
        use oteryn_protocol_oteryn::{house_rotation, world_object};
        let (rejected, payload) = match reply {
            RotationReply::WorldUse => return self.complete_item_use(command, disposition),
            RotationReply::Generic => (
                disposition == world_object::UseDisposition::Rejected,
                world_object::encode_use_result(disposition).ok()?,
            ),
            RotationReply::House => (false, house_rotation::Reply::Applied(disposition).encode()?),
        };
        self.complete_reconciled(command, rejected, &payload)
    }

    pub(super) fn complete_house_transfer(
        &self,
        command: crate::foundation::CommandRef,
        transfer: [u8; 16],
        rejected: bool,
        payload: &[u8],
    ) -> Option<()> {
        let commands = self.0.lock().ok()?;
        let mut state = commands.get(&command.game_session_id())?.lock().ok()?;
        let pending = state.pending_use.as_ref()?;
        if state.active
            || pending.command != command
            || !matches!(pending.receipt, Some(UseReceipt::HouseTransfer { transfer: retained, .. })
                if retained == transfer)
        {
            return None;
        }
        state.complete_reconciled(command.command_id(), rejected, payload)
    }

    pub(super) fn complete_house_wrap(
        &self,
        command: crate::foundation::CommandRef,
        reply: oteryn_protocol_oteryn::house_wrap::Reply,
    ) -> Option<()> {
        let rejected = matches!(reply, oteryn_protocol_oteryn::house_wrap::Reply::Refused(_));
        self.complete_reconciled(command, rejected, &reply.encode())
    }

    pub(super) fn complete_item_move(
        &self,
        command: crate::foundation::CommandRef,
        outcome: oteryn_protocol_oteryn::item_view::ItemMoveOutcome,
    ) -> Option<()> {
        use oteryn_protocol_oteryn::{item_view, refusal_detail};
        let commands = self.0.lock().ok()?;
        let mut state = commands.get(&command.game_session_id())?.lock().ok()?;
        let selected = state.pending_delivery?.selected;
        let mut payload = item_view::encode_item_move_result_for(
            outcome,
            item_view::ItemMoveSelection::default(),
        )
        .ok()?;
        refusal_detail::append_refusal_detail(
            &mut payload,
            &selected.to_vec(),
            refusal_detail::RefusalDetail::of_item_move(outcome),
        );
        state.complete_reconciled(command.command_id(), false, &payload)
    }

    /// Legacy command 220 shares the lamp's native effect, but retains its own
    /// historical Accepted/boolean reply, including a known refused summon.
    pub(super) fn complete_hireling_summon(
        &self,
        command: crate::foundation::CommandRef,
        active: bool,
    ) -> Option<()> {
        self.retain_native_result(command, ProvenNativeReply::HirelingSummon(active))
    }

    pub(super) fn complete_packed_npc_trade(
        &self,
        command: crate::foundation::CommandRef,
        disposition: oteryn_protocol_oteryn::npc_service::NpcIntentDisposition,
    ) -> Option<()> {
        use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, encode_npc_intent_result};
        let commands = self.0.lock().ok()?;
        let mut state = commands.get(&command.game_session_id())?.lock().ok()?;
        if state.active {
            return None;
        }
        let Some(pending) = &state.pending_use else {
            // Another authenticated recovery may have settled the same ordinal.
            return (state.ingress.outstanding() == 0).then_some(());
        };
        if pending.command != command
            || !matches!(pending.receipt, Some(UseReceipt::PackedNpcTrade))
        {
            return None;
        }
        state.complete_reconciled(
            command.command_id(),
            disposition != NpcIntentDisposition::Ok,
            &encode_npc_intent_result(disposition),
        )
    }

    pub(super) fn retain_quest_dialogue(
        &self,
        command: crate::foundation::CommandRef,
        local_chat: bool,
        disposition: oteryn_protocol_oteryn::npc_service::NpcIntentDisposition,
    ) -> Option<()> {
        let result = if local_chat {
            ProvenNativeReply::LocalGreeting(
                disposition == oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::Ok,
            )
        } else {
            ProvenNativeReply::NpcDialogue(disposition)
        };
        self.retain_native_result(command, result)
    }

    fn retain_native_result(
        &self,
        command: crate::foundation::CommandRef,
        result: ProvenNativeReply,
    ) -> Option<()> {
        let commands = self.0.lock().ok()?;
        let Some(entry) = commands.get(&command.game_session_id()) else {
            return Some(());
        };
        let mut state = entry.lock().ok()?;
        let Some(pending) = state.pending_delivery else {
            return (state.ingress.outstanding() == 0).then_some(());
        };
        if pending.command != command.command_id().get()
            || state.ingress.outstanding() != 1
            || !matches!(
                state
                    .ingress
                    .classify_duplicate(command.command_id(), &semantic(command.command_id())?),
                DuplicateDisposition::PendingOriginal
            )
            || pending.proven_native.is_some_and(|known| known != result)
        {
            return None;
        }
        state.pending_delivery.as_mut()?.proven_native = Some(result);
        // An active connection terminalizes its own original frame. If it is
        // cancelled first, the same pending record retains this proven verdict.
        state.complete_native_if_disconnected()
    }

    pub(super) fn complete_reconciled(
        &self,
        command: crate::foundation::CommandRef,
        rejected: bool,
        payload: &[u8],
    ) -> Option<()> {
        let commands = self.0.lock().ok()?;
        let state = commands.get(&command.game_session_id())?;
        let mut state = state.lock().ok()?;
        state.complete_reconciled(command.command_id(), rejected, payload)
    }

    pub(super) fn pending_owner_receipt(
        &self,
        session: GameSessionId,
    ) -> Option<PendingOwnerReceipt> {
        let commands = self.0.lock().ok()?;
        let state = commands.get(&session)?.lock().ok()?;
        state.pending_owner_receipt.clone()
    }

    pub(super) fn complete_owner_receipt(
        &self,
        pending: &PendingOwnerReceipt,
        rejected: bool,
        payload: &[u8],
    ) -> Option<()> {
        let commands = self.0.lock().ok()?;
        let mut state = commands.get(&pending.fence.game_session_id)?.lock().ok()?;
        if state.active || state.pending_owner_receipt.as_ref() != Some(pending) {
            return None;
        }
        state.complete_reconciled(pending.command, rejected, payload)
    }

    pub(super) fn retain_committed_receipt(
        &self,
        admitted: &AdmittedSession,
        key: CommittedCommandKey,
    ) {
        if let Ok(commands) = self.0.lock()
            && let Some(entry) = commands.get(&admitted.game_session_id)
            && let Ok(mut state) = entry.lock()
            && state.active
            && let Some(pending) = state.pending_delivery.as_mut()
            && pending.command == key.command.command_id().get()
            && pending.generation == key.fence.connection_generation.get()
            && pending.selected == admitted.continuity.selected_capabilities
            && pending
                .committed_receipt
                .is_none_or(|previous| previous == key)
            && pending.binding.matches(admitted)
            && admitted.item_fence == Some(key.fence)
        {
            pending.committed_receipt = Some(key);
        }
    }

    pub(super) fn committed_receipt_for_resume(
        &self,
        lost: &AdmittedSession,
    ) -> Option<Option<CommittedCommandKey>> {
        let commands = self.0.lock().ok()?;
        let state = commands.get(&lost.game_session_id)?.lock().ok()?;
        if state.active {
            return None;
        }
        if let Some(proof) = &state.reconciled_receipt {
            return state
                .retained_command
                .as_ref()?
                .command
                .matches(lost)
                .then_some(Some(proof.key));
        }
        let Some(pending) = state.pending_delivery else {
            return Some(None);
        };
        let Some(key) = pending.committed_receipt else {
            return Some(None);
        };
        (pending.selected == lost.continuity.selected_capabilities
            && pending.binding.matches(lost)
            && lost.item_fence == Some(key.fence))
        .then_some(Some(key))
    }

    pub(super) fn complete_committed_receipt(
        &self,
        lost: &AdmittedSession,
        proof: Arc<CommittedCommandProof>,
        rejected: bool,
        payload: &[u8],
    ) -> Option<()> {
        let commands = self.0.lock().ok()?;
        let mut state = commands.get(&lost.game_session_id)?.lock().ok()?;
        if state.active || lost.item_fence != Some(proof.key.fence) {
            return None;
        }
        if let Some(previous) = &state.reconciled_receipt {
            return (previous == &proof).then_some(());
        }
        let pending = state.pending_delivery?;
        if pending.committed_receipt != Some(proof.key) || !pending.binding.matches(lost) {
            return None;
        }
        state.complete_reconciled(proof.key.command.command_id(), rejected, payload)?;
        state.reconciled_receipt = Some(proof);
        Some(())
    }

    /// Carry the one now-known terminal result into the resumed snapshot barrier.
    pub(super) fn recover_trade_continuity(&self, admitted: &mut AdmittedSession) -> Option<()> {
        let commands = self.0.lock().ok()?;
        let mut state = commands.get(&admitted.game_session_id)?.lock().ok()?;
        state.complete_discarded_step(admitted)?;
        state.complete_native_if_disconnected()?;
        let (next, sequence) = state.recovered_continuity(
            admitted.continuity.next_command_id,
            admitted.continuity.server_sequence,
        )?;
        admitted.continuity.next_command_id = next;
        admitted.continuity.server_sequence = sequence;
        Some(())
    }

    pub(super) fn rebind_retained_reply_after_resume(
        &self,
        session: GameSessionId,
        predecessor: u64,
        successor: crate::foundation::ConnectionGeneration,
    ) {
        if predecessor.checked_add(1) == Some(successor.get())
            && let Ok(commands) = self.0.lock()
            && let Some(entry) = commands.get(&session)
            && let Ok(mut state) = entry.lock()
            && let Some(binding) = state.retained_command.as_mut()
        {
            binding.command.rebind_after_resume(predecessor, successor);
            state.reconciled_receipt = None;
        }
    }

    pub(super) fn resumable(&self, admitted: &AdmittedSession) -> bool {
        self.0.lock().is_ok_and(|commands| {
            commands
                .get(&admitted.game_session_id)
                .is_some_and(|state| {
                    state.lock().is_ok_and(|state| {
                        !state.active
                            && !state.activity_recovery
                            && state.ingress.outstanding() == 0
                            && state.ingress.next_command_id().map(CommandId::get)
                                == Some(admitted.continuity.next_command_id)
                            && state.result_sequence_floor <= admitted.continuity.server_sequence
                            && (state.ingress.retained_count() == 0 || state.retained.is_some())
                    })
                })
        })
    }
}

pub(super) fn encode_map_resync(
    generation: u64,
    command_id: u64,
) -> Result<Vec<u8>, FoundationProtocolError> {
    oteryn_protocol_oteryn::encode_command_protocol_error(
        FoundationProtocolError::StateRevisionMismatch,
        generation,
        command_id,
        0,
    )
}

#[derive(Clone)]
pub(super) struct RetainedLook {
    pub target: oteryn_protocol_oteryn::item_look::ItemLookTarget,
    pub grants: super::item_look::LookGrants,
}

#[derive(Clone)]
pub(super) struct RetainedReply {
    pub command: RetainedCommand,
    pub look: Option<RetainedLook>,
}

pub(super) enum CommandAction {
    Execute,
    Pending,
    Replay(Vec<u8>, Box<RetainedReply>),
    ReplayControl(Vec<u8>),
}

/// The connection borrows its session's stream; cancellation releases the active claim
/// while preserving reservations and terminal truth in the owning Channel.
pub(crate) struct SessionCommandStream {
    state: Option<Arc<Mutex<SessionIngress>>>,
    next: u64,
    selected: SelectedCapabilities,
}

fn semantic(command: CommandId) -> Option<CommandSemanticIdentity> {
    // FND-02 §13.4: the reserved CommandId is the operation identity. Replacement
    // bytes are never decoded or compared with a new interpretation of that operation.
    Some(CommandSemanticIdentity::new(
        NormalizedSemanticIntentIdentity::new("session", command.get(), "command", 0).ok()?,
        RetainedBindingIdentity::new("session-owned", "reserved-command").ok()?,
    ))
}

impl SessionCommandStream {
    pub(super) fn open(
        owner: Option<&SessionCommands>,
        admitted: &AdmittedSession,
    ) -> Option<Self> {
        let session = admitted.game_session_id;
        let next = admitted.continuity.next_command_id;
        if owner.is_none() && !cfg!(test) {
            return None;
        }
        let state = if let Some(owner) = owner {
            let mut commands = owner.0.lock().ok()?;
            // Missing high-water/terminal truth must never be reconstructed from a counter.
            if next != 1 && !commands.contains_key(&session) {
                return None;
            }
            let entry = Arc::clone(commands.entry(session).or_default());
            let mut state = entry.lock().ok()?;
            if state.active || state.activity_recovery || state.ingress.outstanding() != 0 {
                return None;
            }
            if state.ingress.next_command_id().map(CommandId::get) != Some(next)
                || state.result_sequence_floor > admitted.continuity.server_sequence
                || (state.ingress.retained_count() != 0 && state.retained.is_none())
            {
                return None;
            }
            // If recovery ever detects corrupt truth, keep the slot unavailable.
            state.active = true;
            state.ingress =
                CommandIngress::recover(std::mem::take(&mut state.ingress).into_recovery_state())
                    .ok()?;
            drop(state);
            Some(entry)
        } else {
            None
        };
        Some(Self {
            state,
            next,
            selected: admitted.continuity.selected_capabilities,
        })
    }

    /// The owner retains this window with the command stream across socket loss.
    pub(super) fn admit_market_statistics(&self, now: tokio::time::Instant) -> Option<bool> {
        let mut state = self.state.as_ref()?.lock().ok()?;
        Some(
            state
                .market_statistics
                .get_or_insert(LookWindow::EMPTY)
                .admit(now),
        )
    }

    pub(super) const fn next_command_id(&self) -> u64 {
        self.next
    }

    pub(super) fn has_proven_item_use(
        &self,
        command: oteryn_protocol_oteryn::ClientCommandView<'_>,
        disposition: oteryn_protocol_oteryn::world_object::UseDisposition,
    ) -> bool {
        self.state.as_ref().is_some_and(|state| {
            state.lock().is_ok_and(|state| {
                state.active
                    && state.pending_delivery.is_some_and(|pending| {
                        pending.command == command.command_id
                            && pending.binding.command_type == command.command_type
                            && pending.proven_native
                                == Some(ProvenNativeReply::ItemUse(disposition))
                    })
                    && state.pending_use.as_ref().is_some_and(|pending| {
                        pending.command.command_id().get() == command.command_id
                            && pending.wire == command.payload
                    })
            })
        })
    }

    pub(super) fn retain_owner_receipt(
        &self,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        command: oteryn_protocol_oteryn::ClientCommandView<'_>,
    ) -> Option<()> {
        let mut state = self.state.as_ref()?.lock().ok()?;
        let pending = state.pending_delivery?;
        if pending.command != command.command_id
            || pending.generation != fence.connection_generation.get()
        {
            return None;
        }
        state.pending_owner_receipt = Some(PendingOwnerReceipt {
            command: CommandId::new(command.command_id).ok()?,
            command_type: command.command_type,
            payload: command.payload.to_vec(),
            fence,
        });
        Some(())
    }

    /// Quest dialogue started by local speech must replay the original chat result format.
    pub(super) fn mark_chat(&self, command: u64) -> Option<()> {
        if let Some(entry) = &self.state {
            let mut state = entry.lock().ok()?;
            let pending = state
                .pending_delivery
                .as_mut()
                .filter(|p| p.command == command)?;
            pending.chat = true;
        }
        Some(())
    }

    pub(super) fn begin_command(
        &mut self,
        command: oteryn_protocol_oteryn::ClientCommandView<'_>,
        admitted: &AdmittedSession,
        sequence: u64,
        buffered_original: bool,
    ) -> Result<CommandAction, (FoundationProtocolError, u64)> {
        self.reserve(
            command.command_id,
            admitted.continuity.connection_generation,
            sequence,
            buffered_original,
            || RetainedCommand::new(command, admitted),
        )
    }

    #[cfg(test)]
    pub(super) fn begin(
        &mut self,
        command: u64,
        generation: u64,
        sequence: u64,
        buffered_original: bool,
    ) -> Result<CommandAction, (FoundationProtocolError, u64)> {
        let selected = self.selected;
        self.reserve(command, generation, sequence, buffered_original, || {
            RetainedCommand::fixture(selected)
        })
    }

    fn reserve(
        &mut self,
        command: u64,
        generation: u64,
        sequence: u64,
        buffered_original: bool,
        binding: impl FnOnce() -> RetainedCommand,
    ) -> Result<CommandAction, (FoundationProtocolError, u64)> {
        use FoundationProtocolError::{CommandOutcomeExpired, CommandSequenceGap};
        let unavailable = (CommandOutcomeExpired, 0);
        sequence.checked_add(1).ok_or(unavailable)?;
        let Some(state) = &self.state else {
            // Transport-only injected authorities have no owning session directory. Keep
            // their historical non-resumable counter semantics; production always supplies it.
            return if command == self.next {
                Ok(CommandAction::Execute)
            } else if command < self.next {
                Err(unavailable)
            } else {
                Err((CommandSequenceGap, self.next))
            };
        };
        let mut state = state.lock().map_err(|_| unavailable)?;
        let id = CommandId::new(command).map_err(|_| unavailable)?;
        let identity = semantic(id).ok_or(unavailable)?;
        match state.ingress.classify_duplicate(id, &identity) {
            DuplicateDisposition::PendingOriginal => {
                return Ok(if buffered_original {
                    // Taking a paced STEP clears its movement proof. A command parked
                    // in the guard retains its proof until actual dispatch begins.
                    let pending = state.pending_delivery.as_mut().ok_or(unavailable)?;
                    if pending.command != command {
                        return Err(unavailable);
                    }
                    pending.buffered_step = false;
                    CommandAction::Execute
                } else {
                    CommandAction::Pending
                });
            }
            DuplicateDisposition::ReplayRetainedOutcome(_) => {
                let retained = state.retained.as_deref().ok_or(unavailable)?;
                let envelope = oteryn_protocol_oteryn::decode_wire_envelope(retained)
                    .map_err(|_| unavailable)?;
                if envelope.message_type() == oteryn_protocol_oteryn::MessageType::ProtocolError {
                    let frame = encode_map_resync(generation, command).map_err(|_| unavailable)?;
                    return Ok(CommandAction::ReplayControl(frame));
                }
                let frame = encode_duplicate_replay(
                    generation,
                    sequence.checked_add(1).ok_or(unavailable)?,
                    retained,
                )
                .map_err(|_| unavailable)?;
                state.result_sequence_floor = sequence + 1;
                return Ok(CommandAction::Replay(
                    frame,
                    Box::new(state.retained_command.clone().ok_or(unavailable)?),
                ));
            }
            DuplicateDisposition::ConflictChangedInput | DuplicateDisposition::OutcomeExpired => {
                return Err(unavailable);
            }
            DuplicateDisposition::NotDuplicate => {}
        }
        if state.pending_delivery.is_some() {
            return Err((
                FoundationProtocolError::TooManyOutstandingCommands,
                self.next,
            ));
        }
        match state.ingress.reserve(id, identity) {
            IngressDecision::Reserved(_) => {
                // Exhaustion is refused before domain execution; the namespace never wraps.
                self.next = state.ingress.next_command_id().ok_or(unavailable)?.get();
                state.team_finder_notice = None;
                state.pending_delivery = Some(PendingDelivery {
                    generation,
                    sequence: sequence + 1,
                    command,
                    selected: self.selected,
                    proven_native: None,
                    reply_receipt: None,
                    committed_receipt: None,
                    buffered_step: false,
                    bed_use: false,
                    buffered_guard: None,
                    chat: false,
                    binding: binding(),
                    write: WriteState::NotIssued,
                });
                state.reconciled_sequence = None;
                state.reconciled_receipt = None;
                Ok(CommandAction::Execute)
            }
            IngressDecision::SequenceGap { expected } => Err((CommandSequenceGap, expected.get())),
            IngressDecision::TooManyOutstanding { expected } => Err((
                FoundationProtocolError::TooManyOutstandingCommands,
                expected.get(),
            )),
            IngressDecision::AlreadyReserved(_) | IngressDecision::CommandSpaceExhausted => {
                Err(unavailable)
            }
        }
    }

    pub(super) fn mark_dispatch_entered(&mut self, command_id: u64) {
        if let Some(entry) = &self.state
            && let Ok(mut state) = entry.lock()
            && let Some(pending) = state.pending_delivery.as_mut()
            && pending.command == command_id
        {
            pending.buffered_guard = None;
        }
    }

    /// Record a parked original whose owner has issued no write.
    pub(super) fn buffer_guard(
        &mut self,
        command: oteryn_protocol_oteryn::ClientCommandView<'_>,
    ) -> bool {
        let Some(entry) = &self.state else {
            return false;
        };
        let Ok(mut state) = entry.lock() else {
            return false;
        };
        // A parked Move with a bound recovery receipt must survive socket loss.
        if state.pending_use.as_ref().is_some_and(|pending| {
            pending.command.command_id().get() == command.command_id
                && matches!(&pending.receipt, Some(UseReceipt::ItemMutation(receipt))
                    if matches!(receipt.as_ref(), ItemMutationReceipt::UnissuedMove))
        }) {
            return false;
        }
        let Some(pending) = state.pending_delivery.as_mut() else {
            return false;
        };
        if pending.command != command.command_id
            || pending.write != WriteState::NotIssued
            || pending.proven_native.is_some()
        {
            return false;
        }
        use oteryn_protocol_oteryn::stash::{COMMAND_TYPE_STASH_INTENT, decode_stash_query};
        let stash_page = (command.command_type == COMMAND_TYPE_STASH_INTENT
            && self.selected.command_selected(command.command_type))
        .then(|| decode_stash_query(command.payload).map_or(0, |(intent, _)| intent.page));
        pending.buffered_guard = Some(BufferedGuard {
            command_type: command.command_type,
            stash_page,
        });
        true
    }

    pub(super) fn has_buffered_guard(&self, command_id: u64, command_type: u32) -> bool {
        self.buffered_guard(command_id, command_type).is_some()
    }

    fn buffered_guard(&self, command_id: u64, command_type: u32) -> Option<BufferedGuard> {
        let state = self.state.as_ref()?.lock().ok()?;
        let pending = state
            .pending_delivery
            .filter(|pending| pending.command == command_id)?;
        pending
            .buffered_guard
            .filter(|guard| guard.command_type == command_type)
    }

    pub(super) fn cancel_buffered_guard(
        &mut self,
        frame: &[u8],
        generation: u64,
        sequence: u64,
    ) -> Option<()> {
        let command = oteryn_protocol_oteryn::decode_wire_envelope(frame)
            .and_then(|envelope| envelope.client_command(generation))
            .ok()?;
        let pending = self.state.as_ref()?.lock().ok()?.pending_delivery?;
        let guard = pending.buffered_guard?;
        if pending.command != command.command_id || guard.command_type != command.command_type {
            return None;
        }
        let (status, payload) = super::connection::discarded_guard_refusal(
            self.selected,
            guard.command_type,
            guard.stash_page,
        )?;
        self.cancel_undispatched(
            command.command_id,
            generation,
            sequence,
            status == oteryn_protocol_oteryn::CommandStatus::Rejected,
            &payload,
        )
    }

    /// Teardown owns a STEP still in its transport buffer, so it proves that this
    /// exact original never entered movement. Retain its refusal rather than leave
    /// an unknown reservation. A taken buffer or an in-flight owner is not proof.
    pub(super) fn cancel_buffered_step(
        &mut self,
        frame: &[u8],
        generation: u64,
        server_sequence: u64,
    ) -> Option<()> {
        use oteryn_protocol_oteryn::world_spatial::{
            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDisposition, decode_step_intent_selected,
            encode_step_outcome,
        };
        if self.state.is_none() {
            return Some(());
        }
        let envelope = oteryn_protocol_oteryn::decode_wire_envelope(frame).ok()?;
        let command = envelope.client_command(generation).ok()?;
        if command.command_type != COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT
            || decode_step_intent_selected(&self.selected.to_vec(), command.payload).is_err()
        {
            return None;
        }
        self.cancel_undispatched(
            command.command_id,
            generation,
            server_sequence,
            true,
            &encode_step_outcome(&self.selected.to_vec(), StepDisposition::Rejected, 0),
        )
    }

    /// Retain a refusal without writing it. The caller must own the original
    /// reservation and prove it can be refused without losing a committed effect.
    pub(super) fn cancel_undispatched(
        &mut self,
        command_id: u64,
        generation: u64,
        server_sequence: u64,
        rejected: bool,
        payload: &[u8],
    ) -> Option<()> {
        let Some(entry) = &self.state else {
            return Some(());
        };
        let id = CommandId::new(command_id).ok()?;
        let result_sequence = server_sequence.checked_add(1)?;
        let mut state = entry.lock().ok()?;
        let pending = state.pending_delivery?;
        if !state.active
            || state.activity_recovery
            || state.ingress.outstanding() != 1
            || pending.command != command_id
            || pending.generation != generation
            || pending.selected != self.selected
            || pending.proven_native.is_some()
            || command_id.checked_add(1) != Some(self.next)
            || state.ingress.next_command_id().map(CommandId::get) != Some(self.next)
            || state.result_sequence_floor > server_sequence
            || pending.sequence > result_sequence
            || !matches!(
                state.ingress.classify_duplicate(id, &semantic(id)?),
                DuplicateDisposition::PendingOriginal
            )
        {
            return None;
        }
        // Periodic pushes can advance the wire after the original reservation.
        // Retain the cancellation immediately after the last actual frame.
        state.pending_delivery.as_mut()?.sequence = result_sequence;
        state.complete_reconciled(id, rejected, payload)
    }

    pub(super) fn requires_receipt(&self, command: u64) -> bool {
        self.state.as_ref().is_some_and(|entry| {
            entry.lock().map_or(true, |state| {
                state.pending_delivery.is_some_and(|pending| {
                    pending.command == command && pending.write != WriteState::NotIssued
                })
            })
        })
    }

    pub(super) fn terminalize(&mut self, command: u64, result: &[u8]) -> Option<()> {
        self.terminalize_with(command, result, || {})
    }
    pub(super) fn terminalize_with(
        &mut self,
        command: u64,
        result: &[u8],
        effect: impl FnOnce(),
    ) -> Option<()> {
        self.terminalize_at(command, result, None, None, effect)
    }

    /// A correlated map resync consumes the CommandId and leaves the wire sequence unchanged.
    pub(super) fn terminalize_map_resync(
        &mut self,
        command: u64,
        result: &[u8],
        server_sequence: u64,
        effect: impl FnOnce(),
    ) -> Option<()> {
        self.terminalize_at(command, result, Some(server_sequence), None, effect)
    }

    pub(super) fn terminalize_with_look(
        &mut self,
        command: u64,
        result: &[u8],
        look: Option<RetainedLook>,
        effect: impl FnOnce(),
    ) -> Option<()> {
        self.terminalize_at(command, result, None, look, effect)
    }
    fn terminalize_at(
        &mut self,
        command: u64,
        result: &[u8],
        map_resync_sequence: Option<u64>,
        look: Option<RetainedLook>,
        effect: impl FnOnce(),
    ) -> Option<()> {
        if let Some(state) = &self.state {
            if result.len() > MAX_RETAINED_RESULT_BYTES {
                return None;
            }
            let envelope = oteryn_protocol_oteryn::decode_wire_envelope(result).ok()?;
            let (disposition, sequence) = match (envelope.message_type(), map_resync_sequence) {
                (oteryn_protocol_oteryn::MessageType::CommandResult, None) => {
                    ("command-result", envelope.server_sequence())
                }
                (oteryn_protocol_oteryn::MessageType::ProtocolError, Some(sequence)) => {
                    let error =
                        oteryn_protocol_oteryn::decode_protocol_error(envelope.payload()).ok()?;
                    if error.error_code != FoundationProtocolError::StateRevisionMismatch.code()
                        || error.related_command_id != command
                        || error.disposition
                            != oteryn_protocol_oteryn::ProtocolDisposition::ResyncRequired
                    {
                        return None;
                    }
                    ("map-resync", sequence)
                }
                _ => return None,
            };
            let digest = base64::engine::general_purpose::STANDARD.encode(Sha256::digest(result));
            let outcome = TerminalSemanticOutcome::new(disposition, &digest, sequence).ok()?;
            let mut state = state.lock().ok()?;
            let binding = state
                .pending_delivery
                .filter(|pending| pending.command == command)?
                .binding;
            let SessionIngress {
                ingress,
                retained,
                retained_command,
                result_sequence_floor,
                ..
            } = &mut *state;
            ingress
                .terminalize(CommandId::new(command).ok()?, outcome, || {
                    effect();
                    *retained = Some(result.to_vec());
                    *retained_command = Some(RetainedReply {
                        command: binding,
                        look,
                    });
                    *result_sequence_floor = sequence;
                })
                .ok()?;
            state.pending_delivery = None;
            state.team_finder_notice = None;
            state.pending_owner_receipt = None;
            state.pending_use = None;
            state.reconciled_sequence = None;
        } else {
            effect();
            self.next = self.next.checked_add(1)?;
        }
        Some(())
    }
}

impl Drop for SessionCommandStream {
    fn drop(&mut self) {
        if let Some(state) = &self.state
            && let Ok(mut state) = state.lock()
        {
            state.active = false;
        }
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod player_trade_tests;
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests;
