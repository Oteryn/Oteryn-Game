//! One gameplay connection. The transport decodes bounded Foundation frames and
//! hands the validated bootstrap to the owning admission authority; it never
//! decides admission itself and fails closed for every message it does not own.

pub(super) mod appearance_change;
mod authority;
#[cfg(test)]
pub(super) use authority::{HOUSE_MOVE_PROBE_BUSY, TRANSFER_GUARD_BARRIER, TransferGuard};

pub use super::item_look::LookReply;
pub use authority::{AchievementNoticeObservation, DepotObservation, FreshAdmissionAuthority};
mod gameplay_idle;
pub(super) mod join_recovery;
pub use gameplay_idle::GameplayIdlePolicy;
#[cfg(test)]
pub use gameplay_idle::GameplayIdleState;
use join_recovery::{UnpublishedJoin, join_published, join_requires_recovery};
mod moved_step;
#[cfg(test)]
pub(super) use serve::check_mana_publication_while_spell_lane_is_held;
#[cfg(test)]
pub(super) use serve::{
    ItemUseContention, regression_item_use_with_busy_holder, regression_world_use_with_busy_holder,
};
mod routing;
pub(super) use routing::receipt::original_wire;
#[cfg(test)]
pub(super) async fn route_wheel_gift_status_for_test(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> Option<(crate::foundation::CommandStatus, Vec<u8>)> {
    let command = oteryn_protocol_oteryn::ClientCommandView {
        command_id: admitted.continuity.next_command_id,
        command_type:
            oteryn_protocol_oteryn::wheel_presentation::COMMAND_TYPE_WHEEL_GIFT_OF_LIFE_STATUS,
        payload: &[],
    };
    match routing::wheel_presentation::route(owner, admitted, command)
        .await
        .ok()?
    {
        routing::Dispatch::Reply(status, payload) => Some((status, payload)),
        _ => None,
    }
}

#[cfg(test)]
pub(super) async fn test_analyser_route(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
    view: &mut super::party_command::SessionPartyView,
) -> Option<Vec<u8>> {
    let reply = if command.command_type
        == oteryn_protocol_oteryn::analyser_catalogue::COMMAND_TYPE_ANALYSER_NPC_PRICES
    {
        routing::analyser_catalogue::route(owner, admitted, command).await
    } else {
        routing::analyser_party::route(owner, admitted, command, view).await
    };
    match reply {
        routing::Dispatch::Reply(crate::foundation::CommandStatus::Accepted, payload) => {
            Some(payload)
        }
        _ => None,
    }
}

#[cfg(test)]
pub(super) async fn test_world_object_use_route(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    command_id: u64,
    target: &oteryn_protocol_oteryn::world_object::WorldObjectTarget,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    use oteryn_protocol_oteryn::{ClientCommandView, world_object as wire};
    let actor = admitted.runtime_actor.ok_or("positioned actor")?;
    let payload = wire::encode_use_intent(target).map_err(|error| format!("{error:?}"))?;
    let command = ClientCommandView {
        command_id,
        command_type: wire::COMMAND_TYPE_USE_INTENT,
        payload: &payload,
    };
    // USE routing binds its wire to the reserved command, as the serving ingress does.
    let sequence = command_id.checked_sub(1).ok_or("command id")?;
    admitted.continuity.next_command_id = command_id;
    admitted.continuity.server_sequence = sequence;
    let mut stream =
        super::session_ingress::SessionCommandStream::open(owner.session_commands(), &admitted)
            .ok_or("world-object USE ingress")?;
    if !matches!(
        stream.begin_command(command, &admitted, sequence, false),
        Ok(super::session_ingress::CommandAction::Execute)
    ) {
        return Err("reserve world-object USE".into());
    }
    let reply = match routing::use_item::route(
        owner,
        actor,
        &mut admitted,
        command,
        &mut None,
        &mut None,
        &None,
    )
    .await
    {
        Ok(Dispatch::Reply(crate::foundation::CommandStatus::Accepted, payload)) => payload,
        Ok(Dispatch::Use(outcome)) => {
            wire::encode_use_result(outcome.disposition).map_err(|error| format!("{error:?}"))?
        }
        _ => return Err("missing world-object USE outcome".into()),
    };
    let result = oteryn_protocol_oteryn::encode_command_result(
        admitted.continuity.connection_generation,
        command_id,
        command_id,
        crate::foundation::CommandStatus::Accepted,
        &reply,
    )
    .map_err(|error| format!("{error:?}"))?;
    stream
        .terminalize(command_id, &result)
        .ok_or("retain world-object USE outcome")?;
    Ok(reply)
}

#[cfg(test)]
pub(super) async fn test_npc_shop_route(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
) -> Option<(crate::foundation::CommandStatus, Vec<u8>)> {
    let actor = admitted.runtime_actor?;
    match routing::npc_shop::route(owner, actor, admitted, command, &mut None).await? {
        routing::Dispatch::NpcShop(status, payload, _, _)
        | routing::Dispatch::Reply(status, payload) => Some((status, payload)),
        _ => None,
    }
}

#[cfg(test)]
pub(super) async fn test_use_frame(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    frame: &[u8],
    items: &mut Option<SessionItemView>,
) -> Option<UseOutcome> {
    let command = crate::foundation::decode_wire_envelope(frame)
        .ok()?
        .client_command(admitted.continuity.connection_generation)
        .ok()?;
    if command.command_type != oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT {
        return None;
    }
    let actor = admitted.runtime_actor?;
    match routing::use_item::route(owner, actor, admitted, command, items, &mut None, &None).await {
        Ok(routing::Dispatch::Use(outcome)) => Some(outcome),
        _ => None,
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
pub(super) async fn test_use_container_frame<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &mut AdmittedSession,
    frame: &[u8],
    items: &mut Option<SessionItemView>,
    views: &mut Option<ContainerViewState>,
) -> Option<(OpenDecision, Option<super::item_view::ItemViewDelta>)> {
    let command = crate::foundation::decode_wire_envelope(frame)
        .ok()?
        .client_command(admitted.continuity.connection_generation)
        .ok()?;
    let actor = admitted.runtime_actor?;
    match routing::use_item::route(authority, actor, admitted, command, items, views, &None).await {
        Ok(Dispatch::UseItem(decision, delta)) => Some((decision, delta)),
        _ => None,
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
pub(super) async fn test_move_with_container_views<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &mut AdmittedSession,
    items: &mut SessionItemView,
    views: &mut ContainerViewState,
    direction: StepDirection,
) -> Option<()> {
    let actor = admitted.runtime_actor?;
    let moved = regression_routed_step(authority, *admitted, actor, direction)
        .await
        .ok()?
        .moved_to?;
    let generation = admitted.continuity.connection_generation;
    let mut appearances = SessionAppearance::new(admitted.continuity.selected_capabilities);
    moved_step_frames(
        &mut tokio::io::sink(),
        authority,
        actor,
        admitted,
        None,
        Some(items),
        Some(views),
        None,
        generation,
        &mut 0,
        &mut 1,
        &mut appearances,
        moved,
    )
    .await
    .ok()
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
pub(super) async fn test_container_seek_frame<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &mut AdmittedSession,
    frame: &[u8],
    items: SessionItemView,
    views: ContainerViewState,
) -> Option<crate::foundation::CommandStatus> {
    let command = crate::foundation::decode_wire_envelope(frame)
        .ok()?
        .client_command(admitted.continuity.connection_generation)
        .ok()?;
    let actor = admitted.runtime_actor?;
    match routing::container_view::route(
        authority,
        actor,
        admitted,
        command,
        &mut Some(views),
        &mut Some(items),
    )
    .await?
    {
        Dispatch::Reply(status, _) => Some(status),
        Dispatch::ContainerPage(..) => Some(crate::foundation::CommandStatus::Accepted),
        _ => None,
    }
}

pub(super) mod serve;
use crate::gameplay_transport::item_move::CorpsePickupError;
use routing::Dispatch;
#[cfg(feature = "qualification-clock")]
pub(super) use serve::step_clock_trace;
#[cfg(test)]
pub(in crate::gameplay_transport) use serve::{
    melee_tick_test, regression_grizzly_step_capacity, regression_routed_step_with_wait,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ParkWake {
    Paced,
    Turn,
    Expired,
}

impl ParkWake {
    /// Start the execution budget at dequeue. A holder retry keeps its queue cutoff.
    fn command_timing(
        self,
        received_at: tokio::time::Instant,
        retry_until: tokio::time::Instant,
        budget: std::time::Duration,
    ) -> (tokio::time::Instant, tokio::time::Instant) {
        let now = tokio::time::Instant::now();
        match self {
            Self::Paced => (now, now + budget),
            Self::Turn => (now, retry_until),
            Self::Expired => (received_at, retry_until),
        }
    }
}

const PARK_RESERVE: std::time::Duration = std::time::Duration::from_millis(250);

async fn wait_parked(
    root: Option<&crate::durability::DurabilityRoot>,
    waiter: Option<&crate::durability::HolderWaiter>,
    earliest: tokio::time::Instant,
    deadline: tokio::time::Instant,
) -> ParkWake {
    wait_parked_until(root, waiter, earliest, deadline - PARK_RESERVE).await
}

async fn wait_parked_until(
    root: Option<&crate::durability::DurabilityRoot>,
    waiter: Option<&crate::durability::HolderWaiter>,
    earliest: tokio::time::Instant,
    expires: tokio::time::Instant,
) -> ParkWake {
    let latest = (earliest + super::RECONCILE_BACKOFF).min(expires);
    if let (Some(root), Some(waiter)) = (root, waiter) {
        if !root.wait_parked_turn(waiter, earliest, latest).await {
            let _ = tokio::time::timeout_at(latest, root.await_ready()).await;
            tokio::time::sleep_until(earliest.min(latest)).await;
        }
    } else {
        tokio::time::sleep_until(earliest.min(expires)).await;
    }
    if tokio::time::Instant::now() < expires {
        ParkWake::Turn
    } else {
        ParkWake::Expired
    }
}

/// Drive the actual STEP router with a production admission snapshot in dispatch regressions.
#[cfg(test)]
pub(in crate::gameplay_transport) async fn regression_routed_step<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: AdmittedSession,
    actor: ExactActorRef,
    direction: StepDirection,
) -> Result<StepOutcome, &'static str> {
    regression_routed_step_with_wait(authority, admitted, actor, direction)
        .await
        .map(|(outcome, _)| outcome)
}

#[path = "newhaven_travel_transport.rs"]
mod newhaven_travel_transport;
#[path = "server_save_countdown_transport.rs"]
mod server_save_countdown_transport;
#[path = "tutorial_notices_transport.rs"]
mod tutorial_notices_transport;
#[path = "zones_nologout_transport.rs"]
mod zones_nologout_transport;
use crate::durability::item_transfer::{
    CommittedItemTransfer, CurrentCharacterItemFence, ItemTransferError, ItemTransferOutcome,
};
#[cfg(test)]
use crate::foundation::{AuthenticatedTransportRefV1, ChannelId, CharacterId};
use crate::foundation::{
    ExactActorRef, FoundationProtocolError, GameSessionId, MessageType, ServerResumeAcceptedValue,
    WorldId, decode_wire_envelope, encode_protocol_error, encode_protocol_error_with_trace,
};
#[cfg(test)]
pub(super) use zones_nologout_transport::emit_notification as emit_test_server_notification;
#[cfg(test)]
pub(super) use zones_nologout_transport::{
    drain as test_drain_server_notices, emit_notification as test_emit_server_notice,
};
pub(super) mod fast_reconnect_exchange;
mod item_use_view_refresh;
pub(in crate::gameplay_transport) use item_use_view_refresh::refresh_newhaven_inventory;

use appearance_change::SessionAppearance;
use moved_step::moved_step_frames;
use std::future::Future;
use tokio::io::{AsyncRead, AsyncWrite};

#[cfg(test)]
tokio::task_local! {
    pub(super) static AFTER_COMMAND_INPUT_GUARDS: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

fn connection_trace() -> Option<[u8; 16]> {
    CONNECTION_TRACE
        .try_with(|context| context.enabled.get().then_some(context.trace))
        .ok()
        .flatten()
}

fn enable_connection_trace() {
    let _ = CONNECTION_TRACE.try_with(|context| context.enabled.set(true));
}

use super::actor_spell::{
    ActorVitals, DELTA_TYPE_ACTOR_VITALS_V1, SNAPSHOT_TYPE_ACTOR_VITALS_V1,
    STATE_DOMAIN_ACTOR_VITALS, SpellCastDisposition, SpellCastIntent, SpellCastOutcome,
    encode_actor_vitals, encode_spell_cast_result,
};
use super::attack::COMBAT_REFRESH;
#[cfg(test)]
use super::attack::CombatContinuity;
use super::capabilities::{
    CAPABILITY_ITEM_LOOK_V1, OfferedCapability, PRODUCTION_OFFERED_CAPABILITIES,
    SelectedCapabilities, with_weather_offer,
};
use super::chat_intent::CHAT_REFRESH;
use super::container_view::{ContainerObservation, ContainerPlan, ContainerViewState, PendingOpen};
use super::highscores::HighscoresReply;
use super::input_gate::InputPermit;
#[cfg(test)]
use super::item_look::LookWindow;
use super::item_move::{
    self, EquipmentMove, EquipmentMoveRefusal, EquipmentMoveResult, ItemMoveStep, LoopMove,
    LoopMoveRefusal, LoopMoveResult,
};
#[cfg(test)]
use super::item_view::ItemViewContinuity;
use super::item_view::{
    CloseTrigger, InventoryItems, ItemKey, ItemTargetObservation, ItemViewDelta, OpenDecision,
    SessionItemView, ViewItem,
};
use super::npc_command::{NpcContinuity, NpcTalkOutcome, NpcUpdate};
use super::npc_trade_command::NpcTradeStep;
use super::tcp_tls::{FrameReader, read_frame, write_frame, write_frame_with_progress};
use super::world_map::{MapUpdate, MapViewError, SessionMapView};
use super::world_spatial::{
    CAPABILITY_WORLD_SPATIAL_ENTITIES, COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, ChannelEntities,
    ChannelEntity, DELTA_TYPE_WORLD_SPATIAL_V1, EntityLights, SNAPSHOT_TYPE_WORLD_SPATIAL_V1,
    STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY, SessionVisibility, StepDirection, StepDisposition,
    VisibilityUpdate, VisibleKind, WorldSpatialEntity, WorldSpatialError, WorldSpatialObservation,
    decode_step_intent_selected, encode_step_outcome, encode_visibility_delta_lit,
    encode_visibility_snapshot_lit, encode_world_spatial, moved_step_wait_ms,
    step_wait_receipts_enabled, too_early_step_wait_ms,
};
use crate::achievement_catalogue::AccountAchievementsRequest;
use crate::chat::EGRESS_MAX_LINES;
use crate::foundation::{
    CommandStatus, DomainSnapshot, encode_command_protocol_error, encode_command_result,
    encode_liveness_probe, encode_single_chunk_snapshot, encode_state_delta,
};
use crate::movement::pacing::StepPacer;
use crate::world_clock::{
    DEFAULT_WORLD_CLOCK_EPOCH_UTC_MS, WorldClockDeltaPacer, WorldClockSource,
};
use crate::world_weather::WorldWeatherSource;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::logout::LogoutReply;
use oteryn_protocol_oteryn::account_achievements::decode_account_achievements_query;
#[cfg(test)]
use oteryn_protocol_oteryn::achievement_notices::AchievementEarned;
use oteryn_protocol_oteryn::achievement_notices::{
    AchievementWatermark, CAPABILITY_ACHIEVEMENT_NOTICES_V1, DELTA_TYPE_ACHIEVEMENT_EARNED_V1,
    SNAPSHOT_TYPE_ACHIEVEMENT_NOTICES_V1, STATE_DOMAIN_ACCOUNT_ACHIEVEMENT_NOTICES,
    encode_achievement_earned, encode_achievement_notices_snapshot,
};
use oteryn_protocol_oteryn::attack::{
    ActorCombatState, AttackIntentDisposition, ChaseMode, FightModes,
    SNAPSHOT_TYPE_ACTOR_COMBAT_STATE_V1, STATE_DOMAIN_ACTOR_COMBAT_STATE,
    decode_attack_target_intent, decode_fight_modes_intent, encode_attack_intent_result,
};
use oteryn_protocol_oteryn::bed::{
    BedSleepIntent, COMMAND_TYPE_BED_SLEEP_INTENT, decode_bed_sleep_intent,
};
use oteryn_protocol_oteryn::chat::{
    ChatIntent, ChatIntentResult, ChatLine, ChatRoomSet, DELTA_TYPE_CHAT_LINE_V1,
    DELTA_TYPE_CHAT_ROOMS_V1, STATE_DOMAIN_CHAT, encode_chat_intent_result, encode_chat_line,
    encode_chat_rooms,
};
use oteryn_protocol_oteryn::container_tree::CAPABILITY_CONTAINER_TREE_V1;
use oteryn_protocol_oteryn::container_tree::{
    ContainerViewOutcome, STATE_DOMAIN_CONTAINER_VIEWS, decode_container_view_intent,
    encode_container_view_result,
};
use oteryn_protocol_oteryn::encode_command_error_result;
use oteryn_protocol_oteryn::encode_snapshot;
use oteryn_protocol_oteryn::highscores::{HighscoresQuery, decode_highscores_query};
use oteryn_protocol_oteryn::item_look::{
    ItemLookRefusal, ItemLookResult, ItemLookSelection, ItemLookTarget,
    decode_item_look_intent_for, encode_item_look_result_for, known_creature_generation,
};
use oteryn_protocol_oteryn::item_view::{
    CAPABILITY_ITEM_EQUIP_DROP_V1, EquipmentSlot, ItemMoveOutcome, ItemMoveSelection,
    STATE_DOMAIN_CHARACTER_INVENTORY, encode_item_move_result_for,
};
use oteryn_protocol_oteryn::logout::{
    COMMAND_TYPE_LOGOUT_INTENT, LogoutResult, decode_logout_intent, encode_logout_result,
};
use oteryn_protocol_oteryn::npc_service::{
    DELTA_TYPE_NPC_TRADE_WINDOW_V1, NpcConversation, NpcIntentDisposition, NpcTalkIntent,
    NpcTradeWindow, SNAPSHOT_TYPE_NPC_CONVERSATION_V1, SNAPSHOT_TYPE_NPC_TRADE_WINDOW_V1,
    STATE_DOMAIN_NPC_CONVERSATION, STATE_DOMAIN_NPC_TRADE_WINDOW, decode_npc_talk_intent,
    encode_npc_conversation, encode_npc_intent_result, encode_npc_trade_window,
};
use oteryn_protocol_oteryn::quest_log::{
    DELTA_TYPE_QUEST_LOG_V1, SNAPSHOT_TYPE_QUEST_LOG_V1, STATE_DOMAIN_QUEST_LOG,
    decode_quest_log_query,
};
use oteryn_protocol_oteryn::world_clock::{
    CAPABILITY_WORLD_LIGHT_V1, DELTA_TYPE_WORLD_CLOCK_V1, SNAPSHOT_TYPE_WORLD_CLOCK_V1,
    STATE_DOMAIN_WORLD_CLOCK, WorldClock, encode_world_clock,
};
use oteryn_protocol_oteryn::world_map::STATE_DOMAIN_WORLD_MAP_VIEW;
use oteryn_protocol_oteryn::world_object::{
    CAPABILITY_ITEM_USE_V1, CAPABILITY_RUNE_USE_V1, CAPABILITY_WORLD_INTERACTION_V1,
    DELTA_TYPE_WORLD_OBJECT_OVERLAY_V1, SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
    STATE_DOMAIN_WORLD_OBJECT_OVERLAY, UseDisposition, UseIntent, UseTarget,
    WorldObjectOverlayEntry, decode_use_intent_target, encode_use_result,
    encode_world_object_overlay_delta, encode_world_object_overlay_snapshot,
};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef as WireEntityRef;
use oteryn_protocol_oteryn::world_weather::{
    CAPABILITY_WORLD_WEATHER_V1, DELTA_TYPE_WORLD_WEATHER_V1, SNAPSHOT_TYPE_WORLD_WEATHER_V1,
    STATE_DOMAIN_WORLD_WEATHER, WorldWeather, encode_world_weather,
};
#[cfg(test)]
use quest_log::QuestLogContinuity;
use quest_log::{QUEST_LOG_REFRESH, QuestLogDomain, QuestLogObservation, QuestLogState};

// QUEST-LOG-WIRE-1: domain 16 and command type 22, a child of the connection that serves them.
#[path = "quest_log.rs"]
pub mod quest_log;

/// Foundation schema revision served by this build (FND-02 v1 contract).
pub const SERVER_SCHEMA_REVISION: u32 = 1;

/// N8: the one pre-admission refusal frame is written and flushed within this bound, or dropped.
const ADMISSION_REFUSAL_WRITE_BOUND: std::time::Duration = std::time::Duration::from_secs(2);

/// DEFLAKE-2: the closed-schema operator line of a silent fresh-admission or resume refusal.
/// It names the refusal kind alone, never a session, account, character or transport.
#[cfg(test)]
pub(super) fn admission_refused_event(refusal: AdmissionRefusal) -> Option<&'static str> {
    match refusal {
        AdmissionRefusal::Unavailable => Some("event=admission_refused kind=unavailable"),
        AdmissionRefusal::Rejected | AdmissionRefusal::PremiumRequired(_) => {
            Some("event=admission_refused kind=rejected")
        }
        _ => None,
    }
}

pub(super) fn report_admission_refusal(refusal: AdmissionRefusal) {
    let (kind, reason) = match refusal {
        AdmissionRefusal::PremiumRequired(_) | AdmissionRefusal::Rejected => ("rejected", None),
        AdmissionRefusal::ChannelSwitch(status) => {
            use oteryn_protocol_oteryn::channel_switch::SwitchLock;
            (
                match status.lock {
                    SwitchLock::ChannelFull => "channel_full",
                    SwitchLock::Cooldown => "channel_cooldown",
                    SwitchLock::Combat => "channel_combat",
                    SwitchLock::Skull => "channel_skull",
                    SwitchLock::Transition => "channel_transition",
                    _ => "channel_locked",
                },
                None,
            )
        }
        AdmissionRefusal::Unavailable => ("unavailable", None),
        AdmissionRefusal::Classified(_) => ("classified", refusal.protocol_error()),
        AdmissionRefusal::PostgresHolderUnavailable { .. } => {
            ("unavailable", refusal.protocol_error())
        }
        AdmissionRefusal::Queued(_) => ("queued", None),
        AdmissionRefusal::RecoveryCapabilityRequired => ("recovery_capability", None),
    };
    let trace = diagnostic_connection_trace().map(super::format_connection_trace);
    let mut line = oteryn_error_codes::Line::new(
        oteryn_error_codes::Level::Warn,
        "admission",
        "admission_refused",
    )
    .field("kind", oteryn_error_codes::FieldValue::Token(kind));
    if let Some(error) = reason {
        line = line.field(
            "reason_code",
            oteryn_error_codes::FieldValue::U64(u64::from(error.code())),
        );
    }
    if let Some(trace) = trace.as_deref() {
        line = line.trace(trace);
    }
    oteryn_error_codes::emit("oteryn-game-server", &line);
}

/// SPEED-1: the one early step a connection holds, as its frame, until its pacing clock is due.
/// The frame then runs through the ordinary path: its CommandId is still the next one, because
/// no result has been sent for it.
struct BufferedStep {
    frame: Vec<u8>,
    due: tokio::time::Instant,
    received_at: tokio::time::Instant,
    /// The holder queue cutoff. A pacing wake starts a new holder window.
    deadline: tokio::time::Instant,
    /// The existing durability holder queue position retained while this command is parked.
    holder_waiter: Option<crate::durability::HolderWaiter>,
    write: super::WriteState,
    admission: Box<serve::FrameAdmission>,
    paced: bool,
    /// The buffered frame is a STEP whose ingress reservation must be released on EOF.
    /// This is independent of `paced`: holder parking did not consume a pacing turn.
    eof_recovery: bool,
}

/// SPEED-1: frames read while a step waits in the buffer are held, in order, until its result;
/// at most the FND-02 outstanding-command window. Reading pauses while it is full.
pub(super) const MAX_FRAMES_HELD_BEHIND_A_BUFFERED_STEP: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LivenessEnd {
    /// `missed_limit` consecutive probes went unanswered.
    ControlLost,
    /// Probe IDs never wrap; exhaustion ends this transport generation (FND-02 §17).
    ProbesExhausted,
}

/// Server-authoritative probe/ack state: only the receipt of the current probe's ack at this
/// server counts; a late ack of an older probe restores nothing.
#[derive(Debug, Clone, Copy)]
struct Liveness {
    missed_limit: u32,
    last_sent: u64,
    awaiting: Option<u64>,
    missed: u32,
    /// Last probe sent on this socket before the current scope.
    scope_start: u64,
    previous: Option<PreviousScope>,
}

/// The scope this socket served just before the current one. Its probes are numbered after
/// `after`, up to and including the current scope's `scope_start`.
#[derive(Debug, Clone, Copy)]
struct PreviousScope {
    generation: u64,
    after: u64,
}

impl Liveness {
    const fn new(policy: LivenessPolicy) -> Self {
        Self {
            missed_limit: policy.missed_limit,
            last_sent: 0,
            awaiting: None,
            missed: 0,
            scope_start: 0,
            previous: None,
        }
    }

    /// The state for the scope that follows on this socket; `generation` is the one the ended
    /// scope used. The probes keep counting: the ack of a probe sent just before the handoff
    /// may arrive after it. The misses count on too, so handoffs do not extend the time a
    /// silent client keeps control; the next tick counts a probe still unanswered here, once.
    fn handed_off(self, generation: u64) -> Self {
        Self {
            scope_start: self.last_sent,
            previous: Some(PreviousScope {
                generation,
                after: self.scope_start,
            }),
            ..self
        }
    }

    /// Whether `envelope` is the late ack of a probe that the immediately previous scope of
    /// this socket really sent, under that scope's generation. The caller drops it: it proves
    /// nothing about the current scope, neither life nor an applied sequence.
    fn answers_previous_scope(
        &self,
        envelope: &oteryn_protocol_oteryn::WireEnvelopeView<'_>,
    ) -> bool {
        self.previous.is_some_and(|scope| {
            envelope
                .liveness_ack(scope.generation)
                .is_ok_and(|ack| ack.probe_id > scope.after && ack.probe_id <= self.scope_start)
        })
    }

    /// One cadence tick: an unanswered previous probe is missed. Returns the next probe ID.
    fn tick(&mut self) -> Result<u64, LivenessEnd> {
        if self.awaiting.is_some() {
            self.missed = self.missed.saturating_add(1);
            if self.missed >= self.missed_limit {
                return Err(LivenessEnd::ControlLost);
            }
        }
        let next = self
            .last_sent
            .checked_add(1)
            .ok_or(LivenessEnd::ProbesExhausted)?;
        self.last_sent = next;
        self.awaiting = Some(next);
        Ok(next)
    }

    fn ack_applied<A: FreshAdmissionAuthority>(
        &mut self,
        authority: &A,
        admitted: &AdmittedSession,
        ack: oteryn_protocol_oteryn::LivenessAckView,
    ) -> Result<(), FoundationProtocolError> {
        self.ack(ack.probe_id)?;
        // The sequence of an ack from before the handoff counted another scope's frames.
        if ack.probe_id > self.scope_start
            && let Some(applied) = ack.last_applied_server_sequence
            && applied <= admitted.continuity.server_sequence
        {
            authority.npc_replies_acknowledged(admitted.game_session_id, applied);
        }
        Ok(())
    }

    /// An ack of a probe never sent is a protocol violation. One of a probe from before the
    /// handoff is no sign of life.
    fn ack(&mut self, probe_id: u64) -> Result<(), FoundationProtocolError> {
        if probe_id == 0 || probe_id > self.last_sent {
            return Err(FoundationProtocolError::InvalidWireIdentifier);
        }
        if probe_id > self.scope_start && self.awaiting == Some(probe_id) {
            self.awaiting = None;
            self.missed = 0;
        }
        Ok(())
    }
}

#[cfg(test)]
mod test_support;
#[cfg(test)]
pub use test_support::serve_connection;

fn fresh_acceptance_pending() -> bool {
    FRESH_CHANNEL_ACCEPTANCE
        .try_with(|acceptance| acceptance.borrow().is_some())
        .unwrap_or(false)
}

fn fresh_acceptance_frame() -> Option<Vec<u8>> {
    FRESH_CHANNEL_ACCEPTANCE
        .try_with(|acceptance| acceptance.borrow().clone())
        .ok()
        .flatten()
}

/// Decode the entry frame, obtain the owning authority's decision and, only on
/// commit, write `ServerAccepted`.
#[allow(
    clippy::result_large_err,
    reason = "one terminal end per connection; boxing would only add an allocation"
)]
#[cfg(test)]
pub async fn admit_frame<S, A, I>(
    stream: &mut S,
    frame: &[u8],
    authority: &A,
    identifiers: &I,
) -> Result<AdmittedSession, ConnectionEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
    I: ConnectionIdentifiers,
{
    let deadline =
        tokio::time::Instant::now() + crate::durability::DurabilityRoot::MAX_BOOT_PASS_DEADLINE;
    admit_frame_inner(stream, frame, authority, identifiers, deadline).await
}

#[allow(
    clippy::result_large_err,
    reason = "the terminal outcome carries the existing admitted connection for loss recovery"
)]
pub(super) async fn admit_frame_by<S, A, I>(
    stream: &mut S,
    frame: &[u8],
    authority: &A,
    identifiers: &I,
    deadline: tokio::time::Instant,
) -> Result<AdmittedSession, ConnectionEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
    I: ConnectionIdentifiers,
{
    // The listener nests this deadline scope inside connection tracing.
    let admission = Box::pin(admit_frame_inner(
        stream,
        frame,
        authority,
        identifiers,
        deadline,
    ));
    crate::durability::with_holder_deadline(deadline, admission).await
}

#[allow(
    clippy::result_large_err,
    reason = "the terminal outcome carries the existing admitted connection for loss recovery"
)]
async fn admit_frame_inner<S, A, I>(
    stream: &mut S,
    frame: &[u8],
    authority: &A,
    identifiers: &I,
    deadline: tokio::time::Instant,
) -> Result<AdmittedSession, ConnectionEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
    I: ConnectionIdentifiers,
{
    super::spectate_session::refuse_observer_bootstrap(stream, frame).await?;
    let envelope = match decode_wire_envelope(frame) {
        Ok(envelope) => envelope,
        Err(error) => return Err(reject(stream, error, 0).await),
    };
    let bootstrap = match envelope.message_type() {
        MessageType::ClientBootstrap => envelope.client_bootstrap(),
        MessageType::ClientResume => {
            let resume = match envelope.client_resume() {
                Ok(resume) => resume,
                Err(error) => return Err(reject(stream, error, 0).await),
            };
            let Some(transport) = identifiers.transport_ref() else {
                return Err(ConnectionEnd::ResumeUnavailable);
            };
            let attempt = ResumeAttempt {
                game_session_id: resume.game_session_id,
                recovery_material: resume.reconnect_material,
                transport,
                last_applied_server_sequence: resume.last_applied_server_sequence,
                supported_capabilities: resume.supported_capabilities,
            };
            let game_proof = super::game_reconnect_key::is_game_proof(resume.reconnect_material);
            let (resumed, fast_proof) = if game_proof {
                let mut progress = fast_reconnect_exchange::Progress::default();
                join_stage(
                    Some(deadline),
                    Box::pin(fast_reconnect_exchange::resume(
                        stream,
                        authority,
                        attempt,
                        deadline,
                        &mut progress,
                    )),
                )
                .await
                .map(|(result, proof)| {
                    // Decision A: the owner's leaf waits end at or after the join deadline with
                    // `Unavailable`; the peer still learns the exchange state it reached.
                    let expired = matches!(result, Err(AdmissionRefusal::Unavailable))
                        && tokio::time::Instant::now() >= deadline;
                    (
                        if expired {
                            Err(progress.timed_out())
                        } else {
                            result
                        },
                        proof,
                    )
                })
                .unwrap_or_else(|| (Err(progress.timed_out()), None))
            } else {
                (
                    join_stage(Some(deadline), Box::pin(authority.resume(attempt)))
                        .await
                        .unwrap_or(Err(AdmissionRefusal::Unavailable)),
                    None,
                )
            };
            if resumed.is_err()
                && let Some(committed) = join_recovery::committed_join()
            {
                return Err(join_unavailable(stream, committed, 0).await);
            }
            let resumed = match resumed {
                Ok(resumed) => resumed,
                Err(refusal) => {
                    let code = match refusal {
                        AdmissionRefusal::Classified(code) if game_proof => Some(code),
                        AdmissionRefusal::RecoveryCapabilityRequired => {
                            Some(FoundationProtocolError::RecoveryCapabilityRequired)
                        }
                        _ => None,
                    };
                    if let Some(code) = code {
                        let _ = bounded_leaf_wait(
                            None,
                            ADMISSION_REFUSAL_WRITE_BOUND,
                            send_error(stream, code, 0),
                        )
                        .await;
                        return Err(ConnectionEnd::AdmissionRefused(refusal));
                    }
                    report_admission_refusal(refusal);
                    return Err(ConnectionEnd::ResumeUnavailable);
                }
            };
            let continuity = resumed.continuity;
            // CAP-NEG-1: the resumed session keeps its original selection. The owning authority
            // refuses a resume that cannot keep it before committing; this never acknowledges one.
            if !continuity
                .selected_capabilities
                .resumable_with(resume.supported_capabilities)
            {
                return Err(ConnectionEnd::AdmittedThenDisconnected(resumed));
            }
            // A real activity receipt/current owner supplies the exact scope;
            // no House acknowledgement or unsolicited command result is used.
            let Ok(activity_scope) = crate::durability::with_holder_deadline(
                deadline,
                authority.activity_scope_snapshot(resumed),
            )
            .await
            else {
                super::operator_event(&format!(
                    "event=resume_bootstrap_failed phase=activity_scope code={}",
                    FoundationProtocolError::SessionJoinUnavailable.code()
                ));
                return Err(join_unavailable(stream, resumed, 0).await);
            };
            let proof = if game_proof {
                let Some(confirmation) = &fast_proof else {
                    return Err(join_unavailable(stream, resumed, 0).await);
                };
                Some(confirmation.material.clone())
            } else {
                let Some(proof) = optional_reconnect_proof(authority, resumed, deadline).await
                else {
                    return Err(join_unavailable(stream, resumed, 0).await);
                };
                proof
            };
            let Ok(accepted) =
                oteryn_protocol_oteryn::encode_server_resume_accepted_with_reconnect_material(
                    &ServerResumeAcceptedValue {
                        game_session_id: resumed.game_session_id,
                        connection_generation: continuity.connection_generation,
                        current_server_sequence: continuity.server_sequence,
                        next_command_id: continuity.next_command_id,
                        schema_revision: SERVER_SCHEMA_REVISION,
                        selected_capabilities: &continuity.selected_capabilities.to_vec(),
                    },
                    proof.as_deref(),
                )
            else {
                return Err(join_unavailable(stream, resumed, 0).await);
            };
            write_join_frame(stream, &accepted, resumed, 0).await?;
            if let Some(confirmation) = fast_proof {
                fast_reconnect_exchange::retain_acceptance(confirmation, resumed, accepted);
            }
            let generation = continuity.connection_generation;
            let Ok(house_ack) = crate::durability::with_holder_deadline(
                deadline,
                authority.house_scope_ack(resumed),
            )
            .await
            else {
                return Err(join_unavailable(stream, resumed, generation).await);
            };
            if let Some((command, payload)) = house_ack {
                if command == 0 {
                    // The native owner admits zero only for an authenticated
                    // fresh House restoration. It is server provenance, not a
                    // client command: the House scope is published by the
                    // existing domain-51 join/resync snapshot instead.
                    return Ok(resumed);
                }
                let Some(Ok(ack)) = continuity.server_sequence.checked_add(1).map(|sequence| {
                    encode_command_result(
                        generation,
                        sequence,
                        command,
                        CommandStatus::Accepted,
                        &payload,
                    )
                }) else {
                    return Err(join_unavailable(stream, resumed, generation).await);
                };
                write_join_frame(stream, &ack, resumed, generation).await?;
                let mut resumed = resumed;
                resumed.continuity.server_sequence += 1;
                return Ok(resumed);
            }
            if !matches!(activity_scope, ActivityScopeProjection::Snapshot(_))
                && (resumed.game_session_id != resume.game_session_id
                    || resumed.item_fence.is_some_and(|f| {
                        matches!(
                            f.runtime_scope,
                            crate::foundation::RuntimeScopeRefV1::Instance { .. }
                        )
                    }))
            {
                return Err(ConnectionEnd::AdmittedThenDisconnected(resumed));
            }
            return Ok(resumed);
        }
        _ => Err(FoundationProtocolError::MalformedEnvelope),
    };
    let bootstrap = match bootstrap {
        Ok(bootstrap) => bootstrap,
        Err(error) => return Err(reject(stream, error, 0).await),
    };
    let (Some(game_session_id), Some(transport)) =
        (identifiers.game_session_id(), identifiers.transport_ref())
    else {
        return Err(ConnectionEnd::AdmissionRefused(
            AdmissionRefusal::Unavailable,
        ));
    };
    // CAP-NEG-1: the client's supported capabilities the server offers, with their `requires`.
    // WEATHER-1: capability 26 is offered only while the authority holds a weather source.
    let Some(Some(selected)) = join_stage(
        Some(deadline),
        fresh_capability_selection(authority, bootstrap.supported_capabilities),
    )
    .await
    else {
        return Err(ConnectionEnd::AdmissionRefused(
            AdmissionRefusal::Unavailable,
        ));
    };
    join_recovery::retain_fresh_selection(selected);
    if selected.contains(oteryn_protocol_oteryn::connection_trace::CAPABILITY_CONNECTION_TRACE_V1) {
        enable_connection_trace();
    }
    // ADMIT0 §4: no capability refusal precedes the owner's grant authentication; the owner
    // checks the Channel's required set itself and answers ADMISSION_CAPABILITY_REQUIRED.
    let attempt = FreshAdmissionAttempt {
        character_id: bootstrap.character_id,
        admission_material: bootstrap.admission_material,
        game_session_id,
        transport,
        supported_capabilities: bootstrap.supported_capabilities,
    };
    let outcome = join_stage(Some(deadline), Box::pin(authority.admit(attempt)))
        .await
        .unwrap_or(Err(AdmissionRefusal::Unavailable));
    let mut admitted = match outcome {
        Ok(admitted) => admitted,
        Err(refusal) => {
            if let Some(committed) = join_recovery::committed_join() {
                return Err(join_unavailable(stream, committed, 0).await);
            }
            report_admission_refusal(refusal);
            if let Some(error) = refusal.protocol_error() {
                // N8: exactly one ProtocolError at generation 0, then close. A slow or
                // failed peer write changes nothing: the refusal already stands.
                let _ = bounded_leaf_wait(
                    None,
                    ADMISSION_REFUSAL_WRITE_BOUND,
                    send_error(stream, error, 0),
                )
                .await;
            }
            if let AdmissionRefusal::PremiumRequired(trigger) = refusal
                && selected.contains(
                    oteryn_protocol_oteryn::premium_refusal::CAPABILITY_PREMIUM_REFUSAL_V1,
                )
            {
                let frame =
                    oteryn_protocol_oteryn::premium_refusal::encode_premium_refusal(trigger);
                let _ = bounded_leaf_wait(
                    None,
                    ADMISSION_REFUSAL_WRITE_BOUND,
                    write_frame(stream, &frame),
                )
                .await;
            }
            if let AdmissionRefusal::ChannelSwitch(status) = refusal
                && status.lock == oteryn_protocol_oteryn::channel_switch::SwitchLock::ChannelFull
            {
                let frame = oteryn_protocol_oteryn::admission_queue::encode_channel_full();
                let _ = bounded_leaf_wait(
                    None,
                    ADMISSION_REFUSAL_WRITE_BOUND,
                    write_frame(stream, &frame),
                )
                .await;
            }
            if let AdmissionRefusal::Queued(queue) = refusal
                && let Ok(frame) =
                    oteryn_protocol_oteryn::admission_queue::encode_queue_refusal(queue)
            {
                let _ = bounded_leaf_wait(
                    None,
                    ADMISSION_REFUSAL_WRITE_BOUND,
                    write_frame(stream, &frame),
                )
                .await;
            }
            return Err(ConnectionEnd::AdmissionRefused(refusal));
        }
    };
    if join_requires_recovery() {
        return Err(join_unavailable(stream, admitted, 0).await);
    }
    admitted.continuity.selected_capabilities = selected;
    // ACHIEVEMENT-0 §5: a session that selected capability 8 starts domain 13 at revision 0.
    admitted.continuity.achievement_notice_revision = selected
        .contains(CAPABILITY_ACHIEVEMENT_NOTICES_V1)
        .then_some(0);
    let accepted_value = crate::foundation::ServerAcceptedValue {
        game_session_id: admitted.game_session_id,
        world_id: admitted.world_id,
        channel_id: admitted.channel_id,
        connection_generation: ADMITTED_GENERATION,
        current_server_sequence: 0,
        next_command_id: 1,
        schema_revision: SERVER_SCHEMA_REVISION,
        selected_capabilities: &selected.to_vec(),
    };
    let Some(proof) = optional_reconnect_proof(authority, admitted, deadline).await else {
        return Err(join_unavailable(stream, admitted, 0).await);
    };
    let trace = connection_trace().filter(|_| {
        selected.contains(oteryn_protocol_oteryn::connection_trace::CAPABILITY_CONNECTION_TRACE_V1)
    });
    let Ok(accepted) = oteryn_protocol_oteryn::encode_server_accepted_with_reconnect_material(
        &accepted_value,
        trace.as_ref(),
        proof.as_deref(),
    ) else {
        return Err(join_unavailable(stream, admitted, 0).await);
    };
    let accepted =
        if let Some(Some(document)) = join_optional_stage(authority.client_bulletin()).await {
            oteryn_protocol_oteryn::bulletin::append_to_acceptance(&accepted, &document)
                .unwrap_or(accepted)
        } else {
            accepted
        };
    let mut acceptance = Some(accepted);
    // Only a fresh Channel join with a runtime actor publishes a join snapshot;
    // resume and House handoffs keep their own acceptance ordering.
    if admitted.runtime_actor.is_some()
        && admitted.item_fence.is_none_or(|fence| {
            matches!(
                fence.runtime_scope,
                crate::foundation::RuntimeScopeRefV1::Channel { .. }
            )
        })
    {
        let _ = FRESH_CHANNEL_ACCEPTANCE.try_with(|slot| slot.replace(acceptance.take()));
    }
    if let Some(accepted) = acceptance {
        write_join_frame(stream, &accepted, admitted, 0).await?;
    }
    Ok(admitted)
}

/// The existing fresh wire selection, shared with native saved-House admission.
/// It is data only; the owner independently authenticates the grant and current
/// required capabilities before any committed scope transition.
pub(in crate::gameplay_transport) async fn fresh_capability_selection<
    A: FreshAdmissionAuthority,
>(
    authority: &A,
    supported: &[u32],
) -> Option<SelectedCapabilities> {
    let offered = with_weather_offer(
        authority.offered_capabilities(),
        authority.world_weather().is_some(),
    );
    let offered = mechanic_offers(authority, offered);
    let offered = super::native_cue_offer::offered(
        &offered,
        authority.native_world_presentation_available().await,
    );
    SelectedCapabilities::select(&offered, supported)
}

/// Retain an authenticated selection only while every capability still has a live producer.
pub(in crate::gameplay_transport) async fn retained_fresh_capability_selection<
    A: FreshAdmissionAuthority,
>(
    authority: &A,
    retained: &[u32],
) -> Option<SelectedCapabilities> {
    let selected = fresh_capability_selection(authority, retained).await?;
    selected.is_exactly(retained).then_some(selected)
}

/// Test observation of a current actor's optional offer. Production Fresh/
/// House selection remains before its immutable acknowledgement; this helper
/// neither installs a selection nor widens a transfer/resume.
#[cfg(test)]
pub(in crate::gameplay_transport) async fn fresh_current_actor_capability_selection<
    A: FreshAdmissionAuthority,
>(
    authority: &A,
    supported: &[u32],
    admitted: AdmittedSession,
) -> Option<SelectedCapabilities> {
    let (Some(actor), Some(_)) = (admitted.runtime_actor, admitted.controller) else {
        return fresh_capability_selection(authority, supported).await;
    };
    let offered = with_weather_offer(
        authority.offered_capabilities(),
        authority.world_weather().is_some(),
    );
    let offered = mechanic_offers(authority, offered);
    let offered = super::native_cue_offer::offered(
        &offered,
        authority
            .native_current_actor_map_cue_frame(actor, admitted.game_session_id)
            .await
            .is_some(),
    );
    SelectedCapabilities::select(&offered, supported)
}

/// No gameplay command, state or liveness semantics are allocated to the seam:
/// any post-admission input ends the connection without mutation.
pub async fn hold_admitted<S>(stream: &mut S, admitted: AdmittedSession) -> ConnectionEnd
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let frame = match read_frame(stream).await {
        Ok(frame) => frame,
        Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
            return close_admitted(stream, admitted, FoundationProtocolError::MalformedFrame).await;
        }
        Err(_) => return ConnectionEnd::AdmittedThenDisconnected(admitted),
    };
    let error = match decode_wire_envelope(&frame) {
        Err(error) => error,
        Ok(envelope)
            if envelope.connection_generation() != admitted.continuity.connection_generation =>
        {
            FoundationProtocolError::StaleConnectionGeneration
        }
        Ok(_) => FoundationProtocolError::UnknownMessageType,
    };
    close_admitted(stream, admitted, error).await
}

/// ARCH-PROGRESSION-SOURCE-0 §1.5: an admitted session that is not playable but holds a runtime
/// actor is held at most `policy.interval * policy.missed_limit`; then the connection reports
/// `NOT_SUPPORTED` before closing, so a silent client cannot keep its committed GameSession and slot. A frame
/// before the bound ends it as `hold_admitted` does. A session with no actor is held unbounded.
async fn hold_refused<S>(
    stream: &mut S,
    admitted: AdmittedSession,
    policy: LivenessPolicy,
) -> ConnectionEnd
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    if admitted.runtime_actor.is_none() {
        return hold_admitted(stream, admitted).await;
    }
    let bound = policy.interval.saturating_mul(policy.missed_limit);
    match tokio::time::timeout(bound, hold_admitted(stream, admitted)).await {
        Ok(end) => end,
        Err(_) => close_admitted(stream, admitted, FoundationProtocolError::NotSupported).await,
    }
}

/// FIRST-CONTROL post-admission play (FND-02 §§14-16, #642/#139). A positioned actor gets the
/// initial `WORLD_SPATIAL_VISIBILITY` snapshot (target sequence 0) before any command is accepted;
/// each `ClientCommand` must carry the next CommandId. A step is one Channel-owner work item
/// (`MOVE-RL-02` = 1) answered by a sequenced `CommandResult` and, when it moved, a sequenced
/// `StateDelta`. An actor that is not positioned, or an authority without gameplay, keeps the
/// admission-only behaviour.
/// How often the Channel owner evaluates a monk actor's Serene (SPELL-D8 §8.2, Canary player
/// think).
const SERENE_EVALUATION: std::time::Duration =
    std::time::Duration::from_micros(crate::spell::harmony::SERENE_EVALUATION_MICROS);

/// VIS-3: how often a session with capability 6 looks for entities of its Channel that changed
/// without its own step.
const VISIBILITY_REFRESH: std::time::Duration = std::time::Duration::from_millis(250);

/// CHASE-1 (`RANGED0-RL-03`): a chase search the Channel budget refused asks again one owner
/// window later.
const CHASE_SEARCH_RETRY: std::time::Duration =
    std::time::Duration::from_micros(crate::combat_attack::CHASE_WINDOW_MICROS);

/// VIS-3: the domain 1 handles of a spatial view's objects under capability 4 (ITEM-VIEW-1b
/// §4.1); without an item view there are none to attach.
fn attach_spatial_handles(
    item_view: Option<&mut SessionItemView>,
    entities: &mut [WorldSpatialEntity],
) -> Result<(), WorldSpatialError> {
    match item_view {
        Some(view) => view
            .attach_spatial_handles(entities)
            .map_err(|_| WorldSpatialError::LimitExceeded),
        None => Ok(()),
    }
}

/// VIS-3: the frame of one visibility refresh after `sequence` and domain 1 `revision`, with the
/// sequence and revision it leaves: a sequenced delta to the next revision, or nothing.
///
/// A change above the delta ceiling (MOVE-RL-11 §4.3 resync) returns `None`, and the caller ends
/// the connection with its continuity at the last delivered sequence and revision. An admitted
/// client accepts no `SnapshotBegin` after its join (`oteryn-session` reads only `StateDelta`,
/// `CommandResult` and `LivenessProbe` there), so the resync snapshot is the one the resume of
/// that continuity sends from the interest set. `None` also fails closed on an encoding error.
fn visibility_frames(
    generation: u64,
    sequence: u64,
    revision: u64,
    selected: &[u32],
    lights: &EntityLights,
    update: &VisibilityUpdate,
) -> Option<(Vec<Vec<u8>>, u64, u64)> {
    match update {
        VisibilityUpdate::Unchanged => Some((Vec::new(), sequence, revision)),
        VisibilityUpdate::Delta(delta) => {
            let (delta_sequence, new_revision) =
                (sequence.checked_add(1)?, revision.checked_add(1)?);
            let (delta_type, payload) =
                encode_visibility_delta_lit(selected, delta, lights).ok()?;
            let frame = encode_state_delta(
                generation,
                delta_sequence,
                STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                revision,
                new_revision,
                delta_type,
                &payload,
            )
            .ok()?;
            Some((vec![frame], delta_sequence, new_revision))
        }
        VisibilityUpdate::Snapshot(_) => None,
    }
}

/// CLOCK-1: the domain 18 delta after `revision`, with its sequence and new revision.
fn world_clock_delta(
    generation: u64,
    sequence: u64,
    revision: u64,
    clock: WorldClock,
) -> Option<(u64, Vec<u8>, u64)> {
    let (delta_sequence, new_revision) = (sequence.checked_add(1)?, revision.checked_add(1)?);
    let payload = encode_world_clock(clock).ok()?;
    let frame = encode_state_delta(
        generation,
        delta_sequence,
        STATE_DOMAIN_WORLD_CLOCK,
        revision,
        new_revision,
        DELTA_TYPE_WORLD_CLOCK_V1,
        &payload,
    )
    .ok()?;
    Some((delta_sequence, frame, new_revision))
}

/// WEATHER-1: the full-replacement domain 22 value for the actor's area at the authority's UTC
/// time fact. `Unavailable` when the authority holds no source (lost after selection) or no time
/// fact.
fn observe_weather<A: FreshAdmissionAuthority>(
    authority: &A,
    position: oteryn_protocol_oteryn::world_spatial::ActorPosition,
) -> WorldWeather {
    match (authority.world_weather(), authority.world_clock_utc_ms()) {
        (Some(source), Some(now)) => source.observe(position, now),
        _ => WorldWeather::Unavailable,
    }
}

/// WEATHER-1: the domain 22 delta after `revision`, with its sequence and new revision.
fn world_weather_delta(
    generation: u64,
    sequence: u64,
    revision: u64,
    weather: WorldWeather,
) -> Option<(u64, Vec<u8>, u64)> {
    let (delta_sequence, new_revision) = (sequence.checked_add(1)?, revision.checked_add(1)?);
    let payload = encode_world_weather(weather).ok()?;
    let frame = encode_state_delta(
        generation,
        delta_sequence,
        STATE_DOMAIN_WORLD_WEATHER,
        revision,
        new_revision,
        DELTA_TYPE_WORLD_WEATHER_V1,
        &payload,
    )
    .ok()?;
    Some((delta_sequence, frame, new_revision))
}

#[cfg(any(test, feature = "test-support"))]
pub fn serve_admitted<'a, S, A>(
    stream: &'a mut S,
    admitted: AdmittedSession,
    authority: &'a A,
    policy: LivenessPolicy,
) -> std::pin::Pin<Box<impl Future<Output = ConnectionEnd> + 'a>>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    Box::pin(serve_admitted_by(stream, admitted, authority, policy, None))
}

#[cfg(test)]
fn start_test_authority_ready<A: FreshAdmissionAuthority>(
    authority: &A,
) -> std::pin::Pin<Box<impl Future<Output = ()>>> {
    // Construct the readiness coroutine outside the serving future's stack frame.
    Box::pin(super::monk_save::test_hooks::maintain_authority_ready(
        authority,
    ))
}

pub(super) async fn serve_admitted_by<S, A>(
    stream: &mut S,
    admitted: AdmittedSession,
    authority: &A,
    policy: LivenessPolicy,
    deadline: Option<tokio::time::Instant>,
) -> ConnectionEnd
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    #[cfg(test)]
    {
        // Deadline fixtures may deliberately hold the root until serving ends.
        let ready = start_test_authority_ready(authority);
        if let Some(deadline) = deadline {
            let _ = tokio::time::timeout_at(deadline, ready).await;
        } else {
            ready.await;
        }
    }
    super::listener::transport_owner(admitted);
    let end = crate::durability::with_holder_session(serve::start_admitted_actor(
        stream, admitted, authority, policy, deadline,
    ))
    .await;
    if fresh_acceptance_pending() {
        let current = match end {
            ConnectionEnd::AdmittedThenClosed(current, _)
            | ConnectionEnd::AdmittedThenDisconnected(current)
            | ConnectionEnd::AdmittedThenControlLost(current) => current,
            _ => admitted,
        };
        send_join_unavailable(stream, 0, deadline).await;
        return ConnectionEnd::AdmittedThenClosed(
            current,
            FoundationProtocolError::SessionJoinUnavailable,
        );
    }
    #[cfg(test)]
    if let Ok(probe) = super::store::STORE_LOOKUP_PROBE.try_with(std::sync::Arc::clone) {
        // Let the EOF fixture return its pass before teardown checks readiness.
        probe.actor_ended.notify_one();
        probe.continue_teardown.notified().await;
    }
    if deadline.is_some_and(|deadline| tokio::time::Instant::now() >= deadline)
        && join_recovery::JOIN_RECOVERY
            .try_with(|join| !join.published())
            .unwrap_or(false)
    {
        return end;
    }
    let ended = match end {
        ConnectionEnd::AdmittedThenClosed(current, _)
        | ConnectionEnd::AdmittedThenDisconnected(current)
        | ConnectionEnd::AdmittedThenFrameReadFailed(current, _)
        | ConnectionEnd::AdmittedThenControlLost(current)
        | ConnectionEnd::AdmittedThenLoggedOut(current) => current,
        _ => admitted,
    };
    let ended = authority.current_activity_connection(ended);
    super::listener::transport_owner(ended);
    #[cfg(test)]
    super::listener::reconnect_checkpoint(super::listener::ReconnectCheckpoint::ServeEnded).await;
    let (actor, session) = (ended.runtime_actor, ended.game_session_id);
    // CHASE-1 (`RANGED0-RL-03`): the ended connection drives no more chase, so its waiting
    // search leaves the Channel's ordering now rather than holding a place through the grace.
    if let Some(actor) = actor {
        let scoped = authority.resolve_native_scope(ended).await.ok().flatten();
        scoped
            .as_ref()
            .unwrap_or(authority)
            .yield_chase_to_client(actor, session)
            .await;
    }
    #[cfg(test)]
    start_test_authority_ready(authority).await;
    end
}

fn vitals_delta(
    generation: u64,
    sequence: u64,
    from: u64,
    to: u64,
    value: &ActorVitals,
    death_occurrence_selected: bool,
) -> Option<(u64, Vec<u8>)> {
    let delta_sequence = sequence.checked_add(1)?;
    if from == 0 || to <= from {
        return None;
    }
    let payload = oteryn_protocol_oteryn::actor_spell::encode_actor_vitals_delta(
        value,
        death_occurrence_selected,
    )
    .ok()?;
    let delta = encode_state_delta(
        generation,
        delta_sequence,
        STATE_DOMAIN_ACTOR_VITALS,
        from,
        to,
        DELTA_TYPE_ACTOR_VITALS_V1,
        &payload,
    )
    .ok()?;
    Some((delta_sequence, delta))
}

/// One whole-view domain 9 or 11 delta at the sequence after `sequence`; `None` on an encoding
/// fault.
fn item_view_delta(
    generation: u64,
    sequence: u64,
    delta: &ItemViewDelta,
) -> Option<(u64, Vec<u8>)> {
    let delta_sequence = sequence.checked_add(1)?;
    let frame = if delta.npc_purchase_command_ids.is_empty() {
        encode_state_delta(
            generation,
            delta_sequence,
            delta.domain_id,
            delta.from,
            delta.to,
            delta.delta_type,
            &delta.payload,
        )
    } else {
        oteryn_protocol_oteryn::encode_npc_purchase_inventory_delta(
            generation,
            delta_sequence,
            delta.from,
            delta.to,
            &delta.payload,
            &delta.npc_purchase_command_ids,
        )
    }
    .ok()?;
    Some((delta_sequence, frame))
}

/// SPEED-1 with CHASE-1 (RANGED-0 §8): claim `actor`'s pacing clock for one step of the
/// connection owning `holder`; the claim holds until [`record_actor_step`], or until the
/// connection and its holder are gone. `Some(due)` when another connection's deadline or step in
/// flight still holds it; the connection's copy then waits for it too.
async fn begin_actor_step<A: FreshAdmissionAuthority>(
    pacer: &mut StepPacer,
    authority: &A,
    actor: ExactActorRef,
    holder: &std::sync::Arc<()>,
) -> Option<tokio::time::Instant> {
    let due = authority.begin_actor_step(actor, holder).await?;
    *pacer = StepPacer::resumed(Some(due));
    Some(due)
}

/// SPEED-1 with CHASE-1: the step claimed by [`begin_actor_step`] ended; its pacing clock
/// starts now, on the connection's copy and on the actor's own deadline (RANGED-0 §8). Only a
/// moved step has a duration; any other end releases the claim.
async fn record_actor_step<A: FreshAdmissionAuthority>(
    pacer: &mut StepPacer,
    authority: &A,
    actor: ExactActorRef,
    holder: &std::sync::Arc<()>,
    duration: Option<std::time::Duration>,
) -> tokio::time::Instant {
    let committed_at = tokio::time::Instant::now();
    pacer.record(committed_at, duration);
    let due = duration.and(pacer.next_due());
    authority
        .record_actor_step_deadline(actor, holder, due)
        .await;
    committed_at
}

/// MAP-WIRE-2: the domain 17 update at the sequence after `sequence`, `Some(None)` when
/// unchanged, or `None` when the map is unserved or cannot encode. A replacement uses the same
/// snapshot producer as admission. Callers write all frames before any later sequenced output,
/// preserving the FND-02 §16 publication barrier and the current connection generation.
async fn world_map_frames<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    generation: u64,
    sequence: u64,
    view: &mut SessionMapView,
    items: &mut SessionItemView,
) -> Option<Option<(u64, Vec<Vec<u8>>)>> {
    let open = items.open_map_corpse();
    let update = authority.observe_world_map(actor, view, items).await?;
    world_map_update_frames(update, open, generation, sequence, items)
}

/// The frames of one map observation; `open` is the map corpse that was open before it.
fn world_map_update_frames(
    update: Result<Option<MapUpdate>, super::world_map::MapViewError>,
    open: Option<super::item_view::ItemKey>,
    generation: u64,
    sequence: u64,
    items: &mut SessionItemView,
) -> Option<Option<(u64, Vec<Vec<u8>>)>> {
    let (mut sequence, mut frames) = match update {
        Ok(None) => return Some(None),
        Ok(Some(MapUpdate::Delta(delta))) => {
            let (sequence, frame) = item_view_delta(generation, sequence, &delta)?;
            (sequence, vec![frame])
        }
        Ok(Some(MapUpdate::Snapshot(snapshot))) => {
            // Admission reserves snapshot ID 1. Sequence boundaries also identify the
            // existing scope-barrier snapshots, so reserve at least boundary 2 here.
            let target = sequence.checked_add(1)?.max(2);
            let frames = encode_snapshot(
                generation,
                target,
                target,
                &[DomainSnapshot {
                    domain_id: snapshot.domain_id,
                    revision: snapshot.revision,
                    snapshot_type: snapshot.snapshot_type,
                    payload: &snapshot.payload,
                }],
            )
            .ok()?;
            (target, frames)
        }
        Err(_) => return None,
    };
    if let Some(corpse) = open
        && items.open_map_corpse().is_none()
        && let Some(delta) = items.close(&CloseTrigger::Decayed { corpse }).ok()?
    {
        let (next, frame) = item_view_delta(generation, sequence, &delta)?;
        sequence = next;
        frames.push(frame);
    }
    Some(Some((sequence, frames)))
}

/// The whole-domain 16 delta to `domain.to` at the sequence after `sequence`; `None` on an
/// encoding fault.
fn quest_log_delta(
    generation: u64,
    sequence: u64,
    domain: &QuestLogDomain,
) -> Option<(u64, Vec<u8>)> {
    let delta_sequence = sequence.checked_add(1)?;
    let frame = encode_state_delta(
        generation,
        delta_sequence,
        STATE_DOMAIN_QUEST_LOG,
        domain.to.checked_sub(1)?,
        domain.to,
        DELTA_TYPE_QUEST_LOG_V1,
        &domain.payload,
    )
    .ok()?;
    Some((delta_sequence, frame))
}

/// The domain 12 line delta from `revision` at the sequence after `sequence`, with the new
/// revision; `None` on an encoding fault.
fn chat_line_delta(
    generation: u64,
    sequence: u64,
    revision: u64,
    line: &ChatLine,
) -> Option<(u64, Vec<u8>, u64)> {
    let payload = encode_chat_line(line).ok()?;
    chat_delta(
        generation,
        sequence,
        revision,
        DELTA_TYPE_CHAT_LINE_V1,
        &payload,
    )
}

/// One domain 12 delta of `delta_type` from the sequence after `sequence` and the revision
/// after `revision`: `(sequence, frame, revision)` of the delta, `None` on an encoding fault.
fn chat_delta(
    generation: u64,
    sequence: u64,
    revision: u64,
    delta_type: u32,
    payload: &[u8],
) -> Option<(u64, Vec<u8>, u64)> {
    let delta_sequence = sequence.checked_add(1)?;
    let to = revision.checked_add(1)?;
    let frame = encode_state_delta(
        generation,
        delta_sequence,
        STATE_DOMAIN_CHAT,
        revision,
        to,
        delta_type,
        payload,
    )
    .ok()?;
    Some((delta_sequence, frame, to))
}

/// The domain 7 and 8 delta frames of `update`, in that order, from the sequence after
/// `sequence` (advanced to the last one); `npc_shown` follows the conversation. `None` on an
/// encoding fault.
async fn npc_update_frames<A: FreshAdmissionAuthority>(
    authority: &A,
    viewer: (AdmittedSession, SelectedCapabilities),
    generation: u64,
    sequence: &mut u64,
    continuity: &mut NpcContinuity,
    update: &NpcUpdate,
    npc_shown: &mut Option<WireEntityRef>,
) -> Option<Vec<Vec<u8>>> {
    let (admitted, selected) = viewer;
    let mut frames = Vec::new();
    let mut next = *sequence;
    let mut conversation_revision = continuity.conversation_revision;
    let mut window_revision = continuity.window_revision;
    let mut shown = *npc_shown;
    if let Some(conversation) = &update.conversation {
        let (delta_sequence, frame, revision) =
            npc_conversation_delta(generation, next, conversation_revision, conversation)?;
        (next, conversation_revision) = (delta_sequence, revision);
        shown = conversation.open.map(|(npc, _)| npc);
        frames.push(frame);
    }
    if let Some(window) = &update.window {
        let details =
            selected.contains(oteryn_protocol_oteryn::trade_details::CAPABILITY_TRADE_DETAILS_V1);
        let packed_quotes = selected
            .contains(oteryn_protocol_oteryn::trade_details::CAPABILITY_NPC_PACKED_QUOTES_V1);
        let mut window = if details {
            authority
                .npc_quote_window(admitted.game_session_id, window)
                .unwrap_or_else(|| window.clone())
        } else {
            window.clone()
        };
        let stock =
            selected.contains(oteryn_protocol_oteryn::trade_details::CAPABILITY_NPC_SALE_STOCK_V1);
        if stock
            && details
            && !window.details.is_empty()
            && window
                .offers
                .iter()
                .any(|offer| offer.side == oteryn_protocol_oteryn::npc_service::NpcTradeSide::Sell)
        {
            Box::pin(authority.npc_sale_stock(admitted, &mut window)).await;
        }
        let delta_sequence = next.checked_add(1)?;
        let to = window_revision.checked_add(1)?;
        let frame = encode_state_delta(
            generation,
            delta_sequence,
            STATE_DOMAIN_NPC_TRADE_WINDOW,
            window_revision,
            to,
            DELTA_TYPE_NPC_TRADE_WINDOW_V1,
            &oteryn_protocol_oteryn::npc_service::encode_npc_trade_window_with_stock(
                &window,
                details,
                packed_quotes,
                stock,
            )
            .ok()?,
        )
        .ok()?;
        (next, window_revision) = (delta_sequence, to);
        frames.push(frame);
    }
    *sequence = next;
    continuity.conversation_revision = conversation_revision;
    continuity.window_revision = window_revision;
    *npc_shown = shown;
    Some(frames)
}

/// LOGOUT-RL-01: whether `frame` is a `LOGOUT_INTENT` of this connection generation.
fn is_logout_command(frame: &[u8], generation: u64) -> bool {
    decode_wire_envelope(frame).is_ok_and(|envelope| {
        envelope.message_type() == MessageType::ClientCommand
            && envelope
                .client_command(generation)
                .is_ok_and(|command| command.command_type == COMMAND_TYPE_LOGOUT_INTENT)
    })
}

async fn close_admitted<S: AsyncWrite + Unpin>(
    stream: &mut S,
    admitted: AdmittedSession,
    error: FoundationProtocolError,
) -> ConnectionEnd {
    super::listener::transport_owner(admitted);
    super::tcp_tls::record_protocol_failure(&error);
    let _ = bounded_leaf_wait(
        None,
        ADMISSION_REFUSAL_WRITE_BOUND,
        send_error(stream, error, admitted.continuity.connection_generation),
    )
    .await;
    ConnectionEnd::AdmittedThenClosed(admitted, error)
}

#[allow(
    clippy::result_large_err,
    reason = "the terminal outcome carries the existing admitted connection for loss recovery"
)]
async fn write_join_frame<S: AsyncWrite + Unpin>(
    stream: &mut S,
    frame: &[u8],
    admitted: AdmittedSession,
    generation: u64,
) -> Result<(), ConnectionEnd> {
    let mut started = false;
    match bounded_leaf_wait(
        None,
        ADMISSION_REFUSAL_WRITE_BOUND,
        write_frame_with_progress(stream, frame, &mut started),
    )
    .await
    {
        Some(Ok(())) => Ok(()),
        Some(Err(_)) => Err(ConnectionEnd::AdmittedThenDisconnected(admitted)),
        None => {
            super::tcp_tls::record_write_timeout();
            if started {
                Err(ConnectionEnd::AdmittedThenDisconnected(admitted))
            } else {
                Err(join_unavailable(stream, admitted, generation).await)
            }
        }
    }
}

// A signing or proof-write fault is optional. Re-prove controller authority
// before falling back after an issuance error or timeout.
async fn optional_reconnect_proof(
    authority: &impl FreshAdmissionAuthority,
    admitted: AdmittedSession,
    deadline: tokio::time::Instant,
) -> Option<Option<Vec<u8>>> {
    let now = tokio::time::Instant::now();
    let allowance =
        (deadline.saturating_duration_since(now) / 8).min(std::time::Duration::from_millis(200));
    #[cfg(test)]
    let allowance = if PATIENT_RECONNECT_PROOF.try_with(|()| ()).is_ok() {
        deadline.saturating_duration_since(now)
    } else {
        allowance
    };
    if let Ok(Ok(proof)) = tokio::time::timeout_at(
        now + allowance,
        crate::durability::with_holder_deadline(
            now + allowance,
            authority.issue_reconnect_proof(admitted),
        ),
    )
    .await
    {
        return Some(proof);
    }
    join_stage(
        Some(deadline),
        Box::pin(authority.reconnect_controller_current(admitted)),
    )
    .await?
    .then_some(None)
}

/// Bounds a wait that already had `leaf_bound` before decision A: outside a join it keeps that
/// bound; inside one (task-local or the explicit `join`) it takes the later of the two.
pub(super) async fn bounded_leaf_wait<T>(
    join: Option<tokio::time::Instant>,
    leaf_bound: std::time::Duration,
    wait: impl Future<Output = T>,
) -> Option<T> {
    let floor = tokio::time::Instant::now() + leaf_bound;
    let deadline = join
        .or_else(crate::durability::holder_deadline)
        .map_or(floor, |join| join.max(floor));
    tokio::time::timeout_at(deadline, wait).await.ok()
}

/// FND-04C §4.1 (owner 2026-11-10): an admitted or resumed session whose join could not be
/// prepared or sent reports `SESSION_JOIN_UNAVAILABLE` once before the transport closes, at
/// `generation` (0 before the client was told it was admitted). A slow or failed write changes
/// nothing: the end stays the same.
async fn send_join_unavailable<S: AsyncWrite + Unpin>(
    stream: &mut S,
    generation: u64,
    join: Option<tokio::time::Instant>,
) {
    if bounded_leaf_wait(
        join,
        ADMISSION_REFUSAL_WRITE_BOUND,
        send_error(
            stream,
            FoundationProtocolError::SessionJoinUnavailable,
            generation,
        ),
    )
    .await
    .is_none()
    {
        super::tcp_tls::record_write_timeout();
    }
}

/// `AdmittedThenDisconnected` after [`send_join_unavailable`].
fn join_unavailable<S: AsyncWrite + Unpin>(
    stream: &mut S,
    admitted: AdmittedSession,
    generation: u64,
) -> std::pin::Pin<Box<impl Future<Output = ConnectionEnd>>> {
    join_unavailable_by(stream, admitted, generation, None)
}

/// [`join_unavailable`] for a caller outside the task-local join scope that holds the join
/// deadline itself.
fn join_unavailable_by<S: AsyncWrite + Unpin>(
    stream: &mut S,
    admitted: AdmittedSession,
    generation: u64,
    join: Option<tokio::time::Instant>,
) -> std::pin::Pin<Box<impl Future<Output = ConnectionEnd>>> {
    Box::pin(async move {
        if !fresh_acceptance_pending() {
            send_join_unavailable(stream, generation, join).await;
        }
        ConnectionEnd::AdmittedThenDisconnected(admitted)
    })
}

async fn reject<S: AsyncWrite + Unpin>(
    stream: &mut S,
    error: FoundationProtocolError,
    generation: u64,
) -> ConnectionEnd {
    let _ = send_error(stream, error, generation).await;
    ConnectionEnd::ProtocolViolation(error)
}

async fn send_error<S: AsyncWrite + Unpin>(
    stream: &mut S,
    error: FoundationProtocolError,
    generation: u64,
) -> std::io::Result<()> {
    let frame = match connection_trace() {
        Some(trace) => encode_protocol_error_with_trace(error, generation, &trace),
        None => encode_protocol_error(error, generation),
    }
    .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
    write_frame(stream, &frame).await
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[allow(clippy::expect_used)]
mod tests;

/// VIS-3 (MOVE-RL-11 §4): domain 1 composed from the interest set on the connection.
#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic)]
mod visibility_tests;
#[cfg(test)]
pub(in crate::gameplay_transport) use visibility_tests::{
    prime_player_status_clock, regression_player_status,
};

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "item_look_dispatch_tests.rs"]
mod item_look_dispatch_tests;

include!(concat!(env!("OUT_DIR"), "/mechanic_offers.rs"));

#[cfg(test)]
use super::actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT;

#[cfg(test)]
use oteryn_protocol_oteryn::account_achievements::COMMAND_TYPE_ACCOUNT_ACHIEVEMENTS_QUERY;

#[cfg(test)]
use oteryn_protocol_oteryn::highscores::COMMAND_TYPE_HIGHSCORES_QUERY_V1;

#[cfg(test)]
use oteryn_protocol_oteryn::npc_service::COMMAND_TYPE_NPC_TALK_INTENT;

#[cfg(test)]
use oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT;

use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    ADMITTED_GENERATION, CONNECTION_TRACE,
};

pub use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    AccountAchievementsReply, ActivityScopeProjection, AdmissionRefusal, AdmittedSession,
    ConnectionEnd, ConnectionIdentifiers, ControlLossResult, ControllerBinding, EarnedNotice,
    FirstEntryOutcome, FreshAdmissionAttempt, GraceExpiryResult, IDLE_LIVENESS, LivenessPolicy,
    ResumeAttempt, SessionContinuity, StepOutcome, UseCommand, UseOutcome,
};

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    FRESH_CHANNEL_ACCEPTANCE, UseCapabilities, diagnostic_connection_trace, join_leaf_wait,
    join_optional_stage, join_stage, negotiated_use_disposition, npc_conversation_delta,
    refuse_permanently, settle_admission_step, take_fresh_acceptance, vitals_delta_publishable,
    with_connection_trace, with_selected_connection_trace,
};

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    OMIT_OPTIONAL_JOIN_ENRICHMENT, PATIENT_RECONNECT_PROOF, STALL_OPTIONAL_JOIN_STAGE,
};

/// Run the command router with the same published corpse handle the client uses.
#[cfg(test)]
pub(super) async fn regression_routed_corpse_open(
    authority: &impl FreshAdmissionAuthority,
    admitted: &mut AdmittedSession,
    handle: oteryn_protocol_oteryn::item_view::ItemHandle,
    items: &mut Option<SessionItemView>,
    visibility: SessionVisibility,
) -> Result<super::item_view::ItemViewDelta, String> {
    let actor = admitted.runtime_actor.ok_or("corpse opener")?;
    let payload = oteryn_protocol_oteryn::world_object::encode_use_item_intent(handle);
    let command = oteryn_protocol_oteryn::ClientCommandView {
        command_id: admitted.continuity.next_command_id,
        command_type: oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
        payload: &payload,
    };
    match routing::use_item::route(
        authority,
        actor,
        admitted,
        command,
        items,
        &mut None,
        &Some(visibility),
    )
    .await
    {
        Ok(routing::Dispatch::UseItem(OpenDecision::Open, Some(delta))) => Ok(delta),
        Ok(routing::Dispatch::UseItem(decision, _)) => {
            Err(format!("corpse USE returned {decision:?}"))
        }
        Ok(routing::Dispatch::Use(outcome)) => {
            Err(format!("corpse USE returned {:?}", outcome.disposition))
        }
        _ => Err("corpse USE did not open a view".into()),
    }
}
