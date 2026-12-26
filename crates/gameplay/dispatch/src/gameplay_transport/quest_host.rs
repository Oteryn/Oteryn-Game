//! Gives `oteryn-gameplay-dispatch-quests` what it needs from the composed admission.
use crate::content::item_ref::ItemDefinitionIndex;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::{DurabilityError, HolderBusy};
use crate::durability::character_equipment::EquipmentSnapshot;
use crate::durability::item_loop_move::HouseMoveBinding;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::quest_world_callback::QuestWorldContext;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId, MovementLocalPosition};
use crate::map::WorldBase;
use crate::map::boot::BundleMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{AdmittedSession, UseCommand, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_move::{LoopMove, LoopMoveResult};
use oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::LoopGroundOverlay;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scripts::{Running, Turn};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::timed_encounter::shared_trial::Run;
use oteryn_gameplay_dispatch_quests::gameplay_transport::boss_activity::BossActivityResult;
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::QuestToolUse;
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::gathering::Member;
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::scene_items::{PreparedSceneItems, SceneItem};
use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::scripts::{BossWaits, Guards};
use oteryn_gameplay_quests::quest::quest_scripts::Script;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Gathering, Position};
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
use std::sync::Arc;
use super::ComposedFreshAdmission;
use oteryn_gameplay_dispatch_quests::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;

impl<'a, 'f, 's> ComposedFreshAdmission<'a, 'f, 's> {
    pub(super) fn quests(&self) -> QuestOwner<'_, 'a, 'f, 's, Self> {
        QuestOwner(Hosted {
            owners: self,
            host: self,
        })
    }
}

// A method that calls one of the same name calls the inherent one.
impl QuestHost for ComposedFreshAdmission<'_, '_, '_> {
    fn admits(
        &self,
        map: &BundleMap,
        arg2: Guards<'_, '_>,
        turn: &Turn,
        script: &Script,
        waits: &BossWaits,
    ) -> bool {
        ComposedFreshAdmission::admits(self, map, arg2, turn, script, waits)
    }

    async fn boss_activity_start(
        &self,
        admitted: AdmittedSession,
        id: u64,
        payload: &[u8],
    ) -> BossActivityResult {
        ComposedFreshAdmission::boss_activity_start(self, admitted, id, payload).await
    }

    fn callback_content(&self) -> &[Callback] {
        ComposedFreshAdmission::callback_content(self)
    }

    fn has_pending_quest_callback(&self, session: GameSessionId) -> bool {
        ComposedFreshAdmission::has_pending_quest_callback(self, session)
    }

    async fn loop_ground(
        &self,
        base: &Arc<WorldBase>,
        index: Option<&ItemDefinitionIndex>,
    ) -> Option<Arc<LoopGroundOverlay>> {
        super::loop_move::loop_ground(self, base, index).await
    }

    async fn move_gathering(&self, map: &BundleMap, gathering: &Gathering, members: &[Member]) {
        ComposedFreshAdmission::move_gathering(self, map, gathering, members).await;
    }

    async fn move_loop_item_with_house_capacity(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        request: LoopMove,
        house_capacity_v2: bool,
        binding: Option<HouseMoveBinding<'_>>,
        equipped_slot: Option<u8>,
    ) -> LoopMoveResult {
        super::loop_move::move_loop_item_with_house_capacity(
            self,
            actor,
            command,
            request,
            house_capacity_v2,
            binding,
            equipped_slot,
        )
        .await
    }

    fn optional_spell_lane_permit(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<SpellLanePermit>> + Send + '_>>
    {
        ComposedFreshAdmission::optional_spell_lane_permit(self)
    }

    fn play(&self, arg1: Guards<'_, '_>, map: &BundleMap, running: Running) {
        ComposedFreshAdmission::play(self, arg1, map, running);
    }

    async fn prepare_scene_item_batch(
        &self,
        map: &BundleMap,
        native_state: &NativeGameplayState,
        index: &ItemDefinitionIndex,
        command: UseCommand,
        key: u64,
        fence: CurrentCharacterItemFence,
        context: &QuestWorldContext,
        items: Vec<SceneItem>,
        checked_drop: bool,
        close: bool,
    ) -> Result<PreparedSceneItems, UseDisposition> {
        ComposedFreshAdmission::prepare_scene_item_batch(
            self,
            map,
            native_state,
            index,
            command,
            key,
            fence,
            context,
            items,
            checked_drop,
            close,
        )
        .await
    }

    async fn refresh_quest_session(&self, session: GameSessionId, insert: bool) {
        ComposedFreshAdmission::refresh_quest_session(self, session, insert).await;
    }

    fn relocate_trial_players(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        map: &BundleMap,
        run: &Run,
        destination: Position,
    ) -> bool {
        ComposedFreshAdmission::relocate_trial_players(self, runtime, states, map, run, destination)
    }

    async fn run_own_scripts(
        &self,
        arg1: (ExactActorRef, GameSessionId),
        command: CommandRef,
        scripts: &[&'static Script],
    ) {
        ComposedFreshAdmission::run_own_scripts(self, arg1, command, scripts).await;
    }

    fn schedule_quest_refresh(&self, session: GameSessionId) {
        ComposedFreshAdmission::schedule_quest_refresh(self, session);
    }

    async fn settle_scripts(&self, callback: &str, turn: &Turn, result: UseDisposition) {
        ComposedFreshAdmission::settle_scripts(self, callback, turn, result).await;
    }

    fn sparkle(
        &self,
        runtime: &mut ChannelRuntimeV1,
        position: MovementLocalPosition,
        now_ms: u64,
    ) -> bool {
        super::primal_pods::sparkle(self, runtime, position, now_ms)
    }

    fn spawn(
        &self,
        runtime: &mut ChannelRuntimeV1,
        position: MovementLocalPosition,
        now_ms: u64,
    ) -> bool {
        super::primal_pods::spawn(self, runtime, position, now_ms)
    }

    async fn special_movement_policy(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<Option<bool>, HolderBusy> {
        ComposedFreshAdmission::special_movement_policy(self, permit, actor, session).await
    }

    fn spell_lane_permit(
        &self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<SpellLanePermit, DurabilityError>> + Send + '_>,
    > {
        ComposedFreshAdmission::spell_lane_permit(self)
    }

    async fn start_use(
        &self,
        actor: ExactActorRef,
        command: &UseCommand,
        at: Position,
        starts: &'static str,
    ) -> UseOutcome {
        ComposedFreshAdmission::start_use(self, actor, command, at, starts).await
    }

    fn tick(&self, runtime: &mut ChannelRuntimeV1, now_ms: u64) {
        super::primal_pods::tick(self, runtime, now_ms);
    }

    async fn use_quest_callback(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        map: &BundleMap,
        target: &WorldObjectTarget,
    ) -> Option<UseOutcome> {
        ComposedFreshAdmission::use_quest_callback(self, actor, command, map, target).await
    }

    async fn use_quest_callback_with_tool(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        map: &BundleMap,
        target: &WorldObjectTarget,
        tool_use: QuestToolUse<'_>,
    ) -> Option<UseOutcome> {
        ComposedFreshAdmission::use_quest_callback_with_tool(
            self, actor, command, map, target, tool_use,
        )
        .await
    }

    fn walkable(&self, runtime: &ChannelRuntimeV1, at: MovementLocalPosition) -> bool {
        super::arena_match::walkable(self, runtime, at)
    }

    async fn worn_equipment(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<EquipmentSnapshot> {
        ComposedFreshAdmission::worn_equipment(self, actor, session).await
    }
}
