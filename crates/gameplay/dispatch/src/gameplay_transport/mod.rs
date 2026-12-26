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
#[cfg(test)]
use crate::foundation::CharacterWorldEligibilityClaimV1;
use crate::foundation::FoundationProtocolError;
#[cfg(test)]
use crate::foundation::admission_authority_publication::AdmissionAuthorityGuardStateV1;
use crate::foundation::admission_authority_publication::{
    AdmissionAuthorityGuardKeyV1, FreshAdmissionClaimTransitionV1,
};
#[cfg(test)]
use crate::foundation::fnd04_verifier::Fnd04ConsumerError;
use crate::foundation::fnd04_verifier::{
    FreshDurabilityCurrentAuthorityV1, FreshDurabilityTrustContext, check_fresh_grant_alone_v1,
    fresh_grant_signing_key_id, verify_fresh_grant_durability_v1,
};
use crate::foundation::fresh_admission_durability::{
    FreshAdmissionCommitAuthorizationV1, FreshAdmissionCommitRequestV1,
    FreshAdmissionDurabilityFlowV1, FreshAdmissionDurableOutcomeV1,
};
use crate::foundation::{
    AccountPresenceClaimV1, ControlLossAuthorizationV1, ControlLossCauseV1, ControlLossEpochRefV1,
    ControlLossFlowV1, ControlLossHistoryV1, ControlLossMark, ControlLossObservationV1,
    ControlLossOutcomeV1, RecoveryProtectionContinuityV1, RecoveryProtectionRearmV1,
    RecoveryProtectionUseV1,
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
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, Semaphore};
use tokio_rustls::rustls;
use world_spatial::{ActorPosition, StepDirection, StepDisposition, WorldSpatialObservation};
use {
    crate::foundation::{
        AuthenticatedTransportRefV1, ChannelId, ChannelRuntimeV1, ExactActorRef,
        FirstEntryPosition, GameSessionAuthoritySnapshot, GameSessionId, GameSessionState,
        PlayerActorReservation, RuntimeScopeRefV1, ScopeOwnershipGeneration, WorldId,
    },
    oteryn_gameplay_domain::domain::carrier_values::CarrierError,
};

pub use listener::serve_listener;
#[cfg(test)]
use listener::{LostControl, control_loss_lifecycle};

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

/// Check that the gameplay certificate chain and key form the served TLS 1.3
/// configuration, before anything is bound or published.
pub fn validate_gameplay_tls(
    certificates: &[rustls::pki_types::CertificateDer<'static>],
    private_key: &rustls::pki_types::PrivateKeyDer<'static>,
) -> Result<(), rustls::Error> {
    tcp_tls::tls_config(certificates.to_vec(), private_key.clone_key()).map(|_| ())
}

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

pub use quest_admission::QuestSession;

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

pub(super) use crate::durability::{CheckoutOutcome, CheckoutResult, HolderBusy};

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

use oteryn_gameplay_dispatch_core::gameplay_transport::{
    ACCEPT_ERROR_PAUSE, AdmissionRetryBudget, AuthorizedRespawn, COMMAND_HOLDER_WINDOW,
    ChannelOwnedLossSource, DeathCommit, EXPIRY_ATTEMPTS, EXPIRY_MAX_BACKOFF, EXPIRY_SLACK,
    FRESH_ADMISSION_ROUNDS, FenceHold, FenceStep, FirstEntryExpectation, HOLD_STEP,
    HOLDER_RETRY_FLOOR, LaneStepError, MAX_ENTRY_FRAME_WITHOUT_UNIT, PARK_COMMAND,
    PLAYER_LEVEL_UNTIL_PROGRESSION_OWNER, PositionWait, PreparedRequest, QUEST_OBLIGATION_RETRY,
    QUEST_RETRY_CADENCE, QUEST_UNREAD_RETRY, RECONCILE_ATTEMPTS, RECONCILE_BACKOFF,
    ReconciliationDisposition, ReleaseAttempt, SQL_RETRY_UNTIL, SessionDeath, SettledRespawn,
    TerminalRelease, TransitionFence, UnendedSettle, account_achievements_reply,
    achievement_notification, achievement_watermark, admitted_respawn_consumed, canonical_uuid,
    death_commit_refusal, death_flush_permits_settle, detect_parked_command,
    durability_error_token, earned_notice, ends_session, familiar_login_first_entry, first,
    first_entry_authority_is_current, flag_checkout_ref, flag_lane_checkout,
    format_connection_trace, fresh_grant_refusal, holder_attempt, holder_wait_guarded,
    item_command_retry_deadline, log_monster_target_protection_start, observe_parking,
    operation_deadline, operator_event, operator_event_with_trace, owns_fresh_session,
    park_command, park_step, pending_holder_busy, periodic_read_contention,
    place_authorized_respawn_at, player_death_request, post_entry_checkout_refusal,
    post_entry_progression_refusal, progression_pass_refused, record_callback_resume_refusal,
    record_entry_decision, record_entry_decision_with_holder, record_join_progress,
    record_join_progress_with_cause, refuse_arrival, report_checkout_failure,
    report_source_callback_retained, respawn_cell, respawn_cell_admissible, respawn_in_order,
    respawned_first_entry, retries_release, retries_training_after, session_progression_binding,
    settle_session_death, settled_respawn_disposition, source_callback_ended,
    source_commit_definitely_rejected, spell_item_durability_error, transient_preparation,
    unix_seconds, with_fresh_command_window, with_fresh_window, within_operation,
    without_command_parking, without_holder_wait, writes_after_progression,
};

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::{
    FIRST_ADMISSION_DEADLINE, HOLDER_TICKET_REGISTERED, OWNER_FENCE_REFUSALS,
    ROPE_HOLDER_REGISTRATIONS, RopeHolderRegistration, achievement_earned,
    achievement_notification_text, callback_resume_refusal, cell_bytes, fresh_admission_backoff,
};

pub use oteryn_gameplay_dispatch_core::gameplay_transport::{
    ConnectionObserver, FenceHolders, GameplayListenerConfig, GameplayServeError, ListenerLimits,
    MAX_CONNECTIONS, MAX_HANDSHAKE_UNITS, MAX_NODE_CONNECTIONS, ProgressionSessions,
    SAME_SESSION_GRACE_SECONDS, SecureIdentifiers, SessionProgressionBinding,
};

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::{
    checkout_outcome, command_refused, flag_busy, flag_checkout, item_fence_of,
    repeatable_read_refusal,
};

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
