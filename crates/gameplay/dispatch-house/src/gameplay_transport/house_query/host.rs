//! Everything that this feature uses from the rest of the transport. Its other files name no module
//! outside the crate, except in tests.
use crate::content::NativeEntryMovementCells;
use crate::domain::CharacterId;
use crate::durability::DurabilityError;
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::character_last_position::FinalLastPosition;
use crate::durability::character_last_position::LastPositionRecord;
use crate::durability::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence,
};
use crate::durability::command_replay::CommandReceipt;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::prey::PreyCatalogue;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::{CheckoutResult, DurabilityRoot};
use crate::foundation::fresh_admission_durability::FreshAdmissionCommitRequestV1;
use crate::foundation::{ChannelRuntimeV1, CommandRef, GameSessionId, RuntimeScopeRefV1};
use crate::gameplay_transport::house_transfer::admission::source::HouseSourceViews;
use crate::map::boot::BundleMap;
use crate::map::overlay::TilePos;
use crate::spell::Vocation;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::join_recovery::UnpublishedJoin;
use oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::equipment_effects_owner::AdmissionEffects;
use oteryn_gameplay_dispatch_core::gameplay_transport::last_position::AdmissionPosition;
use oteryn_gameplay_dispatch_core::gameplay_transport::list_end::Leaving;
use oteryn_gameplay_dispatch_core::gameplay_transport::spell_character_facts::CastFactsLoad;
use oteryn_gameplay_dispatch_core::gameplay_transport::timed_item_clock::ClockCheckpointError;
use oteryn_gameplay_domain::domain::hireling::food::GourmetConditions;
use oteryn_gameplay_domain::domain::premium::PremiumGate;
use oteryn_protocol_oteryn::prey;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::future::Future;
use std::ops::DerefMut;
use std::time::Duration;

pub use crate::foundation::ExactActorRef;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::charm_progression::bestiary_race_completion_threshold;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::use_receipt_recovery::house_command::HouseCommandReceipt;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::use_receipt_recovery::house_guild_command::HouseGuildCommandReceipt;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::battle_instinct_status::actor_is_current;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::bundle_map_position::bundle_map_position;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::OfferedCapability;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::chat_intent::ChatRuntime;
#[cfg(any(test, feature = "test-support"))]
pub use oteryn_gameplay_dispatch_core::gameplay_transport::command_write::test_use_writer;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::command_write::{
    PendingCommand, ReceiptReadFailure, WriteState, current_write, database_unreadable, record_committed,
    record_definitive_refusal, record_prewrite_read_error, record_read_failed, record_unresolved,
    record_use_error,
};
pub use oteryn_gameplay_dispatch_core::gameplay_transport::composed_admission::current_item_actor;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    AdmissionRefusal, AdmittedSession, UseCommand, UseOutcome,
};
pub use oteryn_gameplay_dispatch_core::gameplay_transport::guild_intent::GuildReply;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::house_transfer::current_house_actor;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::item_look::typed_definition;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::map_door::reachable;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::novelty_item_use::{
    carries_lantern_key, is_watch, lantern_feedback,
};
pub use oteryn_gameplay_dispatch_core::gameplay_transport::npc_trade_command::derived;
use oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::SessionCommands;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::{
    ItemMutationReceipt, RotationReply, UseReceipt,
};
pub use oteryn_gameplay_dispatch_core::gameplay_transport::world_map::{
    DecoratedFacts, HouseBaseMapEntry, MapHandleTarget, MapViewSource, resolve_map_handle,
    resolve_map_target, tile_pos,
};
pub use oteryn_gameplay_dispatch_core::gameplay_transport::{
    AdmissionRetryBudget, canonical_uuid, character_gameplay_fence, checkout_outcome, connection,
    durability_error_token, flag_checkout, item_ref_admission, lock_runtime_and_spell_states,
    observe_parking, operator_event, park_command, pvp_live,
};

/// The owners of one admission as the house feature uses them.
pub struct HouseOwner<'o, 'a, 'f, 's, H>(pub Hosted<'o, 'a, 'f, 's, H>);

impl<'o, 'a, 'f, 's, H> std::ops::Deref for HouseOwner<'o, 'a, 'f, 's, H> {
    type Target = Hosted<'o, 'a, 'f, 's, H>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// What the house feature needs from the command ingress of the sessions.
pub trait HouseCommands: Sync {
    fn pending(&self, command: CommandRef) -> bool;
    fn mark_bed_use(&self, command: CommandRef);
    fn pending_bed_use(&self, lost: &AdmittedSession) -> Option<CommandRef>;
    fn complete_item_use(&self, command: CommandRef, disposition: UseDisposition) -> Option<()>;
    fn remember_use_wire(&self, command: CommandRef, wire: &[u8]) -> Option<()>;
    fn bind_use_receipt(&self, command: CommandRef, wire: &[u8], receipt: UseReceipt)
    -> Option<()>;
    fn set_use_receipt(&self, command: CommandRef, receipt: Option<UseReceipt>);
    fn wait_for_use_receipt(&self, command: CommandRef);
}

// A method that calls one of the same name calls the inherent one.
impl HouseCommands for SessionCommands {
    fn pending(&self, command: CommandRef) -> bool {
        SessionCommands::pending(self, command)
    }

    fn mark_bed_use(&self, command: CommandRef) {
        SessionCommands::mark_bed_use(self, command);
    }

    fn pending_bed_use(&self, lost: &AdmittedSession) -> Option<CommandRef> {
        SessionCommands::pending_bed_use(self, lost)
    }

    fn complete_item_use(&self, command: CommandRef, disposition: UseDisposition) -> Option<()> {
        SessionCommands::complete_item_use(self, command, disposition)
    }

    fn remember_use_wire(&self, command: CommandRef, wire: &[u8]) -> Option<()> {
        SessionCommands::remember_use_wire(self, command, wire)
    }

    fn bind_use_receipt(
        &self,
        command: CommandRef,
        wire: &[u8],
        receipt: UseReceipt,
    ) -> Option<()> {
        SessionCommands::bind_use_receipt(self, command, wire, receipt)
    }

    fn set_use_receipt(&self, command: CommandRef, receipt: Option<UseReceipt>) {
        SessionCommands::set_use_receipt(self, command, receipt);
    }

    fn wait_for_use_receipt(&self, command: CommandRef) {
        SessionCommands::wait_for_use_receipt(self, command);
    }
}

/// What the house feature needs from owners that the core does not hold. The dispatch implements it.
pub trait HouseHost: Sync {
    type Commands: HouseCommands;

    fn commands(&self) -> &Self::Commands;
    fn chat(&self) -> &ChatRuntime;
    fn spell_states(&self) -> &tokio::sync::Mutex<ChannelSpellStates>;
    /// Whether the world gate of the Channel lets `actor` act now.
    fn admit_world_action(&self, actor: ExactActorRef) -> bool;
    fn admit_world_use_with(&self, actor: ExactActorRef) -> bool;
    fn bed_reserved(&self, scope: RuntimeScopeRefV1, head: TilePos) -> bool;
    fn permits_nonconsuming_use(
        &self,
        session: GameSessionId,
        fence: CurrentCharacterItemFence,
        item: [u8; 16],
    ) -> bool;

    fn background_start(&self, lane: &'static str, len: usize) -> usize;
    fn background_unit<F: Future>(
        &self,
        lane: &'static str,
        next: usize,
        future: F,
    ) -> impl Future<Output = F::Output>;
    fn recall_lost_houses(
        &self,
        budget: &AdmissionRetryBudget<'_>,
    ) -> impl Future<Output = Option<()>>;

    fn session_account(&self, session: GameSessionId) -> Option<[u8; 16]>;
    fn session_premium_gate(&self, session: GameSessionId) -> impl Future<Output = PremiumGate>;
    fn final_last_position(
        &self,
        session: GameSessionId,
        actor: ExactActorRef,
    ) -> impl Future<Output = Option<FinalLastPosition>>;
    fn guild_fence_current(
        &self,
        runtime: &ChannelRuntimeV1,
        admitted: AdmittedSession,
        fence: CurrentCharacterItemFence,
    ) -> bool;

    fn spell_lane_permit(&self) -> impl Future<Output = Result<SpellLanePermit, DurabilityError>>;
    fn queued_spell_lane(&self) -> impl Future<Output = Result<SpellLanePermit, DurabilityError>>;
    fn optional_spell_lane_permit(&self) -> impl Future<Output = Option<SpellLanePermit>>;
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

    /// The wire of `reference` as its connection received it.
    fn original_wire(&self, reference: CommandRef, command_type: u32) -> Option<Vec<u8>>;
    fn probe_owner_receipt(
        &self,
        reference: CommandRef,
        command_type: u32,
        payload: &[u8],
        fence: CurrentCharacterItemFence,
    ) -> impl Future<Output = Result<Option<CommandReceipt>, DurabilityError>>;
    fn bind_use_receipt_owner(&self, command: UseCommand, receipt: Option<UseReceipt>) -> bool;
    fn mark_use_receipt(&self, command: UseCommand, receipt: Option<UseReceipt>);
    fn mark_item_mutation(&self, command: CommandRef, receipt: ItemMutationReceipt);
    fn retain_house_guild_command(
        &self,
        command: CommandRef,
        fence: CurrentCharacterItemFence,
        request: HouseGuildCommandReceipt,
    );
    fn complete_consumable(&self, command: UseCommand, disposition: UseDisposition);
    #[allow(clippy::result_unit_err)]
    fn publish_watch_time(&self, command: UseCommand) -> Result<(), ()>;
    fn use_rotten_essence_item(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        item: ItemKey,
    ) -> impl Future<Output = Option<UseOutcome>>;

    fn finish_channel_entry(
        &self,
        source: AdmittedSession,
        request: &FreshAdmissionCommitRequestV1,
    ) -> impl Future<Output = Result<AdmittedSession, AdmissionRefusal>>;

    fn prey_catalogue(&self) -> Option<PreyCatalogue>;

    fn read_house_admission_prey(
        &self,
        admitted: &AdmittedSession,
    ) -> impl Future<Output = Result<Option<(prey::Reply, [bool; 3])>, CharacterProgressionError>>;

    fn read_tutorial_admission_position(
        &self,
        fence: CurrentCharacterGameplayFence,
    ) -> impl Future<Output = Result<AdmissionPosition, ()>>;

    fn reconcile_interrupted_resume(
        &self,
        pending: &UnpublishedJoin,
    ) -> impl Future<Output = Result<AdmittedSession, ()>>;

    fn release_refused_house_placement(
        &self,
        source: AdmittedSession,
        inactive: AdmittedSession,
        actor: ExactActorRef,
        fence: CurrentCharacterItemFence,
    ) -> impl Future<Output = Result<AdmittedSession, ()>>;

    fn resume_pending_player_death_items(
        &self,
        permit: &SpellLanePermit,
        fence: CurrentCharacterGameplayFence,
    ) -> impl Future<Output = Result<(), CharacterProgressionError>>;

    fn admission_wheel_vital_bonuses(
        &self,
        character: CharacterId,
        account: Option<[u8; 16]>,
        vocation: &str,
        level: u32,
    ) -> impl Future<Output = Option<(u32, u32)>>;

    fn admit_quest_session(&self, admitted: &AdmittedSession) -> impl Future<Output = ()>;

    fn checkpoint_equipment_clock(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
    ) -> impl Future<Output = Result<(), ClockCheckpointError>>;

    fn ensure_source_map_initialized(&self) -> impl Future<Output = bool> + Send;

    fn fresh_house_selection(
        &self,
        supported: &[u32],
    ) -> impl Future<
        Output = Option<
            oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::SelectedCapabilities,
        >,
    >;

    fn install_admission_suppressions(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        effects: Option<AdmissionEffects>,
    ) -> impl Future<Output = Option<()>>;

    fn leave_list(
        &self,
        fences: impl IntoIterator<Item = CurrentCharacterItemFence>,
        wait: Duration,
    ) -> impl Future<Output = Option<Leaving<'_>>>;

    fn load_character_cast_facts(
        &self,
        root: &DurabilityRoot,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character_id: CharacterId,
    ) -> impl Future<Output = CastFactsLoad>;

    fn monk_values_of(&self, vocation: Vocation, stored: (u8, u64)) -> (u8, u64);

    fn prepare_house_source(
        &self,
        source: AdmittedSession,
    ) -> impl Future<Output = Result<HouseSourceViews, AdmissionRefusal>>;

    fn prepare_house_transfer_checkpoints(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = Result<bool, DurabilityError>>;

    fn read_admission_effects(
        &self,
        session: GameSessionId,
    ) -> impl Future<Output = Result<Option<AdmissionEffects>, ()>>;

    fn recover_at_login(&self, admitted: AdmittedSession) -> impl Future<Output = ()>;

    fn refresh(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
    ) -> impl Future<Output = Option<bool>>;

    fn refresh_house_account(
        &self,
        account: &str,
        until: tokio::time::Instant,
    ) -> impl Future<
        Output = Result<
            (),
            oteryn_gameplay_dispatch_core::gameplay_transport::fresh_evidence::EvidenceUnavailable,
        >,
    >;

    fn refresh_house_recovery(
        &self,
        account: &str,
        key: &str,
    ) -> impl Future<
        Output = Result<
            (),
            oteryn_gameplay_dispatch_core::gameplay_transport::fresh_evidence::EvidenceUnavailable,
        >,
    >;

    fn remember(
        &self,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        saved: GourmetConditions,
        now_us: u64,
    );

    fn resolve(&self, actor: ExactActorRef, session: GameSessionId) -> impl Future<Output = bool>;

    fn resolve_pending_lamp(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = bool> + Send;

    fn restore_house(
        &self,
        budget: &AdmissionRetryBudget<'_>,
        admitted: &AdmittedSession,
        saved: &LastPositionRecord,
        fresh: bool,
    ) -> impl Future<Output = Option<()>>;

    fn retained_house_selection(
        &self,
        retained: &[u32],
    ) -> impl Future<
        Output = Option<
            oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::SelectedCapabilities,
        >,
    >;

    fn try_spell_lane_permit(
        &self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = CheckoutResult<SpellLanePermit>> + Send + '_>,
    >;
}
