//! Registers the trade of `oteryn-gameplay-dispatch-trade` and gives it the owners it needs.
use super::actor_spell::ChannelSpellStates;
use super::channel_journal::ChannelJournal;
use super::connection::{AdmissionRefusal, AdmittedSession, UseCommand};
use super::container_view::ContainerViewState;
use super::container_view::refresh::refresh;
use super::item_move::observe_inventory;
use super::item_ref_admission::visible_corpses_near;
use super::item_view::{ItemKey, ItemViewDelta, SessionItemView};
use super::owner_copy::{Part, Whose};
use super::world_spatial::{
    ActorPosition, ChannelEntities, ChannelEntity, SessionVisibility, VisibleKind,
};
use super::{AdmissionRetryBudget, ComposedFreshAdmission};
use crate::domain::CharacterId;
use crate::durability::CheckoutResult;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{
    ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId, MovementLocalPosition,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::player_trade::TradeBook;
use oteryn_gameplay_dispatch_core::gameplay_transport::player_trade::entity;
pub(super) use oteryn_gameplay_dispatch_trade::gameplay_transport::player_trade::CheckError;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_trade::gameplay_transport::player_trade::preflight;
use oteryn_gameplay_dispatch_trade::gameplay_transport::player_trade::{
    TradeHost, TradeOwner, TradeSpellStates,
};
use oteryn_protocol_oteryn::player_trade::{Intent, ResultCode, State};
use oteryn_protocol_oteryn::world_spatial::StepDirection;
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::ops::Deref;
use std::sync::Arc;

macro_rules! authority_methods {
    () => {
        fn player_trade_open(&self, _admitted: $crate::gameplay_transport::connection::AdmittedSession) -> impl std::future::Future<Output=Option<()>> { async { None } }
        fn player_trade_command(&self, _admitted: $crate::gameplay_transport::connection::AdmittedSession, _id: u64, _intent: oteryn_protocol_oteryn::player_trade::Intent, _item: Option<$crate::gameplay_transport::item_view::ItemKey>) -> impl std::future::Future<Output=Option<oteryn_protocol_oteryn::player_trade::ResultCode>> { async { Some(oteryn_protocol_oteryn::player_trade::ResultCode::Rejected) } }
        fn player_trade_observation(&self, _session: $crate::foundation::GameSessionId) -> impl std::future::Future<Output=Option<(u64, oteryn_protocol_oteryn::player_trade::State, bool)>> { async { None } }
        fn player_trade_inventory(&self, _admitted: $crate::gameplay_transport::connection::AdmittedSession, _view: &mut $crate::gameplay_transport::item_view::SessionItemView, _containers: Option<&mut $crate::gameplay_transport::container_view::ContainerViewState>) -> impl std::future::Future<Output=Option<Vec<$crate::gameplay_transport::item_view::ItemViewDelta>>> { async { None } }
        fn player_trade_item_available(&self, _actor: $crate::foundation::ExactActorRef, _command: $crate::gameplay_transport::connection::UseCommand, _item: Option<$crate::gameplay_transport::item_view::ItemKey>) -> impl std::future::Future<Output=Option<bool>> { async { Some(true) } }
        fn player_trade_source_closed(&self, _admitted: $crate::gameplay_transport::connection::AdmittedSession, _source: $crate::gameplay_transport::item_view::ItemKey) -> Option<()> { Some(()) }
        fn player_trade_terminalized(&self, _session: $crate::foundation::GameSessionId, _command: u64) {}
        fn player_trade_delivered(&self, _session: $crate::foundation::GameSessionId, _revision: u64) {}
        fn player_trade_disconnected(&self, _session: $crate::foundation::GameSessionId) {}
    };
}
pub(in crate::gameplay_transport) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn player_trade_open(
            &self,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
        ) -> Option<()> {
            self.trade_open(admitted).await
        }
        async fn player_trade_command(
            &self,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
            id: u64,
            intent: oteryn_protocol_oteryn::player_trade::Intent,
            item: Option<$crate::gameplay_transport::item_view::ItemKey>,
        ) -> Option<oteryn_protocol_oteryn::player_trade::ResultCode> {
            self.trade_command(admitted, id, intent, item).await
        }
        async fn player_trade_observation(
            &self,
            session: $crate::foundation::GameSessionId,
        ) -> Option<(u64, oteryn_protocol_oteryn::player_trade::State, bool)> {
            self.trade_observation(session).await
        }
        async fn player_trade_inventory(
            &self,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
            view: &mut $crate::gameplay_transport::item_view::SessionItemView,
            containers: Option<&mut $crate::gameplay_transport::container_view::ContainerViewState>,
        ) -> Option<Vec<$crate::gameplay_transport::item_view::ItemViewDelta>> {
            self.trade_inventory_deltas(admitted, view, containers)
                .await
        }
        async fn player_trade_item_available(
            &self,
            actor: $crate::foundation::ExactActorRef,
            command: $crate::gameplay_transport::connection::UseCommand,
            item: Option<$crate::gameplay_transport::item_view::ItemKey>,
        ) -> Option<bool> {
            self.trade_item_available(actor, command, item).await
        }
        fn player_trade_source_closed(
            &self,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
            source: $crate::gameplay_transport::item_view::ItemKey,
        ) -> Option<()> {
            self.trade_source_closed(admitted, source)
        }
        fn player_trade_terminalized(
            &self,
            session: $crate::foundation::GameSessionId,
            command: u64,
        ) {
            self.states.player_trades.terminalized(session, command);
        }
        fn player_trade_delivered(
            &self,
            session: $crate::foundation::GameSessionId,
            revision: u64,
        ) {
            self.trade_delivered(session, revision);
        }
        fn player_trade_disconnected(&self, session: $crate::foundation::GameSessionId) {
            self.states.player_trades.cancel(session);
        }
    };
}
pub(in crate::gameplay_transport) use composed_methods;

/// More than any visibility rule reaches from either of two traders.
const TRADE_VIEW_REACH: u16 = 34;

/// The held lock of the spell states.
struct LockedSpellStates<'a>(tokio::sync::MutexGuard<'a, ChannelSpellStates>);

impl TradeSpellStates for LockedSpellStates<'_> {
    fn current_cooldown_transport(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        generation: u64,
    ) -> bool {
        self.0
            .current_cooldown_transport(actor, session, generation)
    }

    fn has_pending_spell_commit(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        self.0.has_pending_spell_commit(actor, session)
    }

    fn is_dead(&self, actor: ExactActorRef) -> bool {
        self.0.is_dead(actor)
    }
}

// A method that calls one of the same name calls the inherent one.
impl TradeHost for ComposedFreshAdmission<'_, '_, '_> {
    fn trades(&self) -> &TradeBook {
        &self.states.player_trades
    }

    fn owner_now(&self) -> SemanticTimeMicros {
        ComposedFreshAdmission::owner_now(self)
    }

    async fn lock_spell_states(&self) -> impl TradeSpellStates {
        LockedSpellStates(self.states.spell_states.lock().await)
    }

    fn try_spell_states(&self) -> Option<impl TradeSpellStates> {
        self.states
            .spell_states
            .try_lock()
            .ok()
            .map(LockedSpellStates)
    }

    async fn runtime_with_spell_states(
        &self,
    ) -> (impl Deref<Target = ChannelRuntimeV1>, impl TradeSpellStates) {
        let (runtime, states) = ComposedFreshAdmission::runtime_with_spell_states(self).await;
        (runtime, LockedSpellStates(states))
    }

    async fn try_spell_lane_permit(&self) -> CheckoutResult<SpellLanePermit> {
        ComposedFreshAdmission::try_spell_lane_permit(self).await
    }

    fn journal(&self) -> Option<&Arc<ChannelJournal>> {
        self.states.journal.get()
    }

    fn command_pending(&self, command: CommandRef) -> bool {
        self.states.command_ingress.pending(command)
    }

    fn complete_trade(&self, command: CommandRef, code: ResultCode) -> Option<()> {
        self.states.command_ingress.complete_trade(command, code)
    }

    fn worn_writing(&self, character: CharacterId) -> impl Send {
        self.states
            .owner_copies
            .writing(Whose::Character(*character.as_bytes()), Part::Worn)
    }

    fn source_boss_publishing(&self, session: GameSessionId) -> bool {
        ComposedFreshAdmission::source_boss_publishing(self, session)
    }

    async fn speaker_name(
        &self,
        session: GameSessionId,
        budget: &AdmissionRetryBudget<'_>,
    ) -> Result<String, AdmissionRefusal> {
        Ok(self.chat_speaker_name_with_budget(session, budget).await?.0)
    }

    fn shown_to_each_other(
        &self,
        runtime: &ChannelRuntimeV1,
        actors: [ExactActorRef; 2],
        from: MovementLocalPosition,
    ) -> bool {
        // Use the same bounded interest selection as domain 1, including its 256-result cut.
        // The two stand at most two tiles apart, so one place holds what either sees.
        let visible = runtime.visible_entities_near(from, TRADE_VIEW_REACH);
        let entities = visible
            .players
            .iter()
            .map(|e| (VisibleKind::Player, e))
            .chain(visible.creatures.iter().map(|e| (VisibleKind::Creature, e)))
            .chain(visible.npcs.iter().map(|e| (VisibleKind::Npc, e)))
            .map(|(kind, e)| ChannelEntity {
                source_icons:
                    oteryn_protocol_oteryn::world_spatial_entities::NativeCreatureIcons::default(),
                motion: None,
                display_name: None,
                health_percent: 100,
                direction: match runtime
                    .read_actor_position(e.actor)
                    .ok()
                    .and_then(|at| at.facing())
                {
                    Some(crate::foundation::MovementFacing::North) => StepDirection::North,
                    Some(crate::foundation::MovementFacing::East) => StepDirection::East,
                    Some(crate::foundation::MovementFacing::West) => StepDirection::West,
                    Some(crate::foundation::MovementFacing::South) | None => StepDirection::South,
                },
                kind,
                identity: e.actor.placement_identity(),
                generation: e.generation,
                position: ActorPosition {
                    x: e.position.x,
                    y: e.position.y,
                    floor: e.position.floor,
                },
                revision: e.revision,
            })
            .chain(visible_corpses_near(
                runtime,
                self.active_generation,
                from,
                TRADE_VIEW_REACH,
            ))
            .collect::<Vec<_>>();
        for side in 0..2 {
            let channel = ChannelEntities {
                observer: actors[side].placement_identity(),
                content_generation: runtime.content_pin().client_artifact_digest(),
                entities: entities.clone(),
                lights: Default::default(),
                observed_at_ms: ComposedFreshAdmission::owner_now(self).get() / 1000,
            };
            let mut view = SessionVisibility::default();
            if view.snapshot(&channel, &mut |_| Ok(())).is_err()
                || !view.shows(entity(actors[1 - side]))
            {
                return false;
            }
        }
        true
    }
}

type InspectionTradeItem = ([u8; 16], TypedDefinitionRef, u32);

impl<'a, 'f, 's> ComposedFreshAdmission<'a, 'f, 's> {
    fn trading(&self) -> TradeOwner<'_, 'a, 'f, 's, Self> {
        TradeOwner(Hosted {
            owners: self,
            host: self,
        })
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn trade_open(
        &self,
        admitted: AdmittedSession,
    ) -> Option<()> {
        self.trading().trade_open(admitted).await
    }

    pub(in crate::gameplay_transport) async fn trade_command(
        &self,
        admitted: AdmittedSession,
        id: u64,
        intent: Intent,
        item: Option<ItemKey>,
    ) -> Option<ResultCode> {
        self.trading()
            .trade_command(admitted, id, intent, item)
            .await
    }

    pub(in crate::gameplay_transport) fn trade_snapshot(
        &self,
        admitted: AdmittedSession,
    ) -> Option<(u64, State, bool)> {
        self.trading().trade_snapshot(admitted)
    }

    pub(in crate::gameplay_transport) async fn trade_observation(
        &self,
        session: GameSessionId,
    ) -> Option<(u64, State, bool)> {
        self.trading().trade_observation(session).await
    }

    pub(in crate::gameplay_transport) async fn trade_item_available(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        item: Option<ItemKey>,
    ) -> Option<bool> {
        self.trading()
            .trade_item_available(actor, command, item)
            .await
    }

    pub(in crate::gameplay_transport) fn trade_source_closed(
        &self,
        admitted: AdmittedSession,
        source: ItemKey,
    ) -> Option<()> {
        self.trading().trade_source_closed(admitted, source)
    }

    pub(in crate::gameplay_transport) fn trade_delivered(
        &self,
        session: GameSessionId,
        revision: u64,
    ) {
        self.trading().trade_delivered(session, revision);
    }

    /// Every physical lane acquisition reconciles a parked trade before new work.
    pub(in crate::gameplay_transport) async fn resolve_player_trades(
        &self,
        permit: &SpellLanePermit,
    ) -> Result<(), crate::durability::DurabilityError> {
        self.trading().resolve_player_trades(permit).await
    }

    pub(in crate::gameplay_transport) async fn inspection_trade_item_once(
        &self,
        admitted: AdmittedSession,
        id: u64,
        counter: bool,
        index: u8,
    ) -> Result<InspectionTradeItem, CheckError> {
        self.trading()
            .inspection_trade_item_once(admitted, id, counter, index)
            .await
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn inspection_trade_item(
        &self,
        admitted: AdmittedSession,
        id: u64,
        counter: bool,
        index: u8,
    ) -> Option<InspectionTradeItem> {
        self.trading()
            .inspection_trade_item(admitted, id, counter, index)
            .await
    }

    pub(in crate::gameplay_transport) async fn trade_inventory_deltas(
        &self,
        admitted: AdmittedSession,
        view: &mut SessionItemView,
        containers: Option<&mut ContainerViewState>,
    ) -> Option<Vec<ItemViewDelta>> {
        let _permit = self.optional_spell_lane_permit().await?;
        let actor = admitted.runtime_actor?;
        let inventory = observe_inventory(self, actor, admitted.game_session_id, view).await?;
        let mut deltas: Vec<_> = view
            .inventory_committed(inventory)
            .ok()?
            .into_iter()
            .collect();
        if let Some(containers) = containers {
            deltas.extend(
                refresh(self, actor, Some(admitted), containers, view)
                    .await
                    .ok()?,
            );
        }
        Some(deltas)
    }
}
