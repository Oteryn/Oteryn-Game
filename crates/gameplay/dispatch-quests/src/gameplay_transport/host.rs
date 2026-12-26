//! What the quest features use from the rest of the transport.

use crate::content::item_ref::ItemDefinitionIndex;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::{DurabilityError, HolderBusy};
use crate::durability::character_equipment::EquipmentSnapshot;
use crate::durability::item_loop_move::HouseMoveBinding;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::quest_world_callback::QuestWorldContext;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId, MovementLocalPosition};
use crate::gameplay_transport::boss_activity::BossActivityResult;
use crate::gameplay_transport::quest_callbacks::QuestToolUse;
use crate::gameplay_transport::quest_callbacks::gathering::Member;
use crate::gameplay_transport::quest_callbacks::scene_items::{PreparedSceneItems, SceneItem};
use crate::gameplay_transport::quest_callbacks::scripts::{BossWaits, Guards};
use crate::map::WorldBase;
use crate::map::boot::BundleMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{AdmittedSession, UseCommand, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_move::{LoopMove, LoopMoveResult};
use oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::LoopGroundOverlay;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scripts::{Running, Turn};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::timed_encounter::shared_trial::Run;
use oteryn_gameplay_quests::quest::quest_scripts::Script;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Gathering, Position};
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
use std::sync::Arc;
use std::future::Future;
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;

/// The owners of one admission as the quest features use them.
pub struct QuestOwner<'o, 'a, 'f, 's, H>(pub Hosted<'o, 'a, 'f, 's, H>);

impl<'o, 'a, 'f, 's, H> std::ops::Deref for QuestOwner<'o, 'a, 'f, 's, H> {
    type Target = Hosted<'o, 'a, 'f, 's, H>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// What the quest features need from the composed admission. The dispatch implements it.
pub trait QuestHost: Sync {
    fn admits(
        &self,
        map: &BundleMap,
        arg2: Guards<'_, '_>,
        turn: &Turn,
        script: &Script,
        waits: &BossWaits,
    ) -> bool;

    fn boss_activity_start(
        &self,
        admitted: AdmittedSession,
        id: u64,
        payload: &[u8],
    ) -> impl Future<Output = BossActivityResult>;

    fn callback_content(&self) -> &[Callback];

    fn has_pending_quest_callback(&self, session: GameSessionId) -> bool;

    fn loop_ground(
        &self,
        base: &Arc<WorldBase>,
        index: Option<&ItemDefinitionIndex>,
    ) -> impl Future<Output = Option<Arc<LoopGroundOverlay>>>;

    fn move_gathering(
        &self,
        map: &BundleMap,
        gathering: &Gathering,
        members: &[Member],
    ) -> impl Future<Output = ()>;

    fn move_loop_item_with_house_capacity(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        request: LoopMove,
        house_capacity_v2: bool,
        binding: Option<HouseMoveBinding<'_>>,
        equipped_slot: Option<u8>,
    ) -> impl Future<Output = LoopMoveResult>;

    fn optional_spell_lane_permit(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<SpellLanePermit>> + Send + '_>>;

    fn play(&self, arg1: Guards<'_, '_>, map: &BundleMap, running: Running);

    #[allow(clippy::too_many_arguments)]
    fn prepare_scene_item_batch(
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
    ) -> impl Future<Output = Result<PreparedSceneItems, UseDisposition>>;

    fn refresh_quest_session(
        &self,
        session: GameSessionId,
        insert: bool,
    ) -> impl Future<Output = ()>;

    fn relocate_trial_players(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        map: &BundleMap,
        run: &Run,
        destination: Position,
    ) -> bool;

    fn run_own_scripts(
        &self,
        arg1: (ExactActorRef, GameSessionId),
        command: CommandRef,
        scripts: &[&'static Script],
    ) -> impl Future<Output = ()>;

    fn schedule_quest_refresh(&self, session: GameSessionId);

    fn settle_scripts(
        &self,
        callback: &str,
        turn: &Turn,
        result: UseDisposition,
    ) -> impl Future<Output = ()>;

    fn sparkle(
        &self,
        runtime: &mut ChannelRuntimeV1,
        position: MovementLocalPosition,
        now_ms: u64,
    ) -> bool;

    fn spawn(
        &self,
        runtime: &mut ChannelRuntimeV1,
        position: MovementLocalPosition,
        now_ms: u64,
    ) -> bool;

    fn special_movement_policy(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = Result<Option<bool>, HolderBusy>>;

    fn spell_lane_permit(
        &self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<SpellLanePermit, DurabilityError>> + Send + '_>,
    >;

    fn start_use(
        &self,
        actor: ExactActorRef,
        command: &UseCommand,
        at: Position,
        starts: &'static str,
    ) -> impl Future<Output = UseOutcome>;

    fn tick(&self, runtime: &mut ChannelRuntimeV1, now_ms: u64);

    fn use_quest_callback(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        map: &BundleMap,
        target: &WorldObjectTarget,
    ) -> impl Future<Output = Option<UseOutcome>>;

    fn use_quest_callback_with_tool(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        map: &BundleMap,
        target: &WorldObjectTarget,
        tool_use: QuestToolUse<'_>,
    ) -> impl Future<Output = Option<UseOutcome>>;

    fn walkable(&self, runtime: &ChannelRuntimeV1, at: MovementLocalPosition) -> bool;

    fn worn_equipment(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> impl Future<Output = Option<EquipmentSnapshot>>;
}
