//! Everything that this feature uses from the rest of the transport. Its other files name no module
//! outside the crate, except in tests.
use crate::content::{
    NativeEntryMovementCells, QualifiedNativeEntryRoom,
    native_gameplay::{NativeCosmeticsView, NativeGameplayState},
};
use crate::domain::CharacterId;
use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::monster_turn_facts::MonsterTurnFactsRequest;
use crate::durability::quest_state::CommittedQuestTransition;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::{CheckoutResult, DurabilityError};
use crate::foundation::{
    ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId, MovementLocalPosition,
};
use crate::gameplay_transport::newhaven_travel::{NewhavenTravel, TravelOutcome};
use crate::gameplay_transport::npc_command::NpcConversations;
use crate::map::boot::BundleMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::SessionProgressionBinding;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ChannelAttackStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::owner_copy::OwnerCopies;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_admission::QuestSession;
use oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::SessionCommands;
use oteryn_gameplay_domain::domain::premium::PremiumGate;
use oteryn_gameplay_progression::atelier::AtelierState;
use oteryn_gameplay_quests::quest::world_callbacks::Callback;
use oteryn_protocol_oteryn::appearance as wire;
use oteryn_protocol_oteryn::hireling::management::Reply;
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::tutorial_notices::TutorialNotice;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::ops::DerefMut;
use std::sync::{Arc, Mutex};

pub use crate::content::npc_catalogue::DAWNPORT_CHOICE_NPC;
pub use crate::durability::CheckoutOutcome;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::{
    OfferedCapability, SelectedCapabilities, retain_receipt_offer,
};
pub use oteryn_gameplay_dispatch_core::gameplay_transport::character_gameplay_fence::{
    current, current_once,
};
pub use oteryn_gameplay_dispatch_core::gameplay_transport::chat_intent::ChatRuntime;
#[cfg(any(test, feature = "test-support"))]
pub use oteryn_gameplay_dispatch_core::gameplay_transport::command_write::test_use_writer;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::command_write::{
    current_write, record_committed, record_definitive_refusal, record_prewrite_read_error,
    record_read_failed, record_unresolved,
};
#[cfg(any(test, feature = "test-support"))]
pub use oteryn_gameplay_dispatch_core::gameplay_transport::composed_admission::HolderCheckoutProbe;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::composed_admission::current_item_actor;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    AdmissionRefusal, AdmittedSession, EarnedNotice, UseCommand, UseOutcome,
};
pub use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::{Hosted, ImbuementHost};
pub use oteryn_gameplay_dispatch_core::gameplay_transport::house_wrap::wrappable_furniture;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::{
    NativeInboxItemWeights, NativeItemWeights, pinned_index,
};
pub use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::{
    hireling_refusal, remember_hireling_result,
};
pub use oteryn_gameplay_dispatch_core::gameplay_transport::logout::durability_failure_kind;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::memory_turn::reads_memory;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::owner_copy::{Part, Whose};
pub use oteryn_gameplay_dispatch_core::gameplay_transport::pvp_live::pz_blocked;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::matches;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::WriteState;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::timed_item_clock::ClockCheckpointError;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::use_receipt_recovery::house_command::HouseCommandReceipt;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::vocation_choice::{
    ConfirmedNpcVocation, NpcVocationConversation, RetainedNpcVocation, dawnport_choice_dialogue,
};
pub use oteryn_gameplay_dispatch_core::gameplay_transport::weapon_proficiency_receipt::house_origin;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::{
    AdmissionRetryBudget, SecureIdentifiers, checkout_outcome, flag_busy, flag_checkout,
    flag_lane_checkout, lock_runtime_and_spell_states, observe_parking, operator_event,
    park_command, report_checkout_failure, respawn_cell_admissible, unix_seconds,
    with_fresh_command_window, with_fresh_window, without_command_parking,
};
pub use oteryn_gameplay_items::item_ref_admission::{
    generation_inbox_item_facts, generation_item_facts,
};

/// The owners of one admission as the NPC feature uses them.
pub struct NpcOwner<'o, 'a, 'f, 's, H>(pub Hosted<'o, 'a, 'f, 's, H>);

impl<'o, 'a, 'f, 's, H> std::ops::Deref for NpcOwner<'o, 'a, 'f, 's, H> {
    type Target = Hosted<'o, 'a, 'f, 's, H>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// What the NPC feature needs from the command ingress of the sessions.
pub trait NpcCommands: Sync {
    fn first_dispatch(&self, command: CommandRef) -> bool;
    fn complete_hireling_summon(&self, command: CommandRef, active: bool) -> Option<()>;
    fn complete_item_use(&self, command: CommandRef, disposition: UseDisposition) -> Option<()>;
    fn pending_reconciliation(&self, command: CommandRef) -> bool;
    fn reconcilable(&self, command: CommandRef) -> bool;
    fn complete_npc(&self, command: CommandRef, disposition: NpcIntentDisposition) -> Option<()>;
    fn original_terminalized(&self, command: CommandRef) -> bool;
    fn retain_quest_dialogue(
        &self,
        command: CommandRef,
        local_chat: bool,
        disposition: NpcIntentDisposition,
    ) -> Option<()>;
    fn set_use_receipt(&self, command: CommandRef, receipt: Option<UseReceipt>);
    fn record_write(&self, command: CommandRef, write: WriteState);
    fn pending_use_receipt(
        &self,
        session: GameSessionId,
        original_fence: Option<CurrentCharacterItemFence>,
    ) -> Option<Option<(CommandRef, Vec<u8>, UseReceipt)>>;
    fn complete_packed_npc_trade(
        &self,
        command: CommandRef,
        disposition: NpcIntentDisposition,
    ) -> Option<()>;
}

impl NpcCommands for SessionCommands {
    fn first_dispatch(&self, command: CommandRef) -> bool {
        SessionCommands::first_dispatch(self, command)
    }

    fn complete_hireling_summon(&self, command: CommandRef, active: bool) -> Option<()> {
        SessionCommands::complete_hireling_summon(self, command, active)
    }

    fn complete_item_use(&self, command: CommandRef, disposition: UseDisposition) -> Option<()> {
        SessionCommands::complete_item_use(self, command, disposition)
    }

    fn pending_reconciliation(&self, command: CommandRef) -> bool {
        SessionCommands::pending_reconciliation(self, command)
    }

    fn reconcilable(&self, command: CommandRef) -> bool {
        SessionCommands::reconcilable(self, command)
    }

    fn complete_npc(&self, command: CommandRef, disposition: NpcIntentDisposition) -> Option<()> {
        SessionCommands::complete_npc(self, command, disposition)
    }

    fn original_terminalized(&self, command: CommandRef) -> bool {
        SessionCommands::original_terminalized(self, command)
    }

    fn retain_quest_dialogue(
        &self,
        command: CommandRef,
        local_chat: bool,
        disposition: NpcIntentDisposition,
    ) -> Option<()> {
        SessionCommands::retain_quest_dialogue(self, command, local_chat, disposition)
    }

    fn set_use_receipt(&self, command: CommandRef, receipt: Option<UseReceipt>) {
        SessionCommands::set_use_receipt(self, command, receipt);
    }

    fn record_write(&self, command: CommandRef, write: WriteState) {
        SessionCommands::record_write(self, command, write);
    }

    fn pending_use_receipt(
        &self,
        session: GameSessionId,
        original_fence: Option<CurrentCharacterItemFence>,
    ) -> Option<Option<(CommandRef, Vec<u8>, UseReceipt)>> {
        SessionCommands::pending_use_receipt(self, session, original_fence)
    }

    fn complete_packed_npc_trade(
        &self,
        command: CommandRef,
        disposition: NpcIntentDisposition,
    ) -> Option<()> {
        SessionCommands::complete_packed_npc_trade(self, command, disposition)
    }
}

/// What the NPC feature needs from owners that the core does not hold. The dispatch implements it.
pub trait NpcHost: ImbuementHost + Sync {
    type Commands: NpcCommands;

    fn commands(&self) -> &Self::Commands;
    fn chat(&self) -> &ChatRuntime;
    fn npc_conversations(&self) -> &NpcConversations;
    fn newhaven_travel(&self) -> &NewhavenTravel;
    fn spell_states(&self) -> &tokio::sync::Mutex<ChannelSpellStates>;
    fn quest_sessions(&self) -> &Mutex<HashMap<GameSessionId, QuestSession>>;
    fn owner_copies(&self) -> &Arc<OwnerCopies>;
    fn attack(&self) -> &tokio::sync::Mutex<ChannelAttackStates>;
    /// The sessions that lost their connection.
    fn lost(&self) -> &Mutex<HashMap<GameSessionId, AdmittedSession>>;
    fn background_cursors(&self) -> &Mutex<BTreeMap<&'static str, usize>>;
    fn background_start(&self, lane: &'static str, len: usize) -> usize;
    /// A permit to run one command, or `None` once the input gate is closed.
    fn enter_input(&self) -> impl Future<Output = Option<impl Send>>;

    fn trade_physical(&self, session: GameSessionId, item: Option<[u8; 16]>) -> bool;
    fn trade_physical_service(&self, session: GameSessionId) -> bool;
    fn trade_transitioning(&self, session: GameSessionId) -> bool;

    fn level_refresh_marked(&self, character: CharacterId) -> bool;
    fn mark_level_refresh(&self, character: CharacterId);
    fn refresh_level_up_vitals(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = ()>;
    fn tutorial_notice(&self, session: GameSessionId, notice: TutorialNotice);
    fn tutorial_enabled(&self) -> impl Future<Output = bool>;
    fn tutorial_cell(&self, cell: MovementLocalPosition) -> bool;
    fn invalidate_loop_ground(&self);
    fn mark_equipment_move_refresh(&self, session: GameSessionId) -> impl Future<Output = ()>;
    fn refresh_clock_equipment_effects(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        fence: CurrentCharacterItemFence,
        house: bool,
    ) -> impl Future<Output = Result<bool, ClockCheckpointError>>;

    /// The account of `session` as the premium sessions of the Channel hold it.
    fn premium_account(&self, session: GameSessionId) -> Option<[u8; 16]>;
    fn session_account(&self, session: GameSessionId) -> Option<[u8; 16]>;
    fn session_premium_gate(&self, session: GameSessionId) -> impl Future<Output = PremiumGate>;
    fn progression_binding(&self, session: GameSessionId)
    -> Option<Arc<SessionProgressionBinding>>;
    fn initialize_atelier_session(
        &self,
        fence: CurrentCharacterItemFence,
    ) -> impl Future<Output = Result<Option<AtelierState>, CharacterProgressionError>>;
    fn appearance_context(&self) -> Option<(wire::Context, NativeCosmeticsView)>;
    fn npc_cyclopedia_membership(&self) -> Option<Vec<(u32, u32)>>;

    fn spell_lane_permit(&self) -> impl Future<Output = Result<SpellLanePermit, DurabilityError>>;
    fn cast_spell_lane_permit(
        &self,
    ) -> impl Future<Output = Result<SpellLanePermit, DurabilityError>>;
    fn queued_spell_lane(&self) -> impl Future<Output = Result<SpellLanePermit, DurabilityError>>;
    fn optional_spell_lane_permit(&self) -> impl Future<Output = Option<SpellLanePermit>>;
    fn try_spell_lane_permit(&self) -> impl Future<Output = CheckoutResult<SpellLanePermit>>;
    fn runtime_with_spell_states(
        &self,
    ) -> impl Future<
        Output = (
            impl DerefMut<Target = ChannelRuntimeV1>,
            tokio::sync::MutexGuard<'_, ChannelSpellStates>,
        ),
    >;
    fn owner_now(&self) -> SemanticTimeMicros;

    fn bundle_map(&self) -> Option<&BundleMap>;
    fn movement_cells(&self) -> &NativeEntryMovementCells;
    fn monster_turn_facts_due(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
    ) -> Option<MonsterTurnFactsRequest>;
    fn load_monster_turn_facts(
        &self,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
        request: MonsterTurnFactsRequest,
    ) -> impl Future<Output = ()>;

    fn callback_content(&self) -> &[Callback];
    fn refresh_quest_session(
        &self,
        session: GameSessionId,
        insert: bool,
    ) -> impl Future<Output = ()>;
    fn schedule_quest_refresh(&self, session: GameSessionId);
    fn recover_quest_progress_notice(
        &self,
        session: GameSessionId,
        receipt: &CommittedQuestTransition,
    );
    fn spawn_quest_creatures(
        &self,
        runtime: &mut ChannelRuntimeV1,
        origin: MovementLocalPosition,
        keys: &[&str],
    ) -> Vec<ExactActorRef>;
    /// Whether the scripts of a reward row let the player go on in the talk.
    fn admit_talk_scripts(
        &self,
        callback: &str,
        actor: ExactActorRef,
        command: CommandRef,
    ) -> impl Future<Output = bool>;
    /// Runs the scripts of a banker after the bank committed that change of the balance.
    fn run_bank_scripts(
        &self,
        visit: (
            &str,
            oteryn_gameplay_quests::quest::quest_scripts::BalanceMove,
        ),
        actor: ExactActorRef,
        command: CommandRef,
    ) -> impl Future<Output = ()>;
    /// Runs the scripts of a reward row after its commit, or ends them when it was refused.
    fn settle_talk_scripts(
        &self,
        callback: &str,
        actor: ExactActorRef,
        command: CommandRef,
        result: UseDisposition,
    ) -> impl Future<Output = ()>;
    fn deliver_grizzly_reward(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
    ) -> impl Future<Output = Option<UseDisposition>>;
    fn reconcile_newhaven_travel(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = Option<TravelOutcome>>;

    fn bind_use_receipt_owner(&self, command: UseCommand, receipt: Option<UseReceipt>) -> bool;
    fn receipt_controller_current(&self, admitted: AdmittedSession) -> impl Future<Output = bool>;
    fn mark_house_command(
        &self,
        command: CommandRef,
        fence: CurrentCharacterItemFence,
        receipt: HouseCommandReceipt,
    );
    fn source_house_id(&self, key: &str) -> Option<u32>;
    fn hireling_actor_bindings(
        runtime: &ChannelRuntimeV1,
        observer: ExactActorRef,
        session: GameSessionId,
    ) -> Option<Reply>;
}
