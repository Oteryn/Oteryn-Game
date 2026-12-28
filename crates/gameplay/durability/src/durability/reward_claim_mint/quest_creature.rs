//! Sealed exact actor and corpse admission for a carried quest tool.
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::quest_state::{QuestCause, QuestTransitionRequest};
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ChannelRuntimeV1, CommandRef, ExactActorRef};
use oteryn_protocol_oteryn::world_object::{MapUseTarget, UseIntent};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

#[derive(Clone, Copy)]
pub struct QuestCreatureRequest<'a> {
    pub actor: ExactActorRef,
    pub fence: CurrentCharacterGameplayFence,
    pub command: CommandRef,
    pub callback: &'a oteryn_gameplay_quests::quest::reward_callbacks::RewardCallback,
    pub intent: &'a UseIntent,
}

mod capture;
mod reservation;
pub use reservation::{QuestParticipantReservation, ReservedQuestCreature};
#[derive(Clone, Copy)]
enum Target<'runtime> {
    FreshCorpse,
    Live {
        entity: EntityRef,
        actor: ExactActorRef,
        npc_epoch: Option<u64>,
    },
    Corpse {
        item: [u8; 16],
        position: [i32; 3],
        permit: &'runtime SpellLanePermit,
    },
}

/// A live-target proof cannot escape the runtime owner turn that observed it.
///
/// ```compile_fail
/// use oteryn_gameplay_durability::durability::{
///     reward_claim_mint::quest_creature::QuestCreatureUseProof,
///     character_progression::CurrentCharacterGameplayFence,
/// };
/// use oteryn_gameplay_entities::{ChannelRuntimeV1, ExactActorRef, CommandRef};
/// use oteryn_gameplay_quests::quest::reward_callbacks::RewardCallback;
/// use oteryn_protocol_oteryn::world_object::{MapUseTarget, UseIntent};
/// fn escape(runtime: ChannelRuntimeV1, actor: ExactActorRef,
///     fence: CurrentCharacterGameplayFence, command: CommandRef,
///     callback: &RewardCallback, intent: &UseIntent) -> impl std::fmt::Debug + 'static {
///     QuestCreatureUseProof::read_current(&runtime, actor, fence, command, callback, intent)
///         .expect("current target")
/// }
/// ```
mod corpse;
pub use corpse::QuestCorpseOperand;

/// A live target proof binds the complete decoded tool intent and borrows its
/// runtime owner until the quest commit ends.
/// Mutating or releasing that owner while retaining the proof is forbidden.
///
/// ```compile_fail
/// use oteryn_gameplay_durability::durability::reward_claim_mint::quest_creature::QuestCreatureUseProof;
/// let _requires_owner = |runtime: &mut _, actor, fence, command, callback, intent| {
///     let proof = QuestCreatureUseProof::read_current(runtime, actor, fence, command, callback, intent);
///     fn change_runtime<T>(_: &mut T) {}
///     change_runtime(runtime);
///     drop(proof);
/// };
/// ```
pub struct QuestCreatureUseProof<'runtime> {
    _runtime: std::marker::PhantomData<&'runtime ChannelRuntimeV1>,
    fence: CurrentCharacterGameplayFence,
    command: CommandRef,
    callback: String,
    key: Option<String>,
    self_target: Option<oteryn_gameplay_quests::quest::reward_callbacks::SelfTarget>,
    target: Target<'runtime>,
    intent: UseIntent,
    corpse: Option<corpse::CorpseUse<'runtime>>,
    corpse_outcome: std::sync::OnceLock<(u8, crate::durability::spell_items_abi::SpellItemCell)>,
}
impl std::fmt::Debug for QuestCreatureUseProof<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("QuestCreatureUseProof")
            .field("command", &self.command)
            .field("callback", &self.callback)
            .finish_non_exhaustive()
    }
}

impl<'runtime> QuestCreatureUseProof<'runtime> {
    pub fn read_current(
        runtime: &'runtime ChannelRuntimeV1,
        actor: ExactActorRef,
        fence: CurrentCharacterGameplayFence,
        command: CommandRef,
        callback: &oteryn_gameplay_quests::quest::reward_callbacks::RewardCallback,
        intent: &UseIntent,
    ) -> Option<Self> {
        Self::snapshot_read_current(runtime, actor, fence, command, callback, intent)
    }
    fn snapshot_read_current(
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        fence: CurrentCharacterGameplayFence,
        command: CommandRef,
        callback: &oteryn_gameplay_quests::quest::reward_callbacks::RewardCallback,
        intent: &UseIntent,
    ) -> Option<Self> {
        if callback.corpse_target.is_some() || callback.fresh_corpse {
            return None;
        }
        let key = callback.creature_target.as_ref();
        let target = intent.use_with?;
        let lease = runtime
            .bound_attacker_lease(actor, fence.game_session_id)
            .ok()?;
        if actor.runtime_scope() != fence.runtime_scope
            || lease.character_id().as_bytes() != fence.character_id.as_bytes()
            || lease.generation() != fence.character_lease_generation
            || command.game_session_id() != fence.game_session_id
        {
            return None;
        }
        let own = runtime.read_actor_position(actor).ok()?.position();
        if let Some(area) = &callback.self_target {
            let visible = runtime.visible_players_and_npcs();
            let player = visible.players.iter().find(|p| p.actor == actor)?;
            if player.actor.placement_identity() != target.identity
                || player.generation != target.generation
                || !area.contains(own.x, own.y, own.floor)
                || key.is_some()
            {
                return None;
            }
            return Some(Self {
                _runtime: std::marker::PhantomData,
                fence,
                command,
                callback: callback.key.clone(),
                key: None,
                self_target: Some(area.clone()),
                target: Target::Live {
                    entity: target,
                    actor,
                    npc_epoch: None,
                },
                intent: intent.clone(),
                corpse: None,
                corpse_outcome: Default::default(),
            });
        }
        let key = key?;
        let visible = runtime.visible_entities();
        let (subject, npc_epoch) = if let Some(npc) = callback.npc_tool_target() {
            let actor = visible
                .npcs
                .iter()
                .find(|c| {
                    c.actor.placement_identity() == target.identity
                        && c.generation == target.generation
                        && runtime.npc_key(c.actor) == Some(npc)
                })?
                .actor;
            (actor, Some(runtime.world_change_cycles()?.0))
        } else {
            let actor = visible
                .creatures
                .iter()
                .find(|c| {
                    c.actor.placement_identity() == target.identity
                        && c.generation == target.generation
                })?
                .actor;
            let summoned = callback.driven_out.as_ref().is_some_and(|out| out.summoned);
            runtime
                .check_quest_capture_subject(actor, key, summoned)
                .ok()?;
            (actor, None)
        };
        let at = runtime
            .read_movement_actor_position(subject)
            .ok()?
            .position();
        if at.floor != own.floor || at.x.abs_diff(own.x) > 1 || at.y.abs_diff(own.y) > 1 {
            return None;
        }
        Some(Self {
            _runtime: std::marker::PhantomData,
            fence,
            command,
            callback: callback.key.clone(),
            key: Some(key.clone()),
            self_target: None,
            intent: intent.clone(),
            corpse: None,
            corpse_outcome: Default::default(),
            target: Target::Live {
                entity: target,
                actor: subject,
                npc_epoch,
            },
        })
    }
    /// Exact handle observed in the retained runtime turn; used after a committed capture.
    pub fn target_actor(&self) -> Option<ExactActorRef> {
        match self.target {
            Target::Live { actor, .. } => Some(actor),
            Target::Corpse { .. } | Target::FreshCorpse => None,
        }
    }

    /// NPC escort admission seals a current source snapshot before the SQL turn.
    pub fn into_npc_snapshot(self) -> Option<QuestCreatureUseProof<'static>> {
        self.npc_epoch()?;
        Some(QuestCreatureUseProof {
            _runtime: std::marker::PhantomData,
            fence: self.fence,
            command: self.command,
            callback: self.callback,
            key: self.key,
            self_target: self.self_target,
            target: match self.target {
                Target::Live {
                    entity,
                    actor,
                    npc_epoch,
                } => Target::Live {
                    entity,
                    actor,
                    npc_epoch,
                },
                _ => return None,
            },
            intent: self.intent,
            corpse: None,
            corpse_outcome: Default::default(),
        })
    }

    pub(super) fn npc_epoch(&self) -> Option<u64> {
        match self.target {
            Target::Live { npc_epoch, .. } => npc_epoch,
            _ => None,
        }
    }

    pub(super) fn corpse(&self) -> Option<([u8; 16], [i32; 3], &SpellLanePermit)> {
        match self.target {
            Target::Corpse {
                item,
                position,
                permit,
            } => Some((item, position, permit)),
            Target::Live { .. } | Target::FreshCorpse => None,
        }
    }

    pub(super) fn stage_corpse_outcome(
        &self,
        draw: u8,
        cell: crate::durability::spell_items_abi::SpellItemCell,
    ) -> Result<(), crate::durability::DurabilityError> {
        self.corpse_outcome
            .set((draw, cell))
            .map_err(|_| crate::durability::DurabilityError::InvalidStoredState)
    }

    /// Use only after a fresh committed transition. Refusal and replay never
    /// authorize Channel effects.
    pub fn staged_corpse_outcome(
        &self,
    ) -> Option<(u8, crate::durability::spell_items_abi::SpellItemCell)> {
        self.corpse_outcome.get().copied()
    }

    /// Issued by the selected-ground owner after resolving its Item handle.
    /// Position is read from the leased actor under this same runtime turn.
    #[allow(clippy::too_many_arguments)]
    pub fn read_current_corpse(
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        fence: CurrentCharacterGameplayFence,
        command: CommandRef,
        callback: &oteryn_gameplay_quests::quest::reward_callbacks::RewardCallback,
        intent: &UseIntent,
        corpse: [u8; 16],
        permit: &'runtime SpellLanePermit,
    ) -> Option<Self> {
        Self::snapshot_read_current_corpse(
            runtime,
            QuestCreatureRequest {
                actor,
                fence,
                command,
                callback,
                intent,
            },
            corpse,
            permit,
        )
    }
    fn snapshot_read_current_corpse(
        runtime: &ChannelRuntimeV1,
        request: QuestCreatureRequest<'_>,
        corpse: [u8; 16],
        permit: &'runtime SpellLanePermit,
    ) -> Option<Self> {
        let QuestCreatureRequest {
            actor,
            fence,
            command,
            callback,
            intent,
        } = request;
        let at = runtime.read_actor_position(actor).ok()?.position();
        // The durable corpse sample records actor positions in map coordinates.
        let position = [at.x, at.y, -i32::from(at.floor)];
        callback.corpse_target.as_ref()?;
        let key = callback.creature_target.as_ref()?;
        let lease = runtime
            .bound_attacker_lease(actor, fence.game_session_id)
            .ok()?;
        if callback.capture_creature
            || permit.check_scope(fence.runtime_scope).is_err()
            || corpse == [0; 16]
            || actor.runtime_scope() != fence.runtime_scope
            || lease.character_id().as_bytes() != fence.character_id.as_bytes()
            || lease.generation() != fence.character_lease_generation
            || command.game_session_id() != fence.game_session_id
            || intent.use_with.is_some()
            || intent.use_with_position.is_some()
            || !matches!(intent.use_with_map_item, Some(MapUseTarget::Item(_)))
        {
            return None;
        }
        Some(Self {
            _runtime: std::marker::PhantomData,
            fence,
            command,
            callback: callback.key.clone(),
            key: Some(key.clone()),
            self_target: None,
            intent: intent.clone(),
            corpse: None,
            corpse_outcome: Default::default(),
            target: Target::Corpse {
                item: corpse,
                position,
                permit,
            },
        })
    }
    /// Exact server actor checked by the live runtime owner. Capture retirement
    /// can retain this identity instead of reconstructing it from a client handle.
    /// The proof still borrows that runtime; this accessor grants no mutation.
    pub fn live_target(&self) -> Option<ExactActorRef> {
        self.target_actor()
    }

    pub(super) fn permits(
        &self,
        fence: CurrentCharacterGameplayFence,
        request: &QuestTransitionRequest,
        callback: &oteryn_gameplay_quests::quest::reward_callbacks::RewardCallback,
        carried: &super::QuestCarriedUse,
    ) -> bool {
        self.corpse.is_none()
            && self.fence.item_fence() == fence.item_fence()
            && request.cause == QuestCause::Command(self.command)
            && request.transition_key == self.callback
            && self.key == callback.creature_target
            && self.self_target == callback.self_target
            && oteryn_protocol_oteryn::world_object::decode_use_intent_target(
                &[
                    oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
                    oteryn_protocol_oteryn::world_object::CAPABILITY_ITEM_USE_V1,
                    oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
                ],
                &carried.intent,
            )
            .is_ok_and(|intent| {
                intent == self.intent
                    && intent.use_with_position.is_none()
                    && match self.target {
                        Target::FreshCorpse => false,
                        Target::Live { entity, .. } => {
                            intent.use_with == Some(entity) && intent.use_with_map_item.is_none()
                        }
                        Target::Corpse { .. } => {
                            intent.use_with.is_none()
                                && matches!(intent.use_with_map_item, Some(MapUseTarget::Item(_)))
                        }
                    }
            })
    }
}
