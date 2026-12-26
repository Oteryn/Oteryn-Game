//! Registers the NPC dialogues of `oteryn-gameplay-dispatch-npc` and gives them the owners they need.
use super::actor_spell::ChannelSpellStates;
use super::attack::ChannelAttackStates;
use super::chat_intent::ChatRuntime;
use super::connection::{AdmittedSession, UseCommand};
use super::newhaven_travel::{NewhavenTravel, TravelOutcome};
use super::npc_voice::NpcVoiceCycle;
use super::owner_copy::OwnerCopies;
use super::session_ingress::{SessionCommands, UseReceipt, WriteState};
use super::timed_item_clock::ClockCheckpointError;
use super::use_receipt_recovery::HouseCommandReceipt;
use super::{ComposedFreshAdmission, QuestSession, SessionProgressionBinding};
use crate::content::native_gameplay::NativeCosmeticsView;
use crate::content::{NativeEntryMovementCells, NativeGameplayState, QualifiedNativeEntryRoom};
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
use crate::map::boot::BundleMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;
use oteryn_gameplay_dispatch_npc::gameplay_transport::npc_command::host::{
    NpcCommands, NpcHost, NpcOwner,
};
use oteryn_gameplay_domain::domain::premium::PremiumGate;
use oteryn_gameplay_progression::atelier::AtelierState;
use oteryn_gameplay_quests::quest::world_callbacks::Callback;
use oteryn_protocol_oteryn::appearance_change as wire;
use oteryn_protocol_oteryn::hireling::management::Reply;
use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTalkIntent};
use oteryn_protocol_oteryn::tutorial_notices::TutorialNotice;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::collections::{BTreeMap, HashMap};
use std::ops::DerefMut;
use std::sync::{Arc, Mutex};

pub use oteryn_gameplay_dispatch_npc::gameplay_transport::npc_command::*;

impl<'a, 'f, 's> ComposedFreshAdmission<'a, 'f, 's> {
    pub(super) fn npc(&self) -> NpcOwner<'_, 'a, 'f, 's, Self> {
        NpcOwner(Hosted {
            owners: self,
            host: self,
        })
    }
}

// A method that calls one of the same name calls the inherent one.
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

impl NpcHost for ComposedFreshAdmission<'_, '_, '_> {
    type Commands = SessionCommands;

    fn commands(&self) -> &Self::Commands {
        &self.states.command_ingress
    }

    fn chat(&self) -> &ChatRuntime {
        &self.states.chat
    }

    fn npc_conversations(&self) -> &NpcConversations {
        &self.states.npc_conversations
    }

    fn newhaven_travel(&self) -> &NewhavenTravel {
        &self.states.newhaven_travel
    }

    fn spell_states(&self) -> &tokio::sync::Mutex<ChannelSpellStates> {
        &self.states.spell_states
    }

    fn quest_sessions(&self) -> &Mutex<HashMap<GameSessionId, QuestSession>> {
        &self.states.quest_sessions
    }

    fn owner_copies(&self) -> &Arc<OwnerCopies> {
        &self.states.owner_copies
    }

    fn attack(&self) -> &tokio::sync::Mutex<ChannelAttackStates> {
        &self.states.attack
    }

    fn lost(&self) -> &Mutex<HashMap<GameSessionId, AdmittedSession>> {
        &self.states.lost
    }

    fn background_cursors(&self) -> &Mutex<BTreeMap<&'static str, usize>> {
        &self.states.background_cursors
    }

    fn background_start(&self, lane: &'static str, len: usize) -> usize {
        ComposedFreshAdmission::background_start(self, lane, len)
    }

    async fn enter_input(&self) -> Option<impl Send> {
        self.states.input_gate.enter().await
    }

    fn trade_physical(&self, session: GameSessionId, item: Option<[u8; 16]>) -> bool {
        self.states.player_trades.physical(session, item)
    }

    fn trade_physical_service(&self, session: GameSessionId) -> bool {
        self.states.player_trades.physical_service(session)
    }

    fn trade_transitioning(&self, session: GameSessionId) -> bool {
        self.states.player_trades.transitioning(session)
    }

    fn level_refresh_marked(&self, character: CharacterId) -> bool {
        self.states.level_refresh.is_marked(character)
    }

    fn mark_level_refresh(&self, character: CharacterId) {
        self.states.level_refresh.mark([character]);
    }

    async fn refresh_level_up_vitals(&self, actor: ExactActorRef, session: GameSessionId) {
        ComposedFreshAdmission::refresh_level_up_vitals(self, actor, session).await;
    }

    fn tutorial_notice(&self, session: GameSessionId, notice: TutorialNotice) {
        self.states.tutorial_sessions.notice(session, notice);
    }

    async fn tutorial_enabled(&self) -> bool {
        ComposedFreshAdmission::tutorial_enabled(self).await
    }

    fn tutorial_cell(&self, cell: MovementLocalPosition) -> bool {
        super::tutorial_session::tutorial_cell(cell)
    }

    fn invalidate_loop_ground(&self) {
        self.states.loop_ground.invalidate();
    }

    async fn mark_equipment_move_refresh(&self, session: GameSessionId) {
        self.states
            .timed_items
            .sessions
            .lock()
            .await
            .entry(session)
            .or_default()
            .equipment_move_refresh_pending = true;
    }

    async fn refresh_clock_equipment_effects(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        fence: CurrentCharacterItemFence,
        house: bool,
    ) -> Result<bool, ClockCheckpointError> {
        ComposedFreshAdmission::refresh_clock_equipment_effects(self, actor, session, fence, house)
            .await
    }

    fn premium_account(&self, session: GameSessionId) -> Option<[u8; 16]> {
        self.states
            .premium_sessions
            .lock()
            .ok()
            .and_then(|sessions| sessions.account_of(session))
    }

    fn session_account(&self, session: GameSessionId) -> Option<[u8; 16]> {
        ComposedFreshAdmission::session_account(self, session)
    }

    async fn premium_gate(&self, account: [u8; 16]) -> PremiumGate {
        ComposedFreshAdmission::premium_gate(self, account).await
    }

    async fn session_premium_gate(&self, session: GameSessionId) -> PremiumGate {
        ComposedFreshAdmission::session_premium_gate(self, session).await
    }

    fn progression_binding(
        &self,
        session: GameSessionId,
    ) -> Option<Arc<SessionProgressionBinding>> {
        ComposedFreshAdmission::progression_binding(self, session)
    }

    async fn initialize_atelier_session(
        &self,
        fence: CurrentCharacterItemFence,
    ) -> Result<Option<AtelierState>, CharacterProgressionError> {
        ComposedFreshAdmission::initialize_atelier_session(self, fence).await
    }

    fn appearance_context(&self) -> Option<(wire::Context, NativeCosmeticsView)> {
        ComposedFreshAdmission::appearance_context(self)
    }

    fn npc_cyclopedia_membership(&self) -> Option<Vec<(u32, u32)>> {
        ComposedFreshAdmission::npc_cyclopedia_membership(self)
    }

    async fn spell_lane_permit(&self) -> Result<SpellLanePermit, DurabilityError> {
        ComposedFreshAdmission::spell_lane_permit(self).await
    }

    async fn cast_spell_lane_permit(&self) -> Result<SpellLanePermit, DurabilityError> {
        ComposedFreshAdmission::cast_spell_lane_permit(self).await
    }

    async fn queued_spell_lane(&self) -> Result<SpellLanePermit, DurabilityError> {
        ComposedFreshAdmission::queued_spell_lane(self).await
    }

    async fn optional_spell_lane_permit(&self) -> Option<SpellLanePermit> {
        ComposedFreshAdmission::optional_spell_lane_permit(self).await
    }

    async fn try_spell_lane_permit(&self) -> CheckoutResult<SpellLanePermit> {
        ComposedFreshAdmission::try_spell_lane_permit(self).await
    }

    async fn runtime_with_spell_states(
        &self,
    ) -> (
        impl DerefMut<Target = ChannelRuntimeV1>,
        tokio::sync::MutexGuard<'_, ChannelSpellStates>,
    ) {
        ComposedFreshAdmission::runtime_with_spell_states(self).await
    }

    fn owner_now(&self) -> SemanticTimeMicros {
        ComposedFreshAdmission::owner_now(self)
    }

    fn bundle_map(&self) -> Option<&BundleMap> {
        ComposedFreshAdmission::bundle_map(self)
    }

    fn movement_cells(&self) -> &NativeEntryMovementCells {
        ComposedFreshAdmission::movement_cells(self)
    }

    fn monster_turn_facts_due(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
    ) -> Option<MonsterTurnFactsRequest> {
        ComposedFreshAdmission::monster_turn_facts_due(self, runtime, states, room, native)
    }

    async fn load_monster_turn_facts(
        &self,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
        request: MonsterTurnFactsRequest,
    ) {
        ComposedFreshAdmission::load_monster_turn_facts(self, room, native, request).await;
    }

    fn callback_content(&self) -> &[Callback] {
        ComposedFreshAdmission::callback_content(self)
    }

    async fn refresh_quest_session(&self, session: GameSessionId, insert: bool) {
        ComposedFreshAdmission::refresh_quest_session(self, session, insert).await;
    }

    fn schedule_quest_refresh(&self, session: GameSessionId) {
        ComposedFreshAdmission::schedule_quest_refresh(self, session);
    }

    fn recover_quest_progress_notice(
        &self,
        session: GameSessionId,
        receipt: &CommittedQuestTransition,
    ) {
        ComposedFreshAdmission::recover_quest_progress_notice(self, session, receipt);
    }

    fn spawn_quest_creatures(
        &self,
        runtime: &mut ChannelRuntimeV1,
        origin: MovementLocalPosition,
        keys: &[&str],
    ) -> Vec<ExactActorRef> {
        ComposedFreshAdmission::spawn_quest_creatures(self, runtime, origin, keys)
    }

    async fn deliver_grizzly_reward(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
    ) -> Option<UseDisposition> {
        ComposedFreshAdmission::deliver_grizzly_reward(self, actor, command).await
    }

    async fn reconcile_newhaven_travel(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<TravelOutcome> {
        ComposedFreshAdmission::reconcile_newhaven_travel(self, actor, session).await
    }

    fn bind_use_receipt_owner(&self, command: UseCommand, receipt: Option<UseReceipt>) -> bool {
        ComposedFreshAdmission::bind_use_receipt_owner(self, command, receipt)
    }

    async fn receipt_controller_current(&self, admitted: AdmittedSession) -> bool {
        super::weapon_proficiency_receipt::receipt_controller_current(self, admitted).await
    }

    fn mark_house_command(
        &self,
        command: CommandRef,
        fence: CurrentCharacterItemFence,
        receipt: HouseCommandReceipt,
    ) {
        ComposedFreshAdmission::mark_house_command(self, command, fence, receipt);
    }

    fn source_house_id(&self, key: &str) -> Option<u32> {
        super::house_query::source_house_id(key)
    }

    fn hireling_actor_bindings(
        runtime: &ChannelRuntimeV1,
        observer: ExactActorRef,
        session: GameSessionId,
    ) -> Option<Reply> {
        ComposedFreshAdmission::hireling_actor_bindings(runtime, observer, session)
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn newhaven_talk(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: NpcTalkIntent,
    ) -> NpcTalkOutcome {
        self.npc().newhaven_talk(actor, command, intent).await
    }

    pub(super) async fn emit_npc_voices(&self, cycle: &mut NpcVoiceCycle, now_us: u64) {
        self.npc().emit_npc_voices(cycle, now_us).await
    }

    pub(super) async fn prepare_quest_npc_resume(&self, admitted: &AdmittedSession) -> bool {
        self.npc().prepare_quest_npc_resume(admitted).await
    }

    pub(super) async fn prepare_grizzly_npc_resume(&self, admitted: &AdmittedSession) -> bool {
        self.npc().prepare_grizzly_npc_resume(admitted).await
    }

    pub(super) async fn prepare_quest_dialogue_resume(&self, session: GameSessionId) -> bool {
        self.npc().prepare_quest_dialogue_resume(session).await
    }

    pub(super) async fn follow_npc_session(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        shown: Option<EntityRef>,
    ) -> Option<NpcUpdate> {
        self.npc().follow_npc_session(actor, session, shown).await
    }

    #[cfg(test)]
    pub(super) fn has_pending_paid_confirmation(
        &self,
        command: UseCommand,
        intent: &NpcTalkIntent,
        context: &(u64, u64, String),
        received_at: SemanticTimeMicros,
    ) -> bool {
        self.npc()
            .has_pending_paid_confirmation(command, intent, context, received_at)
    }
}

pub(super) async fn recover_bank_talk(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    original: &NpcTalkIntent,
) -> Option<NpcTalkOutcome> {
    oteryn_gameplay_dispatch_npc::gameplay_transport::npc_command::recover_bank_talk(
        &admission.npc(),
        actor,
        command,
        original,
    )
    .await
}

#[cfg(test)]
pub(super) async fn resume_bank_talk(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
) -> Option<NpcTalkOutcome> {
    oteryn_gameplay_dispatch_npc::gameplay_transport::npc_command::resume_bank_talk(
        &admission.npc(),
        actor,
        command,
    )
    .await
}

#[cfg(test)]
pub(super) async fn npc_bank_talk(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: NpcTalkIntent,
    received_at: SemanticTimeMicros,
) -> NpcTalkOutcome {
    oteryn_gameplay_dispatch_npc::gameplay_transport::npc_command::npc_bank_talk(
        &admission.npc(),
        actor,
        command,
        intent,
        received_at,
    )
    .await
}

pub(super) async fn resume_npc_talk(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
) -> Option<NpcTalkOutcome> {
    oteryn_gameplay_dispatch_npc::gameplay_transport::npc_command::resume_npc_talk(
        &admission.npc(),
        actor,
        command,
    )
    .await
}

pub(super) async fn resume_coin_exchange(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
) -> Option<NpcTalkOutcome> {
    oteryn_gameplay_dispatch_npc::gameplay_transport::npc_command::resume_coin_exchange(
        &admission.npc(),
        actor,
        command,
    )
    .await
}

pub(super) mod catalogue {
    pub(in crate::gameplay_transport) mod teleport {
        use crate::durability::npc_travel::PendingArrival;
        use crate::foundation::ExactActorRef;
        use crate::gameplay_transport::ComposedFreshAdmission;
        use crate::gameplay_transport::npc_travel::TravelCapture;
        pub use oteryn_gameplay_dispatch_npc::gameplay_transport::npc_command::catalogue::teleport::DepartureProof;

        pub(in crate::gameplay_transport) async fn commit(
            admission: &ComposedFreshAdmission<'_, '_, '_>,
            actor: ExactActorRef,
            fence: crate::durability::character_progression::CurrentCharacterGameplayFence,
            proof: DepartureProof,
            arrival: PendingArrival,
            capture: &TravelCapture,
        ) -> Option<
            Result<
                Option<PendingArrival>,
                crate::durability::character_progression::CharacterProgressionError,
            >,
        > {
            oteryn_gameplay_dispatch_npc::gameplay_transport::npc_command::catalogue::teleport::commit(&admission.npc(), actor, fence, proof, arrival, capture).await
        }
    }
}

pub(super) mod hireling_services {
    use super::NpcTalkOutcome;
    use crate::foundation::ExactActorRef;
    use crate::gameplay_transport::ComposedFreshAdmission;
    use crate::gameplay_transport::connection::UseCommand;
    #[cfg(test)]
    pub use oteryn_gameplay_dispatch_npc::gameplay_transport::npc_command::hireling_services::PURCHASE_ACK_LOST;
    #[cfg(test)]
    use oteryn_protocol_oteryn::npc_service::NpcTalkIntent;

    pub(in crate::gameplay_transport) async fn stash_access(
        admission: &ComposedFreshAdmission<'_, '_, '_>,
        actor: ExactActorRef,
        command: UseCommand,
    ) -> Result<Option<[u8; 16]>, crate::durability::DurabilityError> {
        oteryn_gameplay_dispatch_npc::gameplay_transport::npc_command::hireling_services::stash_access(&admission.npc(), actor, command).await
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn resume(
        admission: &ComposedFreshAdmission<'_, '_, '_>,
        command: UseCommand,
        intent: &NpcTalkIntent,
    ) -> Option<NpcTalkOutcome> {
        oteryn_gameplay_dispatch_npc::gameplay_transport::npc_command::hireling_services::resume(
            &admission.npc(),
            command,
            intent,
        )
        .await
    }
}

pub(super) mod jimmy {
    use crate::foundation::ChannelRuntimeV1;
    use crate::gameplay_transport::ComposedFreshAdmission;
    pub use oteryn_gameplay_dispatch_npc::gameplay_transport::npc_command::jimmy::remaining;
    use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;

    pub(in crate::gameplay_transport) fn greet(
        admission: &ComposedFreshAdmission<'_, '_, '_>,
        runtime: &mut ChannelRuntimeV1,
        remaining: usize,
    ) -> Result<&'static str, NpcIntentDisposition> {
        oteryn_gameplay_dispatch_npc::gameplay_transport::npc_command::jimmy::greet(
            &admission.npc(),
            runtime,
            remaining,
        )
    }
}

pub(super) mod reward_callbacks {
    use crate::foundation::{ExactActorRef, GameSessionId};
    use crate::gameplay_transport::ComposedFreshAdmission;
    #[cfg(test)]
    pub use oteryn_gameplay_dispatch_npc::gameplay_transport::npc_command::reward_callbacks::{
        dice, fixture_rafzan_resume,
    };
    use oteryn_protocol_oteryn::npc_service::NpcTalkIntent;

    pub(in crate::gameplay_transport) async fn local_iriana_greeting(
        admission: &ComposedFreshAdmission<'_, '_, '_>,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        joined: u64,
        intent: NpcTalkIntent,
    ) -> Result<Option<Vec<String>>, ()> {
        oteryn_gameplay_dispatch_npc::gameplay_transport::npc_command::reward_callbacks::local_iriana_greeting(&admission.npc(), actor, session, command_id, joined, intent).await
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic, reason = "test fixtures")]
#[path = "npc_command_tests.rs"]
mod tests;
