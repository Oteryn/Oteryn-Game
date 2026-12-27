//! Production gameplay TCP/TLS seam. Transport-only: Foundation owns protocol
//! semantics and the composed owners decide admission.

include!(concat!(env!("OUT_DIR"), "/mechanic_methods.rs"));
include!(concat!(env!("OUT_DIR"), "/mechanic_modules.rs"));

// Test mounts, including #[path] mounts, share this block.
// Keep sorted by module name; insert in order, never append.
mod activity_content;
mod activity_cycles;
mod activity_departed;
mod activity_lifecycle;
mod activity_logout;
mod activity_recovery;
mod activity_recovery_admission;
pub mod activity_runtime;
mod activity_terminal_release;
pub mod actor_spell;
mod admission_queue;
mod adventurers_stone;
mod analyser;
pub mod analytics_spool;
pub mod atelier;
mod attack;
mod automatic_spell_progression;
mod background_sweep;
mod bank_npc;
mod bed_regen;
mod bed_sleep;
mod bed_sleep_production;
mod boss_activity;
pub mod bulletin;
mod bundle_chest;
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod bundle_gates_tests;
mod bundle_ladder;
mod bundle_map_position;
mod cake_event;
mod capabilities;
mod carried_recipes;
mod cast_observer;
pub mod channel_journal;
mod channel_states;
mod character_gameplay_fence;
mod character_home_town;
mod character_progression_binding;
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod character_progression_binding_tests;
pub mod charm;
mod chat_intent;
mod chat_relay;
mod coin_use;
mod combat_lock_fact;
mod command_write;
mod committed_reply;
mod composed_admission;
#[cfg(any(test, feature = "test-support"))]
pub mod composed_test_owner;
mod condition_persistence;
mod condition_snapshots;
mod connection;
mod connection_source;
mod consume_transform_use;
mod container_view;
mod control_loss;
mod control_loss_reconciliation;
mod corpse_decay;
mod cosmetic_item_use;
mod creature_field;
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod crystal_map_traversal_tests;
mod daily_world_variants;
mod dawnport_departure;
mod dawnport_trial;
mod death_followups;
/// DEATH-ML-LOSS-1 (CP D1433, #2193 Codex P1 4304911165) on PostgreSQL 18.6: a trained actor
/// whose death lowers its build is rebased onto the receipt's post-loss build at respawn, so its
/// next training save commits on the lowered durable build instead of returning `Unknown`.
#[cfg(test)]
#[path = "tests/death_ml_loss_postgres.rs"]
mod death_ml_loss_postgres;
mod debts;
mod depot;
mod echo_warden;
mod effective_rooms;
mod encounter_phases;
mod endgame_entry;
mod endgame_room_policy;
mod entity_names;
mod equipment_move;
mod equipment_reflection;
mod falcon_chests;
mod field_removal;
mod first_vocation_vitals;
pub mod fresh_evidence;
mod furniture_catalog;
mod game_reconnect_key;
pub mod gameplay_drain;
mod gameplay_idle_presence;
mod gem_atelier_drops;
mod grizzly_boss;
mod grizzly_kills;
mod grizzly_rewards;
mod guild_bank;
mod guild_chat;
mod guild_emblem;
mod guild_war;
mod herald_fire_fields;
mod highscores;
mod hive_shared_kills;
#[cfg(test)]
mod holder_fifo_contract_tests;
mod house_base_decorations;
mod house_destroy;
mod house_furnishing;
mod house_item_use;
mod house_query;
mod house_transfer;
mod hunting_stamina;
mod imbuement_clock;
mod input_gate;
mod inventory_capacity;
mod item_craft;
mod item_look;
mod item_move;
mod item_ref_admission;
mod item_spell_augments;
mod item_transform;
mod item_use;
pub use item_use::premium_scroll::run_premium_scroll_grants;
mod item_view;
#[cfg(test)]
mod item_writer_contract_tests;
mod journal_logout;
mod kill_reward;
mod last_position;
mod level_up_live;
mod list_corpse;
mod list_end;
mod list_saver;
mod list_training;
mod listener;
mod logout;
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod logout_tests;
mod loop_move;
mod loop_training;
mod lost_items;
pub mod mail;
mod map_door;
mod map_ladder;
mod mining;
mod monk_save;
mod monster_ai_cycle;
mod monster_combat_states;
mod monster_plan;
mod monster_profile_cycle;
#[allow(
    dead_code,
    reason = "Private source-qualified monster owner ABI is native-tested; shipping gameplay loop activation remains a separate integration gate"
)]
mod monster_quest_death;
mod monster_reflection;
mod mount_taming;
#[cfg(feature = "qualification-taming")]
pub use mount_taming::arm_qualification_taming_draw;
mod native_activity;
mod native_activity_return;
mod native_claim_reward;
mod native_cue_offer;
mod newhaven_arrival;
mod newhaven_travel;
pub mod node_metrics;
mod novelty_item_use;
mod npc_actor;
mod npc_command;
mod npc_talk;
mod npc_trade_command;
mod npc_travel;
mod npc_voice;
mod online_record;
mod outburst_entry;
mod owner_copy;
mod paced_movement;
pub mod party_command;
mod party_kill_settlement;
mod party_skull;
mod party_spell_feedback;
mod party_spell_owner;
mod party_xp;
mod party_xp_command;
mod plain_object;
mod platform_jail;
mod player_death_items;
mod player_limit;
mod premium_overview;
mod primal_callbacks;
mod primal_entry;
mod primal_menace;
mod primal_pods;
mod private_channel_world;
mod proficiency_checkpoint;
mod promotion_death;
mod promotion_login;
mod public_kill_statistics;
mod pvp_death;
mod pvp_expert;
mod pvp_live;
mod quest_admission;
mod quest_batch3_c;
mod quest_callbacks;
mod quest_collections;
mod quest_death_loot;
mod quest_disguise;
mod quest_door_uses;
mod quest_hits;
mod quest_kill_objectives;
mod quest_kills;
mod quest_log_source;
mod quest_peer_use;
mod quest_stage_events;
mod quest_terrain_uses;
mod quest_timer_cycle;
mod quest_tool_use;
mod raid_live;
mod raid_live_world;
mod raid_notices;
mod raid_schedule;
mod resting_area;
mod resume;
mod reward_bag_use;
mod rotten_blood_callbacks;
pub mod rotten_blood_dispatch;
mod rotten_blood_entry;
mod rune_use_bridge;
mod seam_rooms;
pub mod server_save_countdown;
mod serving;
pub mod session_ingress;
mod soul_kill_live;
mod soul_war_callbacks;
mod soul_war_cloak_blood;
mod soul_war_entry;
mod soul_war_malice;
mod soul_war_scene;
mod soul_war_world;
mod soul_war_world_raid;
mod soulpit;
mod source_boss_exit;
mod source_death;
mod source_item_cycle;
mod source_names;
pub use soulpit::runtime as soulpit_runtime;
pub use soulpit::{
    BossActivityHandoff, BossActivityHandoffSlot, SoulpitCoreSelection, SoulpitEntryIntent,
};
mod source_pvp_expiry;
mod source_volatile_items;
pub mod spectate_session;
mod spell_access_facts;
mod spell_catalog;
mod spell_character_facts;
mod spell_cooldowns;
mod spell_magnitude_facts;
mod spell_parameter_cast;
pub mod spell_premium_coordinator;
mod spell_presentation_publisher;
mod spite_global;
mod spite_step;
mod stash;
mod tcp_tls;
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[allow(clippy::expect_used)]
mod tests;
mod tibiadrome;
mod timed_item;
mod timed_item_clock;
mod timed_item_content;
mod timed_item_save;
mod timed_item_use;
mod timed_item_wire;
mod torch_lifecycle;
mod tutorial_corruptor;
mod tutorial_movement;
mod tutorial_session;
mod use_admission;
mod use_receipt_recovery;
#[cfg(test)]
#[path = "../../tests/support/value_command_guard.rs"]
mod value_command_inventory;
mod viola_book;
mod vip_presence;
mod vocation_choice;
mod weapon_charge;
pub mod weapon_proficiency;
mod wire_position;
mod world_event;
mod world_login_info;
mod world_map;
/// ADMIT0: the boot-bound Channel required gameplay capabilities (D1081-D1084).
pub mod world_required_capabilities;
mod world_required_field_guard;
mod world_respawns;
pub mod world_spatial;
// End sorted module declarations.

use crate::map::boot::BundleCollisionIndexExt;
use bundle_map_position::bundle_map_position;
#[cfg(test)]
use bundle_map_position::bundle_world_map;
pub use coin_market::reconcile_coin_market;
#[doc(hidden)]
pub use connection::join_recovery::UnpublishedJoin;
pub use connection::{GameplayIdlePolicy, IDLE_LIVENESS, quest_log};
pub use debts::DEBTS_AT_STOP;
pub use item_move::CorpsePickupError;
pub use last_position::LastPositionFlush;
pub use list_saver::LIST_SAVED_AT_STOP;
pub use npc_command::validate_quest_reward_offers;
pub use npc_talk::NpcTalkBook;
pub use paced_movement::{AutoWalkRoute, AutoWalkTarget};
pub use player_limit::ChannelPlayerLimit;
pub use promotion_login::PremiumSessions;
pub use quest_callbacks::load_step_content;
pub use raid_notices::{ChannelBroadcastRefusal, ChannelMessages, ChannelNotice};
pub use seam_rooms::SeamRooms;
#[allow(
    unused_imports,
    reason = "Retain the original presentation type path during the ADR-0019 carve"
)]
pub use spell_presentations::PreparedPresentation as PreparedSpellPresentation;
pub use staff::StaffReply;
pub use store::{
    ReopenedStoreServices, StorePurchaseMode, StoreServiceRestoreError, drain_prey_store_recovery,
    prey_store_price_list_pair, reopened_store_services, restore_store_services,
    run_prey_store_recovery, run_retained_store_reconciliation,
    run_store_delivery_status_reconciliation, run_store_receipt_outbox, with_store_offer,
};

use crate::achievement_catalogue::AccountAchievementsRequest;
use crate::content::NativeEntryMovementCells;
use crate::domain;
use crate::durability::DurabilityRoot;
use crate::durability::admission_authority_guards::AdmissionGuardStore;
use crate::durability::character_authority::{
    CharacterAuthorityError, ReconciledCharacterAuthority,
};
use crate::durability::fresh_admission::{
    ExpiredLossReleaseV1, FreshAdmissionStore, FreshLossReconciliation, FreshReconciliation,
};
use crate::durability::fresh_admission_composition::FreshAdmissionSubject;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::runtime_scope_assignment::{AssignmentState, NodeIncarnationProof};
use crate::foundation::FoundationProtocolError;
use crate::foundation::admission_authority_publication::{
    AdmissionAuthorityGuardKeyV1, AdmissionAuthorityGuardStateV1, FreshAdmissionClaimTransitionV1,
};
use crate::foundation::fnd04_verifier::{
    Fnd04ConsumerError, FreshDurabilityCurrentAuthorityV1, FreshDurabilityTrustContext,
    check_fresh_grant_alone_v1, fresh_grant_signing_key_id, recovery_source_sealed,
    verify_fresh_grant_durability_v1,
};
use crate::foundation::fresh_admission_durability::{
    FreshAdmissionCommitAuthorizationV1, FreshAdmissionCommitRequestV1,
    FreshAdmissionDurabilityFlowV1, FreshAdmissionDurabilityPortV1, FreshAdmissionDurableOutcomeV1,
    FreshAdmissionOperationV1, FreshAdmissionSubmissionV1,
};
use crate::foundation::{
    AccountPresenceClaimV1, ControlLossAuthorizationV1, ControlLossCauseV1, ControlLossEpochRefV1,
    ControlLossFlowV1, ControlLossHistoryV1, ControlLossMark, ControlLossObservationV1,
    ControlLossOutcomeV1, ControlLossSourceV1, ReconnectDurabilityErrorV1,
    RecoveryProtectionContinuityV1, RecoveryProtectionRearmV1, RecoveryProtectionUseV1,
};
pub use command_write::{PendingCommand, ReceiptOutcome, ReceiptReadFailure};
pub(crate) use command_write::{
    WriteState, current_write, database_unreadable, record_committed, record_unresolved,
    unresolved_write, with_command_identity, with_command_write, with_wire_identity,
};
use connection::{
    AccountAchievementsReply, AdmissionRefusal, AdmittedSession, ConnectionIdentifiers,
    ControlLossResult, ControllerBinding, FirstEntryOutcome, FreshAdmissionAttempt,
    FreshAdmissionAuthority, GraceExpiryResult, SessionContinuity, StepOutcome, UseOutcome,
};
pub use fresh_evidence::{EvidenceUnavailable, FreshEvidenceSource};
use kill_reward::{KillRelease, KillReleaseMark, ReleaseEnd};
use oteryn_foundation::CancellationToken;
use oteryn_protocol_oteryn::item_look::ItemLookResult;
use oteryn_protocol_oteryn::item_view::ItemHandle;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::future::{Future, poll_fn};
use std::pin::{Pin, pin};
use std::sync::Arc;
use std::task::Poll;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, Semaphore};
use tokio_rustls::rustls;
use world_spatial::{ActorPosition, StepDirection, StepDisposition, WorldSpatialObservation};
use {
    crate::foundation::{
        AuthenticatedTransportRefV1, ChannelId, ChannelRuntimeV1, CharacterWorldEligibilityClaimV1,
        ExactActorRef, FirstEntryPosition, GameSessionAuthoritySnapshot, GameSessionId,
        GameSessionState, PlayerActorReservation, RuntimeScopeRefV1, ScopeOwnershipGeneration,
        WorldId,
    },
    oteryn_gameplay_domain::domain::carrier_values::CarrierError,
};

/// Parses this crate's large embedded documents before the node serves.
pub fn preload_content() {
    furniture_catalog::preload_content();
    monster_ai_cycle::companion::welter::preload_content();
    quest_callbacks::phosphorus::preload_content();
    store::preload_content();
    world_respawns::secret_chamber_blooms::preload_content();
}

/// Registered Server Seam hard maximum of pre-admission connections
/// (`NET03-PREADMISSION-CONNECTIONS`). A player who is online holds none of them.
pub const MAX_CONNECTIONS: usize = 256;
/// Registered hard maximum of all open connections of one node, the players online included
/// (`NET03-NODE-CONNECTIONS`).
pub const MAX_NODE_CONNECTIONS: usize = 2 * MAX_CONNECTIONS;
/// Registered Server Seam hard maximum of concurrent handshake/auth units.
pub const MAX_HANDSHAKE_UNITS: usize = 64;
/// Largest entry frame that waits for its admission without a handshake unit. A bootstrap with
/// the largest admission material and capability list fits. All pre-admission connections
/// together retain at most 8 MiB this way; a larger frame keeps its unit.
const MAX_ENTRY_FRAME_WITHOUT_UNIT: usize = 32 * 1024;

/// Pause after a listener accept error before accepting again.
const ACCEPT_ERROR_PAUSE: Duration = Duration::from_millis(100);

/// Longest time a peer keeps its handshake unit for the TLS handshake, and again for the body
/// of a large entry frame.
const HANDSHAKE_DEADLINE: Duration = Duration::from_secs(5);

/// Caller-supplied listener budgets. Values may reduce, never exceed, the
/// registered maxima; the entry deadline has no default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListenerLimits {
    connections: usize,
    handshake_units: usize,
    entry_deadline: Duration,
    handshake_deadline: Duration,
}

impl ListenerLimits {
    /// Another bound than [`HANDSHAKE_DEADLINE`] on the time a peer keeps its handshake unit.
    #[must_use]
    pub fn with_handshake_deadline(self, handshake_deadline: Duration) -> Option<Self> {
        (!handshake_deadline.is_zero()).then_some(Self {
            handshake_deadline,
            ..self
        })
    }

    /// Whether one more connection may be accepted, with `open` connections of which
    /// `entering` are not past their admission.
    fn has_room(&self, open: usize, entering: usize) -> bool {
        entering < self.connections && open < Self::open_for(self.connections)
    }

    /// All open connections, players online included, beside `connections` before admission.
    const fn open_for(connections: usize) -> usize {
        connections.saturating_mul(2)
    }

    pub fn new(
        connections: usize,
        handshake_units: usize,
        entry_deadline: Duration,
    ) -> Option<Self> {
        ((1..=MAX_CONNECTIONS).contains(&connections)
            && (1..=MAX_HANDSHAKE_UNITS).contains(&handshake_units)
            && !entry_deadline.is_zero())
        .then_some(Self {
            connections,
            handshake_units,
            entry_deadline,
            handshake_deadline: HANDSHAKE_DEADLINE,
        })
    }
}

/// How one accepted connection ended; production ignores it.
pub trait ConnectionObserver {
    fn ended(&self, end: connection::ConnectionEnd);
}

impl ConnectionObserver for () {
    fn ended(&self, _: connection::ConnectionEnd) {}
}

pub use listener::serve_listener;
#[cfg(test)]
use listener::{LostControl, control_loss_lifecycle};
/// Output of `primary`, or `None` when `stop` completes first.
async fn first<T>(primary: impl Future<Output = T>, stop: impl Future<Output = ()>) -> Option<T> {
    let mut primary = pin!(primary);
    let mut stop = pin!(stop);
    poll_fn(|context| {
        if let Poll::Ready(value) = primary.as_mut().poll(context) {
            return Poll::Ready(Some(value));
        }
        stop.as_mut().poll(context).map(|()| None)
    })
    .await
}

/// Owners already composed by the caller: the durability root, the reconciled
/// #414 Character authority, and this GameNode's #415 incarnation holding the
/// served Channel.
pub struct GameplaySeamOwners<'a, 'f, 's> {
    /// The environment's ADM-G8 spool adapter, when configured.
    pub analytics_spool: Option<std::sync::Arc<analytics_spool::AnalyticsSpool>>,
    /// Validated once by the composition root before serving.
    pub platform_enforcement_enabled: bool,
    pub chat_relay_keys_file: Option<&'a std::path::Path>,
    /// Optional Platform client already prepared by the composition root.
    pub premium_client: Option<crate::premium::client::PremiumSnapshotClient>,
    pub cast: Option<cast::CastRuntimeConfig>,
    /// Sealed bounded templates issued by the same existing Content activation owner.
    pub activity_templates:
        &'a [crate::content::bosses::activity_template::QualifiedActivityRoomTemplate],
    pub soulpit_template:
        Option<&'a crate::content::soulpit_activity::QualifiedSoulpitActivityTemplate>,
    pub gameplay_idle_policy: connection::GameplayIdlePolicy,
    pub store_purchases: StorePurchaseMode,
    pub store: Option<crate::native_admission_source::store::StoreClient>,
    pub coins: Option<crate::native_admission_source::coins::CoinClient>,
    /// The composition root's leveled diagnostic writer.
    pub emit: fn(&str, &oteryn_error_codes::Line<'_>),
    pub root: &'a DurabilityRoot,
    pub character: &'a ReconciledCharacterAuthority<'f, 's>,
    pub holder: &'a NodeIncarnationProof,
    /// The Platform admission-evidence route, fetched on demand per attempt.
    pub evidence: &'a FreshEvidenceSource,
    pub world_id: WorldId,
    pub channel_id: ChannelId,
    /// PREMCHAN: static configuration of the served Game Channel.
    pub premium_only: bool,
    /// ADMIT0 §3.2: the requirements boot validated against this generation's real offer
    /// before readiness. Immutable data; it never stands in for current scope authority.
    pub required_capabilities:
        std::sync::Arc<world_required_capabilities::BoundRequiredCapabilities>,
    /// First-slice runtime authority remains crate-owned and cannot be supplied
    /// by a transport or client caller.
    pub runtime: &'a Mutex<ChannelRuntimeV1>,
    /// The same Character revision queue serves gameplay and authorised node effects.
    pub revision_sequencer:
        std::sync::Arc<crate::durability::character_revision_sequencer::CharacterRevisionSequencer>,
    /// The active generation's qualified cells the Channel's Movement reads (#935).
    pub movement_cells: &'a NativeEntryMovementCells,
    /// The one entry-room door's bound runtime (#162 5868482467, M2b): the Channel-owner state
    /// `ComposedFreshAdmission::step` and `::use_object` both lock, alongside `runtime`, to
    /// decide movement blocking and USE_INTENT transitions.
    pub door: &'a Mutex<crate::world_runtime::LocalObjectRuntime>,
    /// C2: the activated entry-room Content with the one reward chest injected
    /// (`interaction_chest_use::with_entry_chest`), read by `::use_object` for a chest `USE`.
    pub chest: &'a crate::content::CanonicalReferencePlayableContent,
    /// The V1 spell book the cast intent's index resolves against (spell cast §3, SPELL-D1).
    pub spells: &'a crate::spell::SpellBook,
    pub active_generation: Option<&'a crate::content::ActiveGeneration>,
    pub premium_coordinator: Option<&'a spell_premium_coordinator::SpellPremiumCoordinator>,
    /// BUNDLE-GATES-1: the qualified entry room and the combat room (BUNDLE-COMBAT-ENABLE-1),
    /// read only through their gates.
    pub rooms: SeamRooms<'a>,
    /// The Achievement catalogue the `ACCOUNT_ACHIEVEMENTS_QUERY` display read resolves every
    /// fact against (display contract §2.1, §4), and a chest's achievement resolves in (C2).
    pub achievements: &'a crate::achievement_catalogue::AchievementCatalogue,
    /// NPC-CMD-1a: what the NPCs of the Channel say; `None` while no NPC catalogue is loaded.
    pub npc_talk: Option<std::sync::Arc<NpcTalkBook>>,
    /// Complete immutable Charm data imported at boot. This reference supplies no current
    /// generation authority or effect availability; gameplay composition is a separate step.
    pub imported_charms: &'a crate::content::charm_source::CanonicalCharmCatalogue,
    /// The quest catalogue loaded at boot for the served content revision (QUEST-CAT-BOOT-1).
    pub quest_catalogue: &'a std::sync::Arc<oteryn_gameplay_quests::quest::QuestStateCatalogue>,
    pub quest_log_content: &'a quest_log::QuestLogLines,
    /// CHAR-POSITION-1: the node's shutdown write of the tracked last positions; `None` when the
    /// caller never withdraws readiness through it.
    pub last_position_flush: Option<&'a LastPositionFlush>,
    /// Whether item actions and positions wait in the list of the Channel and are saved in the
    /// background. Without it every action is written at once.
    pub background_save: bool,
}

/// Explicit listener configuration; nothing has a production default.
pub struct GameplayListenerConfig {
    pub bulletin_source: Option<std::sync::Arc<bulletin::BulletinSource>>,
    pub server_motd: String,
    pub certificates: Vec<rustls::pki_types::CertificateDer<'static>>,
    pub private_key: rustls::pki_types::PrivateKeyDer<'static>,
    /// Connections before admission, at most the registered 256. As many players again may be
    /// online without taking a place from the next login.
    pub max_connections: usize,
    /// The configured players of the Channel, at most [`ChannelPlayerLimit::MAX`]. Without it the
    /// Channel keeps [`ChannelPlayerLimit::DEFAULT`] and nothing more is checked.
    pub max_players: Option<usize>,
    /// At most the registered 64.
    pub max_handshake_units: usize,
    /// Bound on the wait for a handshake unit, TLS and the entry frame of one connection.
    pub entry_deadline: Duration,
    /// Bound on TLS, or on the body of a large entry frame, while the connection holds a
    /// handshake unit.
    pub handshake_deadline: Duration,
}

#[derive(Debug)]
pub enum GameplayServeError {
    /// A budget is zero or above its registered maximum, or the deadline is zero.
    InvalidLimits,
    /// The TLS material cannot form a TLS 1.3 server configuration.
    InvalidTls(rustls::Error),
    InvalidReconnectSigningKey,
    /// Boss activation or an owner timer failed closed; this generation cannot serve.
    OwnerUnavailable,
}

impl std::fmt::Display for GameplayServeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::OwnerUnavailable => formatter.write_str("gameplay owner unavailable"),
            Self::InvalidLimits => formatter.write_str("invalid gameplay listener limits"),
            Self::InvalidReconnectSigningKey => {
                formatter.write_str("invalid Game reconnect signing key")
            }
            Self::InvalidTls(error) => write!(formatter, "invalid gameplay TLS material: {error}"),
        }
    }
}

impl std::error::Error for GameplayServeError {}

/// Check that the gameplay certificate chain and key form the served TLS 1.3
/// configuration, before anything is bound or published.
pub fn validate_gameplay_tls(
    certificates: &[rustls::pki_types::CertificateDer<'static>],
    private_key: &rustls::pki_types::PrivateKeyDer<'static>,
) -> Result<(), rustls::Error> {
    tcp_tls::tls_config(certificates.to_vec(), private_key.clone_key()).map(|_| ())
}

/// ATTACK0-RL-03: the longest wait of one in-fight hold step, the D115 think interval, so a held
/// actor's monster melee pass keeps the cadence a connection would give it.
const HOLD_STEP: Duration = Duration::from_millis(crate::ai_think::CREATURE_THINK_INTERVAL_MILLIS);

/// The wait of one in-fight hold step with `ahead_micros` left on the deadline.
fn hold_step(ahead_micros: u64) -> Duration {
    Duration::from_micros(ahead_micros).min(HOLD_STEP)
}

/// ATTACK0-RL-03: the next hold step of a closed client, at most `limit`, while its in-fight
/// deadline holds it in the world; `None` when nothing holds it. A dead actor is not held: it
/// takes no hit, and its release settles the death.
fn held_step(
    states: &actor_spell::ChannelSpellStates,
    attack: &attack::ChannelAttackStates,
    actor: ExactActorRef,
    session: GameSessionId,
    now: oteryn_simulation_determinism::SemanticTimeMicros,
    limit: Duration,
) -> Option<Duration> {
    if states.is_dead(actor) {
        return None;
    }
    if pvp_live::logout_blocked(states, actor, session, now) {
        return Some(Duration::from_millis(250).min(limit));
    }
    let until = attack.in_fight_until(actor, session, now)?;
    Some(hold_step(until.get().saturating_sub(now.get())).min(limit))
}

pub use serving::serve_gameplay;
/// Run the Platform clients prepared before readiness until the returned owner drops.
pub fn spawn_platform_streams(
    root: &DurabilityRoot,
    pullers: Vec<crate::platform_streams::StreamPuller>,
) -> crate::platform_streams::PlatformStreams {
    crate::platform_streams::PlatformStreams::spawn(root, pullers, operator_event)
}

/// Fresh, unpredictable identifiers from the TLS provider's secure random
/// source.
pub struct SecureIdentifiers;

impl SecureIdentifiers {
    fn random<const N: usize>() -> Option<[u8; N]> {
        let mut bytes = [0u8; N];
        rustls::crypto::aws_lc_rs::default_provider()
            .secure_random
            .fill(&mut bytes)
            .ok()?;
        Some(bytes)
    }
    /// Fresh server DATA occurrence, with no command or session authority.
    /// Source owners retain this identity before their first asynchronous read.
    pub(in crate::gameplay_transport) fn source_think_event_id(&self) -> Option<[u8; 16]> {
        let mut bytes: [u8; 16] = Self::random()?;
        let millis = u64::try_from(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .ok()?
                .as_millis(),
        )
        .ok()?;
        bytes[..6].copy_from_slice(&millis.to_be_bytes()[2..]);
        bytes[6] = 0x70 | (bytes[6] & 0x0f);
        bytes[8] = 0x80 | (bytes[8] & 0x3f);
        Some(bytes)
    }
}

impl ConnectionIdentifiers for SecureIdentifiers {
    fn game_session_id(&self) -> Option<crate::foundation::GameSessionId> {
        crate::foundation::GameSessionId::decode(&self.source_think_event_id()?).ok()
    }

    fn transport_ref(&self) -> Option<crate::foundation::AuthenticatedTransportRefV1> {
        crate::foundation::AuthenticatedTransportRefV1::decode(&Self::random::<16>()?).ok()
    }
}

/// Fresh admission composed from the real owners: the #414 Character decides
/// account and world, this holder's #415 assignment decides the Channel, S2
/// supplies account security and signing trust, and the durable commit
/// revalidates all of them.
#[derive(Clone)]
pub struct ComposedFreshAdmission<'a, 'f, 's> {
    analytics_spool: Option<std::sync::Arc<analytics_spool::AnalyticsSpool>>,
    pub server_motd: &'a str,
    /// The diagnostic writer supplied with the composed gameplay owners.
    pub emit: fn(&str, &oteryn_error_codes::Line<'_>),
    pub root: &'a DurabilityRoot,
    pub character: &'a ReconciledCharacterAuthority<'f, 's>,
    pub holder: &'a NodeIncarnationProof,
    pub evidence: &'a FreshEvidenceSource,
    pub reset_epoch: u64,
    pub world_id: WorldId,
    pub channel_id: ChannelId,
    /// PREMCHAN: static configuration, shared by admission and the channel-list projection.
    pub premium_only: bool,
    /// See [`GameplaySeamOwners::required_capabilities`].
    pub required_capabilities:
        std::sync::Arc<world_required_capabilities::BoundRequiredCapabilities>,
    pub runtime: activity_runtime::SharedOwner<'a, Mutex<ChannelRuntimeV1>>,
    pub movement_cells: activity_runtime::SharedOwner<'a, NativeEntryMovementCells>,
    /// The one entry-room door's bound runtime (#162 5868482467, M2b). Always locked after
    /// `runtime`, never before, so `step` and `use_object` can never deadlock against each
    /// other.
    pub door: activity_runtime::SharedOwner<'a, Mutex<crate::world_runtime::LocalObjectRuntime>>,
    /// C2: the entry-room Content with the injected reward chest; never locked, read-only.
    pub chest: &'a crate::content::CanonicalReferencePlayableContent,
    pub spells: &'a crate::spell::SpellBook,
    pub active_generation: Option<&'a crate::content::ActiveGeneration>,
    pub premium_coordinator: Option<&'a spell_premium_coordinator::SpellPremiumCoordinator>,
    /// See [`GameplaySeamOwners::rooms`].
    pub rooms: SeamRooms<'a>,
    pub achievements: &'a crate::achievement_catalogue::AchievementCatalogue,
    // Keep the same imported catalogue resident for every connection served by this owner.
    pub imported_charms: &'a crate::content::charm_source::CanonicalCharmCatalogue,
    /// Promoted Weapon Proficiency definitions used by runtime and durable validation.
    pub proficiency_catalogue:
        Option<std::sync::Arc<weapon_proficiency::ProductionProficiencyCatalogue>>,
    /// Origin of the owner clock cooldowns are measured on: process-local and monotonic, never a
    /// client or wall-clock time (spell cast §2).
    pub clock_origin: std::time::Instant,
    /// Explicit receipt rollout configuration for isolated composed-owner fixtures.
    #[cfg(test)]
    pub test_step_wait_receipts: Option<bool>,
    pub states: std::sync::Arc<channel_states::ChannelSessionStates>,
    /// Exact native owners retained for committed activity entry, return and recovery.
    pub activity_runtimes: std::sync::Arc<activity_runtime::ActivityRuntimeRegistry<'a>>,
    /// One revision-advancing write in flight per Character (CHAR-REV-SEQ-1). Never awaited
    /// while `runtime` is locked.
    pub revision_sequencer:
        std::sync::Arc<crate::durability::character_revision_sequencer::CharacterRevisionSequencer>,
    /// The quest catalogue of the served content revision (QUEST-STATE-0 §4); `None` while no
    /// quest content is loaded.
    pub quest_catalogue: Option<std::sync::Arc<oteryn_gameplay_quests::quest::QuestStateCatalogue>>,
    pub quest_log_content: Option<quest_log::QuestLogLines>,
    /// The active Wheel ruleset (WHEEL-0 §4, §5.1); `None` when the embedded catalogue does not
    /// read, and every Wheel load then fails closed.
    pub wheel_ruleset: Option<std::sync::Arc<crate::durability::character_wheel::WheelRuleset>>,
    /// PREM-1b: the account's Premium pulls, started at fresh admission and reconnect without
    /// waiting on them, and cancelled when the session is released.
    pub premium: crate::premium::refresh::PremiumRefresher,
    /// The Channel's spell lane (ARCH-SPELL-LOCK-2 §1.2): taken before `runtime` by every
    /// key-33 caller and never while a Channel guard is held.
    pub spell_lane: crate::durability::spell_owner_commit::SpellLane,
    /// STORE_V1: the node's Platform Store client; `None` refuses every purchase as disabled.
    pub store: Option<store::StorePlatform>,
    pub coins: Option<
        std::sync::Arc<tokio::sync::Mutex<crate::native_admission_source::coins::CoinClient>>,
    >,
    pub store_purchases: StorePurchaseMode,
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn movement_cells(&self) -> &NativeEntryMovementCells {
        &self.movement_cells
    }
    pub(super) fn rooms(&self) -> &SeamRooms<'_> {
        &self.rooms
    }
}

/// The progression binding one admitted session holds (ARCH-PROGRESSION-SOURCE-0 §1.4): the
/// pinned table length on both the death and the kill reward paths.
pub type SessionProgressionBinding = crate::combat::RewardProgressionBinding<
    { crate::content::character_progression_content::CHARACTER_EXPERIENCE_TABLE_LEVELS },
>;

/// The seam's map of bound sessions to their progression bindings.
pub type ProgressionSessions = std::sync::Mutex<
    std::collections::HashMap<GameSessionId, std::sync::Arc<SessionProgressionBinding>>,
>;

/// What one durable death attempt under a session's progression binding decided (DEATH-2
/// §4.3-§4.4, ARCH-PROGRESSION-SOURCE-0 §1.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DeathCommit {
    /// The death is committed or replayed; its pending respawn stays recorded until the actor
    /// is placed ([`ComposedFreshAdmission::place_and_consume_settled_respawn`]).
    Settled,
    /// The durable writer refused the binding's progression context: a newer Character
    /// interpretation was configured after the session was bound, so the gameplay fence refuses
    /// every durable progression write under this binding and no retry can commit it.
    ContextMismatch,
    /// No outcome: the actor stays dead and the next cadence retries the same occurrence.
    Unavailable,
}

/// DEATH-2: the decision of a refused durable death. Only `ProgressionContextMismatch` is a
/// refusal of the binding itself; every other refusal keeps the actor dead and retries, as before.
const fn death_commit_refusal(
    error: &crate::durability::character_progression::CharacterProgressionError,
) -> DeathCommit {
    use crate::durability::character_progression::CharacterProgressionError as Refusal;
    match error {
        Refusal::ProgressionContextMismatch => DeathCommit::ContextMismatch,
        _ => DeathCommit::Unavailable,
    }
}

/// The progression binding of `session` in `sessions`; `None` for an unbound or unknown session.
/// The lock is released before the caller awaits.
fn session_progression_binding(
    sessions: &ProgressionSessions,
    session: GameSessionId,
) -> Option<std::sync::Arc<SessionProgressionBinding>> {
    sessions
        .lock()
        .ok()?
        .get(&session)
        .map(std::sync::Arc::clone)
}

/// What settling one runtime death of a session decided (DEATH-2 §4.3-§4.5,
/// DEATH-RESTART-SAFETY-1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SessionDeath {
    /// The durable death is committed or replayed: the actor may be placed, its pending respawn
    /// consumed and only then refilled.
    Durable,
    /// A durable attempt without an outcome: the actor stays dead and the next cadence retries
    /// the same occurrence.
    Retry,
    /// The session holds no progression binding, so no durable death can commit under it. The
    /// actor is never respawned without a durable death (first player death decision §4.5): it
    /// stays dead and input-ineligible, nothing is written and nothing retries. The session's
    /// end releases it; the generation ended before a commit, so no durable death happened and
    /// the next admission recovers the Character normally.
    NoDurableDeath,
}

/// ARCH-PROGRESSION-SOURCE-0 §1.5 (as amended by DEATH-RESTART-SAFETY-1) and DEATH-2
/// §4.3-§4.5: settle one death of `session` under its progression binding. An unbound session
/// commits nothing and never respawns ([`SessionDeath::NoDurableDeath`]). A bound one commits
/// through `commit`; an attempt without an outcome keeps the actor dead for the next cadence.
/// When the durable writer refuses the binding's context (a newer Character interpretation
/// configured after the session was bound), the session is downgraded to unbound
/// (`progression_unbound reason=progression_context_mismatch`) and this death is decided
/// `NoDurableDeath`: no XP, no durable write and no further attempt, so the actor is not left
/// retrying a write that can never commit, and it is not respawned without a durable death
/// either. Only the binding the refused attempt used is removed, and the gameplay fence is not
/// widened.
async fn settle_session_death<F, Fut>(
    sessions: &ProgressionSessions,
    session: GameSessionId,
    commit: F,
) -> SessionDeath
where
    F: FnOnce(std::sync::Arc<SessionProgressionBinding>) -> Fut,
    Fut: std::future::Future<Output = DeathCommit>,
{
    let Some(binding) = session_progression_binding(sessions, session) else {
        return SessionDeath::NoDurableDeath;
    };
    match commit(std::sync::Arc::clone(&binding)).await {
        DeathCommit::Settled => SessionDeath::Durable,
        DeathCommit::Unavailable => SessionDeath::Retry,
        DeathCommit::ContextMismatch => {
            if let Ok(mut bound) = sessions.lock()
                && bound
                    .get(&session)
                    .is_some_and(|current| std::sync::Arc::ptr_eq(current, &binding))
            {
                bound.remove(&session);
            }
            operator_event(&format!(
                "progression_unbound reason={}",
                character_progression_binding::ProgressionUnbound::ContextMismatch.reason()
            ));
            SessionDeath::NoDurableDeath
        }
    }
}

/// DEATH-RESTART-SAFETY-1 (first player death decision §4.5, DEATH-0 §3.4): the order of one
/// in-session respawn. The durable death is settled first; only a durable one is respawned: the
/// actor is placed at its respawn position while the session's current durable fence is held, and
/// its pending respawn is consumed in the same transaction after the placement
/// ([`DurabilityRoot::place_and_consume_pending_respawn`], a settle may replay a retained receipt
/// without checking the fence, so this is the first current check); and only a placed, consumed
/// respawn refills the vitals and ends the death. A step that does not succeed stops the chain
/// with the actor still dead, and the next cadence starts again from the settle, which replays the
/// first receipt. So a restart at any point either finds the pending respawn recorded, and the
/// next admission places the new actor at the recorded position before consuming it, or finds it
/// consumed after the placement, which happens only when a fresh admission writes the recorded
/// cell itself ([`settled_respawn_disposition`]): the recorded respawn is never lost, and the
/// death never commits twice.
///
/// [`DurabilityRoot::place_and_consume_pending_respawn`]: crate::durability::DurabilityRoot::place_and_consume_pending_respawn
async fn respawn_in_order<T>(
    settle: impl std::future::Future<Output = SessionDeath>,
    place_and_consume: impl std::future::Future<Output = bool>,
    refill: impl std::future::Future<Output = Option<T>>,
) -> Option<T> {
    match settle.await {
        SessionDeath::Durable => {}
        SessionDeath::Retry | SessionDeath::NoDurableDeath => return None,
    }
    if !place_and_consume.await {
        return None;
    }
    refill.await
}

/// DEATH-RESTART-SAFETY-1: the durable authority a fenced in-session placement holds, which the
/// placement also checks against the Channel owner's own binding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AuthorizedRespawn {
    /// The Character the fence proves the session's lease holder.
    character_id: domain::CharacterId,
    /// The session's Character lease generation the fence proves current.
    lease_generation: u64,
    /// The runtime scope ownership generation the fence proves current.
    scope_generation: ScopeOwnershipGeneration,
}

/// DEATH-RESTART-SAFETY-1 (third and fourth Codex reviews of #2004): the placement of an in-session
/// respawn, in one Channel owner step under the runtime lock and with no I/O. It runs inside the
/// transaction that holds the session's durable fence ([`ComposedFreshAdmission::place_and_consume_settled_respawn`]),
/// so no termination, supersession, scope move or node revoke commits in PostgreSQL before it
/// returns. Before anything moves, the owner's own binding of that authority is checked too: the
/// actor's slot is still bound to `session` (a successor's rebind detaches it), carries no write
/// fence (every transition that may end the session fences the slot under this lock before its
/// durable write, CHARM-DESC-FENCE-LEASE step (a), and a terminal outcome keeps the fence), holds
/// exactly the Character lease the fence proves current, and the runtime still holds the scope
/// ownership generation it proves. Any mismatch moves nothing and clears no respawn condition: the
/// actor stays dead and its pending respawn stays recorded.
#[cfg(test)]
fn place_authorized_respawn(
    runtime: &mut ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
    authorized: &AuthorizedRespawn,
) -> bool {
    let respawn = runtime.respawn_position();
    place_authorized_respawn_at(runtime, actor, session, authorized, respawn)
}

fn place_authorized_respawn_at(
    runtime: &mut ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
    authorized: &AuthorizedRespawn,
    respawn: crate::foundation::MovementLocalPosition,
) -> bool {
    let current = runtime
        .bound_attacker_lease(actor, session)
        .is_ok_and(|lease| {
            lease.character_id().as_bytes() == authorized.character_id.as_bytes()
                && lease.generation() == authorized.lease_generation
        })
        && runtime.binding().scope_generation() == authorized.scope_generation;
    if !current {
        operator_event("settled_respawn_placement_refused reason=authority_not_current");
        return false;
    }
    runtime
        .place_respawned_player(actor, session, respawn)
        .is_ok()
}

/// What the pending respawn row of an in-session respawn allows (DEATH-RESTART-SAFETY-1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettledRespawn {
    /// No row of this occurrence is left: an earlier attempt consumed it.
    Gone,
    /// The row records the cell a fresh admission writes, so a restart after its consumption
    /// still places the actor at the recorded respawn: it may be consumed.
    Reproduced,
    /// The row records another (or an undecodable) cell. Only the row can bring the actor there
    /// after a restart, so it stays recorded and the actor stays dead in this session; the next
    /// admission places it at the recorded cell (DEATH-2b) and consumes the row.
    Kept,
}

/// DEATH-RESTART-SAFETY-1: whether the pending respawn of `occurrence`, read before the
/// in-session consumption, may be consumed. The in-session placement is volatile, so after the
/// consumption only the next admission's own position can stand in for the recorded respawn: a
/// fresh admission writes the pinned generation's entry start, which is also
/// `ChannelRuntimeV1::respawn_position`, the `admission_cell` here. The row is consumed only when
/// it records exactly that cell; otherwise the durable evidence is kept.
fn settled_respawn_disposition(
    occurrence: crate::durability::character_death::PlayerDeathOccurrence,
    admission_cell: crate::foundation::MovementLocalPosition,
    pending: Option<&crate::durability::character_death::ConsumedRespawn>,
) -> SettledRespawn {
    match pending {
        Some(pending) if pending.occurrence == occurrence => {
            if respawn_cell(&pending.respawn_position) == Some(admission_cell) {
                SettledRespawn::Reproduced
            } else {
                SettledRespawn::Kept
            }
        }
        _ => SettledRespawn::Gone,
    }
}

pub use quest_admission::QuestSession;

/// SPEED-1: the level a player's effective speed uses until a Character progression owner
/// supplies it (as `character_cast_facts` waits for one).
const PLAYER_LEVEL_UNTIL_PROGRESSION_OWNER: u32 = 1;

/// The backoff before pending obligations are requested again (QUEST-STATE-0 §5.4).
const QUEST_OBLIGATION_RETRY: Duration = Duration::from_secs(60);
/// A quest load that the database did not answer requests nothing, so it is due again at the
/// next owner cadence instead of after [`QUEST_OBLIGATION_RETRY`].
const QUEST_UNREAD_RETRY: Duration = Duration::from_secs(1);
/// How often the owner looks for sessions whose quest backoff has passed.
const QUEST_RETRY_CADENCE: Duration = Duration::from_secs(10);

/// The write-fence token of one transition (CHARM-DESC-FENCE-LEASE §3 item 2): the lost epoch
/// for grace expiry and the D449 capability-mismatch release, otherwise a transition id the
/// Channel owner minted.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum TransitionFence {
    GraceExpiry(u64),
    Transition(u64),
}

impl TransitionFence {
    /// Step (a) on the Channel owner, under its runtime lock.
    fn fence(
        self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<(), CarrierError> {
        if runtime.house_actor_state(actor, session).is_ok() {
            let token = match self {
                Self::GraceExpiry(epoch) => ChannelRuntimeV1::grace_expiry_fence(epoch),
                Self::Transition(id) => ChannelRuntimeV1::transition_fence(id),
            };
            return runtime
                .fence_house_player_writes(actor, session, token)
                .map(|_| ());
        }
        match self {
            Self::GraceExpiry(epoch) => runtime.fence_player_writes(
                actor,
                session,
                ChannelRuntimeV1::grace_expiry_fence(epoch),
            ),
            Self::Transition(id) => {
                runtime.fence_player_writes(actor, session, ChannelRuntimeV1::transition_fence(id))
            }
        }
        .map(|_| ())
    }

    /// The exact-token lift of step (c); any other token is a no-op.
    fn lift(
        self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<bool, CarrierError> {
        if runtime.house_actor_state(actor, session).is_ok() {
            let token = match self {
                Self::GraceExpiry(epoch) => ChannelRuntimeV1::grace_expiry_fence(epoch),
                Self::Transition(id) => ChannelRuntimeV1::transition_fence(id),
            };
            return runtime.lift_house_player_fence(actor, session, token);
        }
        match self {
            Self::GraceExpiry(epoch) => runtime.lift_player_fence(
                actor,
                session,
                ChannelRuntimeV1::grace_expiry_fence(epoch),
            ),
            Self::Transition(id) => {
                runtime.lift_player_fence(actor, session, ChannelRuntimeV1::transition_fence(id))
            }
        }
    }
}

/// Step (a) of one write-fenced transition (CHARM-DESC-FENCE-LEASE §3 item 2).
enum FenceStep {
    Fenced,
    /// Another transition of the session is unsettled: wait for its step (c), then re-evaluate.
    Wait,
    /// The slot does not hold the session (or, for grace expiry, its lost epoch): no start.
    Refused(CarrierError),
}

/// PREM-1b (D476): whether a terminal release outcome proves the session over, so the
/// account's Premium pulls stop. Only a durable `Released` or `Terminal` outcome does; an
/// unended session and an unknown outcome keep them.
fn ends_session<E>(outcome: &Result<ExpiredLossReleaseV1, E>) -> bool {
    matches!(
        outcome,
        Ok(ExpiredLossReleaseV1::Released { .. } | ExpiredLossReleaseV1::Terminal)
    )
}

/// The durable terminal release a connection decides.
#[derive(Clone, Copy)]
enum TerminalRelease {
    /// A resumed session whose recovered connection ended again, on its exact transport.
    Abandoned(AuthenticatedTransportRefV1),
    /// Fresh Channel entry refused before its acceptance could reach the peer.
    UnacceptedJoin(AuthenticatedTransportRefV1),
    /// D449: a lost session whose otherwise valid resume lacked a selected capability, at the
    /// exact loss epoch the resume verified.
    CapabilityMismatch(ControlLossEpochRefV1),
    /// LOGOUT-WIRE-1 (ARCH-KILL-REWARD-LOGOUT-1 §1.6): the session's own `LOGOUT_INTENT`, on its
    /// exact current transport, with or without a control-loss epoch.
    Logout(AuthenticatedTransportRefV1),
    /// A signed staff disconnect releases this exact controller after actor-end saves.
    /// It is not a client logout and deliberately bypasses combat/NOLOGOUT waiting.
    StaffKick(AuthenticatedTransportRefV1),
    StaffKickLost(ControlLossEpochRefV1),
}

impl TerminalRelease {
    /// The write-fence token of the release. The mismatch release fences with its lost epoch,
    /// as grace expiry does: its own retry and grace expiry join that fence instead of waiting
    /// on it, a resume of the epoch that wins the race lifts it (`restore_control`), and once
    /// control is restored no mismatch attempt can fence the slot again. An abandoned resumed
    /// session has no loss mark, so its release mints a transition id; so does a logout.
    fn fence(self, runtime: &mut ChannelRuntimeV1) -> Result<TransitionFence, CarrierError> {
        match self {
            Self::Abandoned(_) | Self::UnacceptedJoin(_) | Self::Logout(_) | Self::StaffKick(_) => {
                runtime
                    .mint_transition_fence()
                    .map(TransitionFence::Transition)
            }
            Self::CapabilityMismatch(epoch) | Self::StaffKickLost(epoch) => {
                Ok(TransitionFence::GraceExpiry(epoch.get()))
            }
        }
    }
}

/// The releases in flight on each write fence of the Channel owner. Grace expiry and the D449
/// mismatch releases of one lost epoch join one `ControlLoss(epoch)` fence, so only the last
/// holder to settle lifts it: a joiner settling early never lifts the fence while another
/// release of the epoch is still saving or committing. Only changed while `runtime` is locked.
/// A grace expiry that ends unknown keeps its hold here for the next expiry of the session;
/// concurrent lifecycles of the session each keep their own.
#[derive(Default)]
pub struct FenceHolders(
    std::sync::Mutex<std::collections::HashMap<(GameSessionId, TransitionFence), u32>>,
    std::sync::Mutex<std::collections::HashMap<GameSessionId, Vec<FenceHold>>>,
);

/// One release's hold on its fence token, taken at its first fence and given back when it
/// settles or stops. A release that ends unknown keeps its hold, so the fence stays.
#[derive(Clone)]
struct FenceHold {
    session: GameSessionId,
    token: TransitionFence,
    held: bool,
    finish_logout: bool,
    channel_switch: bool,
    position_wait: PositionWait,
}

/// How often a clean end still tries again for a commit that hides the current state of the
/// actor from its last position. The end goes on without a position once this is used up.
#[derive(Clone, Copy)]
struct PositionWait {
    left: u32,
    /// The part of a logout's own budget that these waits may use.
    until: Option<tokio::time::Instant>,
}

impl PositionWait {
    const ATTEMPTS: u32 = 3;

    const fn until(until: Option<tokio::time::Instant>) -> Self {
        Self {
            left: Self::ATTEMPTS,
            until,
        }
    }

    /// Takes one wait, or `false` when the end must go on now.
    fn take(&mut self) -> bool {
        if self.left == 0
            || self
                .until
                .is_some_and(|until| tokio::time::Instant::now() >= until)
        {
            return false;
        }
        self.left -= 1;
        true
    }
}

impl FenceHold {
    const fn new(session: GameSessionId, token: TransitionFence) -> Self {
        Self {
            session,
            token,
            held: false,
            finish_logout: false,
            channel_switch: false,
            position_wait: PositionWait::until(None),
        }
    }
}

impl FenceHolders {
    fn counts(
        &self,
    ) -> std::sync::MutexGuard<'_, std::collections::HashMap<(GameSessionId, TransitionFence), u32>>
    {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Step (a) under the runtime lock: fence, or join the fence, and count this release once.
    fn fence(
        &self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        hold: &mut FenceHold,
    ) -> Result<(), CarrierError> {
        hold.token.fence(runtime, actor, hold.session)?;
        if !hold.held {
            *self.counts().entry((hold.session, hold.token)).or_default() += 1;
            hold.held = true;
        }
        Ok(())
    }

    /// Step (c) under the runtime lock: give back this release's hold, lifting the exact token
    /// only when no other release holds it. A release holding nothing lifts nothing.
    fn lift(
        &self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        hold: &mut FenceHold,
    ) -> Result<(), CarrierError> {
        if !hold.held {
            return Ok(());
        }
        let key = (hold.session, hold.token);
        let mut counts = self.counts();
        let others = counts.get(&key).copied().unwrap_or(1).saturating_sub(1);
        if others == 0 {
            hold.token.lift(runtime, actor, hold.session)?;
            counts.remove(&key);
        } else {
            counts.insert(key, others);
        }
        hold.held = false;
        Ok(())
    }

    /// A release that stops without settling the fence (its slot or epoch moved): its hold
    /// ends and the fence is left to the others.
    fn release(&self, hold: &mut FenceHold) {
        if !hold.held {
            return;
        }
        let key = (hold.session, hold.token);
        let mut counts = self.counts();
        match counts.get(&key).copied() {
            Some(count) if count > 1 => {
                counts.insert(key, count - 1);
            }
            _ => {
                counts.remove(&key);
            }
        }
        hold.held = false;
    }

    /// The session left the slot: its fences went with it.
    fn forget(&self, session: GameSessionId) {
        self.counts().retain(|(held, _), _| *held != session);
        self.kept().remove(&session);
    }

    fn kept(
        &self,
    ) -> std::sync::MutexGuard<'_, std::collections::HashMap<GameSessionId, Vec<FenceHold>>> {
        self.1
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// A grace expiry ended unknown still holding `hold`: the next expiry of the session takes
    /// it over instead of counting the same release again. A hold another lifecycle of the
    /// session kept stays beside it, each counted once.
    fn keep(&self, hold: FenceHold) {
        if hold.held {
            let mut kept = self.kept();
            let holds = kept.entry(hold.session).or_default();
            if hold.finish_logout
                && let Some(old) = holds.iter_mut().find(|old| old.token == hold.token)
            {
                *old = hold;
            } else {
                holds.push(hold);
            }
        }
    }

    /// LOGOUT-WIRE-1: every hold an unknown logout of `session` kept on its minted transition
    /// token. Only a logout keeps a `Transition` hold; grace expiry and the D449 release keep
    /// their epoch's.
    fn take_transitions(&self, session: GameSessionId) -> Vec<FenceHold> {
        let mut kept = self.kept();
        let Some(holds) = kept.get_mut(&session) else {
            return Vec::new();
        };
        let (taken, rest): (Vec<_>, Vec<_>) = std::mem::take(holds).into_iter().partition(|hold| {
            !hold.finish_logout && matches!(hold.token, TransitionFence::Transition(_))
        });
        if rest.is_empty() {
            kept.remove(&session);
        } else {
            *holds = rest;
        }
        taken
    }

    fn finishing_logout(&self, session: GameSessionId) -> Option<FenceHold> {
        let kept = self.kept();
        let hold = kept.get(&session)?.iter().find(|hold| hold.finish_logout)?;
        // The original entry keeps ownership across cancellation and retry.
        Some(FenceHold {
            session,
            token: hold.token,
            held: true,
            finish_logout: true,
            channel_switch: hold.channel_switch,
            position_wait: hold.position_wait,
        })
    }

    /// One hold an unknown grace expiry of `session` kept, if any.
    fn resume(&self, session: GameSessionId) -> Option<FenceHold> {
        let mut kept = self.kept();
        let holds = kept.get_mut(&session)?;
        let index = holds.iter().rposition(|hold| !hold.finish_logout)?;
        let hold = holds.remove(index);
        if holds.is_empty() {
            kept.remove(&session);
        }
        Some(hold)
    }
}

/// One attempt of a terminal release.
enum ReleaseAttempt {
    /// A step before the durable transaction had no outcome; nothing was sent.
    Retry(&'static str),
    /// The transaction's outcome, or its settle, is unknown: the fence and the kill mark stay.
    Unknown,
    /// The release settled.
    Done(GraceExpiryResult),
}

/// Step (c) of a transition whose durable attempt did not end the hold.
enum UnendedSettle {
    Lifted,
    Terminal,
    Unknown,
}

/// Display contract §3.3, §4: the page of `facts`, encoded. A fact under a key the catalogue
/// lacks is an integrity fault: one operator event through `log` and `ACCOUNT_DATA_INTEGRITY`
/// (owner decision 2026-09-30). A malformed row or an overflow is a server fault (`REJECTED`, no
/// rows, no code); a row over its byte bounds fails closed with `PAYLOAD_LIMIT_EXCEEDED`. Nothing
/// is truncated.
fn account_achievements_reply(
    catalogue: &crate::achievement_catalogue::AchievementCatalogue,
    facts: &[crate::durability::account_achievement::EarnedAchievement],
    request: &AccountAchievementsRequest,
    log: &mut dyn FnMut(&str),
) -> AccountAchievementsReply {
    use oteryn_protocol_oteryn::account_achievements::{
        AccountAchievementsError, encode_account_achievements_result,
    };
    let result = match catalogue.answer_account_achievements(facts, request, log) {
        Ok(result) => result,
        Err(error) => {
            return error.protocol_error().map_or(
                AccountAchievementsReply::Rejected,
                AccountAchievementsReply::Terminal,
            );
        }
    };
    match encode_account_achievements_result(&result) {
        Ok(payload) => AccountAchievementsReply::Page(payload),
        Err(AccountAchievementsError::LimitExceeded) => {
            AccountAchievementsReply::Terminal(FoundationProtocolError::PayloadLimitExceeded)
        }
        Err(AccountAchievementsError::Malformed) => AccountAchievementsReply::Rejected,
    }
}

/// ACHIEVEMENT-0 §5: the watermark of the account's facts (the display contract's `fact_count`
/// and `total_points`); `None` for a key the catalogue lacks.
fn achievement_watermark(
    catalogue: &crate::achievement_catalogue::AchievementCatalogue,
    facts: &[crate::durability::account_achievement::EarnedAchievement],
) -> Option<oteryn_protocol_oteryn::achievement_notices::AchievementWatermark> {
    let page = catalogue.account_achievements_page(facts, 0).ok()?;
    Some(
        oteryn_protocol_oteryn::achievement_notices::AchievementWatermark {
            fact_count: page.fact_count,
            total_points: page.total_points,
        },
    )
}

/// ACH-NOTIFY-1: the earned delta of a committed `Granted` grant, its name from the catalogue
/// and its watermark from the fact keys read in the granting transaction.
fn achievement_earned(
    catalogue: &crate::achievement_catalogue::AchievementCatalogue,
    notice: &crate::durability::reward_claim_mint::GrantedAchievementNotice,
) -> Option<oteryn_protocol_oteryn::achievement_notices::AchievementEarned> {
    use crate::durability::account_achievement::EarnedAchievement;
    let fact = |key: &String| EarnedAchievement {
        achievement_key: key.clone(),
        earned_at_unix_ms: 0,
    };
    let facts: Vec<_> = notice.account_fact_keys.iter().map(fact).collect();
    let granted = catalogue
        .account_achievements_page(&[fact(&notice.achievement_key)], 0)
        .ok()?;
    Some(
        oteryn_protocol_oteryn::achievement_notices::AchievementEarned {
            key: notice.achievement_key.clone(),
            name: granted.rows.into_iter().next()?.name,
            watermark: achievement_watermark(catalogue, &facts)?,
        },
    )
}

/// Tibia Global achievement status text: https://tibia.fandom.com/wiki/Achievements
fn achievement_notification_text(name: &str) -> String {
    format!("Congratulations! You earned the achievement \"{name}\".")
}

/// Acquire both commit owners without parking the Channel behind contended spell state.
async fn lock_runtime_and_spell_states<'a>(
    runtime: &'a tokio::sync::Mutex<ChannelRuntimeV1>,
    states: &'a tokio::sync::Mutex<actor_spell::ChannelSpellStates>,
) -> (
    tokio::sync::MutexGuard<'a, ChannelRuntimeV1>,
    tokio::sync::MutexGuard<'a, actor_spell::ChannelSpellStates>,
) {
    loop {
        let runtime = runtime.lock().await;
        if let Ok(states) = states.try_lock() {
            return (runtime, states);
        }
        // Existing spell work can hold states while waiting for Runtime.
        // Yield both owners so neither lock order can strand the Channel.
        drop(runtime);
        drop(states.lock().await);
    }
}

fn achievement_notification(notice: &connection::EarnedNotice) -> Option<String> {
    match notice {
        connection::EarnedNotice::Earned(earned) => {
            Some(achievement_notification_text(&earned.name))
        }
        connection::EarnedNotice::NoneEarned | connection::EarnedNotice::Unknown => None,
    }
}

/// ACH-NOTIFY-2: the notice of a `USE`'s grant. A `Granted` grant whose notice cannot be derived
/// (a fact key the catalogue lacks) and an `Unknown` read are both `Unknown`, never
/// `NoneEarned`, and each is one operator defect event through `log`.
fn earned_notice(
    catalogue: &crate::achievement_catalogue::AchievementCatalogue,
    notice: crate::durability::reward_claim_mint::GrantNotice,
    log: &mut dyn FnMut(&str),
) -> connection::EarnedNotice {
    use crate::durability::reward_claim_mint::GrantNotice;
    let earned = match notice {
        GrantNotice::None => return connection::EarnedNotice::NoneEarned,
        GrantNotice::Granted(notice) => achievement_earned(catalogue, &notice),
        GrantNotice::Unknown => None,
    };
    earned.map_or_else(
        || {
            log("event=achievement_notice_unknown level=error");
            connection::EarnedNotice::Unknown
        },
        connection::EarnedNotice::Earned,
    )
}

/// A bounded admission decision, with no player identity or raw failure details.
fn record_entry_decision(outcome: &str, attempts: u64, elapsed: Duration, phase: &str) {
    record_entry_decision_with_holder(outcome, attempts, elapsed, phase, None);
}

fn record_entry_decision_with_holder(
    outcome: &str,
    attempts: u64,
    elapsed: Duration,
    phase: &str,
    refusal: Option<crate::durability::HolderCheckoutRefusal>,
) {
    use oteryn_error_codes::{FieldValue, Level, Line};
    let trace = connection::diagnostic_connection_trace().map(format_connection_trace);
    let waiter = refusal.map(|refusal| refusal.waiter.to_string());
    let holder = refusal.and_then(|refusal| refusal.owner);
    let caller = holder.map(|holder| holder.caller.to_string());
    let mut line = Line::new(
        Level::Info,
        "gameplay_transport",
        "admission_entry_decision",
    )
    .field("outcome", FieldValue::Token(outcome))
    .field("attempts", FieldValue::U64(attempts))
    .field(
        "elapsed_ms",
        FieldValue::U64(u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)),
    )
    .field("phase", FieldValue::Token(phase));
    if let Some(waiter) = waiter.as_deref() {
        line = line.field("waiter", FieldValue::Token(waiter)).field(
            "caller",
            FieldValue::Token(caller.as_deref().unwrap_or("none")),
        );
    }
    if let Some(holder) = holder {
        line = line.field(
            "held_ms",
            FieldValue::U64(u64::try_from(holder.held.as_millis()).unwrap_or(u64::MAX)),
        );
    }
    if let Some(trace) = trace.as_deref() {
        line = line.trace(trace);
    }
    oteryn_error_codes::emit("oteryn-game-server", &line);
}

/// Names the resume step that refused a player's return to an interrupted quest callback, and
/// whether its join window had already run out: a step that refuses at once after the window is
/// a symptom of whatever used the window up, not of that step.
fn record_callback_resume_refusal(step: &str) {
    let window_spent = crate::durability::holder_deadline()
        .is_some_and(|deadline| tokio::time::Instant::now() >= deadline);
    operator_event(&callback_resume_refusal(step, window_spent));
}

fn callback_resume_refusal(step: &str, window_spent: bool) -> String {
    let reason = if window_spent {
        "join_window_spent"
    } else {
        "refused"
    };
    format!("event=quest_callback_resume_refused step={step} reason={reason}")
}

/// Join boundaries are emitted before awaiting their work, so a cancelled join still names
/// its last phase. The entry outcome is the current one, after all admission participants.
fn record_join_progress(phase: &str, first_entry: connection::FirstEntryOutcome) {
    record_join_progress_with_cause(phase, first_entry, None);
}

fn record_join_progress_with_cause(
    phase: &str,
    first_entry: connection::FirstEntryOutcome,
    refusal: Option<(&str, String)>,
) {
    use oteryn_error_codes::{FieldValue, Level, Line};
    let trace = connection::diagnostic_connection_trace().map(format_connection_trace);
    let first_entry = format!("{first_entry:?}");
    let mut line = Line::new(Level::Info, "gameplay_transport", "join_progress")
        .field("phase", FieldValue::Token(phase))
        .field("first_entry", FieldValue::Token(&first_entry));
    if let Some((stage, cause)) = refusal {
        line = line
            .field("entry_stage", FieldValue::Token(stage))
            .field("cause", FieldValue::Owned(cause));
    }
    if let Some(trace) = trace.as_deref() {
        line = line.trace(trace);
    }
    oteryn_error_codes::emit("oteryn-game-server", &line);
}

/// One structured stderr event line for the operator, as the node's own events are written
/// (OPS-NODE-BOOT-01 D6).
fn operator_event(line: &str) {
    operator_event_with_trace(line, connection::diagnostic_connection_trace());
}

/// Names the reason of one refused command, which its wire answer does not carry.
pub(super) fn command_refused(command_id: u64, reason: &'static str) {
    operator_event(&format!(
        "event=command_refused command_id={command_id} reason={reason}"
    ));
}

fn log_monster_target_protection_start(kind: &'static str, started_owner_us: u64) {
    use oteryn_error_codes::{FieldValue, Level, Line};
    let Some(trace) = connection::diagnostic_connection_trace() else {
        return;
    };
    let trace = format_connection_trace(trace);
    oteryn_error_codes::emit(
        "oteryn-game-server",
        &Line::new(
            Level::Info,
            "gameplay_transport",
            "monster_target_protection_started",
        )
        .trace(&trace)
        .field("kind", FieldValue::Token(kind))
        .field("started_owner_us", FieldValue::U64(started_owner_us)),
    );
}

fn format_connection_trace(trace: [u8; 16]) -> String {
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        trace[0],
        trace[1],
        trace[2],
        trace[3],
        trace[4],
        trace[5],
        trace[6],
        trace[7],
        trace[8],
        trace[9],
        trace[10],
        trace[11],
        trace[12],
        trace[13],
        trace[14],
        trace[15],
    )
}

fn operator_event_with_trace(line: &str, trace: Option<[u8; 16]>) {
    let mut parts = line.split_whitespace();
    let Some(event) = parts.next().and_then(|part| part.strip_prefix("event=")) else {
        oteryn_error_codes::emit(
            "oteryn-game-server",
            &oteryn_error_codes::Line::new(
                oteryn_error_codes::Level::Warn,
                "gameplay_transport",
                "transport_diagnostic",
            )
            .detail(line),
        );
        return;
    };
    let trace = trace.map(format_connection_trace);
    let mut diagnostic =
        oteryn_error_codes::Line::new(oteryn_error_codes::Level::Warn, "gameplay_transport", event);
    if let Some(trace) = trace.as_deref() {
        diagnostic = diagnostic.trace(trace);
    }
    for part in parts {
        if let Some((key, value)) = part.split_once('=') {
            diagnostic = diagnostic.field(key, oteryn_error_codes::FieldValue::Token(value));
        }
    }
    oteryn_error_codes::emit("oteryn-game-server", &diagnostic);
}

/// Same-session grace from the authoritative `ControlLossEpoch` boundary: registry row
/// `FND04B-SAME-SESSION-GRACE-S` (`DISCONNECT-PROTECTION-V1` §4, provisional until measured).
pub const SAME_SESSION_GRACE_SECONDS: i64 = 60;

/// The owning loss decision, resolved once from the current owners at decision time. It is
/// never built from a request or receipt; the durable adapter re-checks every durable fact.
struct ChannelOwnedLossSource(ControlLossObservationV1);

impl recovery_source_sealed::Sealed for ChannelOwnedLossSource {}

impl ControlLossSourceV1 for ChannelOwnedLossSource {
    fn resolve_loss(
        &self,
        session: GameSessionId,
        _now: i64,
    ) -> Result<ControlLossObservationV1, ReconnectDurabilityErrorV1> {
        if self.0.session.current_game_session_id() != session {
            return Err(ReconnectDurabilityErrorV1::StaleAuthority);
        }
        Ok(self.0.clone())
    }
}

/// Bounded fresh-admission rounds when concurrent owner evidence refreshes leave a
/// round stale (the first round plus two retries).
const FRESH_ADMISSION_ROUNDS: u32 = 3;
/// Bounded reconciliation of one possibly committed admission.
const RECONCILE_ATTEMPTS: u32 = 5;
const RECONCILE_BACKOFF: Duration = Duration::from_millis(200);

/// The 1 ms lock budget makes fenced observations yield the holder on a PostgreSQL
/// retryable statement refusal. Map this only at read retry boundaries.
fn periodic_read_contention(
    stage: &'static str,
    error: crate::durability::DurabilityError,
) -> crate::durability::DurabilityError {
    use crate::durability::{DurabilityError, SqlxFailureClass};
    if matches!(
        error,
        DurabilityError::Database(SqlxFailureClass::RetryableStatement)
    ) {
        operator_event(&format!(
            "event=holder_wait stage={stage} kind=periodic_lock"
        ));
        DurabilityError::HolderBusy(HolderBusy::deadline())
    } else {
        error
    }
}

/// Whether a read that wrote nothing can be repeated: the holder was busy, or a
/// statement gave way to another writer. Neither says that the data is missing.
pub(super) fn repeatable_read_refusal(
    error: &crate::durability::DurabilityError,
) -> Option<HolderBusy> {
    use crate::durability::{DurabilityError, SqlxFailureClass};
    if matches!(
        error,
        DurabilityError::Database(SqlxFailureClass::RetryableStatement)
    ) {
        operator_event("event=holder_wait stage=ground_projection kind=periodic_lock");
        return Some(HolderBusy::deadline());
    }
    checkout_outcome(error)
}

/// The retry budget of one fresh admission or resume (DEFLAKE-2). Every durable pass shares
/// the single, non-blocking durability holder, which background passes also take, so a busy
/// holder fails a step at once with nothing written. Such an `Unavailable` step is retried
/// until the next attempt would start past [`crate::durability::ROOT_RECOVERY_WINDOW`] from
/// the attempt's start. A round left stale by concurrent owner evidence keeps its own bound
/// of [`FRESH_ADMISSION_ROUNDS`] rounds. A rejection or a classified refusal is final.
struct AdmissionRetryBudget<'r> {
    deadline: tokio::time::Instant,
    backoff: Duration,
    retry_holder: bool,
    stale_rounds: u32,
    /// The root whose holder a retry waits for (NODEBOOT-1); without one a retry sleeps the
    /// whole backoff.
    root: Option<&'r DurabilityRoot>,
    // Opt-in foreground owners retain preference across every read and wait of
    // this fixed budget, including cancellation of the enclosing future.
    _foreground: Option<crate::durability::ForegroundDemand>,
    /// This owner's place in the holder queue from its first retried refusal on: a returned
    /// holder goes to it before owners refused later.
    waiter: std::sync::OnceLock<Option<crate::durability::HolderWaiter>>,
}

/// The earliest retry after a step that found the holder busy, measured from the failure
/// (NODEBOOT-1): it bounds how often a step that keeps failing for another reason is
/// repeated while background passes keep returning the holder.
const HOLDER_RETRY_FLOOR: Duration = Duration::from_millis(50);

/// The longest an ordinary command's gating reads wait for a busy holder (NODEBOOT-1).
const COMMAND_HOLDER_WINDOW: Duration = Duration::from_secs(1);

#[cfg(test)]
tokio::task_local! {
    static FIRST_ADMISSION_DEADLINE: std::cell::Cell<Option<
        tokio::sync::oneshot::Sender<tokio::time::Instant>,
    >>;
}

fn operation_deadline(window: Duration) -> tokio::time::Instant {
    crate::durability::holder_deadline().unwrap_or_else(|| tokio::time::Instant::now() + window)
}

fn with_fresh_command_window<F: std::future::Future>(
    operation: F,
) -> impl std::future::Future<Output = F::Output> {
    with_fresh_window(COMMAND_HOLDER_WINDOW, operation)
}

fn with_fresh_window<F: std::future::Future>(
    window: Duration,
    operation: F,
) -> impl std::future::Future<Output = F::Output> {
    let operation = Box::pin(operation);
    async move {
        let deadline = tokio::time::Instant::now() + window;
        crate::durability::outside_holder_deadline(crate::durability::with_holder_deadline(
            deadline,
            crate::durability::fresh_pass_issuance_deadline(deadline, operation),
        ))
        .await
    }
}

/// Boxed before the timeout wraps it, so a caller holds a pointer and not three copies of
/// the operation (`crate::durability::with_holder_deadline`).
fn within_operation<F: std::future::Future>(
    deadline: tokio::time::Instant,
    operation: F,
) -> impl std::future::Future<Output = Result<F::Output, tokio::time::error::Elapsed>> {
    let operation = Box::pin(operation);
    async move {
        crate::durability::with_holder_deadline(
            deadline,
            tokio::time::timeout_at(deadline, operation),
        )
        .await
    }
}

struct HolderAttempt {
    guarded: bool,
    busy: std::cell::Cell<Option<HolderBusy>>,
}

tokio::task_local! {
    static PARK_COMMAND: HolderAttempt;
}

pub(super) use crate::durability::{CheckoutOutcome, CheckoutResult, HolderBusy};

fn park_command(busy: HolderBusy) {
    let _ = PARK_COMMAND.try_with(|attempt| attempt.busy.set(Some(busy)));
}

#[cfg(test)]
tokio::task_local! {
    static ROPE_HOLDER_REGISTRATIONS: tokio::sync::mpsc::UnboundedSender<RopeHolderRegistration>;
}

#[cfg(test)]
#[derive(Debug, PartialEq, Eq)]
enum RopeHolderRegistration {
    Inner,
    Command,
}

fn holder_wait_guarded() -> bool {
    PARK_COMMAND
        .try_with(|attempt| attempt.guarded)
        .unwrap_or(false)
}

fn pending_holder_busy() -> bool {
    PARK_COMMAND
        .try_with(|attempt| attempt.busy.get().is_some())
        .unwrap_or(false)
}

fn park_step(busy: HolderBusy) -> (StepOutcome, Option<Duration>) {
    park_command(busy);
    (StepOutcome::rejected(), None)
}

/// Follow-up work owns its own busy verdict once the command's result is known.
async fn without_command_parking<F: std::future::Future>(follow_up: F) -> F::Output {
    PARK_COMMAND
        .scope(
            HolderAttempt {
                guarded: holder_wait_guarded(),
                busy: std::cell::Cell::new(None),
            },
            follow_up,
        )
        .await
}

/// Runs one attempt and returns the holder refusal it flagged, without flagging the enclosing
/// command: its caller retries the attempt and decides whether the refusal still counts.
async fn observe_parking<F: std::future::Future>(attempt: F) -> (F::Output, Option<HolderBusy>) {
    PARK_COMMAND
        .scope(
            HolderAttempt {
                guarded: holder_wait_guarded(),
                busy: std::cell::Cell::new(None),
            },
            async {
                let output = attempt.await;
                (output, PARK_COMMAND.with(|attempt| attempt.busy.get()))
            },
        )
        .await
}

fn detect_parked_command<T>(
    attempt: impl std::future::Future<Output = T>,
) -> impl std::future::Future<Output = Result<T, HolderBusy>> {
    holder_attempt(false, attempt)
}

fn holder_attempt<T>(
    guarded: bool,
    attempt: impl std::future::Future<Output = T>,
) -> impl std::future::Future<Output = Result<T, HolderBusy>> {
    let attempt = Box::pin(attempt);
    PARK_COMMAND.scope(
        HolderAttempt {
            guarded,
            busy: std::cell::Cell::new(None),
        },
        async move {
            let result = attempt.await;
            match PARK_COMMAND.with(|attempt| attempt.busy.get()) {
                Some(busy) => Err(busy),
                None => Ok(result),
            }
        },
    )
}

/// The one mapping of a holder checkout error. A refused checkout
/// (`RootNotReady`) issued nothing, so at every exit that has committed
/// nothing it is [`HolderBusy`], never a retry, refusal or unknown outcome.
/// `holder_fifo_checkout_errors_map_only_through_checkout_outcome` (in
/// `holder_fifo_contract_tests`) keeps every other site on the busy-holder
/// paths routed through here.
pub(super) fn checkout_outcome(error: &crate::durability::DurabilityError) -> Option<HolderBusy> {
    crate::durability::classify_checkout_error(error)
}

#[derive(Debug)]
enum LaneStepError {
    Busy(HolderBusy),
    Unavailable,
}

impl From<()> for LaneStepError {
    fn from((): ()) -> Self {
        Self::Unavailable
    }
}

impl LaneStepError {
    fn classify(error: &crate::durability::DurabilityError) -> Self {
        checkout_outcome(error).map_or(Self::Unavailable, Self::Busy)
    }

    fn classify_spell_item(
        error: crate::durability::spell_item_transaction::SpellItemError,
    ) -> Self {
        use crate::durability::spell_item_transaction::SpellItemError;
        match error {
            SpellItemError::Durability(error) => {
                checkout_outcome(&error).map_or(Self::Unavailable, Self::Busy)
            }
            _ => Self::Unavailable,
        }
    }
}

fn spell_item_durability_error(
    error: crate::durability::spell_item_transaction::SpellItemError,
) -> crate::durability::DurabilityError {
    use crate::durability::{
        DurabilityError, character_progression::CharacterProgressionError,
        spell_item_transaction::SpellItemError,
    };
    match error {
        SpellItemError::Durability(error)
        | SpellItemError::Training(CharacterProgressionError::Unavailable(error)) => error,
        SpellItemError::Database(error) => error.into(),
        SpellItemError::Rejected(_)
        | SpellItemError::FieldCapabilityRefused
        | SpellItemError::Training(_) => DurabilityError::Unavailable,
    }
}

/// `Rejected` reasons that refuse the owner's own fence and say nothing about the occurrence.
const OWNER_FENCE_REFUSALS: [&str; 2] = [
    "current timer scope/node authority",
    "Creature source recovery authority",
];

/// Whether a failed scoped Ground commit is known to have left nothing behind and the same
/// retained callback would be refused again. An unknown COMMIT, a busy holder, a deadline or a
/// refused owner fence keeps the callback, which then reconciles by its own receipt.
fn source_commit_definitely_rejected(
    error: &crate::durability::spell_item_transaction::SpellItemError,
) -> bool {
    use crate::durability::{DurabilityError, spell_item_transaction::SpellItemError};
    match error {
        SpellItemError::Rejected(reason) => !OWNER_FENCE_REFUSALS.contains(reason),
        SpellItemError::FieldCapabilityRefused
        | SpellItemError::Durability(DurabilityError::CommitRejected) => true,
        SpellItemError::Database(sqlx::Error::Database(error)) => {
            error.code().as_deref() == Some("23514")
        }
        _ => false,
    }
}

/// Whether the failed commit of a detached source callback ends its occurrence, and names the
/// reason. A retained callback is named here only when its caller's error would lose the reason.
fn source_callback_ended(
    callback: &'static str,
    error: &crate::durability::spell_item_transaction::SpellItemError,
) -> bool {
    use crate::durability::spell_item_transaction::SpellItemError;
    let ended = source_commit_definitely_rejected(error);
    let outcome = if ended { "ended" } else { "retained" };
    match error {
        SpellItemError::Rejected(reason) => {
            emit_source_callback_failure(callback, outcome, "rejected", Some(reason));
        }
        SpellItemError::Database(sqlx::Error::Database(database)) if ended => {
            emit_source_callback_failure(callback, outcome, "database", database.code().as_deref());
        }
        SpellItemError::Durability(durability) if ended => {
            let token = durability_error_token(durability);
            emit_source_callback_failure(callback, outcome, token, None);
        }
        _ if ended => {
            emit_source_callback_failure(callback, outcome, "field_capability_refused", None);
        }
        _ => {}
    }
    ended
}

/// Reports a detached source callback that stays pending for the next owner turn.
fn report_source_callback_retained(
    callback: &'static str,
    error: &crate::durability::DurabilityError,
) {
    emit_source_callback_failure(callback, "retained", durability_error_token(error), None);
}

fn emit_source_callback_failure(
    callback: &'static str,
    outcome: &'static str,
    error: &'static str,
    reason: Option<&str>,
) {
    use oteryn_error_codes::{FieldValue, Level, Line};
    let mut line = Line::new(Level::Warn, "gameplay_transport", "source_callback_failed")
        .field("callback", FieldValue::Token(callback))
        .field("outcome", FieldValue::Token(outcome))
        .field("error", FieldValue::Token(error));
    if let Some(reason) = reason {
        line = line.field("reason", FieldValue::Token(reason));
    }
    oteryn_error_codes::emit("oteryn-game-server", &line);
}

fn flag_lane_checkout<T>(outcome: CheckoutOutcome<T>) -> Option<T> {
    match outcome {
        CheckoutOutcome::Acquired(value) => Some(value),
        CheckoutOutcome::Busy(busy) => {
            flag_busy(busy);
            None
        }
        CheckoutOutcome::Failed(error) => {
            report_checkout_failure(&error);
            None
        }
    }
}

/// [`checkout_outcome`] for a lane-held read whose caller sees no error: a busy
/// holder flags the enclosing attempt, which then retries
/// outside the lane through the holder FIFO instead of reading it as absent.
pub(super) fn flag_checkout(error: crate::durability::DurabilityError) {
    flag_checkout_ref(&error);
}

fn flag_checkout_ref(error: &crate::durability::DurabilityError) {
    if let Some(busy) = checkout_outcome(error) {
        flag_busy(busy);
    }
}

/// Reports a busy holder met by a lane-held read to [`without_holder_wait`].
pub(super) fn flag_busy(busy: HolderBusy) {
    park_command(busy);
}

fn durability_error_token(error: &crate::durability::DurabilityError) -> &'static str {
    use crate::durability::DurabilityError;
    match error {
        DurabilityError::AdmissionGameSessionLedgerExhausted => {
            "ADMISSION_GAMESESSION_LEDGER_EXHAUSTED"
        }
        DurabilityError::SessionUseAuthorization(_) => "session_use_authorization",
        DurabilityError::Unavailable => "unavailable",
        DurabilityError::Database(_) => "database",
        DurabilityError::Migration(_) => "migration",
        DurabilityError::SchemaIncompatible(_) => "schema_incompatible",
        DurabilityError::InvalidConfiguration => "invalid_configuration",
        DurabilityError::RootNotReady => "root_not_ready",
        DurabilityError::HolderBusy(_) => "holder_busy",
        DurabilityError::RootPassDeadlineExceeded => "root_pass_deadline_exceeded",
        DurabilityError::CommitRejected => "commit_rejected",
        DurabilityError::CommitTransactionTimeout => "commit_transaction_timeout",
        DurabilityError::CommitOutcomeUnknown => "commit_outcome_unknown",
        DurabilityError::RootTaskFailed => "root_task_failed",
        DurabilityError::InvalidStoredState => "invalid_stored_state",
    }
}

#[track_caller]
fn report_checkout_failure(error: &crate::durability::DurabilityError) {
    let caller = std::panic::Location::caller();
    let token = durability_error_token(error);
    operator_event(&format!(
        "event=holder_checkout_failed site={caller} error={token}"
    ));
}

#[cfg(test)]
fn fixture_checkout<T>(
    checkout: CheckoutResult<T>,
) -> Result<T, crate::durability::DurabilityError> {
    match checkout.checkout_outcome() {
        CheckoutOutcome::Acquired(value) => Ok(value),
        CheckoutOutcome::Busy(_) => Err(crate::durability::DurabilityError::RootNotReady),
        CheckoutOutcome::Failed(error) => Err(error),
    }
}

/// Runs `work` while another owner, queued from `start` on, takes the next returned holder and
/// keeps it until `work` ends: any later checkout of `work` is refused.
#[cfg(test)]
async fn with_next_checkout_taken<T>(
    root: &DurabilityRoot,
    start: impl std::future::Future<Output = ()>,
    work: impl std::future::Future<Output = T>,
) -> T {
    let competitor = DurabilityRoot::with_holder_owner(async {
        start.await;
        let _ticket = root.holder_waiter();
        loop {
            let now = tokio::time::Instant::now();
            root.wait_holder_turn(now, now + crate::durability::ROOT_RECOVERY_WINDOW)
                .await;
            if let Ok(holder) = fixture_checkout(root.checkout_ready()) {
                return holder;
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    });
    let mut competitor = std::pin::pin!(competitor);
    let mut work = std::pin::pin!(work);
    tokio::select! {
        biased;
        holder = &mut competitor => {
            let value = work.await;
            drop(holder);
            value
        }
        value = &mut work => value,
    }
}

/// Runs one lane-held attempt and reports whether any read in it met a busy
/// holder, including reads that signal through [`flag_busy`].
async fn without_holder_wait<T>(
    attempt: impl std::future::Future<Output = Result<T, HolderBusy>>,
) -> Result<T, HolderBusy> {
    holder_attempt(true, attempt).await?
}

#[cfg(test)]
tokio::task_local! {
    static HOLDER_TICKET_REGISTERED: std::sync::Arc<tokio::sync::Notify>;
}

tokio::task_local! {
    static SQL_RETRY_UNTIL: tokio::time::Instant;
}

fn item_command_retry_deadline() -> tokio::time::Instant {
    SQL_RETRY_UNTIL
        .try_with(|deadline| *deadline)
        .unwrap_or_else(|_| operation_deadline(COMMAND_HOLDER_WINDOW))
}

impl<'r> AdmissionRetryBudget<'r> {
    fn new(game_session_id: &GameSessionId) -> Self {
        Self {
            deadline: tokio::time::Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW,
            backoff: fresh_admission_backoff(game_session_id),
            retry_holder: true,
            stale_rounds: 1,
            root: None,
            _foreground: None,
            waiter: std::sync::OnceLock::new(),
        }
    }

    /// The budget of the durable reads that gate one in-session command, such as a step's PvP
    /// lock refresh (NODEBOOT-1): a busy holder is retried, waiting for its return, for at most
    /// [`COMMAND_HOLDER_WINDOW`], then the command fails closed as before.
    fn for_command(root: &'r DurabilityRoot) -> Self {
        Self::for_command_with_optional_root(Some(root))
    }

    fn for_command_with_optional_root(root: Option<&'r DurabilityRoot>) -> Self {
        Self {
            deadline: operation_deadline(COMMAND_HOLDER_WINDOW),
            backoff: RECONCILE_BACKOFF,
            retry_holder: true,
            stale_rounds: FRESH_ADMISSION_ROUNDS,
            root,
            _foreground: root.and_then(|root| root.foreground_demand().ok()),
            waiter: std::sync::OnceLock::new(),
        }
    }

    fn for_item_command(root: &'r DurabilityRoot) -> Self {
        Self {
            deadline: item_command_retry_deadline(),
            ..Self::for_command(root)
        }
    }

    /// An initial read of a session (its admission or resume snapshot) that has no earlier
    /// state to fall back on: the command budget, within the session's recovery window.
    fn for_initial_read(root: &'r DurabilityRoot) -> Self {
        Self {
            deadline: crate::durability::holder_deadline().unwrap_or_else(|| {
                tokio::time::Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW
            }),
            ..Self::for_command(root)
        }
    }

    /// Optional cadence work can leave a retained checkpoint for its next turn.
    fn for_optional_read(root: &'r DurabilityRoot) -> Self {
        Self {
            deadline: operation_deadline(COMMAND_HOLDER_WINDOW),
            backoff: RECONCILE_BACKOFF,
            retry_holder: false,
            stale_rounds: 1,
            root: Some(root),
            _foreground: None,
            waiter: std::sync::OnceLock::new(),
        }
    }

    /// [`Self::new`] whose retries wait for `root`'s holder instead of sleeping blind
    /// (NODEBOOT-1).
    fn for_root(game_session_id: &GameSessionId, root: &'r DurabilityRoot) -> Self {
        let budget = Self::new(game_session_id);
        Self {
            root: Some(root),
            deadline: crate::durability::holder_deadline()
                .map_or(budget.deadline, |deadline| deadline.min(budget.deadline)),
            ..budget
        }
    }

    /// The existing command read budget, with preference retained until every
    /// read completes or its owner is cancelled. Later reads never renew it.
    fn for_foreground_command(
        root: &'r DurabilityRoot,
    ) -> Result<Self, crate::durability::DurabilityError> {
        let budget = Self::for_command(root);
        Ok(Self {
            _foreground: Some(root.foreground_demand()?),
            ..budget
        })
    }

    /// The existing root recovery budget for one foreground lifecycle operation.
    fn for_foreground_root(
        game_session_id: &GameSessionId,
        root: &'r DurabilityRoot,
    ) -> Result<Self, crate::durability::DurabilityError> {
        let budget = Self::for_root(game_session_id, root);
        Ok(Self {
            _foreground: Some(root.foreground_demand()?),
            ..budget
        })
    }

    /// The post-placement owners have their own recovery window after first entry,
    /// which may itself have waited for a Familiar restore.
    fn for_post_entry(mut self) -> Self {
        drop(self.waiter.take());
        self.deadline = crate::durability::holder_deadline().unwrap_or_else(|| {
            tokio::time::Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW
        });
        self
    }

    fn check_deadline(&self) -> Result<(), crate::durability::DurabilityError> {
        if tokio::time::Instant::now() >= self.deadline {
            return Err(crate::durability::DurabilityError::RootPassDeadlineExceeded);
        }
        Ok(())
    }

    /// Whether a step that ended on `refusal` is retried. Only an unavailable outcome (such
    /// as a busy durability holder) is transient: it waits at most one backoff, unless the
    /// retry would start past the window, which fails closed at once. With a root, the attempt
    /// queues for the holder from its first retry on: a returned holder is its turn once every
    /// owner refused before it is served, and it then retries at once, ahead of later owners and
    /// of the background passes that poll the holder on their own cadence. A retrier woken
    /// with the others at each return lost it to faster ones until its window ran out
    /// (NODEBOOT-1). Any other retry after a return starts no earlier than
    /// [`HOLDER_RETRY_FLOOR`].
    async fn retries_unavailable(&self, refusal: AdmissionRefusal) -> bool {
        self.retries_unavailable_with(refusal, || {}).await
    }

    async fn retries_unavailable_with(
        &self,
        refusal: AdmissionRefusal,
        on_retry: impl FnOnce(),
    ) -> bool {
        if refusal == AdmissionRefusal::Unavailable {
            if holder_wait_guarded() {
                return false;
            }
            if crate::durability::holder_wait_forbidden() {
                return false;
            }
        }
        let now = tokio::time::Instant::now();
        let join_budget = crate::durability::holder_deadline().is_some();
        if !self.retry_holder
            || refusal != AdmissionRefusal::Unavailable
            || now >= self.deadline
            || (!join_budget && now + self.backoff >= self.deadline)
        {
            // A given-up owner holds no later owner back.
            if let Some(Some(waiter)) = self.waiter.get() {
                waiter.stop_waiting();
            }
            return false;
        }
        self.wait_before_retry(now, join_budget, on_retry).await
    }

    /// Evidence custody has confirmed a pre-SQL holder refusal. Keep its queue
    /// place through the remaining window, including a partial final backoff.
    async fn retries_holder_until_deadline(&self) -> bool {
        if holder_wait_guarded() || crate::durability::holder_wait_forbidden() {
            return false;
        }
        let now = tokio::time::Instant::now();
        if now >= self.deadline {
            if let Some(Some(waiter)) = self.waiter.get() {
                waiter.stop_waiting();
            }
            return false;
        }
        let join_budget = crate::durability::holder_deadline().is_some();
        self.wait_before_retry(now, join_budget, || {}).await
    }

    /// Waits one backoff (cut at the deadline) for the holder's return before a retry,
    /// and reports whether the retry still starts within the window.
    async fn wait_before_retry(
        &self,
        now: tokio::time::Instant,
        join_budget: bool,
        on_retry: impl FnOnce(),
    ) -> bool {
        on_retry();
        match self.root {
            Some(root) => {
                // Another operation of this owner can have the owner's ticket now and end
                // before this one, so having got none is not remembered.
                if self.waiter.get().is_none()
                    && let Some(ticket) = root.holder_waiter_by(self.deadline)
                {
                    let _ = self.waiter.set(Some(ticket));
                    #[cfg(test)]
                    let _ = ROPE_HOLDER_REGISTRATIONS.try_with(|registrations| {
                        let _ = registrations.send(RopeHolderRegistration::Inner);
                    });
                }
                if self.waiter.get().is_none() && !root.has_holder_waiter() {
                    return false;
                }
                #[cfg(test)]
                let _ = HOLDER_TICKET_REGISTERED.try_with(|registered| registered.notify_one());
                let earliest = now + HOLDER_RETRY_FLOOR;
                let latest = (now + self.backoff).min(self.deadline);
                if !root.wait_holder_turn(earliest, latest).await {
                    // With no live holder, a cold connection can take longer than
                    // one backoff. Let it finish within the remaining join budget
                    // instead of cancelling and restarting it on every retry. It ends one
                    // backoff before the deadline, so the retry it serves still starts.
                    let until = if join_budget {
                        self.deadline
                            .checked_sub(self.backoff)
                            .map_or(latest, |end| end.max(latest))
                    } else {
                        latest
                    };
                    let ready = tokio::time::timeout_at(until, root.await_ready()).await;
                    let retry_at = if matches!(ready, Ok(Ok(()))) {
                        earliest.min(latest)
                    } else {
                        latest
                    };
                    tokio::time::sleep_until(retry_at).await;
                }
            }
            None => tokio::time::sleep_until((now + self.backoff).min(self.deadline)).await,
        }
        tokio::time::Instant::now() < self.deadline
    }

    /// A changed snapshot or database row lock conflict needs a fresh read.
    /// Release any checkout reservation while backing off.
    async fn retries_changed_snapshot(&self) -> bool {
        if crate::durability::holder_wait_forbidden() {
            return false;
        }
        self.retries_observation().await
    }

    /// [`Self::retries_changed_snapshot`] without the backoff, for the first fresh read. The
    /// change it lost to is complete, so there is nothing to wait for yet.
    fn repeats_changed_snapshot_at_once(&self) -> bool {
        if crate::durability::holder_wait_forbidden() {
            return false;
        }
        if let Some(Some(waiter)) = self.waiter.get() {
            waiter.stop_waiting();
        }
        tokio::time::Instant::now() < self.deadline
    }

    async fn retries_observation(&self) -> bool {
        if let Some(Some(waiter)) = self.waiter.get() {
            waiter.stop_waiting();
        }
        let wake = tokio::time::Instant::now() + self.backoff;
        if wake >= self.deadline {
            return false;
        }
        tokio::time::sleep_until(wake).await;
        tokio::time::Instant::now() < self.deadline
    }

    /// Runs one durable `step` of the attempt, retrying an unavailable outcome (such as a
    /// busy holder) under [`Self::retries_unavailable`]; any other refusal is final (DEFLAKE-3).
    async fn retry_unavailable<T>(
        &self,
        step: impl AsyncFnMut() -> Result<T, AdmissionRefusal>,
    ) -> Result<T, AdmissionRefusal> {
        self.retry_unavailable_at(None, step).await
    }

    async fn retry_unavailable_at<T>(
        &self,
        stage: Option<&'static str>,
        mut step: impl AsyncFnMut() -> Result<T, AdmissionRefusal>,
    ) -> Result<T, AdmissionRefusal> {
        let mut wait = stage.and_then(|stage| logout::LogoutFenceWait::for_budget(stage, self));
        loop {
            match logout::LogoutFenceWait::attempt(&mut wait, step()).await {
                Ok(value) => {
                    logout::LogoutFenceWait::recovered(wait);
                    return Ok(value);
                }
                Err(refusal) => {
                    if !logout::LogoutFenceWait::retry(&mut wait, self, refusal, false).await {
                        return Err(refusal);
                    }
                }
            }
        }
    }

    /// Repeats a write that the holder refused before its pass reached SQL. Every other
    /// failure can hide a commit, so it is returned as it is.
    async fn retry_refused_pass<T, E>(
        &self,
        refused: impl Fn(&E) -> bool,
        mut step: impl AsyncFnMut() -> Result<T, E>,
    ) -> Result<T, E> {
        loop {
            match step().await {
                Err(error)
                    if refused(&error)
                        && self
                            .retries_unavailable(AdmissionRefusal::Unavailable)
                            .await => {}
                result => return result,
            }
        }
    }

    /// Retry only transient pre-dispatch holder failures, retaining the exact
    /// failure when this command's fixed foreground budget is exhausted.
    async fn retry_command_guard<T>(
        &self,
        mut step: impl AsyncFnMut() -> Result<T, crate::durability::DurabilityError>,
    ) -> Result<T, crate::durability::DurabilityError> {
        let mut wait = logout::LogoutFenceWait::for_budget("command_guard", self);
        let mut first_error = None;
        let mut attempts = 0;
        loop {
            attempts += 1;
            match logout::LogoutFenceWait::attempt(&mut wait, step()).await {
                Err(error)
                    if error.is_holder_unavailable()
                        || matches!(
                            error,
                            crate::durability::DurabilityError::RootPassDeadlineExceeded
                        ) =>
                {
                    let retry = if error.is_holder_unavailable() {
                        logout::LogoutFenceWait::retry(
                            &mut wait,
                            self,
                            AdmissionRefusal::Unavailable,
                            false,
                        )
                        .await
                    } else {
                        self.retries_changed_snapshot().await
                    };
                    if !retry {
                        return Err(error);
                    }
                    first_error.get_or_insert(error);
                }
                result => {
                    if result.is_ok() {
                        logout::LogoutFenceWait::recovered(wait);
                        if let Some(error) = first_error {
                            charm_progression::guard_recovered(&error, attempts);
                        }
                    }
                    return result;
                }
            }
        }
    }

    /// Retry a read or idempotent prepare step while its owner still has time.
    async fn retry_preparation<T>(
        &self,
        mut step: impl AsyncFnMut() -> Result<T, crate::durability::DurabilityError>,
    ) -> Result<T, crate::durability::DurabilityError> {
        loop {
            let result = step().await;
            if !result.as_ref().is_err_and(transient_preparation)
                || !self
                    .retries_unavailable(AdmissionRefusal::Unavailable)
                    .await
            {
                return result;
            }
        }
    }

    /// House and activity input guards journal idempotent ingress markers.
    /// A successful retry proves the guard; an exhausted retry must preserve
    /// any earlier ambiguous COMMIT so serving can leave the ordinal pending.
    async fn retry_input_guard<T>(
        &self,
        mut step: impl AsyncFnMut() -> Result<T, crate::durability::DurabilityError>,
    ) -> Result<T, crate::durability::DurabilityError> {
        use crate::durability::DurabilityError;

        let mut outcome_unknown = false;
        let result = self
            .retry_command_guard(async || match step().await {
                Err(DurabilityError::CommitOutcomeUnknown) => {
                    outcome_unknown = true;
                    Err(DurabilityError::RootNotReady)
                }
                result => result,
            })
            .await;
        match result {
            Err(_) if outcome_unknown => Err(DurabilityError::CommitOutcomeUnknown),
            result => result,
        }
    }

    /// Repeats an admission `step` that reports any failure as `false` under
    /// [`Self::retries_unavailable`] (NODEBOOT-1). Only for a step that is a read, or an
    /// idempotent fenced write, followed by a runtime install: the step is repeated whole.
    async fn retry_until(&self, mut step: impl AsyncFnMut() -> bool) -> bool {
        self.retry_unavailable(async || {
            if step().await {
                Ok(())
            } else {
                Err(AdmissionRefusal::Unavailable)
            }
        })
        .await
        .is_ok()
    }

    /// Whether a round left stale by concurrent owner evidence is retried: it waits one
    /// backoff while rounds remain.
    async fn retries_stale(&mut self) -> bool {
        if self.stale_rounds >= FRESH_ADMISSION_ROUNDS {
            return false;
        }
        if crate::durability::holder_deadline()
            .is_some_and(|deadline| tokio::time::Instant::now() >= deadline)
        {
            return false;
        }
        if connection::join_leaf_wait(std::time::Duration::ZERO, tokio::time::sleep(self.backoff))
            .await
            .is_none()
            || crate::durability::holder_deadline()
                .is_some_and(|deadline| tokio::time::Instant::now() >= deadline)
        {
            return false;
        }
        self.stale_rounds += 1;
        true
    }
}

/// These failures occur before a successful semantic commit. Read-only and
/// replay-safe preparation can try again under the owning operation's budget.
fn transient_preparation(error: &crate::durability::DurabilityError) -> bool {
    use crate::durability::{DurabilityError, SqlxFailureClass};
    error.is_holder_unavailable()
        || matches!(
            error,
            DurabilityError::RootPassDeadlineExceeded
                | DurabilityError::Database(SqlxFailureClass::RetryableStatement)
        )
}

fn post_entry_checkout_refusal(error: crate::durability::DurabilityError) -> AdmissionRefusal {
    if transient_preparation(&error) {
        AdmissionRefusal::Unavailable
    } else {
        AdmissionRefusal::Rejected
    }
}

/// Whether the holder refused a Character write before its pass reached SQL.
const fn progression_pass_refused(
    error: &crate::durability::character_progression::CharacterProgressionError,
) -> bool {
    matches!(
        error,
        crate::durability::character_progression::CharacterProgressionError::Unavailable(error)
            if error.is_holder_unavailable()
    )
}

/// Names the arrival step that leaves a first entry not playable.
fn refuse_arrival(stage: &'static str, cause: impl std::fmt::Display) -> bool {
    operator_event(&format!(
        "event=arrival_refused stage={stage} cause={cause}"
    ));
    connection::join_recovery::retain_entry_refusal(stage, cause);
    connection::join_recovery::retain_primary_entry_refusal();
    false
}

fn post_entry_progression_refusal(
    error: crate::durability::character_progression::CharacterProgressionError,
) -> AdmissionRefusal {
    match error {
        crate::durability::character_progression::CharacterProgressionError::Unavailable(error) => {
            post_entry_checkout_refusal(error)
        }
        _ => AdmissionRefusal::Rejected,
    }
}

/// The fresh-admission retry backoff: the base plus up to 63 ms taken from the random
/// tail of the attempt's UUIDv7 GameSession id, so concurrent attempts spread out.
fn fresh_admission_backoff(game_session_id: &GameSessionId) -> Duration {
    let jitter = u64::from(game_session_id.as_bytes()[15] & 0x3f);
    RECONCILE_BACKOFF + Duration::from_millis(jitter)
}
/// Bound on grace-expiry release attempts (waits for the deadline and store
/// retries): with the capped backoff, about two minutes of owner unavailability.
const EXPIRY_ATTEMPTS: u32 = 32;

/// Whether a terminal release makes another attempt. KILL-REWARD-COMP-1 §1.3: an abandoned
/// release runs on behind the backoff, unbounded in count, until it ends, since its callers
/// cannot retry it: a kill drain deferred on every attempt, or a kill mark an unknown outcome
/// kept, never strands the session ACTIVE on its dead transport with its fence held.
const fn retries_release(attempt: u32, abandoned: bool) -> bool {
    attempt < EXPIRY_ATTEMPTS || abandoned
}

/// Cap of the grace-expiry store retry backoff.
const EXPIRY_MAX_BACKOFF: Duration = Duration::from_secs(5);
/// Whole-second durable clock: wait just past the deadline second.
const EXPIRY_SLACK: Duration = Duration::from_millis(1100);

/// N8 (ARCH-LOGIN-FIRST-PACKETS-V1 §1.2): each fresh-grant verifier refusal carries its FND-04A
/// row. A recovery error cannot come from the fresh verifier; it stays frameless.
fn fresh_grant_refusal(error: Fnd04ConsumerError) -> AdmissionRefusal {
    use Fnd04ConsumerError as F;
    use FoundationProtocolError as N8;
    AdmissionRefusal::Classified(match error {
        F::FreshMalformed => N8::AdmissionGrantMalformed,
        F::FreshAuthenticationFailed => N8::AdmissionGrantAuthenticationFailed,
        F::FreshBindingMismatch => N8::AdmissionGrantBindingMismatch,
        F::FreshRevisionUnsupported => N8::AdmissionGrantRevisionUnsupported,
        F::FreshNotYetValid => N8::AdmissionGrantNotYetValid,
        F::FreshExpired => N8::AdmissionGrantExpired,
        F::FreshSecurityEvidenceStale => N8::AdmissionGrantSecurityEvidenceStale,
        F::FreshSecurityStateRevoked => N8::AdmissionGrantSecurityStateRevoked,
        F::FreshAccountCharacterConflict => N8::AdmissionAccountCharacterConflict,
        F::FreshWorldStale => N8::AdmissionGrantWorldStale,
        F::FreshRouteStale => N8::AdmissionGrantRouteStale,
        F::FreshRuntimeStale => N8::AdmissionGrantRuntimeGenerationStale,
        F::RecoveryMalformed
        | F::RecoveryAuthenticationFailed
        | F::RecoveryBindingMismatch
        | F::RecoveryRevisionUnsupported
        | F::RecoveryNotYetValid
        | F::RecoveryExpired
        | F::RecoverySecurityEvidenceStale
        | F::RecoverySecurityStateRevoked
        | F::RecoveryWorldStale => return AdmissionRefusal::Rejected,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReconciliationDisposition {
    Committed,
    /// Proven noncommit: the reservation may be rolled back.
    DefinitelyNotCurrent(AdmissionRefusal),
    /// Committed, but this socket no longer owns the session.
    DurableNotOwned,
    Unknown,
}

/// The values a first-entry write expects; each is compared with a current read.
#[derive(Clone, Copy)]
struct FirstEntryExpectation<'a> {
    game_session_id: GameSessionId,
    transport: AuthenticatedTransportRefV1,
    world_id: WorldId,
    channel_id: ChannelId,
    account_id: &'a str,
    scope_generation: ScopeOwnershipGeneration,
}

/// #935 current-authority test for the first-entry position write. Every
/// changed, stale or missing binding refuses: session ownership, the
/// committed World/Channel, current Character/World eligibility (absent means
/// no longer eligible), the session's Character lease, the runtime scope and
/// ownership generation, and the current Character guard's owner account,
/// World, eligibility, lease generation and holder.
fn first_entry_authority_is_current(
    expected: &FirstEntryExpectation<'_>,
    current: GameSessionAuthoritySnapshot<AuthenticatedTransportRefV1>,
    character: Option<&AdmissionAuthorityGuardStateV1>,
) -> bool {
    let commit = current.commit();
    let lease = current.current_character_lease();
    let session = owns_fresh_session(current, expected.game_session_id, expected.transport)
        && commit.world_id() == expected.world_id
        && commit.channel_id() == expected.channel_id
        && current.current_character_world_eligibility()
            == Some(CharacterWorldEligibilityClaimV1::new(
                commit.character_id(),
                expected.world_id,
            ))
        && lease.character_id() == commit.character_id()
        && lease.generation() == commit.character_lease_generation()
        && current.current_runtime_scope()
            == RuntimeScopeRefV1::channel(expected.world_id, expected.channel_id)
        && current.current_scope_generation() == expected.scope_generation;
    let guard = matches!(
        character,
        Some(AdmissionAuthorityGuardStateV1::Character {
            account_id,
            world_id,
            eligible: true,
            lease_generation,
            holder,
        }) if account_id == expected.account_id
            && *world_id == expected.world_id
            && *lease_generation == commit.character_lease_generation()
            && *holder == Some(expected.game_session_id)
    );
    session && guard
}

/// C2: the Character item fence of `current`, the durable GameSession a connection serves: its
/// Character, current GameSession and connection generation, current Character lease
/// generation, runtime scope and scope ownership generation. Only ever built from a current
/// durable session read; each fenced write rechecks every field against current authority.
pub(super) fn item_fence_of<T: Copy + Eq>(
    current: GameSessionAuthoritySnapshot<T>,
) -> Option<CurrentCharacterItemFence> {
    Some(CurrentCharacterItemFence {
        character_id: domain::CharacterId::from_bytes(*current.commit().character_id().as_bytes())
            .ok()?,
        game_session_id: current.current_game_session_id(),
        connection_generation: current.current_connection_generation(),
        character_lease_generation: current.current_character_lease().generation(),
        runtime_scope: current.current_runtime_scope(),
        scope_ownership_generation: current.current_scope_generation(),
    })
}

/// The reconciled current session is still the untouched fresh admission bound
/// to this transport: active, at its admitted generation, never lost or replaced.
fn owns_fresh_session<T: Copy + Eq>(
    current: GameSessionAuthoritySnapshot<T>,
    game_session_id: GameSessionId,
    transport: T,
) -> bool {
    let commit = current.commit();
    commit.game_session_id() == game_session_id
        && commit.initial_transport() == transport
        && current.current_game_session_id() == game_session_id
        && current.session_state() == GameSessionState::Active
        && current.current_connection_generation() == commit.connection_generation()
        && current.current_transport() == Some(transport)
        && current.current_control_loss_epoch().is_none()
}

/// Captures the flow's prepared request; the durable commit is the composed
/// owner-revalidating route, never this port.
struct PreparedRequest(Option<FreshAdmissionCommitRequestV1>);

impl FreshAdmissionDurabilityPortV1 for PreparedRequest {
    fn submit(&mut self, request: &FreshAdmissionCommitRequestV1) -> FreshAdmissionSubmissionV1 {
        if self.0.is_some() {
            return FreshAdmissionSubmissionV1::Unavailable;
        }
        self.0 = Some(request.clone());
        FreshAdmissionSubmissionV1::Accepted
    }

    fn reconcile(&mut self, _: &FreshAdmissionOperationV1) -> FreshAdmissionSubmissionV1 {
        FreshAdmissionSubmissionV1::Unavailable
    }
}

/// The durable intent of one runtime death (DEATH-0 §3.1): the death cell in its exact scope at the
/// pinned map revision and the respawn position, both as the big-endian `(x, y, floor)` cell.
/// No path inserts blessings before DEATH-4, so the held set is empty.
fn player_death_request<const N: usize>(
    progression: &crate::combat::RewardProgressionBinding<N>,
    runtime_scope: crate::foundation::RuntimeScopeRefV1,
    map_revision: [u8; 32],
    death: actor_spell::PlayerDeath,
    respawn: crate::foundation::MovementLocalPosition,
) -> crate::durability::character_death::CharacterDeathRequest<N> {
    let map: String = map_revision
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    crate::durability::character_death::CharacterDeathRequest {
        public_cause: death.public_cause,
        pvp_contributors: Vec::new(),
        occurrence: death.occurrence,
        context: progression.context.clone(),
        policy_revision: progression.policy_revision.clone(),
        reward_revision: progression.reward_revision.clone(),
        policy: progression.policy.clone(),
        held_blessings: Vec::new(),
        death_cell: crate::durability::character_death::DeathCell {
            runtime_scope,
            spatial_position: cell_bytes(death.cell),
            map_revision: format!("map:{map}"),
        },
        respawn_position: cell_bytes(respawn),
    }
}

fn cell_bytes(cell: crate::foundation::MovementLocalPosition) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(10);
    bytes.extend_from_slice(&cell.x.to_be_bytes());
    bytes.extend_from_slice(&cell.y.to_be_bytes());
    bytes.extend_from_slice(&cell.floor.to_be_bytes());
    bytes
}

/// DEATH-2b and CHAR-POSITION-0 §3.3 "valid": `cell` is a Walkable cell of the pinned
/// generation's own movement cells in this World, and no closed door blocks it.
fn respawn_cell_admissible(
    index: &impl crate::content::native_cell_lookup::NativeStaticCellLookup,
    scope: &crate::content::static_cell_engine::EngineeringStaticCellScope,
    world_id: crate::foundation::WorldId,
    pinned_digest: [u8; 32],
    door_cells: &std::collections::BTreeSet<crate::content::LogicalCell>,
    cell: crate::foundation::MovementLocalPosition,
) -> bool {
    let target = crate::content::LogicalCell {
        x: cell.x,
        y: cell.y,
        z: i32::from(cell.floor),
    };
    scope.world_id == world_id
        && scope.generation_digest == pinned_digest
        && index.lookup(scope, target) == Ok(crate::content::CollisionClass::Walkable)
        && !door_cells.contains(&target)
}

/// DEATH-ML-LOSS-1 (#2193 Codex P1 4306417846): a live death settles only after its training
/// flush is durable (`Saved`) or had nothing to write (`NotApplicable`). A fenced-out flush may
/// leave a merged successor only in memory, so the live actor stays dead and retries (a
/// committed checkpoint behind a moved fence is applied first, Codex P1 4306765047).
///
/// The actor-end release settles a fenced-out flush from the durable build only when the fence
/// left no training in memory (`training_left` is `false`): the durable build then holds all of
/// the actor's training, and no write remains to land. A fenced-out flush that still holds a
/// retained checkpoint or pending training (a pre-commit `AuthorityRejected` that raced a
/// reconnect or a generation change, Codex P1 4307011952) keeps the actor dead, and the release
/// retries the flush under the session's current authority, so the death is never priced from
/// a build its training would have moved and the pending progress is never discarded.
fn death_flush_permits_settle(
    save: actor_spell::TrainingSave,
    releasing: bool,
    training_left: bool,
) -> bool {
    match save {
        actor_spell::TrainingSave::Saved | actor_spell::TrainingSave::NotApplicable => true,
        actor_spell::TrainingSave::FencedOut => releasing && !training_left,
        actor_spell::TrainingSave::Unknown => false,
    }
}

/// DEATH-2b: the consumption settled the respawn only if it deleted exactly the occurrence the
/// admission placed; an error or another row settles nothing.
fn admitted_respawn_consumed<E>(
    placed: crate::durability::character_death::PlayerDeathOccurrence,
    consumed: Result<Option<crate::durability::character_death::ConsumedRespawn>, E>,
) -> bool {
    matches!(consumed, Ok(Some(consumed)) if consumed.occurrence == placed)
}

/// ARCH-PROGRESSION-SOURCE-0 §1.5: whether the admission writers after the progression step (the
/// quest session and its Wheel reset; the respawn settle is gated on a playable entry already)
/// run. A positioned first entry that step left `RefusedUnavailable`, its rounds ended undecided,
/// writes nothing more to the Character root: the decision reads only that outcome, so storage
/// that recovers after the last round admits no writer. Any other entry keeps its quest admission.
const fn writes_after_progression(positioned: bool, first_entry: FirstEntryOutcome) -> bool {
    !(positioned && matches!(first_entry, FirstEntryOutcome::RefusedUnavailable))
}

/// DEATH-2b: an unsettled pending respawn refuses the admission's playable first entry, so the
/// connection holds the actor input-ineligible.
const fn respawned_first_entry(first_entry: FirstEntryOutcome, settled: bool) -> FirstEntryOutcome {
    if settled {
        first_entry
    } else {
        FirstEntryOutcome::RefusedByChannel
    }
}

/// An entry the arrival step refused stays unplayable whatever the training step does, and its
/// unsettled respawn refuses every offline settlement. A retry would only spend the join window.
const fn retries_training_after(first_entry: FirstEntryOutcome) -> bool {
    !matches!(first_entry, FirstEntryOutcome::RefusedByChannel)
}

/// #2199: a first entry whose familiar Login did not complete (an unknown or refused lifecycle
/// write, with the stored familiar and its cooldowns unrestored) refuses its playable entry, so
/// the connection holds the actor input-ineligible instead of playing without them.
const fn familiar_login_first_entry(
    first_entry: FirstEntryOutcome,
    initialized: bool,
) -> FirstEntryOutcome {
    if initialized {
        first_entry
    } else {
        FirstEntryOutcome::RefusedByChannel
    }
}

/// The cell [`cell_bytes`] recorded; `None` for any other length.
fn respawn_cell(bytes: &[u8]) -> Option<crate::foundation::MovementLocalPosition> {
    let (x, rest) = bytes.split_first_chunk::<4>()?;
    let (y, rest) = rest.split_first_chunk::<4>()?;
    let floor: &[u8; 2] = rest.try_into().ok()?;
    Some(crate::foundation::MovementLocalPosition {
        x: i32::from_be_bytes(*x),
        y: i32::from_be_bytes(*y),
        floor: i16::from_be_bytes(*floor),
    })
}

fn unix_seconds() -> Option<i64> {
    #[cfg(test)]
    if let Some(now) = monk_save::postgres_tests::host_now() {
        return Some(now);
    }
    let elapsed = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    i64::try_from(elapsed.as_secs()).ok()
}

fn canonical_uuid(value: &[u8; 16]) -> String {
    let hex: String = value.iter().map(|byte| format!("{byte:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

#[cfg(test)]
pub use actor_spell::ChannelSpellStates;
#[cfg(test)]
pub use party_spell_owner::read_source_party_world_in_transaction;
/// Used by the opted-in node-boot qualification fixture in shipping builds of the game server.
pub use spell_character_facts::{CastFactsLoad, load_character_cast_facts};
#[cfg(test)]
pub use spell_presentation_publisher::{
    CandidatePresentationTurn, CandidateSessionPublisher, ObserverSource,
};
#[cfg(test)]
pub use spell_presentations::SpellPresentationOwner;

pub use crate::spell::spell_presentations;

#[cfg(any(test, feature = "test-support"))]
pub use connection::SERVER_SCHEMA_REVISION;
#[cfg(any(test, feature = "test-support"))]
pub use monster_ai_cycle::drive_owner_spawns;
pub use monster_plan::{MonsterPlanning, set_monster_planning};

#[cfg(test)]
#[test]
fn module_registration_block_is_sorted_and_complete() -> Result<(), &'static str> {
    let source = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/gameplay_transport/mod.rs"
    ));
    let (before, rest) = source
        .split_once("// Keep sorted by module name; insert in order, never append.\n")
        .ok_or("module registration block header")?;
    let (block, after) = rest
        .split_once("// End sorted module declarations.\n")
        .ok_or("module registration block footer")?;

    fn module_name(line: &str) -> Option<&str> {
        let line = line.trim();
        let declaration = if let Some(rest) = line.strip_prefix("pub(") {
            rest.split_once(')')?.1.trim_start()
        } else {
            line.strip_prefix("pub ").unwrap_or(line)
        };
        declaration.strip_prefix("mod ").map(|name| {
            assert!(name.ends_with(';'), "one module declaration per line");
            name.trim_end_matches(';')
        })
    }

    for line in before.lines().chain(after.lines()) {
        assert!(module_name(line).is_none(), "module outside block: {line}");
    }
    let names: Vec<_> = block.lines().filter_map(module_name).collect();
    assert!(!names.is_empty(), "module registration block is empty");
    for pair in names.windows(2) {
        assert!(pair[0] < pair[1], "modules out of order: {pair:?}");
    }
    Ok(())
}
