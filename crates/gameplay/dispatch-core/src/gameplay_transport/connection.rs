//! Core part of `gameplay_transport::connection`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod appearance_change;
pub mod authority;
pub mod fast_reconnect_exchange;
pub mod gameplay_idle;
pub mod join_recovery;
pub mod quest_log;
pub mod routing;
pub mod serve;

use super::actor_spell::ActorVitals;
use super::actor_spell::SpellCastDisposition;
use super::actor_spell::SpellCastOutcome;
use super::actor_spell::encode_spell_cast_result;
use super::attack::CombatContinuity;
use super::capabilities::CAPABILITY_ITEM_LOOK_V1;
use super::capabilities::SelectedCapabilities;
use super::container_view::ViewCommandWindow;
use super::highscores::HighscoresReply;
pub use super::item_look::LookReply;
use super::item_look::LookWindow;
use super::item_view::ItemViewContinuity;
use super::item_view::ItemViewDelta;
use super::item_view::OpenDecision;
use super::npc_command::NpcContinuity;
use super::npc_command::NpcUpdate;
use super::world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT;
use super::world_spatial::StepDisposition;
use super::world_spatial::WorldSpatialObservation;
use super::world_spatial::encode_step_outcome;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::AuthenticatedTransportRefV1;
use crate::foundation::ChannelId;
use crate::foundation::CharacterId;
use crate::foundation::CommandStatus;
use crate::foundation::ExactActorRef;
use crate::foundation::FoundationProtocolError;
use crate::foundation::GameSessionId;
use crate::foundation::WorldId;
pub use crate::gameplay_transport::logout::LogoutReply;
pub use authority::AchievementNoticeObservation;
pub use gameplay_idle::GameplayIdlePolicy;
pub use gameplay_idle::GameplayIdleState;
use oteryn_protocol_oteryn::achievement_notices::AchievementEarned;
use oteryn_protocol_oteryn::achievement_notices::AchievementWatermark;
use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
use oteryn_protocol_oteryn::attack::encode_attack_intent_result;
use oteryn_protocol_oteryn::chat::ChatIntentResult;
use oteryn_protocol_oteryn::chat::encode_chat_intent_result;
use oteryn_protocol_oteryn::container_tree::ContainerViewOutcome;
use oteryn_protocol_oteryn::encode_state_delta;
use oteryn_protocol_oteryn::item_look::ItemLookRefusal;
use oteryn_protocol_oteryn::item_look::ItemLookResult;
use oteryn_protocol_oteryn::item_look::ItemLookSelection;
use oteryn_protocol_oteryn::item_look::ItemLookTarget;
use oteryn_protocol_oteryn::item_look::encode_item_look_result_for;
use oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_EQUIP_DROP_V1;
use oteryn_protocol_oteryn::item_view::ItemMoveOutcome;
use oteryn_protocol_oteryn::item_view::ItemMoveSelection;
use oteryn_protocol_oteryn::logout::COMMAND_TYPE_LOGOUT_INTENT;
use oteryn_protocol_oteryn::logout::LogoutResult;
use oteryn_protocol_oteryn::logout::encode_logout_result;
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::npc_service::encode_npc_intent_result;
use oteryn_protocol_oteryn::npc_service::{
    DELTA_TYPE_NPC_CONVERSATION_V1, NpcConversation, STATE_DOMAIN_NPC_CONVERSATION,
    encode_npc_conversation,
};
use oteryn_protocol_oteryn::world_object::CAPABILITY_WORLD_INTERACTION_V1;
use oteryn_protocol_oteryn::world_object::MAX_GATE_MESSAGE_ID;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_object::encode_use_result;
use quest_log::QuestLogContinuity;
use quest_log::QuestLogDomain;
use routing::Dispatch;
pub use routing::receipt::probed_wire;
pub use serve::discarded_guard_refusal;
pub use serve::reject_unavailable_use;
pub use serve::step_clock_trace;
use std::future::Future;

pub struct ConnectionTraceContext {
    pub trace: [u8; 16],
    pub enabled: std::cell::Cell<bool>,
}

tokio::task_local! {
    pub static CONNECTION_TRACE: ConnectionTraceContext;
}

pub fn with_connection_trace<F: Future>(
    trace: [u8; 16],
    future: F,
) -> impl Future<Output = F::Output> {
    with_connection_trace_state(trace, false, future)
}

pub fn with_selected_connection_trace<F: Future>(
    trace: [u8; 16],
    future: F,
) -> impl Future<Output = F::Output> {
    with_connection_trace_state(trace, true, future)
}

/// Boxed before the scopes wrap it (`crate::durability::with_holder_deadline`).
fn with_connection_trace_state<F: Future>(
    trace: [u8; 16],
    enabled: bool,
    future: F,
) -> impl Future<Output = F::Output> {
    CONNECTION_TRACE.scope(
        ConnectionTraceContext {
            trace,
            enabled: std::cell::Cell::new(enabled),
        },
        // LOGDBG-C: the durable passes this connection issues carry its trace.
        crate::durability::with_holder_trace(trace, Box::pin(future)),
    )
}

pub fn diagnostic_connection_trace() -> Option<[u8; 16]> {
    CONNECTION_TRACE.try_with(|context| context.trace).ok()
}

/// Validated fresh-admission input handed to the owning authority.
#[derive(Clone, Copy)]
pub struct FreshAdmissionAttempt<'a> {
    pub character_id: CharacterId,
    pub admission_material: &'a [u8],
    pub game_session_id: GameSessionId,
    pub transport: AuthenticatedTransportRefV1,
    /// The bootstrap's supported capabilities, untrusted. ADMIT0 §4: the owner checks them
    /// against the Channel's required set only after authenticating the grant.
    pub supported_capabilities: &'a [u32],
}

impl std::fmt::Debug for FreshAdmissionAttempt<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("FreshAdmissionAttempt")
            .field("character_id", &self.character_id)
            .field("admission_material", &"[REDACTED]")
            .field("game_session_id", &self.game_session_id)
            .field("transport", &self.transport)
            .field("supported_capabilities", &self.supported_capabilities)
            .finish()
    }
}

/// One `ClientResume` attempt: the GameSession to resume, the untrusted reauthenticated
/// recovery credential and the fresh candidate transport of this connection.
pub struct ResumeAttempt<'a> {
    pub game_session_id: GameSessionId,
    pub recovery_material: &'a [u8],
    pub transport: AuthenticatedTransportRefV1,
    pub last_applied_server_sequence: u64,
    /// The resuming client's supported capabilities: a resume that lacks one the session
    /// selected is refused (CAP-NEG-1).
    pub supported_capabilities: &'a [u32],
}

/// Activity scope projection from the current durable session.
pub enum ActivityScopeProjection {
    /// This GameSession has no activity destination or return to protect.
    Ordinary,
    /// The admitted scope does not provide an activity classification.
    Unclassified,
    Snapshot(Vec<u8>),
}

impl ActivityScopeProjection {
    pub fn into_payload(self) -> Option<Vec<u8>> {
        match self {
            Self::Snapshot(payload) => Some(payload),
            Self::Ordinary | Self::Unclassified => None,
        }
    }
}

/// Authority-committed admission: the only state that lets a transport claim a
/// GameSession.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdmittedSession {
    pub game_session_id: GameSessionId,
    pub world_id: WorldId,
    pub channel_id: ChannelId,
    /// Present for the composed production fresh-admission path. Transport-only
    /// fixtures may omit it; the transport never invents or mutates actor authority.
    pub runtime_actor: Option<ExactActorRef>,
    /// #935 first-entry positioning of `runtime_actor`. Only a positioned actor
    /// may later become input-eligible.
    pub first_entry: FirstEntryOutcome,
    /// The admitted controller: the exact authenticated transport and the account whose
    /// presence the session holds. Transport-only fixtures omit it.
    pub controller: Option<ControllerBinding>,
    /// FND-02 continuity of this controller connection, current at the moment the
    /// connection ends (the next CommandId, server_sequence and spatial revision).
    pub continuity: SessionContinuity,
    /// C2: the Character item fence a fenced item write (the chest `USE` MINT) presents, read
    /// from the durable GameSession this connection serves: set from the committed fresh
    /// admission and refreshed from the committed resume. `None` when it could not be read or
    /// for transport-only fixtures; a `USE` on a chest is then refused. It is expected
    /// evidence only: every fenced write rechecks it against current durable authority.
    pub item_fence: Option<CurrentCharacterItemFence>,
}

/// FND-02 continuity of one admitted controller connection. A same-session recovery
/// resumes CommandId order and server_sequence from the value the lost connection ended
/// with, on a strictly newer connection generation (FND-04B §16).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionContinuity {
    /// Domain 15 cumulative revision, including discards at recovery snapshots.
    pub analyser_revision: u64,
    /// Domain 57 revision and once-per-login MOTD receipt; both survive reconnect/transfer.
    pub server_message_revision: u64,
    pub server_motd_sent: bool,
    /// IDLEKICK: transport traffic and same-session reconnects are not gameplay input.
    pub gameplay_idle: GameplayIdleState,
    pub connection_generation: u64,
    pub next_command_id: u64,
    pub server_sequence: u64,
    pub spatial_revision: u64,
    /// PLAYER_TRADE domain revision last delivered by this GameSession.
    pub player_trade_revision: u64,
    /// Last presentation domain revision delivered, shared by movement effects and sounds.
    pub presentation_revision: u64,
    /// The last `WORLD_OBJECT_OVERLAY` (domain 2) revision emitted to this connection, from
    /// either the join/resync snapshot or a committed-use delta (USE-WIRE-V1, #162 5868482467).
    /// Unlike `spatial_revision` (this actor's own per-actor counter), the door overlay is
    /// Channel-global, so this field is written from the live value actually sent, not trusted
    /// to already match it — see `serve_admitted`.
    pub overlay_revision: u64,
    /// Last complete own-actor vitals state actually transmitted.
    pub vitals_revision: u64,
    pub cooldown_revision: u64,
    /// `ACCOUNT_ACHIEVEMENT_NOTICES` (domain 13, ACHIEVEMENT-0 §5): `None` when the session did
    /// not select capability 8, which production never does before capability negotiation is
    /// composed. Otherwise the domain's revision: 0 at the session's first snapshot, plus 1 for
    /// each delta. It is cumulative per GameSession: a resume carries it and never resets it.
    pub achievement_notice_revision: Option<u64>,
    /// CAP-NEG-1: the capabilities selected at this GameSession's fresh admission. A resume or
    /// channel transfer carries them unchanged and never widens them.
    pub selected_capabilities: SelectedCapabilities,
    /// Whether this transport still owes the durable first-input receipt for
    /// a House handoff. A replacement cannot clear the old transport's flag.
    /// None preserves the admission authority's guard for other owners.
    pub house_input_pending: Option<bool>,
    /// ITEM-VIEW-1b: the item handle counter, the domain 9 and 11 high-water revisions and the
    /// open corpse. Used only with capability 4; a resume or channel transfer carries it.
    pub item_view: ItemViewContinuity,
    /// QUEST-LOG-WIRE-1: the domain 16 revision, the tracked quests and the query window. Used
    /// only with capability 16; a resume or channel transfer carries it.
    pub quest_log: QuestLogContinuity,
    /// ITEMLOOK1-RL-01: carried across resume and transfer with the GameSession.
    pub look: LookWindow,
    /// ATTACK-1b: the domain 10 revision, the last state sent and the command 11 and 12 windows.
    /// Used only with capability 17; a resume or channel transfer carries it.
    pub combat: CombatContinuity,
    /// MAP-WIRE-2: the last domain 17 revision sent. Used only with capability 18; a resume or
    /// channel transfer carries it, and the next connection's snapshot follows it.
    pub world_map_revision: u64,
    /// CHAT-WIRE-1: the last domain 12 revision sent. Used only with capability 7; it is
    /// cumulative per GameSession, so a resume or channel transfer carries it and the next
    /// snapshot follows it.
    pub chat_revision: u64,
    /// NPC-CMD-1a: the last domain 7 and 8 revisions sent. Used only with capability 3; a resume
    /// or channel transfer carries them and the next snapshot follows them.
    pub npc: NpcContinuity,
    /// CLOCK-1: the last domain 18 revision sent. Used only with capability 19; it is cumulative
    /// per GameSession, so a resume or channel transfer carries it and the next snapshot follows
    /// it.
    pub world_clock_revision: u64,
    /// WEATHER-1: the last domain 22 revision sent. Used only with capability 26; it is
    /// cumulative per GameSession, so a resume or channel transfer carries it and the next
    /// snapshot follows it.
    pub world_weather_revision: u64,
    pub tutorial_revision: u64,
    /// PARITY-EVENT-CALLBACKS-1: the last domain 40 revision and the (planned reset instant,
    /// minute) of the last countdown notice sent. Used only with capability 75; a resume or
    /// channel transfer carries them, so a reconnect never repeats a minute.
    pub server_save_revision: u64,
    pub server_save_sent: Option<(i64, u8)>,
}

impl SessionContinuity {
    /// A fresh admission: generation 1, first CommandId 1, no sequenced output yet, the
    /// baseline spatial revision 1, and no overlay observed yet (0, the door's own initial
    /// revision).
    pub const FRESH: Self = Self {
        analyser_revision: 0,
        server_message_revision: 0,
        server_motd_sent: false,
        gameplay_idle: GameplayIdleState::FRESH,
        connection_generation: ADMITTED_GENERATION,
        next_command_id: 1,
        server_sequence: 0,
        spatial_revision: 1,
        player_trade_revision: 0,
        presentation_revision: 0,
        overlay_revision: 0,
        vitals_revision: 0,
        cooldown_revision: 0,
        achievement_notice_revision: None,
        selected_capabilities: SelectedCapabilities::NONE,
        house_input_pending: None,
        item_view: ItemViewContinuity {
            handle_counter: 0,
            inventory_revision: 0,
            container_revision: 0,
            open_corpse: None,
            views_revision: 0,
            view_commands: ViewCommandWindow::EMPTY,
            last_plain_use: None,
        },
        quest_log: QuestLogContinuity::FRESH,
        look: LookWindow::EMPTY,
        combat: CombatContinuity::FRESH,
        world_map_revision: 0,
        chat_revision: 0,
        npc: NpcContinuity {
            conversation_revision: 0,
            window_revision: 0,
        },
        world_clock_revision: 0,
        world_weather_revision: 0,
        tutorial_revision: 0,
        server_save_revision: 0,
        server_save_sent: None,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ControllerBinding {
    pub transport: AuthenticatedTransportRefV1,
    pub account_id: [u8; 16],
}

/// Outcome of turning an ended admitted connection into durable control loss.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlLossResult {
    /// No controller binding, or the session is no longer this controller's.
    NotApplicable,
    /// The durable GameSession is RECONNECTABLE and the Channel owner mirrors the epoch.
    Recorded,
    /// Current authority refused the loss; nothing changed.
    Refused,
    /// The durable outcome could not be proven within the bounded reconciliation.
    Unknown,
    /// The ended controller had resumed a lost session, but its loss after the resume
    /// could not be recorded (resumed history unproven or refused); the session is
    /// released instead of staying ACTIVE on a dead transport.
    ResumedHistory,
    /// LOGOUT-WIRE-1 (§1.6): the current row is TERMINAL. A release committed but its
    /// acknowledgement was lost; the lifecycle reconciles the session (`reconcile_terminal`).
    Terminal,
}

/// Outcome of the FND-04B §6 grace-expiry release of a recorded control loss.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GraceExpiryResult {
    /// No controller binding, or the session is no longer a reconnectable loss
    /// (resumed, replaced or already released by another owner).
    NotApplicable,
    /// The durable session is TERMINAL, its claims are released and the Channel
    /// actor is removed.
    Released,
    /// The outcome could not be proven within the bounded attempts.
    Unknown,
}

/// Outcome of #935 first-entry positioning for one admitted session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FirstEntryOutcome {
    /// Transport-only fixture: there is no Channel runtime actor.
    #[cfg_attr(not(test), allow(dead_code))]
    NotApplicable,
    /// The Channel owner wrote the start position.
    Positioned,
    /// The same initialization had already completed; nothing was written.
    Reconciled,
    /// Current authority no longer matches the admission; nothing was written.
    RefusedStaleAuthority,
    /// Current authority could not be read; nothing was written.
    RefusedUnavailable,
    /// Positioned and otherwise initialized; the connection or resume retries final spell repair.
    AwaitingSpellRepair,
    /// The Channel owner refused the write; nothing was written.
    RefusedByChannel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdmissionRefusal {
    ChannelSwitch(oteryn_protocol_oteryn::channel_switch::SwitchStatus),
    /// PREMCHAN: authenticated destination entry requires current Premium. Clients that select
    /// the Premium refusal capability receive the trigger in the terminal refusal.
    PremiumRequired(oteryn_protocol_oteryn::premium_refusal::PremiumTriggerKind),
    /// The material or current owner facts do not admit this attempt.
    Rejected,
    /// The owning authority could not decide; nothing was admitted.
    Unavailable,
    /// Fresh admission exhausted its wait for the single PostgreSQL holder.
    PostgresHolderUnavailable {
        waited: std::time::Duration,
    },
    /// Refused with an N8 admission refusal code (ARCH-LOGIN-FIRST-PACKETS-V1 §1.2); nothing
    /// was admitted. The client receives the code in one `ProtocolError` before the close.
    Classified(FoundationProtocolError),
    /// Authenticated capacity refusal with a bounded server-owned FIFO position.
    Queued(oteryn_protocol_oteryn::admission_queue::AdmissionQueue),
    /// ADMIT0 §4: an authenticated recovery whose support lacks the Channel's required set.
    /// Sent as `RECOVERY_CAPABILITY_REQUIRED` (1118, CP D1187); no claim is released and no
    /// recovery grant is consumed.
    RecoveryCapabilityRequired,
}

impl AdmissionRefusal {
    pub fn protocol_error(self) -> Option<FoundationProtocolError> {
        match self {
            Self::Classified(error) => Some(error),
            Self::PostgresHolderUnavailable { .. } => {
                Some(FoundationProtocolError::AdmissionRootUnavailable)
            }
            _ => None,
        }
    }
}

/// Names one step before a session exists that no retry can complete: the stored state or this
/// node's content must change first. Step and reason only, never a player identity.
pub fn report_permanent_admission_failure(step: &'static str, reason: &'static str) {
    let trace = diagnostic_connection_trace().map(super::format_connection_trace);
    let mut line = oteryn_error_codes::Line::new(
        oteryn_error_codes::Level::Error,
        "admission",
        "admission_permanent_failure",
    )
    .field("step", oteryn_error_codes::FieldValue::Token(step))
    .field("reason", oteryn_error_codes::FieldValue::Token(reason));
    if let Some(trace) = trace.as_deref() {
        line = line.trace(trace);
    }
    oteryn_error_codes::emit("oteryn-game-server", &line);
}

/// The refusal of such a step: named for the operator, silent for the client as before.
pub fn refuse_permanently(step: &'static str, reason: &'static str) -> AdmissionRefusal {
    report_permanent_admission_failure(step, reason);
    AdmissionRefusal::Unavailable
}

/// Splits a durable step for the admission retry loop: a failure that can pass is the error the
/// budget retries, a permanent one is a value that ends the loop with its fixed log token.
pub fn settle_admission_step<T>(
    result: Result<T, crate::durability::DurabilityError>,
) -> Result<Result<T, &'static str>, AdmissionRefusal> {
    match result {
        Ok(value) => Ok(Ok(value)),
        Err(error) => error
            .permanent_reason()
            .map_or(Err(AdmissionRefusal::Unavailable), |reason| Ok(Err(reason))),
    }
}

/// The terminal outcome of one `ACCOUNT_ACHIEVEMENTS_QUERY` (display contract §3.3, §4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountAchievementsReply {
    /// The encoded `AccountAchievementsResult` of the page.
    Page(Vec<u8>),
    /// `REJECTED` with this registered operation-terminal code and no rows (FND-02 §18):
    /// `PAYLOAD_LIMIT_EXCEEDED` for a reply over its bounds, `ACCOUNT_DATA_INTEGRITY` for a fact
    /// under a key the catalogue lacks.
    Terminal(FoundationProtocolError),
    /// No controller, a malformed query, unreadable storage or a malformed row: `REJECTED`, no
    /// rows, no code.
    Rejected,
}

/// The outcome of one step: its disposition and, only when it moved, the new observation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StepOutcome {
    pub disposition: StepDisposition,
    pub moved_to: Option<WorldSpatialObservation>,
}

impl StepOutcome {
    pub const fn rejected() -> Self {
        Self {
            disposition: StepDisposition::Rejected,
            moved_to: None,
        }
    }

    /// SPEED-1: a second step requested while one waits in the pacing buffer. Encoded as
    /// `TOO_EARLY` only for a session that selected capability 13, otherwise as `REJECTED`.
    pub const fn too_early() -> Self {
        Self {
            disposition: StepDisposition::TooEarly,
            moved_to: None,
        }
    }
}

/// The command identity of one `USE_INTENT` (C2): its FND-02 `CommandRef` parts and the
/// admitted session's Character item fence. Never client input beyond the CommandId, which the
/// connection loop has already sequenced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UseCommand {
    pub game_session_id: GameSessionId,
    pub command_id: u64,
    pub item_fence: Option<CurrentCharacterItemFence>,
}

/// The outcome of one `USE_INTENT`: its disposition and, only when it committed a transition,
/// the resulting `WORLD_OBJECT_OVERLAY` delta entry (USE-WIRE-V1, #162 5868482467).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UseOutcome {
    pub disposition: oteryn_protocol_oteryn::world_object::UseDisposition,
    /// Immutable reward-mint event ID for an admitted treasure claim.
    pub reward_granted: Option<[u8; 16]>,
    pub committed: Option<oteryn_protocol_oteryn::world_object::WorldObjectOverlayEntry>,
    /// ACH-NOTIFY-1/2: what the grant of this `USE` earned, after its commit. The loop acts on
    /// it only for a session that selected capability 8.
    pub earned: EarnedNotice,
    /// The gate message id of a `SEALED` outcome (1 to 127): carried to the result under
    /// capability 11, required by the codec for `SEALED` and absent for every other disposition.
    pub gate_message_id: Option<u8>,
    pub potion_utterance: Option<oteryn_protocol_oteryn::world_object::PotionUtterance>,
    /// PARITY-REFUSAL-DETAIL-1: the refusal detail the disposition alone does not name (the
    /// floor of a target out of reach). `None` sends the disposition's own detail under
    /// capability 66; nothing is sent without it.
    pub refusal_detail: Option<oteryn_protocol_oteryn::refusal_detail::RefusalDetail>,
}

impl UseOutcome {
    pub const fn rejected() -> Self {
        Self {
            disposition: oteryn_protocol_oteryn::world_object::UseDisposition::Rejected,
            committed: None,
            earned: EarnedNotice::NoneEarned,
            reward_granted: None,
            gate_message_id: None,
            potion_utterance: None,
            refusal_detail: None,
        }
    }
}

/// The notice of one command's achievement grant (ACH-NOTIFY-2). `Unknown` is never
/// `NoneEarned`: with capability 8 it ends the connection, so the client resynchronises the
/// watermark from the domain-13 snapshot. The grant itself stays durable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EarnedNotice {
    /// No grant applied, or it was `AlreadyHeld` or `Retired`.
    NoneEarned,
    /// A committed `Granted` grant and its notice.
    Earned(AchievementEarned),
    /// A grant may have committed `Granted`, but its notice could not be derived.
    Unknown,
}

/// Fresh identifiers for one connection attempt.
pub trait ConnectionIdentifiers {
    /// `None` when no unpredictable identifier can be produced.
    fn game_session_id(&self) -> Option<GameSessionId>;
    fn transport_ref(&self) -> Option<AuthenticatedTransportRefV1>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionEnd {
    /// Closed before admission after a Foundation protocol violation.
    ProtocolViolation(FoundationProtocolError),
    /// Admission refused by the owning authority; nothing was admitted.
    AdmissionRefused(AdmissionRefusal),
    /// Resume was refused or could not be proven; nothing was resumed.
    ResumeUnavailable,
    /// Admitted, then closed after unsupported post-admission input.
    AdmittedThenClosed(AdmittedSession, FoundationProtocolError),
    /// Admitted, then the peer closed or the transport failed.
    AdmittedThenDisconnected(AdmittedSession),
    /// Admitted, then reading the next frame failed at the transport layer.
    AdmittedThenFrameReadFailed(AdmittedSession, std::io::ErrorKind),
    /// Admitted, then the authenticated liveness cadence proved playable control lost
    /// (`DISCONNECT-PROTECTION-V1` §1). No durable session state is changed here.
    AdmittedThenControlLost(AdmittedSession),
    /// LOGOUT-WIRE-1 (§1.6): admitted, then logged out. The terminal release committed before
    /// `ACCEPTED` was written, so no control loss follows.
    AdmittedThenLoggedOut(AdmittedSession),
    /// The transport failed before admission.
    TransportFailed,
}

/// Admitted connection generation issued with `ServerAccepted`.
pub const ADMITTED_GENERATION: u64 = 1;

/// FND-02 §17 liveness cadence of one admitted connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LivenessPolicy {
    pub interval: std::time::Duration,
    /// Consecutive unanswered probes that prove playable control lost.
    pub missed_limit: u32,
}

/// Out-of-combat cadence: `FND04B-LIVENESS-IDLE-PROBE-MS` and `FND04B-LIVENESS-IDLE-MISSED`
/// (`DISCONNECT-PROTECTION-V1` §1, provisional until measured). The combat cadence is registered
/// but not composed: no combat state exists yet.
pub const IDLE_LIVENESS: LivenessPolicy = LivenessPolicy {
    interval: std::time::Duration::from_millis(5_000),
    missed_limit: 3,
};

tokio::task_local! {
    // The listener owns this slot from admission through snapshot publication.
    pub static FRESH_CHANNEL_ACCEPTANCE: std::cell::RefCell<Option<Vec<u8>>>;
}

pub fn take_fresh_acceptance() -> Option<Vec<u8>> {
    FRESH_CHANNEL_ACCEPTANCE
        .try_with(|acceptance| acceptance.borrow_mut().take())
        .ok()
        .flatten()
}

/// The `ACTOR_VITALS` delta (domain 3, delta type 1) from the last transmitted revision to `to`, at the
/// sequence after `sequence`; `None` on an encoding fault. The complete value
/// may coalesce multiple actual owner changes from the last transmitted revision.
/// Dispositions 7 to 10 and 25 exist only under capability 15: a session without it
/// gets `Rejected`, the one refusal it can decode, for any of them. So does a session without
/// capability 11 for the dispositions 11 to 17 (WORLD-INTERACTION-0 §10.1), and a session without
/// capability 22 for the dispositions 18 and 19 (RUNE-USE-0 §4).
pub fn negotiated_use_disposition(
    capabilities: UseCapabilities,
    disposition: UseDisposition,
    gate_message_id: Option<u8>,
) -> (UseDisposition, Option<u8>) {
    let UseCapabilities {
        item_use,
        world_interaction,
        rune_use,
    } = capabilities;
    if (disposition.needs_world_interaction() && !world_interaction)
        || (disposition.needs_rune_use() && !rune_use)
    {
        return (UseDisposition::Rejected, None);
    }
    // `SEALED` carries its gate message id and no other disposition does; a mismatch is a server
    // fault, and the one refusal every session can decode replaces it.
    let valid_gate = match (disposition, gate_message_id) {
        (UseDisposition::Sealed, Some(id)) => (1..=MAX_GATE_MESSAGE_ID).contains(&id),
        (UseDisposition::Sealed, None) | (_, Some(_)) => false,
        (_, None) => true,
    };
    if !valid_gate {
        return (UseDisposition::Rejected, None);
    }
    match disposition {
        UseDisposition::RequirementNotMet
        | UseDisposition::Exhausted
        | UseDisposition::Full
        | UseDisposition::NoTarget
        | UseDisposition::PremiumRequired
            if !item_use =>
        {
            (UseDisposition::Rejected, None)
        }
        other => (other, gate_message_id),
    }
}

/// The capabilities that widen the USE result: 15 `ITEM_USE_V1`, 11 `WORLD_INTERACTION_V1` and 22
/// `RUNE_USE_V1`.
#[derive(Debug, Clone, Copy)]
pub struct UseCapabilities {
    pub item_use: bool,
    pub world_interaction: bool,
    pub rune_use: bool,
}

pub fn vitals_delta_publishable(value: &ActorVitals, death_occurrence_selected: bool) -> bool {
    !death_occurrence_selected
        || value.health != 0
        || value.max_health == 0
        || value.death_occurrence_id.is_some()
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static STALL_OPTIONAL_JOIN_STAGE: ();
    pub static OMIT_OPTIONAL_JOIN_ENRICHMENT: ();
    /// The proof gets the whole join deadline: a case about its use needs one on a slow host too.
    pub static PATIENT_RECONNECT_PROOF: ();
}

/// Reserve the greater part of the remaining shared budget for required
/// admission work. Unlike required stages, this best-effort enrichment keeps
/// its own small total cap. A ready optional observation still gets an immediate poll.
pub async fn join_optional_stage<T>(stage: impl Future<Output = T>) -> Option<T> {
    #[cfg(any(test, feature = "test-support"))]
    if OMIT_OPTIONAL_JOIN_ENRICHMENT.try_with(|()| ()).is_ok() {
        return None;
    }
    let Some(deadline) = crate::durability::holder_deadline() else {
        return Some(stage.await);
    };
    let now = tokio::time::Instant::now();
    let allowance =
        (deadline.saturating_duration_since(now) / 8).min(std::time::Duration::from_millis(200));
    #[cfg(any(test, feature = "test-support"))]
    if STALL_OPTIONAL_JOIN_STAGE.try_with(|()| ()).is_ok() {
        return tokio::time::timeout_at(
            now + allowance,
            crate::durability::with_holder_deadline(now + allowance, std::future::pending::<T>()),
        )
        .await
        .ok();
    }
    tokio::time::timeout_at(
        now + allowance,
        crate::durability::with_holder_deadline(now + allowance, stage),
    )
    .await
    .ok()
}

pub async fn join_stage<T>(
    deadline: Option<tokio::time::Instant>,
    stage: impl Future<Output = T>,
) -> Option<T> {
    if let Some(deadline) = deadline {
        // The join deadline bounds holder waits only; a stage that starts after it
        // still runs and is refused only if it has to wait for the holder.
        Some(crate::durability::with_holder_deadline(deadline, stage).await)
    } else {
        Some(stage.await)
    }
}

/// Selects the leaf deadline required by decision A: a join may extend an
/// existing wait bound, but an expired join can never shorten that bound.
pub(super) fn join_leaf_deadline(leaf_bound: std::time::Duration) -> Option<tokio::time::Instant> {
    crate::durability::holder_deadline()
        .map(|join| join.max(tokio::time::Instant::now() + leaf_bound))
}

/// Bounds one join-path leaf wait while leaving the same wait unbounded outside a join.
pub async fn join_leaf_wait<T>(
    leaf_bound: std::time::Duration,
    wait: impl Future<Output = T>,
) -> Option<T> {
    match join_leaf_deadline(leaf_bound) {
        Some(deadline) => tokio::time::timeout_at(deadline, wait).await.ok(),
        None => Some(wait.await),
    }
}

/// The domain 7 delta replacing the whole conversation, from `revision` at the sequence after
/// `sequence`, with the new revision; `None` on an encoding fault.
pub fn npc_conversation_delta(
    generation: u64,
    sequence: u64,
    revision: u64,
    conversation: &NpcConversation,
) -> Option<(u64, Vec<u8>, u64)> {
    let delta_sequence = sequence.checked_add(1)?;
    let to = revision.checked_add(1)?;
    let payload = encode_npc_conversation(conversation).ok()?;
    let frame = encode_state_delta(
        generation,
        delta_sequence,
        STATE_DOMAIN_NPC_CONVERSATION,
        revision,
        to,
        DELTA_TYPE_NPC_CONVERSATION_V1,
        &payload,
    )
    .ok()?;
    Some((delta_sequence, frame, to))
}
