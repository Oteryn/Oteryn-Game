//! Spell cast wire composition (`OTERYN_PLAYER_SPELL_CAST_WIRE_AND_VITALS_CONTRACT_CANDIDATE_V1`
//! §9 step 2). The typed payload codecs live in `oteryn-protocol-oteryn::actor_spell` (#1254) and
//! are re-exported here, as `world_spatial` does; this module adds the Channel owner's per-actor
//! vitals and cooldowns and the owner work item of one cast.

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Realm {
    #[serde(rename = "greed")]
    _greed: serde::de::IgnoredAny,
    malice: String,
    #[serde(rename = "cruelty")]
    _cruelty: serde::de::IgnoredAny,
    #[serde(rename = "megalomania_purple")]
    _megalomania_purple: serde::de::IgnoredAny,
    #[serde(rename = "megalomania_green")]
    _megalomania_green: serde::de::IgnoredAny,
    megalomania_blue: String,
    #[serde(rename = "hatred")]
    _hatred: serde::de::IgnoredAny,
    #[serde(rename = "burning")]
    _burning: serde::de::IgnoredAny,
    #[serde(rename = "brachiodemon")]
    _brachiodemon: serde::de::IgnoredAny,
    #[serde(rename = "manyfaces")]
    _manyfaces: serde::de::IgnoredAny,
    #[serde(rename = "bonyseadevil")]
    _bonyseadevil: serde::de::IgnoredAny,
    cloakofterror: String,
    #[serde(rename = "branchycrawler")]
    _branchycrawler: serde::de::IgnoredAny,
    #[serde(rename = "dreadfulharvester")]
    _dreadfulharvester: serde::de::IgnoredAny,
    #[serde(rename = "home")]
    _home: serde::de::IgnoredAny,
    #[serde(rename = "lesser")]
    _lesser: serde::de::IgnoredAny,
    #[serde(rename = "growth_us")]
    _growth_us: serde::de::IgnoredAny,
    #[serde(rename = "soul_sphere_maximum_health")]
    _soul_sphere_maximum_health: serde::de::IgnoredAny,
    #[serde(rename = "sphere")]
    _sphere: serde::de::IgnoredAny,
    #[serde(rename = "raw_health")]
    _raw_health: serde::de::IgnoredAny,
    #[serde(rename = "soul_war_final_retry_seconds")]
    _soul_war_final_retry_seconds: serde::de::IgnoredAny,
    #[serde(rename = "minimum_players")]
    _minimum_players: serde::de::IgnoredAny,
    #[serde(rename = "minimum_level")]
    _minimum_level: serde::de::IgnoredAny,
    #[serde(rename = "time_limit_seconds")]
    _time_limit_seconds: serde::de::IgnoredAny,
    #[serde(rename = "after_kill_seconds")]
    _after_kill_seconds: serde::de::IgnoredAny,
    #[serde(rename = "slots")]
    _slots: serde::de::IgnoredAny,
    #[serde(rename = "fourth_taint")]
    _fourth_taint: serde::de::IgnoredAny,
    #[serde(rename = "mirror")]
    _mirror: serde::de::IgnoredAny,
    cage: String,
    #[serde(rename = "cage_reflection")]
    _cage_reflection: serde::de::IgnoredAny,
    #[serde(rename = "malice_reflection")]
    _malice_reflection: serde::de::IgnoredAny,
    #[serde(rename = "malice_elements")]
    _malice_elements: serde::de::IgnoredAny,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
static REALM: std::sync::LazyLock<Realm> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/encounters/soul-war-realm.json"
    ))
    .expect("invalid embedded encounters/soul-war-realm.json")
});

#[cfg(test)]
#[test]
fn loads_realm() {
    assert!(!REALM.malice.is_empty() && !REALM.cage.is_empty());
}
pub(super) fn cloak_of_terror() -> &'static [u8] {
    REALM.cloakofterror.as_bytes()
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct DirectHealth {
    phosphorus_rift_percent: u8,
    soulsnatcher: String,
    white_tile: u32,
    fishing_outfit: String,
    fishing_look: u32,
    fishing_ms: u32,
    fishing_damage: u32,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
static DIRECT_HEALTH: std::sync::LazyLock<DirectHealth> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/combat/direct-health.json"
    ))
    .expect("invalid embedded combat/direct-health.json")
});

#[cfg(test)]
#[test]
fn loads_direct_health() {
    assert!(
        (1..100).contains(&DIRECT_HEALTH.phosphorus_rift_percent)
            && DIRECT_HEALTH.fishing_ms > 0
            && DIRECT_HEALTH.fishing_damage > 0
    );
}

mod activity_transfer;
#[path = "novelty_item_owner.rs"]
mod novelty_item_owner;
#[path = "actor_spell/rotten_blood.rs"]
mod rotten_blood;
#[path = "actor_spell/shield_slam.rs"]
mod shield_slam;
#[path = "actor_spell/soul_war_attacks.rs"]
mod soul_war_attacks;
#[path = "actor_spell/soul_war_torment.rs"]
mod soul_war_torment;
pub(in crate::gameplay_transport) use activity_transfer::PreparedActivitySpellStates;
pub(in crate::gameplay_transport) use novelty_item_owner::NoveltyEffectRequest;
pub use oteryn_protocol_oteryn::actor_spell::*;
use shield_slam::ShieldSlamDebuff;
#[path = "actor_conditions.rs"]
#[allow(
    dead_code,
    reason = "Private source-qualified monster owner ABI is native-tested; shipping gameplay loop activation remains a separate integration gate"
)]
mod actor_conditions;
#[path = "actor_invisibility.rs"]
#[allow(
    dead_code,
    reason = "Private source-qualified monster owner ABI is native-tested; shipping gameplay loop activation remains a separate integration gate"
)]
mod actor_invisibility;
use crate::durability::character_last_position::LastVitals;
#[cfg(test)]
use crate::foundation::MovementLocalPosition;
pub use crate::monster_combat_lane::native_conditions::{
    NativeConditionAdmission, NativeConditionApplication, NativeConditionError,
};
#[cfg(test)]
pub use crate::monster_combat_lane::native_invisibility::{
    CreatureVision, InvisibleTileCombatPolicy,
};
pub use crate::monster_combat_lane::native_invisibility::{SelfInvisibleSource, SelfSpeedSource};
use oteryn_gameplay_combat_rules::elite_bounty;

/// The pending commit that only the training checkpoint's background owner settles.
pub(super) const PENDING_TRAINING: &str = "training";

#[path = "actor_movement.rs"]
pub(super) mod actor_movement;
#[path = "familiar_cast.rs"]
mod familiar_cast;
#[path = "actor_spell/house_admission.rs"]
mod house_admission;
#[path = "actor_spell/house_transfer.rs"]
mod house_transfer;
#[path = "movement_equipment.rs"]
mod movement_equipment;
pub(in crate::gameplay_transport) use familiar_cast::{FamiliarActorEnd, FamiliarLogoutSave};
#[cfg(test)]
pub(in crate::gameplay_transport) use familiar_cast::{
    FamiliarFenceRead, PreparedFamiliarLogout, familiar_end_proven, familiar_end_read,
};
#[path = "familiar_defense.rs"]
mod familiar_defense;
#[path = "field_step_ingress.rs"]
pub(in crate::gameplay_transport) mod field_step_ingress;
#[path = "native_combat_cast.rs"]
pub(in crate::gameplay_transport) mod native_combat_cast;
#[path = "actor_spell_non_player_field_contact.rs"]
mod non_player_field_contact;
#[path = "parameter_cast.rs"]
mod parameter_cast;
#[cfg(test)]
pub(super) use parameter_cast::FIND_FIEND_RETRY_BARRIER;
pub(super) use parameter_cast::is_find_fiend;
#[path = "player_field.rs"]
pub(in crate::gameplay_transport) mod player_field;
#[path = "spell_timer_callbacks.rs"]
mod spell_timer_callbacks;
#[path = "world_item_cast.rs"]
mod world_item_cast;
pub(in crate::gameplay_transport) use native_combat_cast::ordinary_combat::due_chain_presentations as prepare_ordinary_due_presentations;
pub(in crate::gameplay_transport) use native_combat_cast::ordinary_combat::prepare_due as prepare_ordinary_due_from_owners;
pub(in crate::gameplay_transport) use native_combat_cast::{
    NativeCastDispatch, replay_with_rune,
    rune_item_cast::{
        current_revision as current_rune_revision, source_context as rune_source_context,
    },
};
pub(in crate::gameplay_transport) use world_item_cast::grants_items;
#[path = "spell_periodic.rs"]
mod spell_periodic;
#[path = "training_save.rs"]
mod training_save;
#[cfg(test)]
pub(in crate::gameplay_transport) use training_save::TRAINING_READBACK_BARRIER;
pub(in crate::gameplay_transport) use training_save::TrainingSave;
#[path = "actor_spell_commit.rs"]
mod owner_commit;
#[path = "stance_cast.rs"]
mod stance_cast;
pub(in crate::gameplay_transport) use owner_commit::DamageSplit;
pub use owner_commit::{
    CheckedOwnerBatch, PlayerBatchPreflight, check_committed_owner_batch, check_owner_batch,
    commit_owner_batch, install_owner_batch, stage_player_batch, stage_player_batch_with_attack,
    stage_player_batch_with_magnitude,
};

use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, SemanticTimeMicros, deterministic_decision_u64,
};
use sha2::{Digest, Sha256};

use super::spell_cooldowns::CooldownCommit;
use crate::ability::creature_bite::{CreatureBiteVitals, CreatureHit};
use crate::ability::{AbilityOccurrence, RevisionSet};
use crate::durability::character_death::PlayerDeathOccurrence;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use crate::spell::SpellBook;
use crate::spell::cast::{CastContext, CharacterCastFacts, PlayerSpellState, cast};

/// Spell cast §4 (SPELL-D2): the Channel owner's vitals and cooldowns of its present player
/// actors, runtime-actor-local and never durable. Like the door runtime it sits beside the
/// `ChannelRuntimeV1` and is only used while that runtime is locked (runtime first), within the
/// same owner work item. An entry is keyed by the exact actor (World, Channel, scope generation,
/// slot and slot generation), so it lives exactly as long as that actor stays present: every read
/// and write first proves the actor is still the committed player of the GameSession, and an
/// entry whose actor is gone is unreachable and dropped at the next initialization.
///
/// DEATH-2 (Reference first player death decision §4.2, §4.5): the vitals owner also keeps each
/// present player's death, from the lethal write until its respawn. A dead player takes no
/// command, no damage and no credit, and its death record goes with its entry.
#[derive(Debug)]
pub struct ChannelSpellStates {
    pub(super) pale_count_access: Option<super::raid_live_world::PaleCountAccess>,
    /// A player keeps at most one cast of each kind with an unknown durable outcome.
    pub(super) player_limit: super::ChannelPlayerLimit,
    #[cfg(test)]
    pub(super) drunk_seed_fixture: Option<[u8; 32]>,
    pub(super) encounter_phases: super::encounter_phases::Registry,
    pub(super) herald_field_schedule: super::herald_fire_fields::HeraldFieldSchedule,
    pub(super) welter_brood: super::monster_ai_cycle::companion::welter::WelterBrood,
    pub(super) maior_attempt: std::sync::Mutex<Option<super::quest_callbacks::maior::Attempt>>,
    pub(super) script_triggers:
        std::sync::Mutex<Vec<super::quest_callbacks::script_actors::Trigger>>,
    pub(super) worn_copies: super::quest_callbacks::script_actors::WornCopies,
    pub(super) timira_ending: std::sync::Mutex<Option<super::quest_callbacks::timira::Ending>>,
    pub(super) phosphorus_trial: std::sync::Mutex<Option<super::quest_callbacks::phosphorus::Trial>>,
    pub(super) native_self_heals: crate::foundation::CreatureSelfHealLedger,
    pub(super) native_self_heal_content: Option<[u8; 32]>,
    pub(super) analyser: std::sync::Arc<super::analyser::AnalyserStreams>,
    pub(in crate::gameplay_transport) enchanting_pending: Vec<(ExactActorRef, GameSessionId)>,
    /// Last persisted native gourmet conditions; a write-suppression projection only.
    pub(in crate::gameplay_transport) gourmet_checkpoints: Vec<(
        ExactActorRef,
        GameSessionId,
        oteryn_gameplay_domain::domain::hireling::food::GourmetConditions,
        u64,
    )>,
    pub(super) pending_house_clues: Vec<super::house_item_use::PendingHouseClue>,
    pub(in crate::gameplay_transport) pending_item_effects:
        Vec<super::novelty_item_use::PendingItemEffect>,
    pub(in crate::gameplay_transport) pending_gourmet: Vec<super::item_use::gourmet::PendingUse>,
    pub(in crate::gameplay_transport) pending_hireling_lamps: Vec<super::hireling::PendingLampUse>,
    pub(super) prey: Vec<super::prey::LivePrey>,
    /// Admitted sessions whose Prey a busy database could not load yet.
    pub(super) prey_deferred: Vec<super::connection::AdmittedSession>,
    pub(in crate::gameplay_transport) elite_bounties:
        std::collections::BTreeMap<GameSessionId, (ExactActorRef, String)>,
    pub(super) hunting_stamina: Vec<super::hunting_stamina::LiveStamina>,
    pub(in crate::gameplay_transport) owner_wake: std::sync::Arc<tokio::sync::Notify>,
    pub(super) cooldown_generations: std::collections::BTreeMap<
        [u8; 16], (ExactActorRef, GameSessionId, u64),
    >,
    pub(super) recovering_transports: std::collections::BTreeMap<
        GameSessionId,
        (ExactActorRef, std::sync::Arc<super::spell_cooldowns::RecoveringTransportViews>),
    >,
    pub(super) cooldown_subscribers: std::collections::BTreeMap<[u8; 16], super::spell_cooldowns::Subscriber>,
    pub(in crate::gameplay_transport) actors: Vec<(ExactActorRef, GameSessionId, PlayerSpellState)>,
    /// Where the last lookup found an actor in `actors`.
    actor_places: ActorPlaces,
    pub(in crate::gameplay_transport) charm_states: Vec<(
        ExactActorRef,
        GameSessionId,
        crate::durability::charm_state::CombatCharmState,
    )>,
    /// One real Channel-owner lane; no timer is restored from client intent.
    pub spell_timers: Option<crate::spell::delayed_execution::SpellTimerOwner>,
    pub pending_familiars: Vec<
        PendingSpellMarker<
            oteryn_protocol_oteryn::actor_spell::SpellCastIntent,
            familiar_cast::PreparedFamiliarCast,
        >,
    >,
    pub pending_familiar_lifecycle: Vec<familiar_cast::PreparedFamiliarLifecycle>,
    pub pending_familiar_logouts: Vec<familiar_cast::PreparedFamiliarLogout>,
    /// ITEM-USE-1c: the item-use gate of each present actor (cooldowns, the one use in flight).
    pub(in crate::gameplay_transport) item_uses: super::item_use::ItemUseGates,
    pub pending_native: Vec<
        PendingSpellMarker<
            native_combat_cast::NativeMarkerIntent,
            native_combat_cast::PendingNativeCast,
        >,
    >,
    pub pending_world_items: Vec<
        PendingSpellMarker<
            oteryn_protocol_oteryn::actor_spell::SpellCastIntent,
            world_item_cast::PreparedWorldItemCast,
        >,
    >,
    pub pending_parameters: Vec<
        PendingSpellMarker<
            oteryn_protocol_oteryn::actor_spell_v2::ParameterSpellCastIntent,
            parameter_cast::PreparedParameterCast,
        >,
    >,
    pub presentations: Option<super::spell_presentations::SpellPresentationOwner>,
    pub(super) sounds: super::spell_presentation_publisher::SoundPublisher,
    /// One bounded Channel pass per second, shared by all present actors.
    pub(in crate::gameplay_transport) next_item_deadline_pass_us: u64,
    pub(in crate::gameplay_transport) source_map_initialized:
        Option<crate::durability::native_map_items_abi::NativeMapOwnerBinding>,
    pub(in crate::gameplay_transport) next_map_initialization_pass_us: u64,
    pub(in crate::gameplay_transport) next_party_deadline_pass_us: u64,
    pub(in crate::gameplay_transport) next_splash_expiry_pass_us: u64,
    pub(in crate::gameplay_transport) monster_summons: crate::monster_summon::NativeSummonOwner,
    pub(super) quest_combat_gates: super::quest_callbacks::personal_encounter::CombatGates,
    pub(super) soul_war_callbacks: super::soul_war_callbacks::SoulWarCallbacks,
    pub(super) cloak_blood_steps: Vec<std::sync::Arc<super::soul_war_cloak_blood::step::PendingBloodStep>>,
    /// Routing hint only; SQL re-proves the actual pool and its source at entry.
    pub(super) cloak_blood_cells: std::collections::BTreeSet<(i32,i32,i16)>,
    pub(super) spite_global: super::spite_global::SpiteGlobalState,
    pub(super) spite_steps: super::spite_step::SpiteStepState,
    pub(super) primal_callbacks: super::primal_callbacks::PrimalCallbacks,
    pub(super) rotten_blood_callbacks: super::rotten_blood_callbacks::RottenBloodCallbacks,
    pub(super) rotten_area: super::monster_profile_cycle::rotten_area::AreaState,
    pub(super) native_callbacks: super::monster_profile_cycle::native_callbacks::NativeCallbacks,
    pub(super) native_profile_pass: super::monster_profile_cycle::retained::ProfilePassOwner,
    pub(super) source_death_action: Option<super::source_death::PreparedSourceDeathAction>,
    pub(super) source_death_action_ready: bool,
    pub(super) source_death_corpse: Option<std::sync::Arc<tokio::sync::Mutex<super::source_death::PendingSourceCorpse>>>,
    /// The held death whose hold is already reported; only the FIFO head is ever held.
    pub(super) source_death_held: Option<crate::foundation::CreatureDeathOccurrenceKey>,
    pub(super) source_death_action_reservation: Option<oteryn_gameplay_entities::carrier::runtime_actor_source_reservation::SourceDeathActionReservation>,
    pub(in crate::gameplay_transport) rotten_waves:
        super::monster_profile_cycle::rotten_waves::RoomWaveStates,
    pub(in crate::gameplay_transport) monster_melee: crate::ai_monster_melee::MonsterMeleeOwner,
    pub(in crate::gameplay_transport) monster_spells:
        crate::creature_damage_spell::DamageSpellOwner,
    pub(in crate::gameplay_transport) monster_chains:
        Option<crate::creature_chain_attack::ChainOwner<crate::creature_damage_spell::SpellSource>>,
    pub(in crate::gameplay_transport) monster_composed:
        crate::creature_damage_spell::composed::ComposedOwner,
    pub(in crate::gameplay_transport) next_monster_ai_pass_us: u64,
    pub(in crate::gameplay_transport) monster_ai_sequence: u64,
    pub(in crate::gameplay_transport) monster_ai_cursor: usize,
    pub(in crate::gameplay_transport) pvp_locks: Vec<(
        ExactActorRef,
        GameSessionId,
        oteryn_gameplay_combat_rules::pvp::CombatLock,
    )>,
    pub(in crate::gameplay_transport) deaths: Vec<(ExactActorRef, GameSessionId, PlayerDeath)>,
    pub(super) equipment_reflection_kills:
        Vec<(ExactActorRef, crate::combat::CapturedRewardPrincipal, u64)>,
    mint_death: fn() -> Option<PlayerDeathOccurrence>,
    source_secondary_memos: Vec<actor_conditions::NativeSecondaryMemo>,
    shield_slam: Vec<(ExactActorRef, ShieldSlamDebuff)>,
    source_damage: Vec<NativeSourceMemo<crate::player_lethal::PlayerDamageReceipt>>,
    source_mana: Vec<NativeSourceMemo<crate::player_lethal::PlayerManaDrainReceipt>>,
    source_heal: Vec<NativeSourceMemo<crate::player_lethal::PlayerHealReceipt>>,
}

/// The pending marker of one committing writer's attempt (ARCH-SPELL-LOCK-2 §1.4). It holds the
/// attempt's identity only, so `has_pending_spell_commit` reads true for the caster from the start
/// of its pass to the end that installs or releases the batch. `attempt` is `None` while the pass
/// holds the attempt, or while the lane holds it in `unresolved`; the marker stays in both cases.
#[derive(Debug)]
pub struct PendingSpellMarker<I, T> {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub command: crate::foundation::CommandRef,
    pub intent: I,
    pub attempt: Option<T>,
}

impl<I, T> PendingSpellMarker<I, T> {
    pub fn is_for(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        self.actor == actor && self.session == session
    }

    /// Puts an attempt back into the caster's marker, creating the marker if none exists.
    pub fn restore(
        markers: &mut Vec<Self>,
        actor: ExactActorRef,
        session: GameSessionId,
        command: crate::foundation::CommandRef,
        intent: I,
        attempt: T,
    ) {
        match markers.iter_mut().find(|m| m.is_for(actor, session)) {
            Some(marker) => marker.attempt = Some(attempt),
            None => markers.push(Self {
                actor,
                session,
                command,
                intent,
                attempt: Some(attempt),
            }),
        }
    }

    /// The end of a writer's pass: an attempt the pass still holds goes back into the marker.
    /// Without one, the marker stays only while the lane holds the attempt in `unresolved`; an
    /// installed, released or never prepared attempt removes it.
    pub fn settle(
        markers: &mut Vec<Self>,
        actor: ExactActorRef,
        session: GameSessionId,
        command: crate::foundation::CommandRef,
        intent: I,
        leftover: Option<T>,
        parked: bool,
    ) {
        match leftover {
            Some(attempt) => Self::restore(markers, actor, session, command, intent, attempt),
            None if !parked => markers.retain(|m| !m.is_for(actor, session)),
            None => {
                if !markers.iter().any(|m| m.is_for(actor, session)) {
                    markers.push(Self {
                        actor,
                        session,
                        command,
                        intent,
                        attempt: None,
                    });
                }
            }
        }
    }

    /// The original of a resolving attempt from its caster's marker (§1.6): the command id and
    /// the intent, only while the marker holds the attempt. A marker without one is vacant (its
    /// writer pass was cancelled after it installed, released or never prepared the attempt) and
    /// is removed, since the resolution holds the lane and no pass or parked record owns it.
    pub fn take_original(
        markers: &mut Vec<Self>,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<(u64, I)>
    where
        I: Clone,
    {
        let original = markers
            .iter()
            .find(|m| m.is_for(actor, session) && m.attempt.is_some())
            .map(|m| (m.command.command_id().get(), m.intent.clone()));
        if original.is_none() {
            markers.retain(|m| !m.is_for(actor, session));
        }
        original
    }

    /// Takes the attempt out of the caster's marker, leaving the marker in place.
    pub fn take_attempt(
        markers: &mut [Self],
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<T> {
        markers
            .iter_mut()
            .find(|m| m.is_for(actor, session))
            .and_then(|m| m.attempt.take())
    }
}

impl ChannelSpellStates {
    pub(super) fn for_players(player_limit: super::ChannelPlayerLimit) -> Self {
        Self {
            player_limit,
            ..Self::default()
        }
    }

    /// Whether `retained` casts of one kind with an unknown durable outcome leave no place for
    /// a new one. They remain obligations, so a full list refuses the new cast.
    pub(super) fn retained_casts_full(&self, retained: usize) -> bool {
        retained >= self.player_limit.get()
    }
}

impl Default for ChannelSpellStates {
    fn default() -> Self {
        Self {
            pale_count_access: None,
            player_limit: Default::default(),
            #[cfg(test)]
            drunk_seed_fixture: None,
            encounter_phases: Default::default(),
            herald_field_schedule: Default::default(),
            welter_brood: Default::default(),
            maior_attempt: Default::default(),
            script_triggers: Default::default(),
            worn_copies: Default::default(),
            timira_ending: Default::default(),
            phosphorus_trial: Default::default(),
            native_self_heals: Default::default(),
            native_self_heal_content: None,
            enchanting_pending: Vec::new(),
            gourmet_checkpoints: Vec::new(),
            pending_house_clues: Vec::new(),
            pending_item_effects: Vec::new(),
            pending_gourmet: Vec::new(),
            pending_hireling_lamps: Vec::new(),
            prey: Vec::new(),
            prey_deferred: Vec::new(),
            elite_bounties: std::collections::BTreeMap::new(),
            hunting_stamina: Vec::new(),
            analyser: Default::default(),
            owner_wake: Default::default(),
            actors: Vec::new(),
            actor_places: ActorPlaces::default(),
            cooldown_generations: Default::default(),
            recovering_transports: Default::default(),
            cooldown_subscribers: Default::default(),
            charm_states: Vec::new(),
            spell_timers: Default::default(),
            pending_familiars: Default::default(),
            pending_familiar_lifecycle: Default::default(),
            pending_familiar_logouts: Default::default(),
            item_uses: Default::default(),
            pending_native: Default::default(),
            pending_world_items: Default::default(),
            pending_parameters: Default::default(),
            presentations: Default::default(),
            sounds: Default::default(),
            next_item_deadline_pass_us: Default::default(),
            source_map_initialized: Default::default(),
            next_map_initialization_pass_us: Default::default(),
            next_party_deadline_pass_us: Default::default(),
            next_splash_expiry_pass_us: Default::default(),
            monster_melee: Default::default(),
            monster_spells: Default::default(),
            monster_chains: None,
            monster_composed: Default::default(),
            monster_summons: Default::default(),
            quest_combat_gates: Default::default(),
            soul_war_callbacks: Default::default(),
            cloak_blood_steps: Vec::new(),
            cloak_blood_cells: Default::default(),
            spite_global: Default::default(),
            spite_steps: Default::default(),
            primal_callbacks: Default::default(),
            rotten_blood_callbacks: Default::default(),
            rotten_area: Default::default(),
            native_callbacks: Default::default(),
            native_profile_pass: Default::default(),
            source_death_action: None,
            source_death_action_ready: false,
            source_death_corpse: None,
            source_death_held: None,
            source_death_action_reservation: None,
            rotten_waves: Default::default(),
            next_monster_ai_pass_us: Default::default(),
            monster_ai_sequence: Default::default(),
            monster_ai_cursor: Default::default(),
            pvp_locks: Vec::new(),
            deaths: Vec::new(),
            equipment_reflection_kills: Vec::new(),
            mint_death: mint_player_death_occurrence,
            source_secondary_memos: Vec::new(),
            shield_slam: Vec::new(),
            source_damage: Vec::new(),
            source_mana: Vec::new(),
            source_heal: Vec::new(),
        }
    }
}

/// A fresh UUIDv7 `PlayerDeathOccurrence`: wall-clock milliseconds and the TLS provider's secure
/// random source, like a GameSession id.
fn mint_player_death_occurrence() -> Option<PlayerDeathOccurrence> {
    let mut bytes = [0_u8; 16];
    rustls::crypto::aws_lc_rs::default_provider()
        .secure_random
        .fill(&mut bytes)
        .ok()?;
    let millis = u64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_millis(),
    )
    .ok()?;
    bytes[..6].copy_from_slice(&millis.to_be_bytes()[2..]);
    bytes[6] = 0x70 | (bytes[6] & 0x0f);
    bytes[8] = 0x80 | (bytes[8] & 0x3f);
    PlayerDeathOccurrence::from_bytes(bytes).ok()
}

impl crate::spell::delayed_execution::due_commit_seal::Sealed for ChannelSpellStates {}

impl crate::spell::delayed_execution::DueCombatCommit for ChannelSpellStates {
    fn commit_due_combat(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        payload: &crate::spell::delayed_execution::TimerPayload,
        batch: &crate::spell::combat_batch::OwnerCombatBatch,
    ) -> Result<
        crate::spell::combat_batch::CombatBatchReceipt,
        crate::spell::delayed_execution::Error,
    > {
        owner_commit::commit_due_batch(runtime, self, payload, batch, None)
    }
}

impl ChannelSpellStates {
    pub(in crate::gameplay_transport) fn install_charm_state(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        state: crate::durability::charm_state::CombatCharmState,
    ) -> bool {
        if runtime.player_control_facts(actor, session).is_err() {
            return false;
        }
        self.charm_states.retain(|(present, held, _)| {
            (runtime.player_control_facts(*present, *held).is_ok()
                || runtime.house_player_control_facts(*present, *held).is_ok())
                && !(*present == actor && *held == session)
        });
        self.charm_states.push((actor, session, state));
        true
    }

    /// One splash expiry pass per second for the whole Channel: the caller that gets `true`
    /// makes it.
    pub(in crate::gameplay_transport) fn claim_splash_expiry_pass(&mut self, now_us: u64) -> bool {
        let due = now_us >= self.next_splash_expiry_pass_us;
        if due {
            self.next_splash_expiry_pass_us = now_us.saturating_add(1_000_000);
        }
        due
    }

    pub(in crate::gameplay_transport) fn charm_state(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<&crate::durability::charm_state::CombatCharmState> {
        runtime.player_control_facts(actor, session).ok()?;
        self.charm_states
            .iter()
            .find(|(present, held, _)| *present == actor && *held == session)
            .map(|(_, _, state)| state)
    }

    /// Unknown durable outcomes retain their original prepared owner state.
    pub fn has_pending_spell_commit(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        self.has_pending_spell_commit_before_actor_end(actor, session)
            || self.has_retained_familiar_logout(actor, session)
    }

    /// The pending commits an actor end must settle first. A retained familiar actor-end save
    /// is not one: only that next actor end supersedes it, so waiting for it beforehand blocks
    /// every later logout and the loss of a closed connection for good.
    pub(in crate::gameplay_transport) fn has_pending_spell_commit_before_actor_end(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        self.pending_spell_commit_kind(actor, session).is_some()
    }

    /// Names one pending commit; [`PENDING_TRAINING`] only when no other one is left.
    pub(in crate::gameplay_transport) fn pending_spell_commit_kind(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<&'static str> {
        let state = |pending: fn(&PlayerSpellState) -> bool| {
            self.actors
                .iter()
                .any(|(a, s, state)| *a == actor && *s == session && pending(state))
        };
        if self.rotten_area.pending_for(actor, session) {
            Some("rotten_area")
        } else if self.primal_callbacks.has_pending_step(actor, session) {
            Some("primal_step")
        } else if self
            .rotten_blood_callbacks
            .pending_for_player(actor, session)
        {
            Some("rotten_blood")
        } else if self
            .pending_item_effects
            .iter()
            .any(|memo| memo.actor == actor && memo.request.command.game_session_id() == session)
        {
            Some("item_effect")
        } else if self
            .pending_gourmet
            .iter()
            .any(|pending| pending.actor == actor && pending.session == session)
        {
            Some("gourmet")
        } else if self
            .pending_hireling_lamps
            .iter()
            .any(|pending| pending.actor == actor && pending.session == session)
        {
            Some("hireling_lamp")
        } else if self.enchanting_pending.contains(&(actor, session)) {
            Some("enchanting")
        } else if self.has_pending_native(actor, session) {
            Some("native")
        } else if self.has_pending_world_items(actor, session) {
            Some("world_items")
        } else if self.has_pending_parameters(actor, session) {
            Some("parameters")
        } else if self.has_pending_familiar_cast(actor, session) {
            Some("familiar")
        } else if state(|state| state.pending_stance().is_some()) {
            Some("stance")
        } else if state(|state| state.pending_training_checkpoint().is_some()) {
            Some(PENDING_TRAINING)
        } else {
            None
        }
    }
    /// Account evidence is only data. Resolve the actual present controlled actor
    /// and exact current player revision independently before applying its transition.
    pub fn apply_current_premium(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        facts: &crate::spell::owned_cast_facts::OwnedCastFacts,
        now_micros: u64,
        promoted: bool,
    ) -> Result<bool, SpellCastDisposition> {
        if runtime.owner_fence().is_err()
            || facts.binding().actor != actor
            || facts.binding().session != session
            || runtime.player_control_facts(actor, session).is_err()
        {
            return Err(SpellCastDisposition::Rejected);
        }
        let state = self
            .get_mut(runtime, actor, session)
            .ok_or(SpellCastDisposition::Rejected)?;
        if state.revision() != facts.binding().player_revision {
            return Err(SpellCastDisposition::Rejected);
        }
        let projection = facts.current_premium(now_micros);
        // Observe expiry before installing a fresh grant, even if no periodic cycle ran
        // in between. Stage both transitions on a clone so failure publishes neither.
        let mut next = state.clone();
        let expired = next.expire_owner_premium(now_micros)?;
        let changed = next.apply_owner_promotion_transition_at(
            promoted,
            projection.is_some_and(|value| value.value),
            projection
                .filter(|value| value.value)
                .map(|value| value.valid_until_micros),
            now_micros,
        )?;
        *state = next;
        Ok(expired || changed)
    }

    /// Drains the one actor-owned lane from an actual current owner cycle.
    /// Callback receives the real current player states read-only; no awaited
    /// service or detached fence may cross this uninterrupted owner turn.
    pub fn drain_spell_timers(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        now: SemanticTimeMicros,
        mut build: impl FnMut(
            &ChannelRuntimeV1,
            &ChannelSpellStates,
            &crate::spell::delayed_execution::TimerPayload,
            crate::spell::delayed_execution::SpellTimerOccurrence,
            crate::foundation::owner_timer::SemanticTimeMicros,
            crate::foundation::RuntimeWorkStamp,
        ) -> Result<
            crate::spell::combat_batch::OwnerCombatBatch,
            crate::spell::delayed_execution::Error,
        >,
    ) -> Result<crate::spell::delayed_execution::FireReport, crate::spell::delayed_execution::Error>
    {
        use crate::spell::delayed_execution::Error;
        let Some(timer) = self.spell_timers.as_ref() else {
            return Ok(Default::default());
        };
        let binding = runtime.binding();
        if timer.scope() != binding.runtime_scope()
            || timer.generation() != binding.scope_generation()
        {
            return Err(Error::StaleOwner);
        }
        let stamp = runtime.issue_owner_work().map_err(|_| Error::StaleOwner)?;
        let Some(mut timer) = self.spell_timers.take() else {
            return Err(Error::StaleOwner);
        };
        struct Clock(crate::foundation::owner_timer::SemanticTimeMicros);
        impl crate::foundation::owner_timer::OwnerClock for Clock {
            fn now(&self) -> crate::foundation::owner_timer::SemanticTimeMicros {
                self.0
            }
        }
        let result = timer.fire_one_due_current_with_context(
            runtime,
            &Clock(crate::foundation::owner_timer::SemanticTimeMicros::from_micros(now.get())),
            stamp,
            self,
            |runtime, states, payload, occurrence, due, stamp| {
                build(runtime, states, payload, occurrence, due, stamp)
            },
        );
        self.spell_timers = Some(timer);
        result
    }
    pub fn load_owned_build(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        build: &crate::durability::character_build::DurableBuildState,
    ) -> bool {
        self.get_mut(runtime, actor, session)
            .is_some_and(|state| state.load_owned_build(build).is_ok())
    }
    pub fn load_owned_stance(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        stance: &crate::durability::character_stance::DurableCharacterStance,
        book: &SpellBook,
    ) -> bool {
        self.get_mut(runtime, actor, session)
            .is_some_and(|state| state.load_owned_stance(stance, book).is_ok())
    }
    /// Create the actor's vitals at its maxima and empty cooldowns in the owner step that makes
    /// it playable, with the durable monk values `(harmony, serene_forced_micros)` the Character
    /// owner loaded (SPELL-D8 §8.2), and run the Serene initialization evaluation at `now` before
    /// any command. A present actor that already has them (a retry, a same-GameSession
    /// reconnect) keeps them exactly: nothing is refilled or reset, and only Serene is evaluated
    /// again. `None` when the actor is not the committed player of `game_session_id`, the facts
    /// exceed the SPELL-D8 bounds, or the monk values are corrupt.
    pub fn initialize(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        facts: CharacterCastFacts,
        (harmony, serene_forced_micros): (u8, u64),
        now: SemanticTimeMicros,
    ) -> Option<&PlayerSpellState> {
        runtime.player_control_facts(actor, game_session_id).ok()?;
        self.initialize_owner_bookkeeping(runtime)?;
        let index = match self.index(actor, game_session_id) {
            Some(index) => index,
            None => {
                let mut state = PlayerSpellState::new(facts, harmony, serene_forced_micros)?;
                state.set_seasonal_regeneration_multiplier(
                    runtime.seasonal_regeneration_multiplier(),
                );
                state.make_playable(now).ok()?;
                self.actors.try_reserve(1).ok()?;
                self.actors.push((actor, game_session_id, state));
                return self.actors.last().map(|(_, _, state)| state);
            }
        };
        let state = &mut self.actors.get_mut(index)?.2;
        state.make_playable(now).ok()?;
        Some(state)
    }

    /// Shared carrier-owner bookkeeping. This uses the carrier's actual Channel
    /// binding to maintain its existing timer owner; it grants no actor authority.
    /// Each caller first proves ordinary Channel, named House, or activity custody.
    pub(in crate::gameplay_transport) fn initialize_owner_bookkeeping(
        &mut self,
        runtime: &ChannelRuntimeV1,
    ) -> Option<()> {
        let binding = runtime.binding();
        if self.spell_timers.as_ref().is_some_and(|timers| {
            timers.scope() != binding.runtime_scope()
                || timers.generation() != binding.scope_generation()
        }) {
            return None;
        }
        if self.spell_timers.is_none() {
            self.spell_timers = Some(
                crate::spell::delayed_execution::SpellTimerOwner::new(
                    binding.runtime_scope(),
                    binding.scope_generation(),
                )
                .ok()?,
            );
        }
        if self.presentations.is_none() {
            self.presentations = Some(super::spell_presentations::SpellPresentationOwner::new(
                runtime,
            ));
        }
        self.elite_bounties
            .retain(|session, (actor, _)| runtime.player_control_facts(*actor, *session).is_ok());
        self.actors.retain(|(present, session, _)| {
            runtime.player_control_facts(*present, *session).is_ok()
                || runtime
                    .house_player_control_facts(*present, *session)
                    .is_ok()
        });
        self.cooldown_generations.retain(|_, (actor, session, _)| {
            runtime.player_control_facts(*actor, *session).is_ok()
                || runtime.house_player_control_facts(*actor, *session).is_ok()
        });
        self.recovering_transports
            .retain(|session, (actor, recovery)| {
                let retained = runtime.player_control_facts(*actor, *session).is_ok()
                    || runtime.house_player_control_facts(*actor, *session).is_ok();
                if !retained {
                    recovery.retire();
                }
                retained
            });
        self.gourmet_checkpoints.retain(|(present, session, _, _)| {
            runtime.player_control_facts(*present, *session).is_ok()
                || runtime
                    .house_player_control_facts(*present, *session)
                    .is_ok()
        });
        self.pending_gourmet.retain(|pending| {
            runtime
                .player_control_facts(pending.actor, pending.session)
                .is_ok()
                || runtime
                    .house_player_control_facts(pending.actor, pending.session)
                    .is_ok()
        });
        self.pending_house_clues.retain(|pending| {
            runtime
                .house_player_control_facts(pending.actor, pending.command.game_session_id())
                .is_ok()
        });
        self.pending_item_effects.retain(|pending| {
            let session = pending.request.command.game_session_id();
            runtime.player_control_facts(pending.actor, session).is_ok()
                || runtime
                    .house_player_control_facts(pending.actor, session)
                    .is_ok()
        });
        self.pending_hireling_lamps.retain(|pending| {
            runtime
                .player_control_facts(pending.actor, pending.session)
                .is_ok()
                || runtime
                    .house_player_control_facts(pending.actor, pending.session)
                    .is_ok()
        });
        self.charm_states.retain(|(actor, session, _)| {
            runtime.player_control_facts(*actor, *session).is_ok()
                || runtime.house_player_control_facts(*actor, *session).is_ok()
        });
        self.prune_source_memos(runtime);
        let actors = &self.actors;
        self.deaths.retain(|(dead, session, _)| {
            actors
                .iter()
                .any(|(present, held, _)| present == dead && held == session)
        });
        Some(())
    }

    /// FND-04B §20/§21 recovery made the present actor playable again: the Serene
    /// initialization evaluation runs before its first command (§8.2). `false` when the actor has
    /// no spell state or the evaluation failed.
    pub fn resume(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        now: SemanticTimeMicros,
    ) -> bool {
        self.get_mut(runtime, actor, game_session_id)
            .is_some_and(|state| state.reattach(now).is_ok())
    }

    /// The session left the actor (control loss): no command is accepted until [`Self::resume`].
    pub fn detach(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
    ) {
        if let Some(state) = self.get_mut(runtime, actor, game_session_id) {
            state.detach();
        }
    }

    /// Reattach the existing condition owner only after native House custody
    /// and its reservation state have been proved by the current carrier.
    pub fn resume_house(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        now: SemanticTimeMicros,
    ) -> bool {
        if runtime
            .assert_house_actor_spell_unreserved(actor, game_session_id)
            .is_err()
        {
            return false;
        }
        self.index(actor, game_session_id)
            .and_then(|index| self.actors.get_mut(index))
            .is_some_and(|(_, _, state)| state.reattach(now).is_ok())
    }

    /// The House path retains the exact same condition owner across control
    /// loss; it cannot turn a Channel actor or stale session into a resident.
    pub fn detach_house(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
    ) {
        if runtime
            .assert_house_actor_spell_unreserved(actor, game_session_id)
            .is_ok()
            && let Some(index) = self.index(actor, game_session_id)
            && let Some((_, _, state)) = self.actors.get_mut(index)
        {
            state.detach();
        }
    }

    /// The periodic 1000 ms Serene evaluation of the actor (§8.2): the new `ACTOR_VITALS`
    /// revision and value when Serene changed, which the owner publishes.
    #[allow(
        dead_code,
        reason = "the periodic Serene owner caller is not wired on this branch"
    )]
    pub fn tick(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        now: SemanticTimeMicros,
    ) -> Option<(u64, ActorVitals)> {
        if self.is_dead(actor) {
            return None;
        }
        if self.has_pending_spell_commit(actor, game_session_id) {
            return None;
        }
        self.get_mut(runtime, actor, game_session_id)?
            .expire_owner_premium(now.get())
            .ok()?;
        let state = self.get_mut(runtime, actor, game_session_id)?;
        let cycle = crate::spell::actor_conditions::stage_owner_cycle(state, now, None).ok()??;
        if !cycle.combat_ticks.is_empty() {
            return None;
        }
        let publish = cycle.publish_vitals;
        *state = cycle.next;
        publish.then(|| (state.revision(), state.vitals()))
    }

    /// Current authored PZ metadata belongs to the active map and the real
    /// movement snapshot. Missing metadata still permits non-ticking expiry.
    /// Outside a PZ, DOT additionally needs the actual dynamic field/source
    /// legality owners; this path deliberately leaves those ticks pending.
    pub fn tick_in_environment(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        cells: &crate::content::NativeEntryMovementCells,
        actor: ExactActorRef,
        session: GameSessionId,
        now: SemanticTimeMicros,
    ) -> Option<(u64, ActorVitals)> {
        use oteryn_gameplay_foundation::foundation::condition::{TickFacts, TickKind};
        if self.has_pending_spell_commit(actor, session) {
            return None;
        }
        self.get_mut(runtime, actor, session)?
            .expire_owner_premium(now.get())
            .ok()?;
        let controls = runtime.player_control_facts(actor, session).ok()?;
        if controls.control_loss.is_some() {
            return None;
        }
        let in_pz = qualified_protection_zone(runtime, cells, actor);
        let state = self.get_mut(runtime, actor, session)?;
        let has_dot = crate::spell::actor_conditions::has_periodic_damage(state);
        let facts = in_pz.map(|in_protection_zone| TickFacts {
            in_protection_zone,
            // Dynamic fields cannot suppress non-damage ticks; every PZ
            // damage tick is consumed independently of standing-field facts.
            standing_on_field: None,
        });
        let cycle = if has_dot && facts.is_some_and(|facts| !facts.in_protection_zone) {
            crate::spell::actor_conditions::stage_source_owner_cycle_without_damage(
                state, now, facts?, None,
            )
        } else {
            crate::spell::actor_conditions::stage_source_owner_cycle(state, now, facts, None)
        }
        .ok()??;
        // NIGHT-W1 #1: permitted PZ damage needs the same damage/death owner
        // as ticks outside PZ. Refused ticks keep the existing consumption path.
        if in_pz == Some(true)
            && cycle.combat_ticks.iter().any(|tick| {
                matches!(
                    tick.kind,
                    TickKind::Damage { refused: false, .. }
                        | TickKind::Agony { refused: false, .. }
                )
            })
        {
            return self
                .tick_current_creature_field_damage(runtime, actor, session, now, facts?, None)
                .flatten();
        }
        if cycle.combat_ticks.iter().any(|tick| {
            !matches!(
                tick.kind,
                TickKind::Damage { refused: true, .. }
                    | TickKind::Regeneration {
                        suppressed: true,
                        ..
                    }
            )
        }) {
            return None;
        }
        let publish = cycle.publish_vitals;
        *state = cycle.next;
        publish.then(|| (state.revision(), state.vitals()))
    }

    /// The monk values the actor-end save writes (§8.2), or `None` when the actor has no spell
    /// state or is not a monk.
    pub fn monk_save_values(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        now: SemanticTimeMicros,
    ) -> Option<(u8, u64)> {
        self.get(runtime, actor, game_session_id)?
            .monk_save_values(now)
    }

    /// CHAR-VITALS-1: the (health, mana) a last-position write saves for the committed player
    /// of `game_session_id`: `Some(None)` when both are at their maxima, and `None` when it has
    /// no spell state, so the caller keeps the vitals already stored rather than saving the
    /// maxima. A dead actor is never captured (its caller checks [`Self::is_dead`] first).
    pub fn saved_vitals(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
    ) -> Option<Option<(u32, u32)>> {
        self.get(runtime, actor, game_session_id)
            .map(PlayerSpellState::saved_vitals)
    }

    /// CHAR-VITALS-1: [`Self::initialize`] in the first-entry owner step, which also restores the
    /// `saved` (health, mana) of the Character's last-position row when this call creates the
    /// actor's state. A state that already existed (a retry, a same-GameSession reconnect) keeps
    /// its vitals exactly, as [`Self::initialize`] keeps them.
    #[allow(
        clippy::too_many_arguments,
        reason = "the initialize inputs plus the saved vitals of the admission"
    )]
    pub fn initialize_admitted(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        facts: CharacterCastFacts,
        monk: (u8, u64),
        now: SemanticTimeMicros,
        saved: Option<(u32, u32)>,
        rest: Option<[u32; 4]>,
        wheel_bonus: Option<(u32, u32)>,
    ) -> Option<&PlayerSpellState> {
        let created = self.index(actor, game_session_id).is_none();
        self.initialize(runtime, actor, game_session_id, facts, monk, now)?;
        let index = self.index(actor, game_session_id)?;
        if created {
            self.actors
                .get_mut(index)?
                .2
                .restore_admitted_vitals(saved, wheel_bonus);
        }
        if created
            && let Some(rest) = rest
            && self
                .actors
                .get_mut(index)?
                .2
                .restore_bed_rest(rest, now.get())
                .is_none()
        {
            self.actors.remove(index);
            return None;
        }
        self.actors.get(index).map(|(_, _, state)| state)
    }

    /// Whether `actor` of `session` holds training state a forced checkpoint would write.
    pub fn has_training_to_flush(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
    ) -> bool {
        self.get(runtime, actor, game_session_id)
            .is_some_and(|state| state.has_training_to_flush())
            || self.stamina_to_flush(actor, game_session_id)
    }

    /// Commit a resolved health credit under the Channel owner's runtime lock.
    /// The occurrence owner suppresses replay before calling this method.
    /// Zero/full-pool credit writes nothing; stale bindings and exhaustion refuse.
    pub fn apply_health_gain(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        amount: u64,
    ) -> Option<(u32, u64)> {
        let (gained, revision) =
            self.apply_health_credit(runtime, actor, game_session_id, amount)?;
        self.analyser.impact(actor, game_session_id, gained, None);
        Some((gained, revision))
    }

    fn apply_health_credit(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        amount: u64,
    ) -> Option<(u32, u64)> {
        if self.is_dead(actor) {
            return None;
        }
        let state = self.get(runtime, actor, game_session_id)?;
        let (next, gained) = state.after_health_gain(amount)?;
        let revision = next.revision();
        if gained == 0 {
            return Some((0, revision));
        }
        if !self.commit(runtime, actor, game_session_id, next) {
            return None;
        }
        Some((gained, revision))
    }

    /// Commit a resolved mana credit under the Channel owner's runtime lock.
    /// The occurrence owner suppresses replay before calling this method.
    /// Zero/full-pool credit writes nothing; stale bindings and exhaustion refuse.
    pub fn apply_mana_gain(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        amount: u64,
    ) -> Option<(u32, u64)> {
        if self.is_dead(actor) {
            return None;
        }
        let state = self.get(runtime, actor, game_session_id)?;
        let (next, gained) = state.after_mana_gain(amount)?;
        let revision = next.revision();
        if gained == 0 {
            return Some((0, revision));
        }
        self.commit(runtime, actor, game_session_id, next)
            .then_some((gained, revision))
    }

    pub(super) fn apply_resting_soul(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        soul_due: bool,
    ) -> Option<(u64, ActorVitals)> {
        if self.is_dead(actor) || self.has_pending_spell_commit(actor, session) {
            return None;
        }
        let current = self.get(runtime, actor, session)?.clone();
        let next = if soul_due {
            current.after_resting_soul()?
        } else {
            current.clone()
        };
        let soul_changed = next.revision() != current.revision();
        if soul_changed && !self.commit(runtime, actor, session, next) {
            return None;
        }
        let state = self.get(runtime, actor, session)?;
        soul_changed.then(|| (state.revision(), state.vitals()))
    }

    /// True while no spell commit is pending for the committed player and no durable spell holds
    /// the actor reserved: nothing then stages a successor of its spell state.
    pub(in crate::gameplay_transport) fn spell_idle(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
    ) -> bool {
        !self.has_pending_spell_commit(actor, game_session_id)
            && runtime.assert_actor_spell_unreserved(actor).is_ok()
    }

    /// Compare-commit the fed time of one eaten food (ITEM-USE-1c) as the direct successor
    /// revision. `None` when the actor is dead, stale, or eating is refused; nothing changes then.
    pub(in crate::gameplay_transport) fn apply_food(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        regeneration_seconds: u16,
        now_ms: u64,
    ) -> Option<u64> {
        if self.is_dead(actor) {
            return None;
        }
        let next = self
            .get(runtime, actor, game_session_id)?
            .after_food(regeneration_seconds, now_ms)?;
        let revision = next.revision();
        self.commit(runtime, actor, game_session_id, next)
            .then_some(revision)
    }

    /// DEATH-2 §4.2: true from the lethal write until the respawn. A dead player takes no input.
    pub fn is_dead(&self, actor: ExactActorRef) -> bool {
        self.deaths.iter().any(|(dead, _, _)| *dead == actor)
    }

    /// The death of the committed player of `game_session_id`, while it waits for its respawn.
    pub fn player_death(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
    ) -> Option<PlayerDeath> {
        runtime.player_control_facts(actor, game_session_id).ok()?;
        self.deaths
            .iter()
            .find(|(dead, session, _)| *dead == actor && *session == game_session_id)
            .map(|(_, _, death)| *death)
    }

    /// DEATH-2 §4.5 (D63): the respawn of `occurrence` in one owner step, after the caller placed
    /// the actor at its respawn position. Health and mana are initialized under one
    /// new `ACTOR_VITALS` revision, a monk's Harmony and forced Serene are reset with its Serene
    /// evaluation initialized at `now`, and the death record ends; the new revision and value are
    /// returned for the owner to publish. `None` changes nothing: the actor is not this death's
    /// committed player.
    pub fn respawn(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        occurrence: PlayerDeathOccurrence,
        now: SemanticTimeMicros,
    ) -> Option<(u64, ActorVitals)> {
        self.respawn_with_vitals(runtime, actor, game_session_id, occurrence, now, None)
    }

    pub(super) fn respawn_with_vitals(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        occurrence: PlayerDeathOccurrence,
        now: SemanticTimeMicros,
        vitals: Option<LastVitals>,
    ) -> Option<(u64, ActorVitals)> {
        let death = self.deaths.iter().position(|(dead, session, death)| {
            *dead == actor && *session == game_session_id && death.occurrence == occurrence
        })?;
        let next = self
            .get(runtime, actor, game_session_id)?
            .respawned_with_vitals(now, vitals.map(|vitals| (vitals.health(), vitals.mana())))?;
        let vitals = (next.revision(), next.vitals());
        if !self.commit(runtime, actor, game_session_id, next) {
            return None;
        }
        self.forget_source_memos(actor, game_session_id);
        self.deaths.swap_remove(death);
        Some(vitals)
    }

    pub(in crate::gameplay_transport) fn get_mut(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
    ) -> Option<&mut PlayerSpellState> {
        runtime.assert_actor_spell_unreserved(actor).ok()?;
        runtime.player_control_facts(actor, game_session_id).ok()?;
        let index = self.index(actor, game_session_id)?;
        self.actors.get_mut(index).map(|(_, _, state)| state)
    }

    pub(in crate::gameplay_transport) fn get(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
    ) -> Option<&PlayerSpellState> {
        runtime.player_control_facts(actor, game_session_id).ok()?;
        let index = self.index(actor, game_session_id)?;
        self.actors.get(index).map(|(_, _, state)| state)
    }

    /// Test-only full owned state read; admission remains the existing exact actor/session read.
    #[cfg(test)]
    pub fn read_owned_player_state_test_snapshot(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
    ) -> Option<&PlayerSpellState> {
        self.get(runtime, actor, game_session_id)
    }

    #[cfg(test)]
    pub(crate) fn open_analyser_for_test(&self, actor: ExactActorRef, session: GameSessionId) {
        assert!(self.analyser.snapshot(actor, session, 1, None).is_some());
    }

    #[cfg(test)]
    pub(crate) fn analyser_update_for_test(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<Vec<u8>> {
        self.analyser.next(actor, session, 1)
    }

    /// Test-only numerical fixture replacement through the existing current actor/session
    /// lookup. This cannot add an actor or bypass the production mutation visibility.
    #[cfg(test)]
    pub(crate) fn replace_owned_player_state_test_fixture(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        next: PlayerSpellState,
    ) -> bool {
        let Some(current) = self.get_mut(runtime, actor, game_session_id) else {
            return false;
        };
        *current = next;
        true
    }

    /// Compare-commit (SPELL-D3): `next` replaces the state only as the direct successor of the
    /// current revision, so one write carries the heal and the whole anchor payment. A player
    /// that an unresolved spell or PvP batch holds is refused, as [`Self::get_mut`] refuses it:
    /// that batch installs the successor of the state it staged.
    pub(in crate::gameplay_transport) fn commit(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        next: PlayerSpellState,
    ) -> bool {
        self.commit_with_cooldown_origin(runtime, actor, game_session_id, next, None)
    }

    fn commit_with_cooldown_origin(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        next: PlayerSpellState,
        commit: Option<CooldownCommit>,
    ) -> bool {
        if runtime
            .player_control_facts(actor, game_session_id)
            .is_err()
            || runtime.spell_batch_pending(actor)
        {
            return false;
        }
        let Some(index) = self.index(actor, game_session_id) else {
            return false;
        };
        if self.actors[index].2.revision().checked_add(1) != Some(next.revision()) {
            return false;
        }
        let before = std::mem::replace(&mut self.actors[index].2, next);
        self.committed_cooldowns(
            runtime,
            actor,
            game_session_id,
            &before,
            &self.actors[index].2,
            commit,
        );
        true
    }

    fn index(&self, actor: ExactActorRef, game_session_id: GameSessionId) -> Option<usize> {
        let named = |(present, session, _): &(ExactActorRef, GameSessionId, _)| {
            *present == actor && *session == game_session_id
        };
        if let Some(place) = self.actor_places.of(actor)
            && self.actors.get(place).is_some_and(named)
        {
            return Some(place);
        }
        let found = self.actors.iter().position(named)?;
        self.actor_places.keep(actor, found);
        Some(found)
    }

    /// The entry of `actor`, whatever session it names. An actor has one: each owner that adds an
    /// entry first drops those whose session is no longer the actor's.
    pub(in crate::gameplay_transport) fn entry_of(
        &self,
        actor: ExactActorRef,
    ) -> Option<&(ExactActorRef, GameSessionId, PlayerSpellState)> {
        self.actor_places
            .of(actor)
            .and_then(|place| self.actors.get(place))
            .filter(|entry| entry.0 == actor)
            .or_else(|| self.actors.iter().find(|entry| entry.0 == actor))
    }
}

/// A place in [`ChannelSpellStates::actors`] for each low part of an actor's local id. It is only a
/// hint: `actors` may have changed since, so a reader asks the entry there whose it is.
#[derive(Debug)]
struct ActorPlaces(Box<[std::sync::atomic::AtomicU32]>);

impl Default for ActorPlaces {
    fn default() -> Self {
        Self(
            (0..4096)
                .map(|_| std::sync::atomic::AtomicU32::new(0))
                .collect(),
        )
    }
}

impl ActorPlaces {
    fn cell(&self, actor: ExactActorRef) -> Option<&std::sync::atomic::AtomicU32> {
        let id = usize::try_from(actor.actor_local_id()).ok()?;
        self.0.get(id.checked_rem(self.0.len())?)
    }

    fn of(&self, actor: ExactActorRef) -> Option<usize> {
        let place = self.cell(actor)?.load(std::sync::atomic::Ordering::Relaxed);
        usize::try_from(place).ok()
    }

    fn keep(&self, actor: ExactActorRef, place: usize) {
        if let (Some(cell), Ok(place)) = (self.cell(actor), u32::try_from(place)) {
            cell.store(place, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

impl ChannelSpellStates {
    fn has_timed_regeneration(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        self.get(runtime, actor, session).is_some_and(|state| {
            state
                .equipped_regeneration()
                .iter()
                .any(|clock| clock.worn.timed)
        })
    }

    pub(super) fn settle_wear_before_movement(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        cells: &crate::content::NativeEntryMovementCells,
        actor: ExactActorRef,
        session: GameSessionId,
        now_us: u64,
    ) {
        if self.has_timed_regeneration(runtime, actor, session) {
            let in_pz = qualified_protection_zone(runtime, cells, actor) != Some(false);
            if let Some(state) = self.get_mut(runtime, actor, session) {
                state.settle_equipped_wear(now_us / 1_000, in_pz);
            }
        }
    }

    /// Direct relocations share the outgoing eligibility sample with paced movement.
    pub(super) fn commit_relocation(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        cells: &crate::content::NativeEntryMovementCells,
        session: GameSessionId,
        now_us: u64,
        proof: impl crate::foundation::SourceStepCommitProof,
    ) -> bool {
        let (actor, _, _, _) = proof.parts();
        if self.has_timed_regeneration(runtime, actor, session)
            && !self.spell_idle(runtime, actor, session)
        {
            return false;
        }
        self.settle_wear_before_movement(runtime, cells, actor, session, now_us);
        runtime.commit_source_step(proof).is_ok()
    }
}

pub(super) fn qualified_protection_zone(
    runtime: &mut ChannelRuntimeV1,
    cells: &crate::content::NativeEntryMovementCells,
    actor: ExactActorRef,
) -> Option<bool> {
    let position = runtime.borrow_movement_position().read(actor).ok()?;
    if position.context() != runtime.pinned_movement_context() {
        return None;
    }
    let position = position.position();
    qualified_protection_zone_at(
        runtime,
        cells,
        crate::content::LogicalCell {
            x: position.x,
            y: position.y,
            z: i32::from(position.floor),
        },
    )
}

fn qualified_protection_zone_at(
    runtime: &ChannelRuntimeV1,
    cells: &crate::content::NativeEntryMovementCells,
    cell: crate::content::LogicalCell,
) -> Option<bool> {
    let scope = cells.scope();
    if scope.world_id != runtime.binding().world_id()
        || scope.world_id != runtime.content_pin().world_id()
        || scope.generation_digest != runtime.content_pin().server_artifact_digest()
    {
        return None;
    }
    if let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
        cells.index()
    {
        use crate::map::boot::BundleCollisionIndexExt;
        use sha2::{Digest, Sha256};
        // Zone flags belong to the pinned map even when a pickupable stack
        // makes its spell metadata unknown, as on the logout path.
        let revision: [u8; 32] = Sha256::digest(scope.map_revision.as_str().as_bytes()).into();
        if revision != runtime.content_pin().map_revision_digest() {
            return None;
        }
        index.lookup(scope, cell).ok()?;
        let pos = crate::content::bundle_spell_tiles::tile_pos(cell)?;
        return Some(
            index
                .map()
                .overlay
                .base()
                .tile(pos.x, pos.y, pos.floor)?
                .protection_zone(),
        );
    }
    let tile = cells.spell_tiles().lookup(scope, cell).ok()?;
    Some(tile.flags().protection_zone)
}

/// GAME-AI-01 slice §4.6/§4.7: the vitals owner's side of a creature bite. One hit is one
/// compare-committed vitals revision. DEATH-2 (§4.1, §4.2): a hit to 0 is lethal; the death
/// occurrence is minted and the death recorded with the cell in the same write, and a dead
/// player is no target. A failed mint or position read refuses the hit with nothing written.
enum PlayerHitOrigin<'a> {
    Combat,
    Source(&'a str),
    ResolvedBite,
    DirectHealth,
}

impl ChannelSpellStates {
    pub(in crate::gameplay_transport) fn apply_phosphorus_rift_health_loss(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        let Some(after) = self.get(runtime, actor, session).and_then(|state| {
            state.after_current_health_loss(DIRECT_HEALTH.phosphorus_rift_percent)
        }) else {
            return false;
        };
        if self.is_dead(actor)
            || !self.spell_idle(runtime, actor, session)
            || !self.commit(runtime, actor, session, after)
        {
            return false;
        }
        self.owner_wake.notify_one();
        true
    }

    pub(super) fn apply_npc_dialogue_damage(
        &mut self,
        runtime: &ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        amount: u32,
    ) -> Option<CreatureHit> {
        self.apply_player_damage_stage(
            runtime,
            target,
            session,
            crate::player_lethal::PlayerHitKind::Physical,
            oteryn_protocol_oteryn::analyser::AnalyserDamageSource::None,
            None,
            |state| {
                let available = state.vitals().health.saturating_sub(1);
                state.after_creature_damage(amount.min(available))
            },
        )
    }

    pub(in crate::gameplay_transport) fn apply_creature_damage_native(
        &mut self,
        runtime: &ChannelRuntimeV1,
        target: ExactActorRef,
        target_session: GameSessionId,
        magnitude: u32,
        now: crate::foundation::owner_timer::SemanticTimeMicros,
    ) -> Option<CreatureHit> {
        self.apply_creature_damage_kind(
            runtime,
            target,
            target_session,
            magnitude,
            crate::player_lethal::PlayerHitKind::Physical,
            now,
            oteryn_protocol_oteryn::analyser::AnalyserDamageSource::Creature(None),
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "final HP owner inputs plus advisory damage provenance"
    )]
    pub(in crate::gameplay_transport) fn apply_creature_damage_kind(
        &mut self,
        runtime: &ChannelRuntimeV1,
        target: ExactActorRef,
        target_session: GameSessionId,
        magnitude: u32,
        kind: crate::player_lethal::PlayerHitKind,
        now: crate::foundation::owner_timer::SemanticTimeMicros,
        analyser_source: impl Into<super::analyser::HitSource>,
    ) -> Option<CreatureHit> {
        self.apply_creature_damage_kind_inner(
            runtime,
            target,
            target_session,
            magnitude,
            kind,
            now,
            analyser_source,
            PlayerHitOrigin::Combat,
            None,
        )
    }

    /// Incoming bites reach HP after the occurrence-scoped dodge and equipment block.
    #[allow(
        clippy::too_many_arguments,
        reason = "existing lethal owner inputs plus native historical cause"
    )]
    pub(in crate::gameplay_transport) fn apply_resolved_creature_bite(
        &mut self,
        runtime: &ChannelRuntimeV1,
        target: ExactActorRef,
        target_session: GameSessionId,
        magnitude: u32,
        kind: crate::player_lethal::PlayerHitKind,
        now: crate::foundation::owner_timer::SemanticTimeMicros,
        analyser_source: impl Into<super::analyser::HitSource>,
        public_cause: Option<crate::durability::character_death::PublicDeathCause>,
    ) -> Option<CreatureHit> {
        self.apply_creature_damage_kind_inner(
            runtime,
            target,
            target_session,
            magnitude,
            kind,
            now,
            analyser_source,
            PlayerHitOrigin::ResolvedBite,
            public_cause,
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "routing reuses native movement preflight without granting movement or Item authority"
    )]
    pub(super) fn cloak_blood_ingress_needed(
        &self,
        runtime: &ChannelRuntimeV1,
        cells: &crate::content::NativeEntryMovementCells,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: crate::foundation::MovementPositionSnapshot,
        direction: crate::movement::CardinalStep,
        blocking: &dyn crate::map::floor::CellBlocker,
    ) -> bool {
        !self.cloak_blood_cells.is_empty()
            && field_step_ingress::destination(
                runtime, cells, actor, session, origin, direction, blocking,
            )
            .is_ok_and(|p| self.cloak_blood_cells.contains(&(p.x, p.y, p.floor)))
    }

    /// Crystal's blood MoveEvent uses addHealth with ENERGY and a null attacker.
    #[allow(
        clippy::too_many_arguments,
        reason = "source-qualified direct Lua health loss retains the existing HP/shield/death owner"
    )]
    pub(super) fn apply_soul_war_blood_loss(
        &mut self,
        runtime: &ChannelRuntimeV1,
        native: &crate::content::native_gameplay::NativeGameplayState,
        target: ExactActorRef,
        session: GameSessionId,
        magnitude: u32,
        now: crate::foundation::owner_timer::SemanticTimeMicros,
    ) -> Option<CreatureHit> {
        if !super::soul_war_callbacks::qualifies_source(runtime, native) {
            return None;
        }
        self.apply_creature_damage_kind_inner(
            runtime,
            target,
            session,
            magnitude,
            crate::player_lethal::PlayerHitKind::Energy,
            now,
            oteryn_protocol_oteryn::analyser::AnalyserDamageSource::Creature(None),
            PlayerHitOrigin::DirectHealth,
            None,
        )
    }

    /// Exact native Soul War Lua health callbacks use the existing HP/shield/death
    /// owner, with source qualification before selecting origin-less processing.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn apply_soul_war_lua_health_loss(
        &mut self,
        runtime: &ChannelRuntimeV1,
        native: &crate::content::native_gameplay::NativeGameplayState,
        source: ExactActorRef,
        target: ExactActorRef,
        target_session: GameSessionId,
        magnitude: u32,
        now: crate::foundation::owner_timer::SemanticTimeMicros,
    ) -> Option<CreatureHit> {
        let key = super::soul_war_callbacks::source_actor(runtime, native, source)?;
        let blue = key == REALM.megalomania_blue;
        let permitted = if blue {
            native.creature_profiles().records.iter().find(|row|row.profile.target.key==key)
                .and_then(|row|native.soul_war_source_attacks(&row.profile.target))
                .is_some_and(|proof|proof.abilities().keys().any(|ability|
                    proof.kind(ability)==Some(crate::content::native_soul_war::QualifiedSoulWarAttackKind::MegalomaniaBlue)))
        } else {
            (key == DIRECT_HEALTH.soulsnatcher || key == REALM.malice || key == REALM.cage)
                && super::soul_war_callbacks::qualifies_source(runtime, native)
        };
        if !permitted
            || !matches!(
                runtime.binding().runtime_scope(),
                crate::foundation::RuntimeScopeRefV1::Instance { .. }
            )
        {
            return None;
        }
        self.apply_creature_damage_kind_inner(
            runtime,
            target,
            target_session,
            magnitude,
            if blue {
                crate::player_lethal::PlayerHitKind::Death
            } else {
                crate::player_lethal::PlayerHitKind::Mitigated
            },
            now,
            oteryn_protocol_oteryn::analyser::AnalyserDamageSource::Creature(None),
            PlayerHitOrigin::DirectHealth,
            None,
        )
    }

    /// Crystal mechanical_fishing.lua:109-112,227-235. Direct health loss and
    /// the temporary outfit publish through the same Player state comparison.
    pub(super) fn apply_mechanical_fishing_shock(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        now: u64,
    ) -> Option<CreatureHit> {
        use oteryn_gameplay_domain::domain::appearance::{AppearanceSelection, Colours};

        let appearance = AppearanceSelection {
            outfit_key: DIRECT_HEALTH.fishing_outfit.clone(),
            colours: Colours::default(),
            addons: 0,
            mount_key: None,
        };
        self.apply_player_damage_stage(
            runtime,
            actor,
            session,
            crate::player_lethal::PlayerHitKind::Undefined,
            oteryn_protocol_oteryn::analyser::AnalyserDamageSource::Creature(None),
            None,
            |state| {
                let (mut after, damage) =
                    crate::spell::actor_conditions::stage_soul_war_lua_health_loss(
                        state,
                        DIRECT_HEALTH.fishing_damage,
                        now,
                    )
                    .ok()?;
                after
                    .conditions
                    .overlay_outfit(
                        DIRECT_HEALTH.fishing_look,
                        appearance,
                        DIRECT_HEALTH.fishing_ms,
                        now,
                    )
                    .ok()?;
                Some((after, damage))
            },
        )
    }

    /// Crystal soul_war.lua:1074: fixed 8000 death damage from the retained
    /// room callback. This shares the existing shield/lethal/HP owner.
    pub(super) fn apply_soul_war_white_tile_damage(
        &mut self,
        runtime: &ChannelRuntimeV1,
        native: &crate::content::native_gameplay::NativeGameplayState,
        source: &oteryn_gameplay_entities::carrier::soul_war::SoulWarSpawnSource,
        target: ExactActorRef,
        session: GameSessionId,
        now: crate::foundation::owner_timer::SemanticTimeMicros,
    ) -> Option<CreatureHit> {
        if !super::soul_war_callbacks::qualifies_source(runtime, native)
            || !runtime.soul_war_white_tile_source_current(source)
        {
            return None;
        }
        self.apply_creature_damage_kind_inner(
            runtime,
            target,
            session,
            DIRECT_HEALTH.white_tile,
            crate::player_lethal::PlayerHitKind::Death,
            now,
            oteryn_protocol_oteryn::analyser::AnalyserDamageSource::Creature(None),
            PlayerHitOrigin::DirectHealth,
            None,
        )
    }

    pub(super) fn apply_received_damage_reflection(
        &mut self,
        runtime: &ChannelRuntimeV1,
        attacker: ExactActorRef,
        session: GameSessionId,
        components: [u32; 2],
        now: crate::foundation::owner_timer::SemanticTimeMicros,
    ) {
        for amount in components {
            if amount > 0 {
                self.apply_creature_damage_kind_inner(
                    runtime,
                    attacker,
                    session,
                    amount,
                    crate::player_lethal::PlayerHitKind::from_element(None),
                    now,
                    oteryn_protocol_oteryn::analyser::AnalyserDamageSource::Creature(None),
                    PlayerHitOrigin::DirectHealth,
                    None,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_creature_damage_kind_inner(
        &mut self,
        runtime: &ChannelRuntimeV1,
        target: ExactActorRef,
        target_session: GameSessionId,
        magnitude: u32,
        kind: crate::player_lethal::PlayerHitKind,
        now: crate::foundation::owner_timer::SemanticTimeMicros,
        analyser_source: impl Into<super::analyser::HitSource>,
        origin: PlayerHitOrigin<'_>,
        public_cause: Option<crate::durability::character_death::PublicDeathCause>,
    ) -> Option<CreatureHit> {
        let magnitude = if matches!(origin, PlayerHitOrigin::DirectHealth) {
            magnitude
        } else {
            runtime
                .tibiadrome_incoming_damage(target, magnitude, now.get())
                .ok()?
        };
        self.apply_player_damage_stage(
            runtime,
            target,
            target_session,
            kind,
            analyser_source,
            public_cause,
            |state| {
                use crate::spell::actor_conditions;
                match origin {
                    PlayerHitOrigin::DirectHealth => {
                        actor_conditions::stage_soul_war_lua_health_loss(
                            state,
                            magnitude,
                            now.get(),
                        )
                    }
                    PlayerHitOrigin::Combat => actor_conditions::stage_typed_hit_in_world(
                        runtime,
                        target,
                        state,
                        magnitude,
                        kind,
                        now.get(),
                    ),
                    PlayerHitOrigin::Source(_) | PlayerHitOrigin::ResolvedBite => {
                        let dodged = matches!(origin, PlayerHitOrigin::Source(occurrence)
                        if magnitude > 0 && actor_conditions::ruse_dodges(
                            runtime, target, state, occurrence.as_bytes(), 0,
                        ));
                        actor_conditions::stage_typed_hit_after_ruse(
                            runtime,
                            target,
                            state,
                            magnitude,
                            kind,
                            now.get(),
                            dodged,
                        )
                        .map(|(next, damage, _)| (next, damage))
                    }
                }
                .ok()
            },
        )
    }

    pub(super) fn apply_soul_war_fifth_taint(
        &mut self,
        runtime: &ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        proof: &super::soul_war_callbacks::QualifiedFifthTaint,
        now: crate::foundation::owner_timer::SemanticTimeMicros,
    ) -> Option<CreatureHit> {
        if !proof.permits(
            runtime,
            target,
            session,
            now.get(),
            self.get(runtime, target, session)?.revision(),
        ) {
            return None;
        }
        self.apply_player_damage_stage(
            runtime,
            target,
            session,
            crate::player_lethal::PlayerHitKind::Mitigated,
            oteryn_protocol_oteryn::analyser::AnalyserDamageSource::Creature(None),
            None,
            |state| {
                crate::spell::actor_conditions::stage_soul_war_fifth_taint(state, now.get()).ok()
            },
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "same player HP commit owner retains independently qualified historical death metadata"
    )]
    fn apply_player_damage_stage(
        &mut self,
        runtime: &ChannelRuntimeV1,
        target: ExactActorRef,
        target_session: GameSessionId,
        kind: crate::player_lethal::PlayerHitKind,
        analyser_source: impl Into<super::analyser::HitSource>,
        public_cause: Option<crate::durability::character_death::PublicDeathCause>,
        stage: impl FnOnce(
            &PlayerSpellState,
        ) -> Option<(
            PlayerSpellState,
            crate::ability::creature_bite::FlooredDamage,
        )>,
    ) -> Option<CreatureHit> {
        self.apply_player_damage_components(
            runtime,
            target,
            target_session,
            [kind, kind],
            analyser_source,
            public_cause,
            |state| {
                let (next, damage) = stage(state)?;
                Some((next, damage, damage.applied))
            },
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "one HP commit retains per-element accounting and independently qualified death metadata"
    )]
    pub(super) fn apply_player_damage_components(
        &mut self,
        runtime: &ChannelRuntimeV1,
        target: ExactActorRef,
        target_session: GameSessionId,
        kinds: [crate::player_lethal::PlayerHitKind; 2],
        analyser_source: impl Into<super::analyser::HitSource>,
        public_cause: Option<crate::durability::character_death::PublicDeathCause>,
        stage: impl FnOnce(
            &PlayerSpellState,
        ) -> Option<(
            PlayerSpellState,
            crate::ability::creature_bite::FlooredDamage,
            u32,
        )>,
    ) -> Option<CreatureHit> {
        let analyser_source = analyser_source.into();
        // Durable unknown outcomes retain their exact before-state, including
        // another caster's reserved target. All source hit variants share this
        // existing commit, analyser and lethal owner.
        if self.is_dead(target)
            || self.has_pending_spell_commit(target, target_session)
            || runtime.assert_actor_spell_unreserved(target).is_err()
        {
            return None;
        }
        let state = self.get(runtime, target, target_session)?;
        let (next, damage, primary_applied) = stage(state)?;
        if next.revision() == state.revision() {
            return Some(CreatureHit {
                damage,
                vitals_revision: state.revision(),
                death: None,
            });
        }
        let death = if damage.health_after == 0 {
            let cell = runtime.read_actor_position(target).ok()?.position();
            self.deaths.try_reserve(1).ok()?;
            Some(PlayerDeath {
                public_cause,
                occurrence: (self.mint_death)()?,
                cell,
            })
        } else {
            None
        };
        let vitals_revision = next.revision();
        if !self.commit(runtime, target, target_session, next) {
            return None;
        }
        self.analyser.damage_input(
            (target, target_session),
            analyser_source,
            [
                (primary_applied, kinds[0]),
                (damage.applied - primary_applied, kinds[1]),
            ],
        );
        if let Some(death) = death {
            self.deaths.push((target, target_session, death));
        }
        Some(CreatureHit {
            damage,
            vitals_revision,
            death: death.map(|death| *death.occurrence.as_bytes()),
        })
    }
}

impl CreatureBiteVitals for ChannelSpellStates {
    fn reflect_equipment_damage(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        source: ExactActorRef,
        target: ExactActorRef,
        session: GameSessionId,
        element: Option<&str>,
        magnitude: u32,
        stream: &[u8],
        now: crate::foundation::owner_timer::SemanticTimeMicros,
    ) -> bool {
        self.reflect_equipment(
            runtime, source, target, session, element, magnitude, stream, now,
        )
    }

    fn apply_creature_damage(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        target_session: GameSessionId,
        magnitude: u32,
        now: crate::foundation::owner_timer::SemanticTimeMicros,
    ) -> Option<CreatureHit> {
        self.apply_creature_damage_native(runtime, target, target_session, magnitude, now)
    }

    fn target_armor(
        &self,
        runtime: &ChannelRuntimeV1,
        target: ExactActorRef,
        target_session: GameSessionId,
    ) -> u32 {
        self.get(runtime, target, target_session)
            .map_or(0, crate::spell::cast::PlayerSpellState::equipped_armor)
    }

    fn target_physical_protection(
        &self,
        runtime: &ChannelRuntimeV1,
        target: ExactActorRef,
        target_session: GameSessionId,
    ) -> Option<crate::content::ReferenceRationalPercent> {
        self.get(runtime, target, target_session)?
            .equipped_physical_protection()
    }
}

/// `SPELL-RL-01`: cast inputs applied per actor per Channel owner work cycle. [`cast_in_channel`]
/// is that work item and takes exactly one intent; the serve loop reads no further command of the
/// actor until it returns, so later inputs stay outstanding FND-02 commands.
#[cfg(test)]
pub const SPELL_RL_01_CAST_INPUTS_PER_WORK_CYCLE: usize = 1;

/// The owner's result of one cast: its disposition and, only when it committed, the actor's new
/// `ACTOR_VITALS` revision and value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpellCastOutcome {
    pub refusal_detail: Option<oteryn_protocol_oteryn::actor_spell::SpellCastRefusalDetail>,
    pub disposition: SpellCastDisposition,
    pub vitals: Option<(u64, ActorVitals)>,
}

impl SpellCastOutcome {
    pub const fn rejected() -> Self {
        Self {
            refusal_detail: None,
            disposition: SpellCastDisposition::Rejected,
            vitals: None,
        }
    }
}

/// The admitted actor's current `ACTOR_VITALS` revision and value, or `None` while it has no
/// Character cast facts.
pub fn observe_vitals(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    actor: ExactActorRef,
    game_session_id: GameSessionId,
) -> Option<(u64, ActorVitals)> {
    let state = states.get(runtime, actor, game_session_id)?;
    Some((state.revision(), state.vitals()))
}

/// CONDITIONS-0 §3.5 at the transport: once the cast's spell is identified, a gate answers
/// `REJECTED` before every dispatcher pre-check and every SPELL-D1 `resolve_cast` check; only
/// the CHAT-0 §6 chat-mute pre-gate runs earlier. A gate in the player's spell state or in its
/// runtime condition slot refuses alike, as at attack admission. The refusal is the typed gate
/// in §3.5 precedence across both, kept server-side (§7); the caller answers `REJECTED`.
/// `None` lets the cast go on.
pub fn condition_gated_cast(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    book: &SpellBook,
    actor: ExactActorRef,
    game_session_id: GameSessionId,
    intent: &SpellCastIntent,
    now: SemanticTimeMicros,
) -> Option<oteryn_gameplay_domain::domain::condition::ConditionGate> {
    let (spell, _) = book.source_indexed(intent.spell)?;
    let state = states.get(runtime, actor, game_session_id)?;
    cast_condition_gate(runtime, actor, game_session_id, state, spell, now)
}

/// Whether a fresh cast must stop at the Channel owner's gates: a staff mute, a chat mute or a
/// condition gate. A cast asks before it starts, and again once it holds the guards after its
/// reads, because each of the three may begin while the guards are free.
pub(super) fn fresh_cast_stopped(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    (actor, session): (ExactActorRef, GameSessionId),
    intent: &SpellCastIntent,
    staff_mute_end: u64,
    now: SemanticTimeMicros,
) -> bool {
    super::staff::staff_mute_end_is_active(staff_mute_end)
        || owner.states.chat.muted_cast(session, now).is_some()
        || condition_gated_cast(runtime, states, owner.spells, actor, session, intent, now)
            .is_some()
}

pub(super) fn cast_condition_gate(
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    game_session_id: GameSessionId,
    state: &PlayerSpellState,
    spell: &crate::spell::SpellDefinition,
    now: SemanticTimeMicros,
) -> Option<oteryn_gameplay_domain::domain::condition::ConditionGate> {
    let slot = runtime
        .actor_conditions(actor, Some(game_session_id))
        .ok()
        .and_then(|store| crate::spell::cast::store_condition_gate(store, spell, now).err());
    let own = crate::spell::cast::condition_gate(state, spell, now).err();
    let cargo_crate = cargo_disguise_cast_gate(state, now);
    own.into_iter().chain(slot).chain(cargo_crate).min()
}

fn cargo_disguise_cast_gate(
    state: &PlayerSpellState,
    now: SemanticTimeMicros,
) -> Option<oteryn_gameplay_domain::domain::condition::ConditionGate> {
    use oteryn_gameplay_domain::domain::condition::{ConditionGate, ConflictKey};

    let gate = ConditionGate::Powerless;
    state
        .owned_conditions()
        .active_at(ConflictKey::Gate(gate), now.get())
        .filter(|effect| effect.definition().key() == super::quest_callbacks::CARGO_CRATE_DISGUISE)
        .map(|_| gate)
}

/// One cast of `intent` by the admitted actor, as one Channel-owner work item under the runtime
/// lock the caller holds (and `states` beside it): read the actor's state, resolve, plan, and compare-commit the next state
/// with its anchor payment (SPELL-D3). `command_id` binds the occurrence and its draws, so the
/// outcome never depends on anything the client chooses beyond its intent. An actor without
/// Character cast facts, a stale binding or an unknown spell is `REJECTED` with no effect.
#[allow(clippy::too_many_arguments)]
pub fn cast_in_channel(
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    book: &SpellBook,
    actor: ExactActorRef,
    game_session_id: GameSessionId,
    command_id: u64,
    intent: &SpellCastIntent,
    now: SemanticTimeMicros,
) -> SpellCastOutcome {
    if states.is_dead(actor) {
        return SpellCastOutcome::rejected();
    }
    let Some(state) = states.get(runtime, actor, game_session_id) else {
        return SpellCastOutcome::rejected();
    };
    if cargo_disguise_cast_gate(state, now).is_some() {
        return SpellCastOutcome::rejected();
    }
    let placement = actor.placement_identity();
    let occurrence_bytes: [u8; 16] = {
        let digest = Sha256::new()
            .chain_update(b"oteryn:spell-cast-occurrence:v1")
            .chain_update(placement)
            .chain_update(game_session_id.as_bytes())
            .chain_update(command_id.to_be_bytes())
            .finalize();
        let mut bytes = [0_u8; 16];
        bytes.copy_from_slice(&digest[..16]);
        bytes
    };
    let caster = format!("actor:{}", hex(&placement));
    let occurrence_id = format!("spell-cast:{}", hex(&occurrence_bytes));
    let pin = runtime.content_pin();
    let content = format!("content:{}", pin.activation_sequence());
    let Ok(occurrence) = RevisionSet::new(
        "ruleset:spell-v1",
        &content,
        "world:spell-v1",
        "formula:spell-p3a",
        "simulation:v1",
    )
    .and_then(|revisions| AbilityOccurrence::new(&occurrence_id, revisions)) else {
        return SpellCastOutcome::rejected();
    };
    // SIM determinism: every magnitude is drawn from the owner stream bound to this occurrence.
    let root = GameplayDecisionRoot::from_bytes(pin.server_artifact_digest());
    let decision = DecisionOccurrenceId::from_bytes(occurrence_bytes);
    let mut draw_index = 0_u64;
    let mut draw = |minimum: i64, maximum: i64| {
        let value =
            deterministic_decision_u64(&root, decision, "spell.cast.draw", draw_index).unwrap_or(0);
        draw_index = draw_index.saturating_add(1);
        crate::spell::uniform_draw(value, minimum, maximum)
    };
    let next = cast(
        book,
        state,
        intent,
        CastContext {
            caster: &caster,
            owner_scope: "channel-owner",
            occurrence,
            now,
            draw: &mut draw,
        },
    );
    match next {
        Ok(next) => {
            let vitals = (next.revision(), next.vitals());
            if states.commit_with_cooldown_origin(
                runtime,
                actor,
                game_session_id,
                next,
                Some(CooldownCommit {
                    command_id,
                    clock_us: now.get(),
                }),
            ) {
                SpellCastOutcome {
                    refusal_detail: None,
                    disposition: SpellCastDisposition::Cast,
                    vitals: Some(vitals),
                }
            } else {
                SpellCastOutcome::rejected()
            }
        }
        Err(disposition) => SpellCastOutcome {
            refusal_detail: None,
            disposition,
            vitals: None,
        },
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(any(test, feature = "test-support"))]
#[allow(clippy::expect_used)]
#[path = "actor_spell_tests.rs"]
pub mod tests;
// Reconciled source consumers: the existing ChannelSpellStates remains the only vitals/death owner.
#[derive(Debug)]
struct NativeSourceMemo<T> {
    actor: ExactActorRef,
    session: GameSessionId,
    occurrence: String,
    magnitude: u32,
    kind: Option<crate::player_lethal::PlayerHitKind>,
    receipt: T,
    source_primary: Option<(ExactActorRef, u32)>,
}
impl ChannelSpellStates {
    /// Reads the canonical committed source receipts; creates no test vitals owner.
    #[cfg(test)]
    pub(crate) fn mushroom_damage_receipts_for_test(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Vec<(u32, crate::player_lethal::PlayerDamageReceipt)> {
        self.source_damage
            .iter()
            .filter(|memo| {
                memo.actor == actor
                    && memo.session == session
                    && memo.occurrence.starts_with("native:mushroom-fuse:")
                    && memo.kind == Some(crate::player_lethal::PlayerHitKind::LifeDrain)
            })
            .map(|memo| (memo.magnitude, memo.receipt))
            .collect()
    }

    fn prune_source_memos(&mut self, runtime: &ChannelRuntimeV1) {
        self.source_damage
            .retain(|m| runtime.player_control_facts(m.actor, m.session).is_ok());
        self.source_mana
            .retain(|m| runtime.player_control_facts(m.actor, m.session).is_ok());
        self.source_heal
            .retain(|m| runtime.player_control_facts(m.actor, m.session).is_ok());
    }
    fn forget_source_memos(&mut self, actor: ExactActorRef, session: GameSessionId) {
        self.source_secondary_memos
            .retain(|m| m.actor != actor || m.session != session);
        self.source_damage
            .retain(|m| m.actor != actor || m.session != session);
        self.source_mana
            .retain(|m| m.actor != actor || m.session != session);
        self.source_heal
            .retain(|m| m.actor != actor || m.session != session);
    }
    fn source_occurrence_text(occurrence: &str) -> Option<String> {
        if occurrence.is_empty() || occurrence.len() > 4096 {
            return None;
        }
        let mut text = String::new();
        text.try_reserve(occurrence.len()).ok()?;
        text.push_str(occurrence);
        Some(text)
    }
}
impl ChannelSpellStates {
    pub(in crate::gameplay_transport) fn source_incoming_magnitude(
        &self,
        runtime: &ChannelRuntimeV1,
        source: ExactActorRef,
        target: ExactActorRef,
        session: GameSessionId,
        magnitude: u32,
        now: u64,
    ) -> u32 {
        let magnitude = runtime
            .companion_snapshot(source)
            .ok()
            .map_or(magnitude, |snapshot| {
                if self.elite_bounty(
                    runtime,
                    target,
                    session,
                    &snapshot.state.policy.definition_key,
                ) {
                    elite_bounty::incoming(magnitude)
                } else {
                    magnitude
                }
            });
        let percent = runtime.companion_snapshot(source).ok().map_or(0, |s| {
            self.prey_percent(
                runtime,
                target,
                session,
                &s.state.policy.definition_key,
                2,
                now,
            )
        });
        magnitude - (u64::from(magnitude) * u64::from(percent) / 100) as u32
    }

    // Current and externally fenced entry points share staging, receipts and secondary effects.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::gameplay_transport) fn source_composite_attack_damage(
        &mut self,
        runtime: &ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        magnitude: u32,
        kind: crate::player_lethal::PlayerHitKind,
        occurrence: &str,
        source: ExactActorRef,
        definitions: &[crate::foundation::ConditionDefinition],
        facts: &crate::foundation::ApplicationFacts<'_>,
        immunities: &[crate::foundation::ConditionType],
        fence: Option<&crate::foundation::ScopeRuntimeFence>,
        stamp: crate::foundation::RuntimeWorkStamp,
        shield_slam: Option<ShieldSlamDebuff>,
    ) -> Option<crate::player_lethal::PlayerDamageReceipt> {
        let current = fence.or_else(|| runtime.owner_fence().ok())?;
        let binding = runtime.binding();
        if !current.is_current_for_scope(binding.runtime_scope(), binding.scope_generation())
            || !current.accepts_stamp(stamp)
        {
            return None;
        }

        let magnitude =
            self.source_incoming_magnitude(runtime, source, target, session, magnitude, facts.now);
        let magnitude = shield_slam.map_or(magnitude, |effect| effect.reduce(magnitude));
        let replayed = self.source_secondary_memos.iter().any(|memo| {
            memo.actor == target && memo.session == session && memo.occurrence == occurrence
        }) || self.source_damage.iter().any(|memo| {
            memo.actor == target && memo.session == session && memo.occurrence == occurrence
        });
        if definitions.is_empty() {
            let receipt = Self::apply_typed_attack_damage_from(
                self,
                runtime,
                target,
                session,
                magnitude,
                kind,
                occurrence,
                crate::foundation::owner_timer::SemanticTimeMicros::from_micros(facts.now),
                super::analyser::source(runtime, source),
            );
            if !replayed && receipt.is_some_and(|receipt| receipt.death.is_some()) {
                self.capture_native_death_cause(runtime, target, session, source);
            }
            if !replayed
                && receipt.is_some()
                && let Ok(snapshot) = runtime.companion_snapshot(source)
            {
                self.prey_activity(runtime, target, session, super::prey::PreyActivity {
                    creature: &snapshot.state.policy.definition_key,
                    kind: if receipt.is_some_and(|hit| hit.applied > 0) {
                        oteryn_gameplay_progression::prey::difficulty::PreyActivityKind::ReceivedDamage
                    } else {
                        oteryn_gameplay_progression::prey::difficulty::PreyActivityKind::Attacked
                    },
                    now: facts.now,
                });
            }
            return receipt;
        }
        let before = self.get(runtime, target, session)?.vitals().health;
        let receipt = self.native_composite_conditions(
            runtime,
            target,
            session,
            occurrence,
            source,
            definitions,
            facts,
            immunities,
            Some(magnitude),
            kind,
            fence,
            stamp,
        )??;
        if !replayed && let Ok(snapshot) = runtime.companion_snapshot(source) {
            self.prey_activity(runtime, target, session, super::prey::PreyActivity {
                creature: &snapshot.state.policy.definition_key,
                kind: if receipt.applied > 0 && receipt.health_after < before {
                    oteryn_gameplay_progression::prey::difficulty::PreyActivityKind::ReceivedDamage
                } else {
                    oteryn_gameplay_progression::prey::difficulty::PreyActivityKind::Attacked
                },
                now: facts.now,
            });
        }
        if !replayed && let Some(value) = std::num::NonZeroU32::new(receipt.applied) {
            let hit = super::analyser::source(runtime, source);
            self.analyser.push_hit(
                target,
                session,
                oteryn_protocol_oteryn::analyser::AnalyserFact::DamageInput {
                    value,
                    element: super::analyser::element(kind),
                    source: hit.source,
                },
                hit.attacker,
            );
        }
        Some(receipt)
    }
}
impl crate::player_lethal::PlayerLethalVitals for ChannelSpellStates {
    fn reflect_equipment_damage_at_occurrence(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        source: ExactActorRef,
        target: ExactActorRef,
        session: GameSessionId,
        element: Option<&str>,
        magnitude: u32,
        stream: &[u8],
        sequence: u64,
        now: crate::foundation::owner_timer::SemanticTimeMicros,
    ) -> bool {
        self.reflect_equipment_for_source_occurrence(
            runtime, source, target, session, element, magnitude, stream, sequence, now,
        )
    }

    fn reflect_equipment_damage(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        source: ExactActorRef,
        target: ExactActorRef,
        session: GameSessionId,
        element: Option<&str>,
        magnitude: u32,
        stream: &[u8],
        now: crate::foundation::owner_timer::SemanticTimeMicros,
    ) -> bool {
        self.reflect_equipment(
            runtime, source, target, session, element, magnitude, stream, now,
        )
    }

    fn apply_source_appearance_batch(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        fence: &crate::foundation::ScopeRuntimeFence,
        stamp: crate::foundation::RuntimeWorkStamp,
        source: ExactActorRef,
        definitions: &[crate::foundation::ConditionDefinition],
        targets: &[crate::player_lethal::SourceAppearanceTarget<'_>],
    ) -> Option<Vec<crate::player_lethal::SourceAppearanceReceipt>> {
        self.native_source_appearance_batch(
            runtime,
            Some(fence),
            stamp,
            source,
            definitions,
            targets,
        )
    }

    fn apply_source_appearance_batch_current(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        stamp: crate::foundation::RuntimeWorkStamp,
        source: ExactActorRef,
        definitions: &[crate::foundation::ConditionDefinition],
        targets: &[crate::player_lethal::SourceAppearanceTarget<'_>],
    ) -> Option<Vec<crate::player_lethal::SourceAppearanceReceipt>> {
        self.native_source_appearance_batch(runtime, None, stamp, source, definitions, targets)
    }

    fn apply_attack_conditions(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        occurrence: &str,
        source: ExactActorRef,
        definitions: &[crate::foundation::ConditionDefinition],
        facts: &crate::foundation::ApplicationFacts<'_>,
        immunities: &[crate::foundation::ConditionType],
        fence: &crate::foundation::ScopeRuntimeFence,
        stamp: crate::foundation::RuntimeWorkStamp,
    ) -> bool {
        self.native_composite_conditions(
            runtime,
            target,
            session,
            occurrence,
            source,
            definitions,
            facts,
            immunities,
            None,
            crate::player_lethal::PlayerHitKind::Mitigated,
            Some(fence),
            stamp,
        )
        .is_some()
    }
    fn apply_attack_conditions_current(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        occurrence: &str,
        source: ExactActorRef,
        definitions: &[crate::foundation::ConditionDefinition],
        facts: &crate::foundation::ApplicationFacts<'_>,
        immunities: &[crate::foundation::ConditionType],
        stamp: crate::foundation::RuntimeWorkStamp,
    ) -> bool {
        self.native_composite_conditions(
            runtime,
            target,
            session,
            occurrence,
            source,
            definitions,
            facts,
            immunities,
            None,
            crate::player_lethal::PlayerHitKind::Mitigated,
            None,
            stamp,
        )
        .is_some()
    }
    fn apply_composite_attack_damage(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        magnitude: u32,
        occurrence: &str,
        source: ExactActorRef,
        definitions: &[crate::foundation::ConditionDefinition],
        facts: &crate::foundation::ApplicationFacts<'_>,
        immunities: &[crate::foundation::ConditionType],
        fence: &crate::foundation::ScopeRuntimeFence,
        stamp: crate::foundation::RuntimeWorkStamp,
    ) -> Option<crate::player_lethal::PlayerDamageReceipt> {
        self.source_composite_attack_damage(
            runtime,
            target,
            session,
            magnitude,
            crate::player_lethal::PlayerHitKind::Mitigated,
            occurrence,
            source,
            definitions,
            facts,
            immunities,
            Some(fence),
            stamp,
            None,
        )
    }
    fn apply_composite_attack_damage_current(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        magnitude: u32,
        occurrence: &str,
        source: ExactActorRef,
        definitions: &[crate::foundation::ConditionDefinition],
        facts: &crate::foundation::ApplicationFacts<'_>,
        immunities: &[crate::foundation::ConditionType],
        stamp: crate::foundation::RuntimeWorkStamp,
    ) -> Option<crate::player_lethal::PlayerDamageReceipt> {
        self.source_composite_attack_damage(
            runtime,
            target,
            session,
            magnitude,
            crate::player_lethal::PlayerHitKind::Mitigated,
            occurrence,
            source,
            definitions,
            facts,
            immunities,
            None,
            stamp,
            None,
        )
    }
    fn apply_typed_composite_attack_damage(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        magnitude: u32,
        kind: crate::player_lethal::PlayerHitKind,
        occurrence: &str,
        source: ExactActorRef,
        definitions: &[crate::foundation::ConditionDefinition],
        facts: &crate::foundation::ApplicationFacts<'_>,
        immunities: &[crate::foundation::ConditionType],
        fence: &crate::foundation::ScopeRuntimeFence,
        stamp: crate::foundation::RuntimeWorkStamp,
    ) -> Option<crate::player_lethal::PlayerDamageReceipt> {
        self.source_composite_attack_damage(
            runtime,
            target,
            session,
            magnitude,
            kind,
            occurrence,
            source,
            definitions,
            facts,
            immunities,
            Some(fence),
            stamp,
            None,
        )
    }
    fn apply_typed_composite_attack_damage_current(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        magnitude: u32,
        kind: crate::player_lethal::PlayerHitKind,
        occurrence: &str,
        source: ExactActorRef,
        definitions: &[crate::foundation::ConditionDefinition],
        facts: &crate::foundation::ApplicationFacts<'_>,
        immunities: &[crate::foundation::ConditionType],
        stamp: crate::foundation::RuntimeWorkStamp,
    ) -> Option<crate::player_lethal::PlayerDamageReceipt> {
        self.source_composite_attack_damage(
            runtime,
            target,
            session,
            magnitude,
            kind,
            occurrence,
            source,
            definitions,
            facts,
            immunities,
            None,
            stamp,
            None,
        )
    }
    fn remove_attack_invisibility(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        source: ExactActorRef,
        now: u64,
        fence: &crate::foundation::ScopeRuntimeFence,
        stamp: crate::foundation::RuntimeWorkStamp,
    ) -> bool {
        self.native_remove_attack_invisibility(
            runtime,
            target,
            session,
            source,
            now,
            Some(fence),
            stamp,
        )
    }

    fn remove_attack_invisibility_current(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        source: ExactActorRef,
        now: u64,
        stamp: crate::foundation::RuntimeWorkStamp,
    ) -> bool {
        self.native_remove_attack_invisibility(runtime, target, session, source, now, None, stamp)
    }

    fn source_player_health(
        &self,
        runtime: &ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
    ) -> Option<(u32, u32, u64)> {
        if self.is_dead(target)
            || runtime
                .player_control_facts(target, session)
                .ok()?
                .control_loss
                .is_some()
        {
            return None;
        }
        let state = self.get(runtime, target, session)?;
        let v = state.vitals();
        (v.health > 0 && v.health <= v.max_health).then_some((
            v.health,
            v.max_health,
            state.revision(),
        ))
    }
    fn source_player_health_including_dead(
        &self,
        runtime: &ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
    ) -> Option<(u32, u32, u64)> {
        // DATA only. The native event's Combat reader separately proves the
        // actual in-fight hold or rejects other control-loss states.
        runtime.player_control_facts(target, session).ok()?;
        let state = self.get(runtime, target, session)?;
        let vitals = state.vitals();
        (vitals.max_health > 0 && vitals.health <= vitals.max_health).then_some((
            vitals.health,
            vitals.max_health,
            state.revision(),
        ))
    }
    fn apply_attack_damage(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        magnitude: u32,
        occurrence: &str,
        now: crate::foundation::owner_timer::SemanticTimeMicros,
    ) -> Option<crate::player_lethal::PlayerDamageReceipt> {
        self.apply_typed_attack_damage(
            runtime,
            target,
            session,
            magnitude,
            crate::player_lethal::PlayerHitKind::Mitigated,
            occurrence,
            now,
        )
    }
    fn apply_typed_attack_damage(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        magnitude: u32,
        kind: crate::player_lethal::PlayerHitKind,
        occurrence: &str,
        now: crate::foundation::owner_timer::SemanticTimeMicros,
    ) -> Option<crate::player_lethal::PlayerDamageReceipt> {
        self.apply_typed_attack_damage_from(
            runtime,
            target,
            session,
            magnitude,
            kind,
            occurrence,
            now,
            oteryn_protocol_oteryn::analyser::AnalyserDamageSource::None,
        )
    }
    fn apply_source_typed_attack_damage(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        source: ExactActorRef,
        target: ExactActorRef,
        session: GameSessionId,
        magnitude: u32,
        kind: crate::player_lethal::PlayerHitKind,
        occurrence: &str,
        now: crate::foundation::owner_timer::SemanticTimeMicros,
    ) -> Option<crate::player_lethal::PlayerDamageReceipt> {
        self.prune_source_memos(runtime);
        if let Some(previous) = self.source_damage.iter().find(|memo| {
            memo.actor == target && memo.session == session && memo.occurrence == occurrence
        }) {
            return (previous.source_primary == Some((source, magnitude))
                && previous.kind == Some(kind))
            .then_some(previous.receipt);
        }
        // Equipment reflection only queues source death; the same held runtime
        // still retains its exact incarnation and percentage until the cast
        // finishes (equipment_reflection.rs:70-89). HP0 is not removal.
        let adjusted = runtime
            .soul_war_hatred_player_primary(source, magnitude)
            .ok()?;
        let receipt = self.apply_typed_attack_damage_from(
            runtime,
            target,
            session,
            adjusted,
            kind,
            occurrence,
            now,
            oteryn_protocol_oteryn::analyser::AnalyserDamageSource::Creature(None),
        )?;
        let memo = self.source_damage.iter_mut().find(|memo| {
            memo.actor == target && memo.session == session && memo.occurrence == occurrence
        })?;
        memo.source_primary = Some((source, magnitude));
        Some(receipt)
    }
    fn apply_source_player_heal(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        magnitude: u32,
        occurrence: &str,
        now: crate::foundation::owner_timer::SemanticTimeMicros,
    ) -> Option<crate::player_lethal::PlayerHealReceipt> {
        use crate::player_lethal::PlayerHealReceipt;
        if self.has_pending_spell_commit(target, session)
            || runtime.assert_actor_spell_unreserved(target).is_err()
        {
            return None;
        }
        if !self
            .get(runtime, target, session)?
            .owned_conditions()
            .accepts_time(now.get())
        {
            return None;
        }
        let (health, max_health, _) = self.source_player_health(runtime, target, session)?;
        let text = Self::source_occurrence_text(occurrence)?;
        self.prune_source_memos(runtime);
        let old = self
            .source_heal
            .iter()
            .position(|m| m.actor == target && m.session == session);
        if let Some(i) = old {
            let m = &self.source_heal[i];
            if m.occurrence == occurrence {
                return (m.magnitude == magnitude).then_some(m.receipt);
            }
        }
        if old.is_none() {
            self.source_heal.try_reserve(1).ok()?;
        }
        // Reuse current main's cap/revision/no-op semantics; no duplicate health formula or cooldown.
        let (applied, vitals_revision) =
            self.apply_health_credit(runtime, target, session, u64::from(magnitude))?;
        let receipt = PlayerHealReceipt {
            applied,
            health_before: health,
            health_after: health + applied,
            max_health,
            vitals_revision,
        };
        let memo = NativeSourceMemo {
            source_primary: None,
            actor: target,
            session,
            occurrence: text,
            magnitude,
            kind: None,
            receipt,
        };
        if let Some(i) = old {
            self.source_heal[i] = memo
        } else {
            self.source_heal.push(memo)
        }
        Some(receipt)
    }
    fn apply_attack_mana_drain(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        magnitude: u32,
        occurrence: &str,
        now: crate::foundation::owner_timer::SemanticTimeMicros,
    ) -> Option<crate::player_lethal::PlayerManaDrainReceipt> {
        use crate::player_lethal::PlayerManaDrainReceipt;
        if self.has_pending_spell_commit(target, session)
            || runtime.assert_actor_spell_unreserved(target).is_err()
        {
            return None;
        }
        if magnitude == 0
            || self.is_dead(target)
            || runtime
                .player_control_facts(target, session)
                .ok()?
                .control_loss
                .is_some()
        {
            return None;
        }
        if !self
            .get(runtime, target, session)?
            .owned_conditions()
            .accepts_time(now.get())
        {
            return None;
        }
        let text = Self::source_occurrence_text(occurrence)?;
        self.prune_source_memos(runtime);
        let old = self
            .source_mana
            .iter()
            .position(|m| m.actor == target && m.session == session);
        if let Some(i) = old {
            let m = &self.source_mana[i];
            if m.occurrence == occurrence {
                return (m.magnitude == magnitude).then_some(m.receipt);
            }
        }
        let current = self.get(runtime, target, session)?;
        let mana_before = current.vitals().mana;
        let resolved = current.after_wheel_mana_drain(magnitude, now.get())?;
        // A qualified resistance or the current mana cap can remove the whole drain.
        // Keep the admitted zero result in the same occurrence ledger without advancing HP/MP.
        let (next, applied) = if resolved == 0 {
            (current.clone(), 0)
        } else {
            current.after_creature_mana_drain(resolved)?
        };
        let receipt = PlayerManaDrainReceipt {
            applied,
            mana_before,
            mana_after: next.vitals().mana,
            vitals_revision: next.revision(),
        };
        if old.is_none() {
            self.source_mana.try_reserve(1).ok()?;
        }
        if applied > 0 && !self.commit(runtime, target, session, next) {
            return None;
        }
        let memo = NativeSourceMemo {
            source_primary: None,
            actor: target,
            session,
            occurrence: text,
            magnitude,
            kind: None,
            receipt,
        };
        if let Some(i) = old {
            self.source_mana[i] = memo
        } else {
            self.source_mana.push(memo)
        }
        Some(receipt)
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "actor_spell_source_native_vitals_tests.rs"]
mod source_native_vitals_tests;
pub use crate::monster_combat_lane::native_ticks::{NativeOwnedPlayerTickReceipt, PlayerDeath};
impl ChannelSpellStates {
    /// Independently qualified map/field facts are supplied by the same source owner turn.
    /// Creature provenance is frozen by native source application, never reacquired from a
    /// dead caster. Player/unknown provenance must use the separate actual PvP legality owner.
    #[allow(
        dead_code,
        reason = "Private source-qualified monster owner ABI is native-tested; shipping gameplay loop activation remains a separate integration gate"
    )]
    pub fn tick_source_player_conditions(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        _occurrence: DecisionOccurrenceId,
        facts: oteryn_gameplay_foundation::foundation::condition::TickFacts,
        now: crate::foundation::owner_timer::SemanticTimeMicros,
    ) -> Option<NativeOwnedPlayerTickReceipt> {
        let catalogue = self
            .charm_state(runtime, target, session)
            .map(|_| crate::content::charm_source::CanonicalCharmCatalogue::embedded())
            .transpose()
            .ok()?;
        self.tick_source_player_conditions_with_charms(
            runtime,
            target,
            session,
            facts,
            now,
            catalogue.as_ref().map(|catalogue| {
                catalogue as &dyn oteryn_gameplay_progression::charm_effects::CharmCatalogueRead
            }),
        )
    }

    pub(in crate::gameplay_transport) fn tick_source_player_conditions_with_charms(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        facts: oteryn_gameplay_foundation::foundation::condition::TickFacts,
        now: crate::foundation::owner_timer::SemanticTimeMicros,
        catalogue: Option<&dyn oteryn_gameplay_progression::charm_effects::CharmCatalogueRead>,
    ) -> Option<NativeOwnedPlayerTickReceipt> {
        use oteryn_gameplay_foundation::foundation::condition::COND0_RL_03_DAMAGE_TICKS_PER_SIM_TICK;
        // Without charms, retain the existing batch owner. With charms, each occurrence
        // must publish damage and settle its minors before the next cursor is selected.
        if catalogue.is_none() {
            return self.tick_source_player_condition_step(
                runtime, target, session, facts, now, catalogue,
            );
        }
        let mut ticks = Vec::new();
        ticks
            .try_reserve(COND0_RL_03_DAMAGE_TICKS_PER_SIM_TICK)
            .ok()?;
        let mut receipt = self
            .tick_source_player_condition_step(runtime, target, session, facts, now, catalogue)?;
        ticks.append(&mut receipt.ticks);
        for _ in 1..COND0_RL_03_DAMAGE_TICKS_PER_SIM_TICK {
            if ticks.is_empty() || receipt.death.is_some() {
                break;
            }
            let Some(mut step) = self
                .tick_source_player_condition_step(runtime, target, session, facts, now, catalogue)
            else {
                // Earlier occurrences are already settled; a refused next tick stays due.
                break;
            };
            receipt.revision = step.revision;
            if step.ticks.is_empty() {
                break;
            }
            ticks.append(&mut step.ticks);
            receipt.damage = receipt.damage.checked_add(step.damage)?;
            receipt.death = step.death;
        }
        receipt.ticks = ticks;
        Some(receipt)
    }

    fn tick_source_player_condition_step(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        facts: oteryn_gameplay_foundation::foundation::condition::TickFacts,
        now: crate::foundation::owner_timer::SemanticTimeMicros,
        catalogue: Option<&dyn oteryn_gameplay_progression::charm_effects::CharmCatalogueRead>,
    ) -> Option<NativeOwnedPlayerTickReceipt> {
        use oteryn_gameplay_foundation::foundation::condition::{ConditionSourceKind, TickKind};
        if self.is_dead(target)
            || self.has_pending_spell_commit(target, session)
            || runtime.assert_actor_spell_unreserved(target).is_err()
            || runtime
                .player_control_facts(target, session)
                .ok()?
                .control_loss
                .is_some()
        {
            return None;
        }
        let before = self.get(runtime, target, session)?;
        if before.vitals().health == 0 || !before.owned_conditions().accepts_time(now.get()) {
            return None;
        }
        let mut next = before.clone();
        let ticks = if catalogue.is_some() {
            next.source_take_next_due(now.get(), facts)
                .into_iter()
                .collect()
        } else {
            next.source_take_due(now.get(), facts)
        };
        let mut analyser_facts = Vec::new();
        let mut damage = 0u32;
        let mut public_cause = None;
        let root = GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
        let mut reflections: Vec<(ExactActorRef, u32)> = Vec::new();
        let mut minor = None;
        let mut minor_outcomes = Vec::new();

        for tick in &ticks {
            if next.vitals().health == 0 {
                break;
            }
            match tick.kind {
                TickKind::Damage {
                    amount,
                    element,
                    refused: false,
                } => {
                    // PAR-M10: environment drown has no source actor; it is dealt like a
                    // creature hit.
                    if !tick.provenance.is_unattributed() && !tick.provenance.is_self_inflicted() && !crate::gameplay_transport::paced_movement::underwater_drown::is_environment_drown(
                        &tick.provenance,
                    ) && !super::quest_tool_use::corpse_transform::is_corpse_damage(&tick.provenance)
                    && !super::encounter_phases::is_curse(&tick.provenance)
                    && (tick.provenance.source_kind != ConditionSourceKind::Creature
                        || !tick
                            .provenance
                            .source
                            .as_deref()
                            .is_some_and(|s| s.starts_with("creature:")))
                    {
                        return None;
                    }
                    let amount = self.elite_condition_damage(
                        runtime,
                        target,
                        session,
                        &tick.provenance,
                        amount,
                    );
                    let source = catalogue.and_then(|_| {
                        let label = tick.provenance.source.as_deref()?;
                        let field = crate::durability::spell_items_abi::DurableCreatureFieldOrigin::from_condition_source(label);
                        match &field {
                            Some(field) => runtime.placed_actor_named(field.actor_placement).filter(|actor| {
                                actor.actor_local_generation() == field.actor_generation
                                    && actor.scope_generation().get() == field.source_scope_generation
                                    && field.content_digest == runtime.content_pin().server_artifact_digest()
                            }),
                            None => super::task_board::bounty_talisman::placement_label(label)
                                .and_then(|identity| runtime.placed_actor_named(identity)),
                        }
                    });
                    let source = source.filter(|source| {
                        runtime.companion_snapshot(*source).is_ok_and(|snapshot| {
                            snapshot.health > 0
                                && snapshot.state.master.is_none()
                                && !snapshot.state.policy.is_familiar
                        })
                    });
                    // The frozen instance sequence and due time identify this tick, even
                    // when a caller retries with another pass ID or assignment selection.
                    let text = format!(
                        "condition:{}:{}:{}:{}",
                        hex(&target.placement_identity()),
                        tick.sequence,
                        tick.due,
                        tick.provenance.definition_key
                    );
                    if let (Some(source), Some(catalogue)) = (source, catalogue) {
                        let digest = Sha256::new()
                            .chain_update(b"oteryn.charm.source.v1")
                            .chain_update(text.as_bytes())
                            .finalize();
                        let mut identity = [0; 16];
                        identity.copy_from_slice(&digest[..16]);
                        let occurrence = DecisionOccurrenceId::from_bytes(identity);
                        let snapshot = runtime.companion_snapshot(source).ok()?;
                        if super::attack::charm_combat::evaluate(self, runtime, catalogue, target, session,
                            &snapshot.state.policy.definition_key, &root, occurrence,
                            oteryn_gameplay_progression::charm_effects::CharmHookEvent::IncomingCreatureAttack)
                            .iter().any(|outcome| matches!(super::attack::charm_combat::effect(outcome),
                                Some(oteryn_gameplay_progression::charm_effects::CharmEffectOutcome::DodgeAttack))) {
                            continue;
                        }
                    }
                    let (successor, hit, gate) =
                        crate::spell::actor_conditions::stage_typed_hit_with_gate(
                            runtime,
                            target,
                            &next,
                            amount,
                            crate::player_lethal::PlayerHitKind::from_dot(element),
                            now.get(),
                        )
                        .ok()?;
                    if gate > 0
                        && let (Some(source), Some(catalogue)) = (source, catalogue)
                        && let Some((identity, race, reflected)) =
                            super::attack::charm_combat::prepare_incoming(
                                self, runtime, catalogue, &root, source, target, session, amount,
                                &text, None,
                            )
                    {
                        if reflected > 0 {
                            reflections.try_reserve(1).ok()?;
                            reflections.push((source, reflected));
                        }
                        // Select defensive minors only after the native owner has staged
                        // this reflection, using its reduced successor HP.
                        minor = Some((source, identity, race, amount));
                    }
                    if let Some(value) = std::num::NonZeroU32::new(hit.applied) {
                        analyser_facts.push(oteryn_protocol_oteryn::analyser::AnalyserFact::DamageInput {
                            value, element: super::analyser::element(crate::player_lethal::PlayerHitKind::from_dot(element)),
                            source: if tick.provenance.source_kind == ConditionSourceKind::Creature {
                                oteryn_protocol_oteryn::analyser::AnalyserDamageSource::Creature(None)
                            } else { oteryn_protocol_oteryn::analyser::AnalyserDamageSource::None },
                        });
                    }
                    damage = damage.checked_add(hit.applied)?;
                    next = successor;
                }
                // Food duration is consumed here; source selection already stepped its clock.
                TickKind::Regeneration {
                    key: oteryn_gameplay_domain::domain::condition::ConflictKey::FoodRegeneration,
                    ..
                }
                | TickKind::Damage { refused: true, .. }
                | TickKind::Regeneration {
                    suppressed: true, ..
                } => {}
                TickKind::SpellRegeneration {
                    health_gain,
                    mana_gain,
                    suppressed,
                } => {
                    if !suppressed {
                        let (successor, _) = next.after_health_gain(u64::from(health_gain))?;
                        next = successor;
                        let (successor, _) = next.after_mana_gain(u64::from(mana_gain))?;
                        next = successor;
                    }
                }
                TickKind::Regeneration {
                    suppressed: false, ..
                } => return None,
                // CONDITIONS-0 §3.5: the creature provenance of `Damage`; the mana shield never
                // absorbs agony. NIGHT-W1 #1 permits agony in protection zones too.
                TickKind::Agony { amount, refused } => {
                    if !refused {
                        if !tick.provenance.is_unattributed()
                            && !tick.provenance.is_self_inflicted()
                            && (tick.provenance.source_kind != ConditionSourceKind::Creature
                                || !tick
                                    .provenance
                                    .source
                                    .as_deref()
                                    .is_some_and(|s| s.starts_with("creature:")))
                        {
                            return None;
                        }
                        let amount = self.elite_condition_damage(
                            runtime,
                            target,
                            session,
                            &tick.provenance,
                            amount,
                        );
                        let (successor, hit) = crate::spell::actor_conditions::stage_agony_hit(
                            &next,
                            amount,
                            now.get(),
                        )
                        .ok()?;
                        if let Some(value) = std::num::NonZeroU32::new(hit.applied) {
                            analyser_facts.push(oteryn_protocol_oteryn::analyser::AnalyserFact::DamageInput {
                                value,
                                element: oteryn_protocol_oteryn::damage_element::DamageElement::Untyped,
                                source: if tick.provenance.source_kind == ConditionSourceKind::Creature {
                                    oteryn_protocol_oteryn::analyser::AnalyserDamageSource::Creature(None)
                                } else { oteryn_protocol_oteryn::analyser::AnalyserDamageSource::None },
                            });
                        }
                        damage = damage.checked_add(hit.applied)?;
                        next = successor;
                    }
                }
            }
            if next.vitals().health == 0 {
                public_cause = crate::durability::character_death::PublicDeathCause::from_condition(
                    &tick.provenance,
                );
            }
        }
        let changed = next != *before;
        let revision = if changed {
            before.revision().checked_add(1)?
        } else {
            before.revision()
        };
        next.source_set_batch_revision(revision);
        let death = if next.vitals().health == 0 {
            let cell = runtime.read_actor_position(target).ok()?.position();
            self.deaths.try_reserve(1).ok()?;
            Some(PlayerDeath {
                public_cause,
                occurrence: (self.mint_death)()?,
                cell,
            })
        } else {
            None
        };
        self.equipment_reflection_kills
            .try_reserve(reflections.len())
            .ok()?;
        let principal = if reflections.is_empty() {
            None
        } else {
            let lease = runtime.bound_attacker_lease(target, session).ok()?;
            Some(crate::combat::CapturedRewardPrincipal {
                character: lease.character_id(),
                lease_generation: lease.generation(),
                actor: target,
                session,
            })
        };
        let mut reflected = Vec::new();
        reflected.try_reserve(reflections.len()).ok()?;
        runtime
            .commit_source_damage_batch_with_vitals(
                &reflections,
                target,
                session,
                b"charm-parry-condition-ticks",
                revision,
                now.get(),
                |runtime, results| {
                    if let (Some((source, identity, race, amount)), Some(catalogue)) =
                        (&minor, catalogue)
                    {
                        let alive = results.first().map_or_else(
                            || {
                                runtime
                                    .companion_snapshot(*source)
                                    .is_ok_and(|snapshot| snapshot.health > 0)
                            },
                            |result| result.health_after > 0,
                        );
                        minor_outcomes = super::attack::charm_combat::evaluate_incoming_category(
                            self,
                            runtime,
                            catalogue,
                            &root,
                            target,
                            session,
                            race,
                            *identity,
                            *amount,
                            oteryn_gameplay_progression::charm_effects::CharmCategory::Minor,
                            alive,
                        );
                    }
                    if changed && !self.commit(runtime, target, session, next) {
                        return None;
                    }
                    reflected.extend_from_slice(results);
                    Some(())
                },
            )
            .ok()??;
        for ((source, _), result) in reflections.iter().zip(reflected) {
            if result.applied {
                self.analyser.charm_impact(
                    runtime,
                    target,
                    session,
                    super::analyser::CharmImpact {
                        target: *source,
                        result,
                        element: oteryn_gameplay_progression::charm_effects::CharmElement::Physical,
                        key: super::attack::charm_combat::PARRY_KEY,
                    },
                );
                if result.health_after == 0
                    && let Some(principal) = &principal
                {
                    self.equipment_reflection_kills
                        .push((*source, *principal, now.get()));
                }
            }
        }
        if let Some((source, identity, _, _)) = minor {
            super::attack::charm_combat::apply_incoming_minor(
                self,
                runtime,
                &root,
                source,
                target,
                session,
                identity,
                now.get(),
                &minor_outcomes,
            );
        }
        for fact in analyser_facts {
            self.analyser.push(target, session, fact);
        }
        if let Some(death) = death {
            self.deaths.push((target, session, death));
        }
        Some(NativeOwnedPlayerTickReceipt {
            ticks,
            revision: self.get(runtime, target, session)?.revision(),
            damage,
            death,
        })
    }
}
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "actor_spell_owned_source_tick_tests.rs"]
mod owned_source_tick_tests;

#[cfg(test)]
impl ChannelSpellStates {
    /// Component fixture seam inside the real owner: exact live creature provenance,
    /// native Player condition staging and existing session-checked CAS publication.
    /// This creates no production grant or mutable PlayerSpellState accessor.
    pub fn install_owned_source_condition_fixture(
        &mut self,
        runtime: &ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        caster: ExactActorRef,
        definitions: &[crate::foundation::ConditionDefinition],
        facts: &crate::foundation::ApplicationFacts<'_>,
    ) -> bool {
        if !runtime.contains_live_creature(caster)
            || runtime.player_control_facts(target, session).is_err()
            || self.has_pending_spell_commit(target, session)
            || runtime.assert_actor_spell_unreserved(target).is_err()
        {
            return false;
        }
        let Some(before) = self.get(runtime, target, session) else {
            return false;
        };
        let source = format!(
            "creature:{}",
            caster
                .placement_identity()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        );
        let historical =
            native_public_death_cause(runtime, caster).and_then(|cause| cause.historical_source());
        let Some(next) = before.stage_source_player_conditions_with_history(
            source,
            definitions,
            &[],
            facts,
            historical.as_ref(),
        ) else {
            return false;
        };
        self.commit(runtime, target, session, next)
    }
    /// Read-only copy of the actual canonical Player condition store for fixture assertions.
    pub fn owned_source_condition_fixture_snapshot(
        &self,
        runtime: &ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
    ) -> Option<oteryn_gameplay_foundation::foundation::condition::ConditionStore<String>> {
        Some(
            self.get(runtime, target, session)?
                .owned_conditions()
                .clone(),
        )
    }
}

impl ChannelSpellStates {
    /// Same locked Channel turn reads the canonical live attacker owner and
    /// commits Creature HP+store together. No player slot condition fallback.
    pub fn tick_source_creature_conditions(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        facts: crate::foundation::TickFacts,
        now: crate::foundation::owner_timer::SemanticTimeMicros,
    ) -> Result<
        crate::foundation::CreaturePeriodicReceipt,
        oteryn_gameplay_domain::domain::carrier_values::CarrierError,
    > {
        self.tick_source_creature_conditions_with_health_observations(
            runtime,
            target,
            facts,
            now,
            &[],
        )
    }

    pub fn tick_source_creature_conditions_with_health_observations(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        target: ExactActorRef,
        facts: crate::foundation::TickFacts,
        now: crate::foundation::owner_timer::SemanticTimeMicros,
        observations: &[oteryn_gameplay_entities::NativeHealthChangeObservation],
    ) -> Result<
        crate::foundation::CreaturePeriodicReceipt,
        oteryn_gameplay_domain::domain::carrier_values::CarrierError,
    > {
        let mut receipt = crate::foundation::CreaturePeriodicReceipt {
            impacts: Vec::new(),
            actor: target,
            health_before: runtime.companion_snapshot(target)?.health,
            health_after: 0,
            ticks: Vec::new(),
        };
        loop {
            let mut lookup = |r: &ChannelRuntimeV1, source: ExactActorRef, at: u64| {
                if !r.borrow_exact_actor_lookup().contains(source) {
                    return Ok(None);
                }
                let position = r.read_actor_position(source)?;
                if position.context() != r.pinned_movement_context() {
                    return Err(oteryn_gameplay_domain::domain::carrier_values::CarrierError::PositionContextMismatch);
                }
                let Some((_, session, state)) = self.actors.iter().find(|(a, _, _)| *a == source)
                else {
                    // An extant live actor with no canonical state is UNKNOWN, not
                    // a positive no-attacker fact. A retired exact generation is absent.
                    return Err(
                        oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict,
                    );
                };
                let current = r.player_control_facts(source, *session)?;
                if current.control_loss.is_some()
                    || self.is_dead(source)
                    || state.vitals().health == 0
                {
                    return Ok(None);
                }
                if !state.owned_conditions().accepts_time(at) {
                    return Err(
                        oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict,
                    );
                }
                if self.has_pending_spell_commit(source, *session) {
                    return Err(
                        oteryn_gameplay_domain::domain::carrier_values::CarrierError::PlanConflict,
                    );
                }
                r.assert_actor_spell_unreserved(source)?;
                use oteryn_gameplay_domain::domain::condition::ConditionValues;
                let percent = match state.owned_conditions().attributes_at(at) {
                    Some(ConditionValues::Attributes {
                        damage_dealt_percent,
                        ..
                    }) => damage_dealt_percent,
                    _ => 100,
                };
                let elite = r.companion_snapshot(target).is_ok_and(|victim| {
                    self.elite_bounty(r, source, *session, &victim.state.policy.definition_key)
                });
                Ok(Some(if elite {
                    elite_bounty::outgoing(percent)
                } else {
                    percent
                }))
            };
            let tick = match runtime.apply_next_creature_periodic_tick(
                target,
                now.get(),
                facts,
                &mut lookup,
                observations,
            ) {
                Ok(tick) => tick,
                // Earlier ticks and their recoil have already committed.
                Err(_) if !receipt.ticks.is_empty() => break,
                Err(error) => return Err(error),
            };
            for impact in &tick.impacts {
                // The damage of a player's creature counts for its master.
                let source = impact.source.map(|source| {
                    runtime
                        .companion_snapshot_including_dead(source)
                        .ok()
                        .and_then(|creature| creature.state.master)
                        .map_or(source, |master| master.actor)
                });
                if let Some(source) = source
                    && let Some((_, session, _)) = self.actors.iter().find(|(actor, session, _)| {
                        *actor == source && runtime.bound_attacker_lease(*actor, *session).is_ok()
                    })
                {
                    let session = *session;
                    self.analyser.impact_amount(
                        source,
                        session,
                        impact.damage,
                        Some(impact.element.map_or(
                            oteryn_protocol_oteryn::damage_element::DamageElement::Untyped,
                            |element| {
                                super::analyser::element(
                                    crate::player_lethal::PlayerHitKind::from_dot(element),
                                )
                            },
                        )),
                    );
                    if impact.player_post_block_damage > 0
                        && let Some(element) = impact.element
                        && let Some((element, _)) =
                            super::monster_reflection::element(match element {
                                crate::foundation::DotElement::Drown => {
                                    crate::player_lethal::PlayerHitKind::Drowning
                                }
                                other => crate::player_lethal::PlayerHitKind::from_dot(other),
                            })
                        && let Some(state) = self.get(runtime, source, session)
                        && let Ok(reflector) = runtime.companion_snapshot_including_dead(target)
                        && let Some(reflection) =
                            super::monster_reflection::MonsterReflection::prepare(
                                runtime,
                                target,
                                reflector.state.policy.definition_key.as_bytes(),
                                [(impact.player_post_block_damage, element), (0, "")],
                                state.vitals().max_health,
                            )
                    {
                        reflection.apply(
                            runtime,
                            self,
                            (source, session),
                            &reflector.state.policy.definition_key,
                            now,
                        );
                    }
                }
            }
            receipt.health_after = tick.health_after;
            let finished = tick.ticks.is_empty() || tick.health_after == 0;
            // Each single-tick receipt numbers its ticks from zero; rebase the
            // impacts onto the aggregated tick list.
            let base = receipt.ticks.len();
            receipt.ticks.extend(tick.ticks);
            receipt
                .impacts
                .extend(tick.impacts.into_iter().map(|mut impact| {
                    impact.tick_index += base;
                    impact
                }));
            if finished {
                break;
            }
        }
        Ok(receipt)
    }
}
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "actor_spell_source_creature_dot_owner_tests.rs"]
mod source_creature_dot_owner_tests;

#[derive(Debug, Clone, Copy)]
pub(in crate::gameplay_transport) enum NonPlayerFieldOrigin {
    Creature,
    Environment,
}

#[derive(Debug)]
pub(in crate::gameplay_transport) struct NonPlayerFieldContact {
    pub(in crate::gameplay_transport) origin: NonPlayerFieldOrigin,
    pub(in crate::gameplay_transport) source: String,
    pub(in crate::gameplay_transport) definition:
        oteryn_gameplay_foundation::foundation::condition::ConditionDefinition,
    pub(in crate::gameplay_transport) element:
        Option<oteryn_gameplay_domain::domain::condition::DotElement>,
    pub(in crate::gameplay_transport) content: [u8; 32],
}
pub(in crate::gameplay_transport) struct PreparedNonPlayerFieldContact {
    index: usize,
    next: PlayerSpellState,
    changed: bool,
    death: Option<PlayerDeathOccurrence>,
    origin: NonPlayerFieldOrigin,
}

impl ChannelSpellStates {
    /// Real STEP and field initial HP/DOT are staged before movement. This is an
    /// owner method, not a callback that can mutate the stores during preflight.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::gameplay_transport) fn step_with_non_player_field_contact(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        cells: &crate::content::NativeEntryMovementCells,
        actor: ExactActorRef,
        session: GameSessionId,
        now_us: u64,
        direction: crate::movement::CardinalStep,
        blocking: &dyn crate::map::floor::CellBlocker,
        equipment_delta: Option<i32>,
        proof: Option<crate::movement::source_floor_change::SourceStepProof<'_>>,
        contact: Option<NonPlayerFieldContact>,
        commit_now: &dyn Fn() -> u64,
    ) -> actor_movement::StepInChannel {
        if self.has_pending_spell_commit(actor, session) || self.is_dead(actor) {
            return Err(crate::movement::MovementError::NotQualified);
        }
        let Some(contact) = contact else {
            return actor_movement::step_in_channel_with_source_step(
                runtime,
                self,
                cells,
                actor,
                session,
                now_us,
                direction,
                blocking,
                equipment_delta,
                proof,
                commit_now,
            );
        };
        let expected = runtime
            .read_actor_position(actor)
            .map_err(crate::movement::MovementError::Actor)?;
        let destination = if let Some(proof) = proof.as_ref() {
            if !proof.matches_request(actor, session, direction) || proof.expected() != expected {
                return Err(crate::movement::MovementError::NotQualified);
            }
            proof.validate_current(runtime)?;
            proof.destination()
        } else {
            field_step_ingress::destination(
                runtime, cells, actor, session, expected, direction, blocking,
            )?
        };
        let field = self.prepare_non_player_field_contact(
            runtime,
            actor,
            session,
            now_us,
            destination,
            contact,
        )?;
        // Existing movement computes speed/ground/duration/current proof before
        // committing its one physical position and any movement exhaust.
        let result = actor_movement::step_in_channel_with_source_step(
            runtime,
            self,
            cells,
            actor,
            session,
            now_us,
            direction,
            blocking,
            equipment_delta,
            proof,
            commit_now,
        )?;
        self.publish_non_player_field_contact(runtime, actor, session, result.0.position(), field);
        Ok(result)
    }

    pub(in crate::gameplay_transport) fn publish_non_player_field_contact(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        destination: crate::foundation::MovementLocalPosition,
        field: PreparedNonPlayerFieldContact,
    ) {
        let PreparedNonPlayerFieldContact {
            index,
            mut next,
            changed,
            death,
            origin,
        } = field;
        if changed {
            // The committed step may have started movement exhaust in the same cooldown
            // owner. Preserve it when publishing the staged field contact.
            if death.is_none() {
                let key = oteryn_gameplay_spell_rules::cast::STAIRHOP_COOLDOWN_KEY;
                if let Some(deadline) = self.actors[index].2.cooldowns.group_ready_at(key) {
                    next.cooldowns.groups.insert(key.into(), deadline);
                }
            }
            let before = std::mem::replace(&mut self.actors[index].2, next);
            self.committed_cooldowns(
                runtime,
                actor,
                session,
                &before,
                &self.actors[index].2,
                None,
            );
        }
        if let Some(occurrence) = death {
            self.deaths.push((
                actor,
                session,
                PlayerDeath {
                    public_cause: matches!(origin, NonPlayerFieldOrigin::Creature).then_some(
                        crate::durability::character_death::PublicDeathCause::UnidentifiedCreature,
                    ),
                    occurrence,
                    cell: destination,
                },
            ));
        }
    }
}

impl ChannelSpellStates {
    pub(in crate::gameplay_transport) fn source_hit_is_replay(
        &self,
        target: ExactActorRef,
        session: GameSessionId,
        occurrence: &str,
    ) -> bool {
        self.source_damage
            .iter()
            .any(|m| m.actor == target && m.session == session && m.occurrence == occurrence)
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "existing damage owner inputs plus advisory source"
    )]
    pub(in crate::gameplay_transport) fn apply_typed_attack_damage_from(
        &mut self,
        runtime: &ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        magnitude: u32,
        kind: crate::player_lethal::PlayerHitKind,
        occurrence: &str,
        now: crate::foundation::owner_timer::SemanticTimeMicros,
        analyser_source: impl Into<super::analyser::HitSource>,
    ) -> Option<crate::player_lethal::PlayerDamageReceipt> {
        use crate::player_lethal::{PlayerDamageReceipt, PlayerLethalReceipt};
        if magnitude == 0
            || runtime
                .player_control_facts(target, session)
                .ok()?
                .control_loss
                .is_some()
        {
            return None;
        }
        if self
            .source_secondary_memos
            .iter()
            .any(|m| m.actor == target && m.session == session && m.occurrence == occurrence)
            && !self
                .source_damage
                .iter()
                .any(|m| m.actor == target && m.session == session && m.occurrence == occurrence)
        {
            return None;
        }
        let text = Self::source_occurrence_text(occurrence)?;
        self.prune_source_memos(runtime);
        let old = self
            .source_damage
            .iter()
            .position(|m| m.actor == target && m.session == session);
        if let Some(i) = old {
            let m = &self.source_damage[i];
            if m.occurrence == occurrence {
                return (m.magnitude == magnitude && m.kind == Some(kind)).then_some(m.receipt);
            }
        }
        if self.is_dead(target) {
            return None;
        }
        // Position/allocation failures precede native HP. Existing native owner rechecks position,
        // reserves and mints its one PlayerDeathOccurrence before its own compare-commit.
        let position = runtime.read_actor_position(target).ok()?.position();
        if old.is_none() {
            self.source_damage.try_reserve(1).ok()?;
        }
        let hit = self.apply_creature_damage_kind_inner(
            runtime,
            target,
            session,
            magnitude,
            kind,
            now,
            analyser_source,
            PlayerHitOrigin::Source(occurrence),
            None,
        )?;
        // PREY-DIFF: the composite source boundary records the race-qualified activity;
        // this lower-level method also serves source-less condition damage.
        let death = hit.death.map(|bytes| {
            PlayerLethalReceipt::from_native_commit(
                runtime,
                target,
                session,
                hit.vitals_revision,
                bytes,
                position,
            )
        });
        let receipt = PlayerDamageReceipt {
            applied: hit.damage.applied,
            health_after: hit.damage.health_after,
            vitals_revision: hit.vitals_revision,
            death,
        };
        let memo = NativeSourceMemo {
            source_primary: None,
            actor: target,
            session,
            occurrence: text,
            magnitude,
            kind: Some(kind),
            receipt,
        };
        if let Some(i) = old {
            self.source_damage[i] = memo
        } else {
            self.source_damage.push(memo)
        }
        Some(receipt)
    }
}

/// The current creature slot owns its content identity and historical display.
/// No analyser race/sprite id or source label is an identity substitute.
pub(in crate::gameplay_transport) fn native_public_death_cause(
    runtime: &ChannelRuntimeV1,
    source: ExactActorRef,
) -> Option<crate::durability::character_death::PublicDeathCause> {
    let source = runtime.companion_snapshot(source).ok()?;
    public_death_cause_for_creature(runtime, &source)
}

pub(super) fn public_death_cause_for_creature(
    runtime: &ChannelRuntimeV1,
    source: &oteryn_gameplay_entities::CompanionSnapshot,
) -> Option<crate::durability::character_death::PublicDeathCause> {
    if let Some(master) = source.state.master {
        // Donor death.lua resolves player-owned summons to their master. Preserve
        // classified PvP/privacy: never publish a summon as an anonymous PvE killer.
        runtime
            .player_control_facts(master.actor, master.session)
            .ok()?;
        return Some(
            crate::durability::character_death::PublicDeathCause::PlayerSession {
                game_session_id: *master.session.as_bytes(),
            },
        );
    }
    Some(
        crate::durability::character_death::PublicDeathCause::native_creature(
            &source.state.policy.definition_key,
            &source.state.policy.display_name,
        ),
    )
}
impl ChannelSpellStates {
    pub(in crate::gameplay_transport) fn capture_native_death_cause(
        &mut self,
        runtime: &ChannelRuntimeV1,
        target: ExactActorRef,
        session: GameSessionId,
        source: ExactActorRef,
    ) {
        if let Some((_, _, death)) = self
            .deaths
            .iter_mut()
            .rev()
            .find(|(actor, held, _)| *actor == target && *held == session)
        {
            death.public_cause = native_public_death_cause(runtime, source);
        }
    }
}

mod drome_modifiers;
pub(in crate::gameplay_transport) use drome_modifiers::DromeHealthLoss;
