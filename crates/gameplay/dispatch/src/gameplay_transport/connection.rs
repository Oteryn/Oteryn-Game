//! One gameplay connection. The transport decodes bounded Foundation frames and
//! hands the validated bootstrap to the owning admission authority; it never
//! decides admission itself and fails closed for every message it does not own.

pub(super) mod appearance_change;
mod authority;
use authority::CoreAuthority;
pub use authority::FreshAdmissionAuthority;
pub use oteryn_gameplay_dispatch_core::authority::{
    AchievementNoticeObservation, DepotObservation,
};
use oteryn_gameplay_dispatch_core::connection::ADMITTED_GENERATION;
#[cfg(any(test, feature = "test-support"))]
pub use oteryn_gameplay_dispatch_core::connection::SERVER_SCHEMA_REVISION;
pub use oteryn_gameplay_dispatch_core::connection::{
    AccountAchievementsReply, AdmissionRefusal, AdmittedSession, ConnectionEnd,
    ConnectionIdentifiers, ControlLossResult, ControllerBinding, EarnedNotice, FirstEntryOutcome,
    FreshAdmissionAttempt, GraceExpiryResult, IDLE_LIVENESS, LivenessPolicy, ResumeAttempt,
    SessionContinuity, StepOutcome, UseCommand, UseOutcome,
};
mod dispatch_adapter;
pub(super) use dispatch_adapter::admit_frame_by;
#[cfg(test)]
use dispatch_adapter::hold_admitted;
use dispatch_adapter::{
    close_admitted, hold_refused, join_unavailable, send_error, send_join_unavailable,
};
pub use gameplay_idle::{GameplayIdlePolicy, GameplayIdleState};
use join_recovery::{UnpublishedJoin, join_published};
pub(super) use oteryn_gameplay_dispatch_connection::{
    admission::{join_optional_stage, join_stage},
    join_recovery,
    trace::{diagnostic_connection_trace, with_connection_trace, with_selected_connection_trace},
};
use oteryn_gameplay_dispatch_connection::{
    gameplay_idle,
    liveness::{Liveness, LivenessEnd},
    wire::{
        BufferedStep, MAX_FRAMES_HELD_BEHIND_A_BUFFERED_STEP, UseCapabilities, chat_delta,
        chat_line_delta, is_logout_command, negotiated_use_disposition, npc_conversation_delta,
        vitals_delta, world_clock_delta, world_weather_delta,
    },
};
mod moved_step;
mod routing;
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
    match routing::use_item::route(owner, actor, admitted, command, items, &mut None, &None).await?
    {
        routing::Dispatch::Use(outcome) => Some(outcome),
        _ => None,
    }
}

mod serve;
use crate::combat_pickup::GroundPickupError;
use routing::Dispatch;
#[cfg(test)]
pub(in crate::gameplay_transport) use serve::regression_routed_step;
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
use crate::foundation::{
    AuthenticatedTransportRefV1, ChannelId, CharacterId, encode_protocol_error,
};
use crate::foundation::{
    ExactActorRef, FoundationProtocolError, GameSessionId, MessageType, WorldId,
    decode_wire_envelope,
};
mod item_use_view_refresh;
pub(in crate::gameplay_transport) use item_use_view_refresh::refresh_newhaven_inventory;

use appearance_change::SessionAppearance;
use moved_step::moved_step_frames;
use std::future::Future;
use tokio::io::{AsyncRead, AsyncWrite};

use super::actor_spell::{
    ActorVitals, SNAPSHOT_TYPE_ACTOR_VITALS_V1, STATE_DOMAIN_ACTOR_VITALS, SpellCastDisposition,
    SpellCastIntent, SpellCastOutcome, decode_spell_cast_intent, encode_actor_vitals,
    encode_spell_cast_result,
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
    self, EquipmentMove, EquipmentMoveRefusal, EquipmentMoveReplay, EquipmentMoveResult,
    ItemMoveStep, LoopMove, LoopMoveRefusal, LoopMoveReplay, LoopMoveResult,
};
#[cfg(test)]
use super::item_view::ItemViewContinuity;
use super::item_view::{
    CloseTrigger, InventoryItems, ItemKey, ItemTargetObservation, ItemViewDelta, OpenDecision,
    SessionItemView, ViewItem,
};
pub use super::logout::LogoutReply;
use super::npc_command::{NpcContinuity, NpcTalkOutcome, NpcUpdate};
use super::npc_trade_command::NpcTradeStep;
#[cfg(test)]
use super::tcp_tls::read_frame;
use super::tcp_tls::{FrameReader, write_frame, write_frame_with_progress};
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
use oteryn_protocol_oteryn::account_achievements::decode_account_achievements_query;
#[cfg(test)]
use oteryn_protocol_oteryn::achievement_notices::{
    AchievementEarned, CAPABILITY_ACHIEVEMENT_NOTICES_V1,
};
use oteryn_protocol_oteryn::achievement_notices::{
    AchievementWatermark, DELTA_TYPE_ACHIEVEMENT_EARNED_V1, SNAPSHOT_TYPE_ACHIEVEMENT_NOTICES_V1,
    STATE_DOMAIN_ACCOUNT_ACHIEVEMENT_NOTICES, encode_achievement_earned,
    encode_achievement_notices_snapshot,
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
    CAPABILITY_WORLD_LIGHT_V1, SNAPSHOT_TYPE_WORLD_CLOCK_V1, STATE_DOMAIN_WORLD_CLOCK,
    encode_world_clock,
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
    CAPABILITY_WORLD_WEATHER_V1, SNAPSHOT_TYPE_WORLD_WEATHER_V1, STATE_DOMAIN_WORLD_WEATHER,
    WorldWeather, encode_world_weather,
};
#[cfg(test)]
use quest_log::QuestLogContinuity;
use quest_log::{QUEST_LOG_REFRESH, QuestLogDomain, QuestLogObservation, QuestLogState};

// QUEST-LOG-WIRE-1: domain 16 and command type 22, a child of the connection that serves them.
#[path = "quest_log.rs"]
pub mod quest_log;

/// DEFLAKE-2: the closed-schema operator line of a silent fresh-admission or resume refusal.
/// It names the refusal kind alone, never a session, account, character or transport.
#[cfg(test)]
pub(super) fn admission_refused_event(refusal: AdmissionRefusal) -> Option<&'static str> {
    match refusal {
        AdmissionRefusal::Unavailable => Some("event=admission_refused kind=unavailable"),
        // PREMCHAN: a Premium refusal takes the silent rejection path.
        AdmissionRefusal::Rejected | AdmissionRefusal::PremiumRequired => {
            Some("event=admission_refused kind=rejected")
        }
        _ => None,
    }
}

pub(super) fn report_admission_refusal(refusal: AdmissionRefusal) {
    let (kind, reason) = match refusal {
        AdmissionRefusal::PremiumRequired | AdmissionRefusal::Rejected => ("rejected", None),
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
        AdmissionRefusal::Classified(error) => ("classified", Some(error)),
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

#[cfg(test)]
mod test_support;
#[cfg(test)]
pub use test_support::serve_connection;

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
    S: AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
    I: ConnectionIdentifiers,
{
    let deadline =
        tokio::time::Instant::now() + crate::durability::DurabilityRoot::MAX_BOOT_PASS_DEADLINE;
    oteryn_gameplay_dispatch_connection::admission::admit_frame_inner(
        stream,
        frame,
        &CoreAuthority(authority),
        identifiers,
        deadline,
    )
    .await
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

#[cfg(any(test, feature = "test-support"))]
pub async fn serve_admitted<S, A>(
    stream: &mut S,
    admitted: AdmittedSession,
    authority: &A,
    policy: LivenessPolicy,
) -> ConnectionEnd
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    serve_admitted_by(stream, admitted, authority, policy, None).await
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
    super::monk_save::postgres_tests::maintain_authority_ready(authority).await;
    let end = serve::start_admitted_actor(stream, admitted, authority, policy, deadline).await;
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
        | ConnectionEnd::AdmittedThenControlLost(current)
        | ConnectionEnd::AdmittedThenLoggedOut(current) => current,
        _ => admitted,
    };
    let ended = authority.current_activity_connection(ended);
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
    super::monk_save::postgres_tests::maintain_authority_ready(authority).await;
    end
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
) {
    pacer.record(tokio::time::Instant::now(), duration);
    let due = duration.and(pacer.next_due());
    authority
        .record_actor_step_deadline(actor, holder, due)
        .await;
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
    match authority.observe_world_map(actor, view, items).await? {
        Ok(None) => Some(None),
        Ok(Some(MapUpdate::Delta(delta))) => {
            let (sequence, frame) = item_view_delta(generation, sequence, &delta)?;
            Some(Some((sequence, vec![frame])))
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
            Some(Some((target, frames)))
        }
        Err(_) => None,
    }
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

/// The domain 7 and 8 delta frames of `update`, in that order, from the sequence after
/// `sequence` (advanced to the last one); `npc_shown` follows the conversation. `None` on an
/// encoding fault.
fn npc_update_frames<A: FreshAdmissionAuthority>(
    authority: &A,
    viewer: (GameSessionId, SelectedCapabilities),
    generation: u64,
    sequence: &mut u64,
    continuity: &mut NpcContinuity,
    update: &NpcUpdate,
    npc_shown: &mut Option<WireEntityRef>,
) -> Option<Vec<Vec<u8>>> {
    let (game_session_id, selected) = viewer;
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
        let window = if details {
            authority
                .npc_quote_window(game_session_id, window)
                .unwrap_or_else(|| window.clone())
        } else {
            window.clone()
        };
        let delta_sequence = next.checked_add(1)?;
        let to = window_revision.checked_add(1)?;
        let frame = encode_state_delta(
            generation,
            delta_sequence,
            STATE_DOMAIN_NPC_TRADE_WINDOW,
            window_revision,
            to,
            DELTA_TYPE_NPC_TRADE_WINDOW_V1,
            &oteryn_protocol_oteryn::npc_service::encode_npc_trade_window_for(&window, details)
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

#[cfg(test)]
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

#[cfg(test)]
#[path = "item_look_dispatch_tests.rs"]
mod item_look_dispatch_tests;

include!(concat!(env!("OUT_DIR"), "/mechanic_offers.rs"));

#[cfg(test)]
use super::actor_spell::{COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT, DELTA_TYPE_ACTOR_VITALS_V1};

#[cfg(test)]
use oteryn_protocol_oteryn::account_achievements::COMMAND_TYPE_ACCOUNT_ACHIEVEMENTS_QUERY;

#[cfg(test)]
use oteryn_protocol_oteryn::highscores::COMMAND_TYPE_HIGHSCORES_QUERY_V1;

#[cfg(test)]
use oteryn_protocol_oteryn::npc_service::COMMAND_TYPE_NPC_TALK_INTENT;

#[cfg(test)]
use oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT;
