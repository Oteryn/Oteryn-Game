//! Everything that the progression uses from the rest of the transport. The other files of this
//! feature name no module outside it, except in tests.
use crate::content::creature_reward::CreatureRewardTable;
use crate::domain::CharacterId;
use crate::domain::CharacterRevision;
use crate::domain::premium::PremiumGate;
use crate::durability::DurabilityError;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::character_tutorial::StoredTutorialProgress;
use crate::durability::character_wheel::WheelChangeRequest;
use crate::durability::cyclopedia_character::combat::CombatSnapshotReceipt;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::item_use::{ItemUseError, ItemUseInventory};
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::starter_grant::NewhavenStarterOutcome;
use crate::foundation::ExactActorRef;
use crate::foundation::{CommandRef, GameSessionId};
use crate::gameplay_transport::daily_reward::DailyRewardSessions;
use crate::gameplay_transport::task_board::CachedCatalogue;
use crate::gameplay_transport::wheel_allocation::FencedWheelChange;
use crate::spell::Vocation;
use crate::spell::cast::CharacterCastFacts;
use oteryn_gameplay_dispatch_core::gameplay_transport::SessionProgressionBinding;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ChannelAttackStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::character_info::CharacterInfoReply;
use oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::equipment_effects_owner::AdmissionEffects;
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;
use oteryn_gameplay_dispatch_core::gameplay_transport::owner_copy::OwnerCopies;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_admission::QuestSession;
use oteryn_gameplay_dispatch_core::gameplay_transport::weapon_proficiency::WeaponProficiencyDispatch;
use oteryn_protocol_oteryn::charm_progression::catalogue::Page;
use oteryn_protocol_oteryn::cyclopedia_character;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;
use tokio::sync::Mutex;

pub(crate) use crate::durability::{CheckoutOutcome, CheckoutResult};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::qualified_protection_zone;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::training_save::TrainingSave;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::battle_instinct_status::actor_is_current;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::bundle_map_position::{
    BundleMapPosition, bundle_map_position,
};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::OfferedCapability;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::character_gameplay_fence::current;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::character_gameplay_fence::current_once;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::charm_progression::canonical_races;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::charm_progression::fee_change;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::command_write::test_use_writer;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::command_write::{
    current_write, record_prewrite_read_error, record_read_failed, record_unresolved,
    record_use_error,
};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::connection::join_recovery::retain_entry_refusal;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    AdmissionRefusal, FirstEntryOutcome, SessionContinuity,
};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    AdmittedSession, UseCommand, UseOutcome,
};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::death_protection::query_fence;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::guild_intent::GuildReply;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::item_look::typed_definition;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::{
    NativeItemWeights, pinned_index,
};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::{
    ItemKey, SessionItemView,
};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::{
    DrainOutcome, PendingKillSettlement,
};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::npc_trade_command::{
    derived, unix_ms_now,
};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::owner_copy::{Part, Whose};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::spell_premium_coordinator::DailyRewardPremium;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::timed_item_clock::ClockCheckpointError;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::use_admission::rules_out;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::weapon_proficiency_receipt::house_origin;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::within_operation;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::{
    AdmissionOwners, flag_checkout, transient_preparation,
};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::{
    AdmissionRetryBudget, checkout_outcome, park_command,
};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::{
    SecureIdentifiers, item_fence_of, operator_event, post_entry_progression_refusal,
};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::{
    flag_lane_checkout, report_checkout_failure, without_command_parking,
};
pub(crate) use oteryn_gameplay_items::item_ref_admission::generation_item_facts;

/// The owners of one admission as the progression uses them.
pub struct ProgressionOwner<'o, 'a, 'f, 's, H>(pub Hosted<'o, 'a, 'f, 's, H>);

impl<'o, 'a, 'f, 's, H> std::ops::Deref for ProgressionOwner<'o, 'a, 'f, 's, H> {
    type Target = Hosted<'o, 'a, 'f, 's, H>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// What the progression needs from owners that the core does not hold. The dispatch implements it.
pub trait ProgressionHost: Sync {
    /// Always locked after `runtime`, never before.
    fn spell_states(&self) -> &Mutex<ChannelSpellStates>;
    fn session_premium_gate(&self, session: GameSessionId) -> impl Future<Output = PremiumGate>;
    fn bind_use_receipt(&self, command: CommandRef, wire: &[u8], receipt: UseReceipt)
    -> Option<()>;
    fn bind_use_receipt_owner(&self, command: UseCommand, receipt: Option<UseReceipt>) -> bool;
    fn clear_unissued_imbuement(&self, command: CommandRef, binding: [u8; 32]);
    fn complete_consumable(&self, command: UseCommand, disposition: UseDisposition);
    fn complete_reconciled(
        &self,
        command: CommandRef,
        rejected: bool,
        payload: &[u8],
    ) -> Option<()>;
    /// `page` with the completions of the Echo Warden.
    fn echo_warden_bestiary_page(
        &self,
        admitted: AdmittedSession,
        page: Page,
    ) -> impl Future<Output = GuildReply>;
    /// Never held over an await.
    fn proficiencies(&self)
    -> &std::sync::Mutex<HashMap<GameSessionId, WeaponProficiencyDispatch>>;
    fn attack(&self) -> &Mutex<ChannelAttackStates>;
    fn command_controller_current(&self, admitted: AdmittedSession) -> impl Future<Output = bool>;
    fn mark_use_receipt(&self, command: UseCommand, receipt: Option<UseReceipt>);
    fn optional_spell_lane_permit(&self) -> impl Future<Output = Option<SpellLanePermit>>;
    /// Whether no open trade holds the item.
    fn player_trade_physical(&self, session: GameSessionId, item: Option<[u8; 16]>) -> bool;
    fn progression_binding(&self, session: GameSessionId)
    -> Option<Arc<SessionProgressionBinding>>;
    /// The carried tree as this attempt first read it.
    fn use_inventory(
        &self,
        fence: CurrentCharacterItemFence,
    ) -> impl Future<Output = Result<Arc<ItemUseInventory>, ItemUseError>>;
    fn wheel_removal_permitted(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = bool>;
    fn drain_kill_rewards(&self, session: GameSessionId) -> impl Future<Output = DrainOutcome>;
    fn queued_spell_lane(&self) -> impl Future<Output = Result<SpellLanePermit, DurabilityError>>;
    /// Never held over an await.
    fn daily_rewards(&self) -> &DailyRewardSessions;
    fn install_resting_area(&self, session: GameSessionId, actor: ExactActorRef, streak: u32);
    fn player_trade_transitioning(&self, session: GameSessionId) -> bool;
    fn refresh_quest_session(
        &self,
        session: GameSessionId,
        insert: bool,
    ) -> impl Future<Output = ()>;
    /// Commits the authored quest steps `keys` of `command`.
    fn commit_quest_keys(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        keys: Vec<String>,
        park_on_busy: bool,
    ) -> impl Future<Output = bool>;
    fn forget_kill_copy(&self, session: GameSessionId);
    fn mark_title_refresh(&self, character: CharacterId);
    fn owner_copies(&self) -> &OwnerCopies;
    /// Never held over an await.
    fn quest_sessions(&self) -> &std::sync::Mutex<HashMap<GameSessionId, QuestSession>>;
    fn reload_quest_copy(&self, session: GameSessionId) -> impl Future<Output = ()>;
    fn schedule_quest_refresh(&self, session: GameSessionId);
    /// Never held over an await.
    fn task_board_catalogue_cache(&self) -> &std::sync::Mutex<Option<CachedCatalogue>>;
    fn task_board_lane_after_kills(
        &self,
    ) -> impl Future<Output = CheckoutOutcome<Option<SpellLanePermit>>>;

    fn cyclopedia_movement_speed(
        &self,
        admitted: AdmittedSession,
        fence: CurrentCharacterItemFence,
    ) -> impl Future<Output = Option<cyclopedia_character::MovementSpeed>>;

    fn query(&self, admitted: AdmittedSession) -> impl Future<Output = CharacterInfoReply>;

    fn read_displayed_effects(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = Result<Option<AdmissionEffects>, ()>>;

    fn refresh_cyclopedia_combat(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        expected_fence: Option<CurrentCharacterItemFence>,
    ) -> impl Future<Output = Result<CombatSnapshotReceipt, ()>>;

    fn refresh_wheel_vitals(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = bool>;

    fn reward_table(&self) -> &CreatureRewardTable;

    fn wheel_fenced_change(
        &self,
        admitted: AdmittedSession,
        item_fence: CurrentCharacterItemFence,
        request: WheelChangeRequest,
        permit: SpellLanePermit,
    ) -> impl Future<Output = FencedWheelChange>;

    fn enter_soulseal_fight(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        payload: &[u8],
        species: String,
    ) -> impl Future<Output = Result<Option<UseOutcome>, ()>>;

    fn grant_newhaven_starter(
        &self,
        fence: CurrentCharacterItemFence,
    ) -> impl Future<Output = std::result::Result<NewhavenStarterOutcome, DurabilityError>>;

    fn loaded_cast_facts(
        &self,
        character: CharacterId,
    ) -> impl Future<Output = Option<(CharacterCastFacts, CharacterRevision, bool)>>;

    fn newhaven_kit_has_room(
        &self,
        actor: ExactActorRef,
        fence: CurrentCharacterGameplayFence,
        choice: Option<u8>,
    ) -> impl Future<Output = Option<()>>;

    fn reconcile_automatic_spells(
        &self,
        character: CharacterId,
        session: GameSessionId,
        revision: CharacterRevision,
        level: u32,
        vocation: Vocation,
    ) -> impl Future<Output = bool>;

    fn refresh_clock_equipment_effects(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        fence: CurrentCharacterItemFence,
        house: bool,
    ) -> impl Future<Output = Result<bool, ClockCheckpointError>>;

    fn replay_soulseal_entry(
        &self,
        admitted: AdmittedSession,
        id: u64,
        payload: &[u8],
    ) -> impl Future<Output = Result<(), ()>>;

    fn save_spell_training_checked(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
    ) -> impl Future<Output = Result<TrainingSave, DurabilityError>>;

    fn save_spell_training_checked_with_budget(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        force: bool,
        budget: &AdmissionRetryBudget<'_>,
    ) -> impl Future<Output = Result<TrainingSave, DurabilityError>>;

    fn tutorial_enabled(&self) -> impl Future<Output = bool>;

    fn tutorial_progress(
        &self,
        fence: CurrentCharacterGameplayFence,
    ) -> impl Future<Output = Result<Option<StoredTutorialProgress>, ()>>;
}
