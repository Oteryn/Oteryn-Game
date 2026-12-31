//! Bounded world effects. The Quest writer owns durable outfit grants; Channel owns projections.
use super::*;

crate::quest::native_facts::objects::facts!("world-callbacks-effects.json",
    tide_veil: &'static str => text,
    whisper_reed: &'static str => text,
    veil_sample: &'static str => text,
    reed_sample: &'static str => text,
    shards_quest: &'static str => text,
    sample_knife: &'static str => text,
    alternative_knives: [&'static str; 2] => texts,
    veil_appearance: u16 => u16,
    reed_appearance: u16 => u16,
    sample_count: u16 => u16,
    knife_count: u16 => u16,
    merchant_count: usize => usize,
    coin_count: u16 => u16,
    net_count: u16 => u16,
    garlic_offerings: usize => usize,
    garlic: &'static str => text,
    garlic_count: u16 => u16,
    technomancer_count: usize => usize,
    placed_net: u16 => u16,
    merchant_reset_ms: u32 => u32,
    merchant: &'static str => text,
    technomancer_lever: &'static str => text,
    quest_prefix: &'static str => text,
    charge_prefix: &'static str => text,
    charge_tool: &'static str => text,
    keeper_prefix: &'static str => text,
    merchant_mission: &'static str => text,
    corpse_track: &'static str => text,
    coin: &'static str => text,
    trap_track: &'static str => text,
    net: &'static str => text,
    secret_service: &'static str => text,
    corpse_appearance: u16 => u16,
    trap_target: u16 => u16,
    mission_stage: i64 => i64,
    corpse_bounds: [i64; 3] => stages,
    corpse_increment: i64 => i64,
    wave_bounds: [i64; 3] => stages,
    trap_bounds: [i64; 3] => stages,
    trap_increment: i64 => i64,
    technomancer_position: Position => position,
    lever_appearances: [u16; 2] => ids,
);

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Facing {
    North,
    East,
    South,
    West,
}

/// A creature owned by a single committed native Use, with Channel-local expiry.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TransientSpawn {
    pub creature: String,
    pub direction: Facing,
    pub lifetime_ms: u32,
}

impl TransientSpawn {
    pub fn position(&self, source: Position) -> Option<Position> {
        let (x, y) = match self.direction {
            Facing::North => (source.x, source.y.checked_sub(1)?),
            Facing::East => (source.x.checked_add(1)?, source.y),
            Facing::South => (source.x, source.y.checked_add(1)?),
            Facing::West => (source.x.checked_sub(1)?, source.y),
        };
        Some(Position { x, y, ..source })
    }

    fn valid(&self, callback: &Callback) -> bool {
        let effects = &callback.effects;
        callback.actor_kind == ActorKind::Player
            && callback.trigger == Trigger::Use
            && callback.requires_world_admission
            && !callback.reversible
            && !callback.opening_only
            && callback
                .selector
                .native
                .as_ref()
                .is_some_and(|source| self.position(source.position).is_some())
            && callback.selector.position_aliases.is_empty()
            && callback.selector.position.is_none()
            && callback.selector.ordinal.is_none()
            && callback.selector.unique.is_none()
            && callback.selector.action.is_none()
            && callback.selector.appearance.is_none()
            && callback.storage.iter().any(|state| {
                !state.preserve
                    && !state.read_only
                    && !state.increment
                    && !state.at_least
                    && state.add.is_none()
                    && state.set_if.is_none()
                    && !(state.minimum..=state.maximum).contains(&state.set)
            })
            && callback.passages.is_empty()
            && callback.lever.is_none()
            && callback.teleport.is_none()
            && callback.remote_teleport.is_none()
            && effects.encounter.is_none()
            && effects.scene.is_none()
            && effects.portals.is_none()
            && effects.party_transfer.is_none()
            && effects.transform.is_none()
            && effects.place_item.is_none()
            && effects.item_presence.is_none()
            && effects.item_cycle.is_none()
            && effects.target_transform.is_none()
            && effects.reset_after_ms.is_none()
            && self.creature.starts_with("oteryn:creature.")
            && super::super::valid_quest_key(&self.creature)
            && (1..=60_000).contains(&self.lifetime_ms)
    }
}

/// A once-only earned mount through the existing account appearance owner.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MountReward {
    pub mount: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub achievement: Option<String>,
}

impl MountReward {
    pub fn grant_key(&self) -> String {
        super::super::reward_callbacks::mount_grant_key(&self.mount)
    }
}

/// Periodically expose the authored USE target using the Channel's tile timer.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct StartupTransform {
    /// The map epoch owns both the draw and expiry. Personal use leaves the tile intact.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub server_save: bool,
    pub dormant: u16,
    pub active: u16,
    pub interval_ms: u32,
    pub one_in: u16,
    pub active_intervals: [u16; 2],
    pub effect: u16,
}

impl StartupTransform {
    pub fn active_duration_us(self, draw: u64) -> Option<u64> {
        let odds = u64::from(self.one_in);
        let [minimum, maximum] = self.active_intervals.map(u64::from);
        if odds == 0 || minimum > maximum || !draw.is_multiple_of(odds) {
            return None;
        }
        let intervals = minimum + (draw / odds) % (maximum - minimum + 1);
        Some(u64::from(self.interval_ms) * 1_000 * intervals)
    }

    pub(super) fn valid(self, callback: &Callback) -> bool {
        let [minimum, maximum] = self.active_intervals;
        (!self.server_save || self.active_intervals == [1, 1])
            && self.dormant != 0
            && self.active != 0
            && self.dormant != self.active
            && (1_000..=86_400_000).contains(&self.interval_ms)
            && self.one_in != 0
            && (1..=24).contains(&minimum)
            && (minimum..=24).contains(&maximum)
            && callback.trigger == Trigger::Use
            && callback.requires_world_admission
            && callback
                .selector
                .native
                .as_ref()
                .is_some_and(|native| [self.dormant, self.active].contains(&native.appearance))
            && callback.item_on_target.as_ref().is_some_and(|tool| {
                tool.selected_instance && tool.target_replacement == Some(self.dormant)
            })
    }
}

/// A source-authored, nonportable object distinct from the interaction target.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TargetTransform {
    pub position: Position,
    pub from: u16,
    pub to: u16,
    pub reset_after_ms: u32,
}

/// Cutting either Marapur sample retains the selected knife.
fn retains_marapur_knife(
    callback: &Callback,
    reward: &super::super::reward_callbacks::ItemReward,
) -> bool {
    let (appearance, sample) = match callback.key.as_str() {
        key if key == FACTS.tide_veil => (FACTS.veil_appearance, FACTS.veil_sample),
        key if key == FACTS.whisper_reed => (FACTS.reed_appearance, FACTS.reed_sample),
        _ => return false,
    };
    callback.quest == FACTS.shards_quest
        && callback.requires_world_admission
        && callback
            .selector
            .native
            .as_ref()
            .is_some_and(|target| target.appearance == appearance)
        && reward.item == sample
        && reward.count == FACTS.sample_count
        && reward.additional.is_empty()
        && callback.item_on_target.as_ref().is_some_and(|tool| {
            tool.item == FACTS.sample_knife
                && tool.count == FACTS.knife_count
                && tool.selected_instance
                && tool.reusable
                && !tool.target_remove
                && tool.ingredients.is_empty()
                && tool
                    .alternatives
                    .iter()
                    .map(String::as_str)
                    .eq(FACTS.alternative_knives)
        })
}

/// Replace the selected nonportable fixture once its decay timer expires.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TargetDecay {
    pub to: u16,
    pub after_ms: u32,
}

/// Transform the exact carried item selected as the USE target.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CarriedTargetTransform {
    pub from: String,
    pub to: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ItemDisguiseRequirement {
    pub item: String,
    pub condition: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AnnualWindow {
    pub start: [u8; 2],
    pub end: [u8; 2],
    #[serde(default, skip_serializing_if = "is_false")]
    pub outside: bool,
}

impl AnnualWindow {
    pub fn admits(self, date: [u8; 2]) -> bool {
        ((self.start..=self.end).contains(&date)) != self.outside
    }

    fn valid(self) -> bool {
        let valid_date = |[month, day]: [u8; 2]| {
            [31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
                .get(usize::from(month.wrapping_sub(1)))
                .is_some_and(|days| (1..=*days).contains(&day))
        };
        valid_date(self.start) && valid_date(self.end) && self.start <= self.end
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RandomRelocation {
    pub minimum: Position,
    pub maximum: Position,
    pub chance_percent: u8,
    pub attempts: u8,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ToolRefusal {
    pub track: String,
    pub message: String,
}

/// The intrinsic map transition a source-selected StepIn takes over.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum StepInTransition {
    FloorChange,
    Teleport { destination: Position },
}

/// The other fixed placement toggled with the selected lever.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PairedTransform {
    pub position: Position,
    pub appearances: [u16; 2],
}

/// Shared encounter configuration repeated by the switches in the group.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SharedLatch {
    pub switches: Vec<Position>,
    pub stations: Vec<Position>,
    pub room_min: Position,
    pub room_max: Position,
    pub exit: Position,
    pub monster: EncounterMonster,
    pub warning_after_ms: u32,
    pub reset_after_ms: u32,
}

impl SharedLatch {
    pub fn contains(&self, position: Position) -> bool {
        position.floor == self.room_min.floor
            && (self.room_min.x..=self.room_max.x).contains(&position.x)
            && (self.room_min.y..=self.room_max.y).contains(&position.y)
    }

    fn valid(&self, callback: &Callback) -> bool {
        (2..=8).contains(&self.switches.len())
            && self.switches.len() == self.stations.len()
            && self.switches.iter().collect::<BTreeSet<_>>().len() == self.switches.len()
            && self.stations.iter().collect::<BTreeSet<_>>().len() == self.stations.len()
            && self
                .switches
                .iter()
                .chain(&self.stations)
                .all(|p| self.contains(*p))
            && self.contains(self.monster.position)
            && super::super::valid_quest_key(&self.monster.creature)
            && (-15..=0).contains(&self.room_min.floor)
            && self.room_min.floor == self.room_max.floor
            && (-15..=0).contains(&self.exit.floor)
            && !self.contains(self.exit)
            && 0 < self.warning_after_ms
            && self.warning_after_ms < self.reset_after_ms
            && self.reset_after_ms <= 3_600_000
            && callback
                .selector
                .position
                .is_some_and(|p| self.switches.contains(&p))
            && callback.lever.is_some()
            && callback.reversible
            && !callback.has_state()
            && callback.effects.encounter.is_none()
            && callback.effects.party_transfer.is_none()
            && callback.effects.scene.as_ref().is_some_and(|scene| {
                !scene.open.is_empty()
                    && scene.open.len() == scene.close.len()
                    && scene.open.iter().zip(&scene.close).all(|(add, remove)| {
                        self.contains(add.position)
                            && add.remove.is_none()
                            && add.passable == Some(false)
                            && remove.position == add.position
                            && remove.remove == add.create
                            && remove.create.is_none()
                    })
                    && scene.relocations.is_empty()
                    && scene.evacuate_open.is_empty()
                    && scene.evacuate_close.is_empty()
            })
    }
}

/// Roll once per admitted use. A miss leaves the reward and progress pending.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RewardChance {
    pub numerator: u16,
    pub denominator: u16,
    pub success_effect: u16,
    pub retry_effect: u16,
    pub success_speech: String,
    pub retry_speech: String,
}

impl RewardChance {
    pub fn wins(&self, draw: i32) -> bool {
        (1..=i32::from(self.numerator)).contains(&draw)
    }

    pub fn feedback(&self, changes: &[super::super::QuestTrackChange]) -> (&str, u16) {
        if changes.iter().any(|change| change.before != change.after) {
            (&self.success_speech, self.success_effect)
        } else {
            (&self.retry_speech, self.retry_effect)
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RankDestination {
    pub track: String,
    pub minimum: i64,
    pub position: super::Position,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CallbackEffects {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eject_players: Option<super::EjectPlayers>,
    /// Every other player this near the committed Use, on its floor, gets the row's
    /// storage values too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credit_radius: Option<u8>,
    /// A player on every station at once: each gets the row's storage values and all pass.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gathering: Option<super::Gathering>,
    /// A committed Use puts down an item that players may push and that blows up later.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fuse: Option<super::FuseItem>,
    /// The storage credit of a fuse item that blows up in this room.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blast_room: Option<super::BlastRoom>,
    /// A committed step looks like a death that costs nothing and ends at home.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub staged_death: Option<super::StagedDeath>,
    /// The appearance the selected placement must show now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires_form: Option<u16>,
    /// A tile swap the callback needs to be open; it does not match otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires_swap: Option<String>,
    /// The form `reset_after_ms` restores instead of the form before this callback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_to: Option<u16>,
    /// Retain a retired transition for immutable receipt lookup only.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub historical_only: bool,
    /// Alternative Use rows of one source, told apart by disjoint stored values.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub storage_branch: bool,
    /// Starts the endurance trial of the entered room.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endurance: Option<super::Endurance>,
    /// The player must have passed this endurance trial in the current session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires_endurance: Option<String>,
    /// Starts the shooting lane of the entered tile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_range: Option<super::TargetRange>,
    /// Needs this target in the user's own lane and takes it down.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_hit: Option<super::TargetHit>,
    /// This row is one drawn outcome of its source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chance_band: Option<super::ChanceBand>,
    /// Life and mana the committed Use gives to or takes from its player.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vitals: Option<super::PlayerVitals>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timed_swap: Option<super::TimedSwap>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timed_swap_close: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub add_item: Option<GroundAddItem>,
    /// Fresh portable stacks produced at fixed cells on the opening stroke.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ground_outputs: Vec<super::Offering>,
    /// Reference to the guarded STEP projected by linked reversible switches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passage_exit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elemental_gate: Option<super::elemental_gate::ElementalGate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offering_fluid_subtype: Option<u8>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub offering_accepts_splash: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub annual_window: Option<AnnualWindow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step_in_transition: Option<StepInTransition>,
    /// Relocate a refused read-only StepIn even when the explicit landing is occupied.
    #[serde(default, skip_serializing_if = "is_false")]
    pub force_failure_teleport: bool,
    /// Cue on the source tile when the StepIn refuses entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure_magic: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<super::ConditionEffect>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub creature_removal: Option<super::CreatureRemoval>,
    /// Feedback when only this storage guard refuses the selected carried tool.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_refusal: Option<ToolRefusal>,
    /// Also allow a carried exchange on the exact native station under the user.
    #[serde(default, skip_serializing_if = "is_false")]
    pub direct_native_exchange: bool,
    /// Survey tools credit the current player tile inside this inclusive rectangle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direct_use_area: Option<[Position; 2]>,
    /// Channel-local access earned by defeating every member of a native encounter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub combat_gate: Option<CombatGate>,
    /// Distinct carried definitions consumed atomically by the Quest receipt owner.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub carried_inputs: Vec<super::super::reward_callbacks::ItemAmount>,
    /// An exact carried-tool attempt can miss without spending input or advancing state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub success_percent: Option<u8>,
    /// Opt in to source-script displacement onto a present blocked pad.
    #[serde(default, skip_serializing_if = "is_false")]
    pub scripted_teleport: bool,
    /// A channel-local blocking item published with the native StepIn transfer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timed_obstruction: Option<TimedObstruction>,
    /// Source actions that refuse an active PZ lock even on a non-PZ landing.
    #[serde(default, skip_serializing_if = "is_false")]
    pub requires_no_pz_lock: bool,
    /// Route access gated by the Character's current boss cooldown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires_boss_ready: Option<String>,
    /// Expire an admitted solo encounter and recover its living participant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encounter_recovery: Option<EncounterRecovery>,
    /// Require victory in the named encounter from this actor's current visit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encounter_victory: Option<String>,
    /// Current native occupants must be absent before a previously started stage commits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clear_area: Option<ClearArea>,
    /// Once claims that must already belong to this character.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_claimed_rewards: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wave: Option<Wave>,
    /// Finish this quest only through its bound, irreversible native trial.
    #[serde(default, skip_serializing_if = "is_false")]
    pub completes_quest: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires_item_disguise: Option<ItemDisguiseRequirement>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub restore_disguise: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mount_reward: Option<MountReward>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_reward: Option<super::super::reward_callbacks::ItemReward>,
    /// Permit the empty extra equipment slot for a single plain item.
    #[serde(default, skip_serializing_if = "is_false")]
    pub belt_fallback: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reward_draw: Option<super::RewardDraw>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reward_chance: Option<RewardChance>,
    /// Draw one item after proving which mount pool the character can use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mount_filtered_rewards: Option<super::super::reward_callbacks::MountFilteredRewards>,
    /// Live appearance on the exact native placement, which can differ from its base shape.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_appearance: Option<u16>,
    /// An existing, preserved local quest epoch; commands never create reward cycles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_reward_cycle: Option<String>,
    /// Source-authored renewable pickup: one mint for each admitted USE command.
    #[serde(default, skip_serializing_if = "is_false")]
    pub item_reward_per_use: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reward_lifetime_ms: Option<u32>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub requires_live_item: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub renew_item_ms: Option<u32>,
    /// Equally likely alternatives to the primary per-use reward.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alternative_rewards: Vec<super::super::reward_callbacks::ItemReward>,
    /// Evaluate the achievement on the post-transition value of an incremented track.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub achievement_at: Option<super::super::reward_callbacks::TrackRequirement>,
    /// The bound clock operation controls the mint while this Use still transfers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_reward_cooldown: Option<super::per_use_reward::RewardCooldown>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quest_completion: Option<QuestCompletion>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub party_transfer: Option<PartyTransfer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reward_door: Option<RewardDoor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outfit_reward: Option<super::super::reward_callbacks::OutfitReward>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene: Option<super::SceneEdits>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground_scene: Option<super::GroundScene>,
    /// Source-authored public player MONSTER_SAY, emitted only after commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player_speech: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub startup_transform: Option<StartupTransform>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub survey: Option<super::survey::SurveyTool>,
    /// Mirror the first unit counter into the second, one-based journal stage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counter_journal_limit: Option<u16>,
    /// A successful selected weapon roll transforms the source and attempts this spawn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weapon_destruction: Option<EncounterMonster>,
    pub transform: Option<u16>,
    /// One of two mutually exclusive effects for an exact live tool target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub random_outcome: Option<RandomOutcome>,
    /// Hide the native harvest until its original placement is restored.
    #[serde(default, skip_serializing_if = "super::is_false")]
    pub remove_until_reset: bool,
    /// Restore the exact source revision after a transform or selected-tool removal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_after_ms: Option<u32>,
    /// Draw an inclusive whole-second lockout for each committed Crystal Keeper repair.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub random_reset_seconds: Option<[u16; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub random_relocation: Option<RandomRelocation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_transform: Option<TargetTransform>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_decay: Option<TargetDecay>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carried_target_transform: Option<CarriedTargetTransform>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paired_transform: Option<PairedTransform>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_latch: Option<SharedLatch>,
    /// Allow guests through a paid step for a limited time in this channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_passage_seconds: Option<u32>,
    /// Base vocation checked by the fenced writer, including promoted characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_vocation: Option<String>,
    /// Resolve a value-free step landing through the current Character hometown owner.
    #[serde(default, skip_serializing_if = "is_false")]
    pub return_home: bool,
    /// Empty the exact selected vessel only when this liquid is present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pour_fluid: Option<u8>,
    /// An ordered second liquid on this same placement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_fluid: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires_pours: Option<String>,
    /// Bind a guarded STEP to the original destination on a native teleport object.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_teleport_from: Option<Position>,
    /// Restore remote passage objects independently of the source object.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passages_reset_after_ms: Option<u32>,
    pub facing: Option<Facing>,
    pub magic: Option<MagicEffect>,
    /// A cue at the definition-selected target, after a fresh receipt commits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_magic: Option<u16>,
    /// Repeat the committed magic cue independently of any item transform.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub magic_repeat_after_ms: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rank_destination: Option<RankDestination>,
    /// One cue at a committed landing, or at the restored STEP origin on refusal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub teleport_effect: Option<u16>,
    /// Emit the same cue at the player's departure tile after relocation commits.
    #[serde(default, skip_serializing_if = "is_false")]
    pub teleport_departure_effect: bool,
    /// Override the visual cue at the restored origin of a refused StepIn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure_teleport_effect: Option<u16>,
    pub portals: Option<PortalPair>,
    pub item_cycle: Option<ItemCycle>,
    /// Create one volatile trap at the selected world target after its item debit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place_item: Option<u16>,
    /// Display an immovable item at the selected target after its paid transition.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timed_item_placement: Option<TimedItemPlacement>,
    /// Replace each consumed ground offering with a temporary field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offering_field: Option<TimedItemPlacement>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merchant_entrance: Option<Position>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub loot_merchant: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_presence: Option<ItemPresence>,
    pub encounter: Option<Encounter>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_trial: Option<SharedTrial>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transient_spawn: Option<TransientSpawn>,
    /// A single portable Item minted into Ground custody on the native Use tile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub floor_reward: Option<String>,
    /// Mint beneath the user instead of the stationary source.
    #[serde(default, skip_serializing_if = "is_false")]
    pub floor_reward_at_actor: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_ritual: Option<super::SharedRitual>,
    /// Stage an immediate native wave with the fenced source callback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encounter_deployment: Option<EncounterDeployment>,
    /// Independent creature spawn at an offset from the player who committed the Use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor_relative_spawn: Option<ActorRelativeSpawn>,
    /// Creatures called to fixed places by the commit of this Use.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ambush: Vec<super::Ambush>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ActorRelativeSpawn {
    pub creature: String,
    pub dx: i8,
    pub dy: i8,
}

impl ActorRelativeSpawn {
    pub fn resolve(&self, actor: super::Position) -> Option<super::Position> {
        if !(-8..=8).contains(&self.dx)
            || !(-8..=8).contains(&self.dy)
            || (self.dx, self.dy) == (0, 0)
        {
            return None;
        }
        Some(super::Position {
            x: actor.x.checked_add_signed(i16::from(self.dx))?,
            y: actor.y.checked_add_signed(i16::from(self.dy))?,
            floor: actor.floor,
        })
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TimedItemPlacement {
    pub appearance: u16,
    pub lifetime_ms: u32,
}

/// The original wire shapes retain distinct owners: a child quest or the current quest.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(untagged, deny_unknown_fields)]
pub enum QuestCompletion {
    Child(String),
    Current {
        #[serde(default)]
        claimed_rewards: Vec<String>,
    },
}

impl QuestCompletion {
    pub fn child_quest(&self) -> Option<&str> {
        match self {
            Self::Child(quest) => Some(quest),
            Self::Current { .. } => None,
        }
    }

    pub fn claimed_rewards(&self) -> Option<&[String]> {
        match self {
            Self::Current { claimed_rewards } => Some(claimed_rewards),
            Self::Child(_) => None,
        }
    }
}

impl From<String> for QuestCompletion {
    fn from(quest: String) -> Self {
        Self::Child(quest)
    }
}

impl From<&str> for QuestCompletion {
    fn from(quest: &str) -> Self {
        Self::Child(quest.to_owned())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RewardDoor {
    pub claim: String,
}

impl CallbackEffects {
    fn has_conflicting_paired_projection(&self) -> bool {
        self.target_transform.is_some()
            || self.scene.is_some()
            || self.reset_after_ms.is_some()
            || self.passages_reset_after_ms.is_some()
            || self.encounter.is_some()
            || self.portals.is_some()
            || self.item_presence.is_some()
            || self.item_cycle.is_some()
            || self.place_item.is_some()
            || self.transform.is_some()
    }

    pub(super) fn is_empty(&self) -> bool {
        self == &Self::default()
    }
}

/// Preserve the existing positional magic array alongside the shared engine's
/// structured effects. Each wire form keeps its original receipt serialization.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CallbackEffectSet {
    shared: CallbackEffects,
    legacy: Vec<CallbackEffect>,
}

impl CallbackEffectSet {
    pub(super) fn from_shared(shared: CallbackEffects) -> Self {
        Self {
            shared,
            legacy: Vec::new(),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.shared.is_empty() && self.legacy.is_empty()
    }

    pub fn has_shared_effects(&self) -> bool {
        !self.shared.is_empty()
    }

    pub fn len(&self) -> usize {
        self.legacy.len()
    }

    pub fn iter(&self) -> std::slice::Iter<'_, CallbackEffect> {
        self.legacy.iter()
    }
}

impl std::ops::Deref for CallbackEffectSet {
    type Target = CallbackEffects;
    fn deref(&self) -> &Self::Target {
        &self.shared
    }
}

impl std::ops::DerefMut for CallbackEffectSet {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.shared
    }
}

impl<'a> IntoIterator for &'a CallbackEffectSet {
    type Item = &'a CallbackEffect;
    type IntoIter = std::slice::Iter<'a, CallbackEffect>;
    fn into_iter(self) -> Self::IntoIter {
        self.legacy.iter()
    }
}

impl<'de> Deserialize<'de> for CallbackEffectSet {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Wire {
            Legacy(Vec<CallbackEffect>),
            Shared(Box<CallbackEffects>),
        }
        Ok(match Wire::deserialize(deserializer)? {
            Wire::Legacy(legacy) => Self {
                legacy,
                ..Self::default()
            },
            Wire::Shared(shared) => Self {
                shared: *shared,
                ..Self::default()
            },
        })
    }
}

impl Serialize for CallbackEffectSet {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.legacy.is_empty() {
            self.shared.serialize(serializer)
        } else if self.shared.is_empty() {
            self.legacy.serialize(serializer)
        } else {
            Err(serde::ser::Error::custom(
                "mixed legacy and structured callback effects",
            ))
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MagicEffect {
    /// Direct carried surveys omit this anchor to use the acting player’s tile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<Position>,
    pub effect: u16,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Portal {
    pub position: Position,
    pub destination: Position,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PortalPair {
    pub appearance: u16,
    pub portals: [Portal; 2],
    /// None means until the matching lever removes the pair or the Channel ends.
    pub lifetime_us: Option<u64>,
}

/// An immovable walkable projection owned by its source callback, never an Item instance.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ItemPresence {
    pub position: Position,
    pub appearance: u16,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ItemCycle {
    pub position: Position,
    pub remove: u16,
    pub create: u16,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct EncounterPlayer {
    pub from: Position,
    pub to: Position,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct EncounterMonster {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alternatives: Vec<String>,
    pub position: Position,
    pub creature: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Encounter {
    pub minimum_level: u32,
    pub players: Vec<EncounterPlayer>,
    pub monsters: Vec<EncounterMonster>,
    pub room_min: Position,
    pub room_max: Position,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spectator_bounds: Option<[Position; 2]>,
    /// A personal step-in encounter returns its hunter once the visit expires.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_after_ms: Option<u32>,
    /// The source's fixed return tile, when it gives one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_position: Option<Position>,
    /// A value-free source switch schedules native monsters without moving a party.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timing: Option<EncounterTiming>,
    /// An exclusive room lease admits players from a rectangular staging area.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_lease: Option<EncounterGroupLease>,
    /// Source phases run on the shared encounter owner after atomic party admission.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<EncounterPhase>,
    /// Eject a fenced solo visitor and retire the encounter at its deadline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visit_timeout: Option<VisitTimeout>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skirmish: Option<Skirmish>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sequence: Option<EncounterSequence>,
    /// The words to a player who tries to enter while the room is taken.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub busy: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct EncounterSequence {
    /// The initial wave is admitted atomically with the staged players.
    pub waves: Vec<TimedEncounterWave>,
    pub timeout_ms: u32,
    pub timeout_exit: Position,
    pub victory_exit: Position,
    pub death_transition: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TimedEncounterWave {
    pub after_ms: u32,
    pub monsters: Vec<EncounterMonster>,
}

impl EncounterSequence {
    pub fn wave_deadline(&self, started_us: u64, index: usize) -> Option<u64> {
        started_us.checked_add(u64::from(self.waves.get(index)?.after_ms) * 1000)
    }

    pub fn timeout(&self, started_us: u64) -> Option<u64> {
        started_us.checked_add(u64::from(self.timeout_ms) * 1000)
    }

    fn valid(&self, encounter: &Encounter, in_room: impl Fn(Position) -> bool) -> bool {
        (1..=16).contains(&self.waves.len())
            && !encounter.monsters.is_empty()
            && encounter.phase.is_none()
            && encounter.timing.is_none()
            && (1..=3_600_000).contains(&self.timeout_ms)
            && (-15..=0).contains(&self.timeout_exit.floor)
            && (-15..=0).contains(&self.victory_exit.floor)
            && !in_room(self.timeout_exit)
            && !in_room(self.victory_exit)
            && self
                .waves
                .last()
                .is_some_and(|wave| wave.monsters.len() == 1)
            && self
                .waves
                .windows(2)
                .all(|pair| pair[0].after_ms < pair[1].after_ms)
            && self.waves.iter().all(|wave| {
                (1..self.timeout_ms).contains(&wave.after_ms)
                    && (1..=8).contains(&wave.monsters.len())
                    && wave
                        .monsters
                        .iter()
                        .map(|m| m.position)
                        .collect::<BTreeSet<_>>()
                        .len()
                        == wave.monsters.len()
                    && wave.monsters.iter().all(|monster| {
                        in_room(monster.position)
                            && super::super::valid_quest_key(&monster.creature)
                    })
            })
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Skirmish {
    pub defenders: usize,
    pub strike_period_ms: u32,
    pub strike_max_damage: [u16; 2],
    pub deadline_ms: u32,
    pub exit: Position,
    pub boss: EncounterMonster,
    pub escort: EncounterMonster,
}

impl Encounter {
    /// Whether the tile belongs to the room.
    pub fn contains(&self, at: Position) -> bool {
        self.areas().any(|[min, max]| {
            at.floor == min.floor
                && (min.x..=max.x).contains(&at.x)
                && (min.y..=max.y).contains(&at.y)
        })
    }

    pub fn overlaps_room(&self, other: &Self) -> bool {
        self.areas().any(|[min, max]| {
            other.areas().any(|[low, high]| {
                min.floor == low.floor
                    && min.x <= high.x
                    && low.x <= max.x
                    && min.y <= high.y
                    && low.y <= max.y
            })
        })
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct EncounterGroupLease {
    pub staging_min: Position,
    pub staging_max: Position,
    pub arrival: Position,
    pub duration_ms: u32,
    /// Optional ordered boss forms. Only the first is part of the initial roster.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub boss_forms: Vec<String>,
}

impl EncounterGroupLease {
    pub fn contains(&self, at: Position) -> bool {
        at.floor == self.staging_min.floor
            && (self.staging_min.x..=self.staging_max.x).contains(&at.x)
            && (self.staging_min.y..=self.staging_max.y).contains(&at.y)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum EncounterDeployment {
    InPlace {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sex: Option<EncounterSex>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        on_clear: Option<ClearedEncounterWave>,
    },
    Area {
        minimum: Position,
        maximum: Position,
        destination: Position,
    },
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EncounterSex {
    Female,
    Male,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ClearedEncounterWave {
    pub destination: Position,
    pub monsters: Vec<EncounterMonster>,
}

impl EncounterDeployment {
    pub fn sex(&self) -> Option<EncounterSex> {
        match self {
            Self::InPlace { sex, .. } => *sex,
            Self::Area { .. } => None,
        }
    }

    pub fn destination(&self, at: Position) -> Option<Position> {
        match *self {
            Self::Area {
                minimum,
                maximum,
                destination,
            } if at.floor == minimum.floor
                && (minimum.x..=maximum.x).contains(&at.x)
                && (minimum.y..=maximum.y).contains(&at.y) =>
            {
                Some(destination)
            }
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct VisitTimeout {
    /// Only the death of this member of the admitted formation opens the exit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub victory_index: Option<usize>,
    pub seconds: u32,
    pub exit: Position,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[allow(
    clippy::large_enum_variant,
    reason = "one phase per encounter row, parsed once and then only borrowed"
)]
pub enum EncounterPhase {
    #[serde(rename = "court_warlock")]
    CourtWarlock,
    #[serde(rename = "crackler_vortex")]
    CracklerVortex(CracklerVortex),
    #[serde(rename = "cradle_of_monsters")]
    Cradle,
    #[serde(rename = "opposed_forces")]
    OpposedForces,
    #[serde(rename = "arbaziloth")]
    Arbaziloth,
    #[serde(rename = "cults_boss_phase_closures")]
    Cults,
    #[serde(rename = "rebirth")]
    Rebirth(RebirthPhase),
    #[serde(rename = "boss_room")]
    BossRoom(super::boss_room::BossRoom),
    #[serde(rename = "grave_danger")]
    GraveDanger(GraveDanger),
    #[serde(rename = "king_zelos")]
    KingZelos,
    #[serde(rename = "podzilla_coin_toss")]
    PodzillaCoinToss,
    #[serde(rename = "podzilla_rootkraken")]
    PodzillaRootkraken,
    #[serde(rename = "podzilla_roots")]
    PodzillaRoots,
    #[serde(rename = "secret_library")]
    SecretLibrary,
    #[serde(rename = "timed_interaction")]
    TimedInteraction(TimedInteraction),
    #[serde(rename = "ward_waves")]
    WardWaves(WardWaves),
    #[serde(rename = "wave_sequence")]
    WaveSequence(EncounterWaveSequence),
    #[serde(rename = "room_deaths")]
    RoomDeaths {
        #[serde(default)]
        linked_spawn_after_ms: Option<u32>,
        timeout_ms: u32,
        after_kill_ms: u32,
        exit: Position,
    },
}

/// Heart of Destruction crackler room: rotating pad sets polarize the cracklers.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CracklerVortex {
    pub exit: Position,
    pub limit_ms: u32,
    pub minimum_players: u8,
    pub rotation_ms: u32,
    /// Pad sets in activation order; a set is polarized while every tile has a player.
    pub pad_sets: Vec<Vec<Position>>,
    /// Ground shown on the active pad set, and the ground the others have.
    pub pad_active_item: u16,
    pub pad_idle_item: u16,
    pub polarized_creature: String,
    /// Polarized deaths needed before `transition` credits the room.
    pub kills: u8,
    /// Source death rule of `polarized_creature` retained only on the granting death.
    pub transition: String,
}

impl CracklerVortex {
    fn valid(&self, encounter: &Encounter, in_room: impl Fn(Position) -> bool) -> bool {
        let Some(base) = encounter.monsters.first() else {
            return false;
        };
        encounter
            .monsters
            .iter()
            .all(|monster| monster.creature == base.creature)
            && self.polarized_creature != base.creature
            && super::super::valid_quest_key(&self.polarized_creature)
            && self
                .transition
                .strip_prefix("oteryn:")
                .is_some_and(|key| key.starts_with("quest-transition/"))
            && (-15..=0).contains(&self.exit.floor)
            && !in_room(self.exit)
            && (1..=3_600_000).contains(&self.limit_ms)
            && (1..=encounter.players.len()).contains(&usize::from(self.minimum_players))
            && (1_000..=60_000).contains(&self.rotation_ms)
            && self.pad_active_item > 0
            && self.pad_idle_item > 0
            && self.pad_active_item != self.pad_idle_item
            && (1..=8).contains(&self.pad_sets.len())
            && self.pad_sets.iter().all(|set| {
                (1..=8).contains(&set.len())
                    && set.iter().all(|pad| in_room(*pad))
                    && set.iter().collect::<BTreeSet<_>>().len() == set.len()
            })
            && (1..=encounter.monsters.len()).contains(&usize::from(self.kills))
    }
}

/// A Grave Danger boss fight on the source boss lever; `monsters[0]` is the boss.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct GraveDanger {
    pub exit: Position,
    pub limit_ms: u32,
    pub after_kill_ms: u32,
    pub fight: GraveFight,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum GraveFight {
    DukeKrule {
        first_cycle_ms: u32,
        cycle_ms: u32,
        active_ms: u32,
        pulse_ms: u32,
        pulses: u8,
        radius_squared: u16,
        min_damage: u32,
        max_damage: u32,
        fire_look: u16,
        water_look: u16,
    },
    EarlOsam {
        center: Position,
        channel_creature: String,
        sphere_creature: String,
        spheres: Vec<Position>,
        threshold_percent: u8,
        step_ms: u32,
        sphere_heal: u32,
        return_after_ms: u32,
        scatter_radius: u8,
    },
    LordAzaram {
        soul_creature: String,
        splinter_creature: String,
        splinters: Vec<Position>,
        threshold_percent: u8,
        soul_health_percent: u8,
        absorbs: u8,
        return_after_ms: u32,
    },
    ScarlettEtzel {
        /// The chestplate a participant uses, then turns the mirrors against.
        armor: Position,
        armor_item: u16,
        armor_cooldown_ms: u32,
        /// Count the vulnerability deadline from relic use, including mirror setup.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        lock_from_use: bool,
        /// How long after the use a solved square locks her.
        window_ms: u32,
        shuffle_after_ms: u32,
        /// North-west mirror of the grid of `squares` x `squares` mirror squares.
        squares_min: Position,
        square_size: u8,
        squares: u8,
        /// Mirror appearances in turning order, also top left, top right, bottom
        /// right and bottom left of a solved square.
        mirrors: [u16; 4],
        reduction_percent: u8,
        lock_ms: u32,
        burst_health_percent: u8,
        blast_damage: u32,
    },
}

impl GraveDanger {
    fn valid(&self, encounter: &Encounter, in_room: impl Fn(Position) -> bool) -> bool {
        let spots = |points: &[Position]| {
            (1..=8).contains(&points.len())
                && points.iter().all(|point| in_room(*point))
                && points.iter().collect::<BTreeSet<_>>().len() == points.len()
        };
        let key = |creature: &String| {
            super::super::valid_quest_key(creature)
                && encounter
                    .monsters
                    .first()
                    .is_some_and(|boss| boss.creature != *creature)
        };
        encounter.monsters.len() == 1
            && (-15..=0).contains(&self.exit.floor)
            && !in_room(self.exit)
            && (1..=3_600_000).contains(&self.limit_ms)
            && self.after_kill_ms <= self.limit_ms
            && match &self.fight {
                GraveFight::DukeKrule {
                    first_cycle_ms,
                    cycle_ms,
                    active_ms,
                    pulse_ms,
                    pulses,
                    radius_squared,
                    min_damage,
                    max_damage,
                    fire_look,
                    water_look,
                } => {
                    *first_cycle_ms <= 60_000
                        && (1_000..=600_000).contains(cycle_ms)
                        && (1..=*cycle_ms).contains(active_ms)
                        && (1..=*active_ms).contains(pulse_ms)
                        && (1..=8).contains(pulses)
                        && *radius_squared > 0
                        && (1..=*max_damage).contains(min_damage)
                        && *max_damage <= 100_000
                        && *fire_look > 0
                        && *water_look > 0
                }
                GraveFight::EarlOsam {
                    center,
                    channel_creature,
                    sphere_creature,
                    spheres,
                    threshold_percent,
                    step_ms,
                    sphere_heal,
                    return_after_ms,
                    scatter_radius,
                } => {
                    in_room(*center)
                        && key(channel_creature)
                        && key(sphere_creature)
                        && spots(spheres)
                        && !spheres.contains(center)
                        && (1..100).contains(threshold_percent)
                        && (100..=60_000).contains(step_ms)
                        && (1..=10_000_000).contains(sphere_heal)
                        && *return_after_ms <= 60_000
                        && (3..=8).contains(scatter_radius)
                }
                GraveFight::LordAzaram {
                    soul_creature,
                    splinter_creature,
                    splinters,
                    threshold_percent,
                    soul_health_percent,
                    absorbs,
                    return_after_ms,
                } => {
                    key(soul_creature)
                        && key(splinter_creature)
                        && spots(splinters)
                        && (1..100).contains(threshold_percent)
                        && (1..100).contains(soul_health_percent)
                        && (1..=8).contains(absorbs)
                        && usize::from(*absorbs) <= splinters.len()
                        && *return_after_ms <= 60_000
                }
                GraveFight::ScarlettEtzel {
                    armor,
                    armor_item,
                    armor_cooldown_ms,
                    lock_from_use: _,
                    window_ms,
                    shuffle_after_ms,
                    squares_min,
                    square_size,
                    squares,
                    mirrors,
                    reduction_percent,
                    lock_ms,
                    burst_health_percent,
                    blast_damage,
                } => {
                    let span = u16::from(*square_size) * u16::from(*squares);
                    let squares_max = Position {
                        x: squares_min.x.saturating_add(span),
                        y: squares_min.y.saturating_add(span),
                        floor: squares_min.floor,
                    };
                    in_room(*armor)
                        && in_room(*squares_min)
                        && in_room(squares_max)
                        && *armor_item > 0
                        && (100..=60_000).contains(window_ms)
                        && (*window_ms..=600_000).contains(armor_cooldown_ms)
                        && (100..=600_000).contains(shuffle_after_ms)
                        && (2..=8).contains(square_size)
                        && (1..=4).contains(squares)
                        && mirrors.iter().all(|id| *id > 0)
                        && mirrors.iter().collect::<BTreeSet<_>>().len() == mirrors.len()
                        && (1..=100).contains(reduction_percent)
                        && (100..=60_000).contains(lock_ms)
                        && (1..100).contains(burst_health_percent)
                        && (1..=100_000).contains(blast_damage)
                }
            }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RebirthPhase {
    pub boss: String,
    pub refuge: Position,
    pub return_to: Position,
    pub exit: Position,
    pub heal: i64,
    pub window_ms: u32,
    pub attempt_ms: u32,
    pub vulnerable_forms: Vec<String>,
    pub dormant_forms: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct EncounterWaveSequence {
    pub waves: Vec<EncounterWave>,
    pub timeout_seconds: u32,
    pub exit: Position,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct EncounterWave {
    pub monsters: Vec<EncounterMonster>,
    #[serde(default)]
    pub linked_health: bool,
    #[serde(default)]
    pub morph: Option<EncounterCreatureMorph>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct EncounterCreatureMorph {
    pub creature: String,
    pub tile: Position,
    pub appearance: u16,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TimedInteraction {
    pub exit: Position,
    pub limit_ms: u32,
    pub victory_grace_ms: u32,
    pub mechanic: TimedMechanic,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum TimedMechanic {
    TileWindow {
        tiles: Vec<Position>,
        presses: u8,
        reuse_ms: u32,
        window_ms: u32,
        resets: u8,
        reset_percent: u8,
    },
    Curse {
        pole: super::NativeSelector,
        eject: Position,
        first_ms: u32,
        second_ms: u32,
        cast_interval_ms: u32,
        pole_reuse_ms: u32,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct WardWaves {
    pub thresholds: Vec<u8>,
    pub wards: Vec<Position>,
    pub add_spawns: Vec<Position>,
    pub ward_creature: String,
    pub add_creature: String,
    pub hits_per_ward: u16,
    pub reflection_range: u8,
    pub time_limit_ms: u32,
    pub victory_exit_ms: u32,
    pub exit: Position,
    pub curse_interval_ms: u32,
    pub curse_damage_percent: u8,
    pub curse_ticks: u8,
}

impl WardWaves {
    fn valid(&self, encounter: &Encounter, in_room: impl Fn(Position) -> bool) -> bool {
        let points = self.wards.iter().chain(&self.add_spawns);
        encounter.monsters.len() == 1
            && encounter.minimum_level > 0
            && (1..=4).contains(&self.thresholds.len())
            && self.thresholds.iter().all(|value| (1..100).contains(value))
            && self.thresholds.windows(2).all(|pair| pair[0] > pair[1])
            && (1..=4).contains(&self.wards.len())
            && self.wards.len() == self.add_spawns.len()
            && points.clone().all(|point| {
                in_room(*point)
                    && encounter.monsters[0].position != *point
                    && encounter.players.iter().all(|station| station.to != *point)
            })
            && points.clone().copied().collect::<BTreeSet<_>>().len() == points.count()
            && self.ward_creature != self.add_creature
            && [&self.ward_creature, &self.add_creature].iter().all(|key| {
                super::super::valid_quest_key(key) && *key != &encounter.monsters[0].creature
            })
            && (1..=1000).contains(&self.hits_per_ward)
            && (1..=4).contains(&self.reflection_range)
            && (1..=3_600_000).contains(&self.time_limit_ms)
            && (1..=120_000).contains(&self.victory_exit_ms)
            && (-15..=0).contains(&self.exit.floor)
            && !in_room(self.exit)
            && (1_000..=60_000).contains(&self.curse_interval_ms)
            && (1..=25).contains(&self.curse_damage_percent)
            && (1..=10).contains(&self.curse_ticks)
    }
}

impl Encounter {
    /// Linked rooms author the terminal first and the delayed lethal trigger last.
    pub fn delayed_link_ms(&self) -> Option<u32> {
        match self.phase {
            Some(EncounterPhase::RoomDeaths {
                linked_spawn_after_ms,
                ..
            }) => linked_spawn_after_ms,
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct EncounterTiming {
    pub spawn_after_ms: u32,
    pub reset_after_ms: u32,
    /// Immediate solo admission uses the normal encounter commit and this exit deadline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eject_to: Option<Position>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_offerings: Option<SharedOfferings>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SharedOfferings {
    pub threshold: u16,
    pub despawn_after_ms: u32,
}

/// A source rite transports the exact players on bounded stations. The initiator
/// may stand elsewhere; no social party or monster room is inferred.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PartyTransfer {
    /// Run the rite only after the lever changes to this source appearance.
    pub activation_appearance: u16,
    pub stations: Vec<PartyStation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carried_admission: Option<PartyCarriedAdmission>,
}

/// Read-only member prerequisites for rites that retain the offered items.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PartyCarriedAdmission {
    pub initiator: Position,
    pub items: Vec<String>,
    pub track: String,
    pub minimum: i64,
    pub maximum: i64,
    pub room_min: Position,
    pub room_max: Position,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PartyStation {
    pub from: Position,
    pub to: Position,
    /// Base vocation; promoted members retain their base eligibility.
    pub vocation: String,
    pub offering: Position,
}

fn valid_party_transfer(callback: &Callback, party: &PartyTransfer) -> bool {
    let pos = |p: Position| (-15..=0).contains(&p.floor);
    let unique = |positions: Vec<Position>| {
        positions.iter().copied().collect::<BTreeSet<_>>().len() == positions.len()
    };
    callback.trigger == Trigger::Use
        && callback
            .lever
            .is_some_and(|pair| pair.contains(&party.activation_appearance))
        && callback.reversible
        && !callback.storage.is_empty()
        && party.carried_admission.as_ref().map_or_else(
            || callback.offerings.len() == party.stations.len(),
            |admission| {
                callback.offerings.is_empty()
                    && callback.requires_world_admission
                    && callback.opening_only
                    && party
                        .stations
                        .iter()
                        .any(|station| station.from == admission.initiator)
                    && admission.items.len() == party.stations.len()
                    && admission
                        .items
                        .iter()
                        .all(|key| super::super::valid_quest_key(key))
                    && super::super::valid_quest_key(&admission.track)
                    && admission.minimum <= admission.maximum
                    && callback.storage.iter().any(|guard| {
                        guard.track == admission.track
                            && !guard.preserve
                            && guard.minimum == admission.minimum
                            && guard.maximum == admission.maximum
                    })
                    && admission.room_min.floor == admission.room_max.floor
                    && admission.room_min.x <= admission.room_max.x
                    && admission.room_min.y <= admission.room_max.y
                    && pos(admission.room_min)
                    && party.stations.iter().all(|station| {
                        station.to.floor == admission.room_min.floor
                            && (admission.room_min.x..=admission.room_max.x).contains(&station.to.x)
                            && (admission.room_min.y..=admission.room_max.y).contains(&station.to.y)
                    })
            },
        )
        && callback.item_on_target.is_none()
        && callback.minimum_level.is_none()
        && callback.experience.is_none()
        && callback.monk_reward.is_none()
        && callback.native_rule.is_none()
        && callback.passages.is_empty()
        && callback.teleport.is_none()
        && callback.effects.outfit_reward.is_none()
        && callback.effects.transform.is_none()
        && callback.effects.facing.is_none()
        && callback.effects.magic.is_none()
        && (1..=8).contains(&party.stations.len())
        && unique(party.stations.iter().map(|s| s.from).collect())
        && unique(party.stations.iter().map(|s| s.to).collect())
        && unique(party.stations.iter().map(|s| s.offering).collect())
        && party.stations.iter().all(|station| {
            pos(station.from)
                && pos(station.to)
                && pos(station.offering)
                && station.from != station.to
                && matches!(
                    station.vocation.as_str(),
                    "druid" | "sorcerer" | "paladin" | "knight" | "monk"
                )
                && (party.carried_admission.is_some()
                    || callback
                        .offerings
                        .iter()
                        .filter(|o| o.position == station.offering && o.count == 1)
                        .count()
                        == 1)
        })
}

impl Callback {
    /// The final net USE starts the timed merchant wave on the shared encounter owner.
    pub fn starts_merchant_wave(&self) -> bool {
        self.effects.place_item == Some(FACTS.placed_net)
            && self.trigger == Trigger::Use
            && self.teleport.is_some()
            && self.effects.merchant_entrance.is_some()
            && self.effects.encounter.as_ref().is_some_and(|encounter| {
                encounter.monsters.len() == FACTS.merchant_count
                    && encounter
                        .timing
                        .is_some_and(|timing| timing.reset_after_ms == FACTS.merchant_reset_ms)
                    && encounter
                        .monsters
                        .iter()
                        .all(|monster| monster.creature == FACTS.merchant)
            })
    }
}

/// Two rules sharing a selector can differ by exact carried operands.
pub(super) fn disjoint_operands(left: &Callback, right: &Callback) -> bool {
    let (Some(a), Some(b)) = (&left.item_on_target, &right.item_on_target) else {
        return false;
    };
    if !a.selected_instance || !b.selected_instance {
        return false;
    }
    match (
        &left.effects.carried_target_transform,
        &right.effects.carried_target_transform,
    ) {
        (Some(left), Some(right)) if left.from != right.from => return true,
        (None, None) => {}
        (Some(_), Some(_)) => {}
        _ => return false,
    }
    std::iter::once(&a.item)
        .chain(&a.alternatives)
        .all(|key| key != &b.item && !b.alternatives.contains(key))
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct GroundAddItem {
    pub item: String,
    pub fluid_subtype: u8,
    #[serde(default, skip_serializing_if = "is_false")]
    pub accepts_splash: bool,
    pub magic: Vec<CallbackEffect>,
}

pub(super) fn valid_ground_item_triggers(callback: &Callback) -> bool {
    if callback.effects.offering_accepts_splash && callback.effects.offering_fluid_subtype.is_none()
    {
        return false;
    }
    if let Some(subtype) = callback.effects.offering_fluid_subtype
        && (subtype == 0
            || callback.trigger != Trigger::StepIn
            || !callback.requires_world_admission
            || !callback.return_on_failure
            || !matches!(callback.offerings.as_slice(), [offering] if offering.count == 1))
    {
        return false;
    }
    let Some(add) = &callback.effects.add_item else {
        return callback.trigger != Trigger::AddItem;
    };
    callback.trigger == Trigger::AddItem
        && callback.actor_kind == ActorKind::Player
        && callback.selector.position.is_some()
        && callback.selector.appearance.is_some_and(|id| id != 0)
        && !callback.has_state()
        && !callback.requires_durable_commit()
        && callback.passages.is_empty()
        && callback.teleport.is_none()
        && callback.lever.is_none()
        && callback.item_on_target.is_none()
        && callback.effects.shared
            == CallbackEffects {
                add_item: Some(add.clone()),
                ..CallbackEffects::default()
            }
        && super::super::valid_quest_key(&add.item)
        && add.fluid_subtype != 0
        && (1..=MAX_EFFECTS).contains(&add.magic.len())
        && add.magic.iter().all(|cue| {
            (1..=super::MAX_MAGIC_EFFECT).contains(&cue.effect)
                && (-15..=0).contains(&cue.position.floor)
        })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct TimedObstruction {
    pub position: Position,
    pub appearance: u16,
    pub lifetime_ms: u32,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct EncounterRecovery {
    pub timeout_ms: u32,
    pub return_to: Position,
}

/// The Secret Service lever attempts each spawn in order when opened.
pub const TBI_TECHNOMANCER_LEVER: &str = FACTS.technomancer_lever;

#[path = "offering_fields.rs"]
mod offering_fields;

pub(super) fn valid(callback: &Callback) -> bool {
    if !offering_fields::valid(callback) {
        return false;
    }
    if callback
        .effects
        .elemental_gate
        .as_ref()
        .is_some_and(|gate| !gate.valid(callback))
    {
        return false;
    }
    if callback
        .effects
        .shared_trial
        .as_ref()
        .is_some_and(|trial| !trial.valid(callback))
    {
        return false;
    }
    let effects = &callback.effects;
    if effects.belt_fallback
        && (!effects.item_reward.as_ref().is_some_and(|reward| {
            reward.count == 1
                && reward.contents.is_empty()
                && reward.additional.is_empty()
                && reward.backpack_outputs.is_empty()
                && reward.text.is_none()
                && reward.key_number.is_none()
        }) || effects.item_reward_per_use
            || effects.item_reward_cycle.is_some()
            || effects.mount_filtered_rewards.is_some()
            || effects.reward_draw.is_some()
            || callback.has_repeating_clock()
            || callback.storage.iter().any(|gate| gate.add.is_some()))
    {
        return false;
    }
    if let Some(rank) = &effects.rank_destination
        && (callback.trigger != Trigger::StepIn
            || callback.actor_kind != ActorKind::Player
            || callback.teleport.is_none()
            || callback.remote_teleport.is_some()
            || !rank.track.starts_with("oteryn:quest-progress/")
            || rank.minimum <= 0
            || !(-15..=0).contains(&rank.position.floor))
    {
        return false;
    }
    if effects.direct_native_exchange
        && (callback.direct_native_tool_anchor().is_none() || effects.direct_use_area.is_some())
    {
        return false;
    }
    if effects.teleport_departure_effect
        && (effects.teleport_effect.is_none() || callback.teleport.is_none())
    {
        return false;
    }
    if let Some(placement) = effects.timed_item_placement
        && (placement.appearance == 0
            || !(1..=3_600_000).contains(&placement.lifetime_ms)
            || callback.trigger != Trigger::Use
            || callback.actor_kind != ActorKind::Player
            || !callback.requires_world_admission
            || !callback.has_state_writes()
            || callback.reversible
            || callback.opening_only
            || callback.lever.is_some()
            || callback.teleport.is_some()
            || callback.remote_teleport.is_some()
            || callback.world_change.is_some()
            || callback.native_rule.is_some()
            || !callback.passages.is_empty()
            || callback.item_on_target.as_ref().is_none_or(|item| {
                !item.selected_instance
                    || item.reusable
                    || item.on_step
                    || item.target_remove
                    || item.target_replacement.is_some()
            })
            || effects.shared
                != (CallbackEffects {
                    timed_item_placement: Some(placement),
                    ..CallbackEffects::default()
                }))
    {
        return false;
    }
    if effects.teleport_departure_effect
        && (effects.teleport_effect.is_none() || callback.teleport.is_none())
    {
        return false;
    }
    if effects.paired_transform.is_some_and(|pair| {
        callback.trigger != Trigger::Use
            || callback.lever.is_none()
            || callback.selector.position.is_none()
            || callback.selector.position == Some(pair.position)
            || !(-15..=0).contains(&pair.position.floor)
            || pair.appearances.contains(&0)
            || pair.appearances[0] == pair.appearances[1]
            || effects.has_conflicting_paired_projection()
            || !callback.passages.is_empty()
            || callback.item_on_target.is_some()
    }) {
        return false;
    }
    if effects
        .shared_latch
        .as_ref()
        .is_some_and(|latch| !latch.valid(callback))
    {
        return false;
    }
    if effects.next_fluid.is_some_and(|second| {
        !(1..=20).contains(&second)
            || effects.pour_fluid.is_none_or(|first| first == second)
            || !callback.requires_world_admission
            || effects.requires_pours.is_some()
    }) || effects.requires_pours.as_ref().is_some_and(|key| {
        !key.starts_with("oteryn:quest-callback/")
            || !callback.requires_world_admission
            || callback.item_on_target.is_none()
            || callback.teleport.is_none()
    }) {
        return false;
    }
    if effects.shared_passage_seconds.is_some_and(|seconds| {
        seconds == 0
            || callback.teleport.is_none()
            || !callback.return_on_failure
            || !callback.passages.is_empty()
            || !callback.offerings.is_empty()
            || callback.item_on_target.as_ref().is_none_or(|item| {
                !item.on_step || item.selected_instance || !item.ingredients.is_empty()
            })
    }) {
        return false;
    }
    if effects.base_vocation.as_deref().is_some_and(|vocation| {
        !matches!(
            vocation,
            "druid" | "sorcerer" | "paladin" | "knight" | "monk"
        ) || !(super::vocation_step::valid(callback)
            || (callback.trigger == Trigger::Use
                && callback.requires_world_admission
                && (effects.paired_transform.is_some()
                    || callback
                        .item_on_target
                        .as_ref()
                        .is_some_and(|input| input.selected_instance))))
    }) {
        return false;
    }
    if effects.return_home
        && (callback.actor_kind != ActorKind::Player
            || callback.trigger != Trigger::StepIn
            || callback.selector.native.is_none()
            || callback.teleport.is_some()
            || callback.remote_teleport.is_some()
            // A read-only phase may choose the home landing; it still writes nothing.
            || (callback.has_state() && !callback.is_read_only())
            || !callback.passages.is_empty()
            || !callback.offerings.is_empty()
            || callback.item_on_target.is_some()
            || effects.has_conflicting_paired_projection()
            || effects.paired_transform.is_some()
            || effects.party_transfer.is_some())
    {
        return false;
    }
    if effects
        .transient_spawn
        .as_ref()
        .is_some_and(|spawn| !spawn.valid(callback))
    {
        return false;
    }
    if effects.floor_reward_at_actor
        && (effects.floor_reward.is_none()
            || effects.transient_spawn.is_some()
            || callback.trigger != Trigger::Use
            || !callback.requires_world_admission
            || callback.reversible
            || !callback
                .storage
                .iter()
                .any(|s| !s.preserve && s.set > s.maximum))
    {
        return false;
    }
    if effects.floor_reward.as_ref().is_some_and(|item| {
        (!effects.floor_reward_at_actor && effects.transient_spawn.is_none())
            || !super::super::valid_quest_key(item)
            || !item
                .strip_prefix("oteryn:item.tibia.i")
                .is_some_and(|id| id.parse::<u16>().is_ok_and(|id| id != 0))
            || effects.item_reward.is_some()
            || callback.item_reward.is_some()
            || callback.item_on_target.is_some()
            || !effects.carried_inputs.is_empty()
            || !callback.offerings.is_empty()
    }) {
        return false;
    }
    if effects.annual_window.is_some_and(|window| !window.valid()) {
        return false;
    }

    if let Some(item) = effects.timed_obstruction {
        let allowed = CallbackEffects {
            timed_obstruction: Some(item),
            teleport_effect: effects.teleport_effect,
            ..CallbackEffects::default()
        };
        if **effects != allowed
            || callback.trigger != Trigger::StepIn
            || callback.actor_kind != ActorKind::Player
            || callback
                .selector
                .native
                .as_ref()
                .is_none_or(|source| source.position == item.position)
            || callback
                .teleport
                .is_none_or(|destination| destination == item.position)
            || callback.remote_teleport.is_some()
            || !callback.return_on_failure
            || callback.has_state()
            || callback.reversible
            || callback.lever.is_some()
            || !callback.passages.is_empty()
            || !callback.world_requirements.is_empty()
            || item.appearance == 0
            || !(1..=60_000).contains(&item.lifetime_ms)
            || !(-15..=0).contains(&item.position.floor)
        {
            return false;
        }
    }
    if let Some(placement) = effects.timed_item_placement
        && (placement.appearance == 0
            || !(1..=3_600_000).contains(&placement.lifetime_ms)
            || callback.trigger != Trigger::Use
            || callback.actor_kind != ActorKind::Player
            || !callback.requires_world_admission
            || !callback.has_state_writes()
            || callback.reversible
            || callback.opening_only
            || callback.lever.is_some()
            || callback.teleport.is_some()
            || callback.remote_teleport.is_some()
            || callback.world_change.is_some()
            || callback.native_rule.is_some()
            || !callback.passages.is_empty()
            || callback.item_on_target.as_ref().is_none_or(|item| {
                !item.selected_instance
                    || item.reusable
                    || item.on_step
                    || item.target_remove
                    || item.target_replacement.is_some()
            })
            || effects.shared
                != (CallbackEffects {
                    timed_item_placement: Some(placement),
                    ..CallbackEffects::default()
                }))
    {
        return false;
    }
    if let Some(ritual) = &effects.shared_ritual {
        return super::shared_ritual::valid(callback, ritual);
    }
    if let Some(scene) = &effects.ground_scene {
        return super::scene::valid_ground_scene(callback, scene);
    }
    let exact_arbaziloth = super::arbaziloth::exact(callback);
    let exact_library = effects.encounter.as_ref().is_some_and(|encounter| {
        encounter.phase == Some(EncounterPhase::SecretLibrary)
            && super::exact_library_phase(callback)
    });
    let podzilla_room = effects.encounter.as_ref().is_some_and(|encounter| {
        encounter.phase.as_ref().is_some_and(|phase| {
            super::super::podzilla::room(phase).is_some()
                && callback.key == super::super::podzilla::entry(phase)
                && callback.quest == super::super::podzilla::QUEST
                && callback.trigger == Trigger::Use
                && !callback.has_personal_state()
                && encounter.players.len() == 1
        })
    });
    let exact_cradle = super::cradle::exact(callback);
    if callback.key == super::cradle::KEY && !exact_cradle {
        return false;
    }
    if callback.key == super::arbaziloth::KEY && !exact_arbaziloth {
        return false;
    }
    if let Some(decay) = &effects.target_decay
        && (decay.to == 0
            || !(1..=3_600_000).contains(&decay.after_ms)
            || !callback.requires_world_admission
            || callback.trigger != Trigger::Use
            || callback.actor_kind != ActorKind::Player
            || callback.reversible
            || callback.lever.is_some()
            || !callback.passages.is_empty()
            || callback.teleport.is_some()
            || callback.selector.position.is_none() && callback.selector.native.is_none()
            || callback
                .selector
                .appearance
                .or_else(|| {
                    callback
                        .selector
                        .native
                        .as_ref()
                        .map(|site| site.appearance)
                })
                .is_none_or(|appearance| appearance == decay.to)
            || callback.item_on_target.as_ref().is_none_or(|tool| {
                !tool.selected_instance
                    || tool.replacement.is_none()
                    || tool.target_replacement.is_some()
                    || tool.target_remove
            })
            || effects.transform.is_some()
            || effects.target_transform.is_some()
            || effects.reset_after_ms.is_some()
            || effects.scene.is_some()
            || effects.item_cycle.is_some()
            || effects.portals.is_some()
            || effects.item_presence.is_some()
            || effects.encounter.is_some())
    {
        return false;
    }
    let required_claims = &effects.required_claimed_rewards;
    if !required_claims.is_empty()
        && (!callback.requires_world_admission
            || required_claims.len() > 8
            || required_claims.iter().collect::<BTreeSet<_>>().len() != required_claims.len()
            || required_claims.iter().any(|key| {
                !key.starts_with("oteryn:reward-claim.") || !super::super::valid_quest_key(key)
            }))
    {
        return false;
    }
    if let Some(target) = &effects.carried_target_transform {
        let item =
            |key: &str| key.starts_with("oteryn:item.") && super::super::valid_quest_key(key);
        // A carried pair has no world projection. The normal world writer still
        // provides the session, content and quest admission fences.
        let isolated = CallbackEffects {
            carried_target_transform: Some(target.clone()),
            ..CallbackEffects::default()
        };
        if !item(&target.from)
            || !item(&target.to)
            || target.from == target.to
            || callback.trigger != Trigger::Use
            || callback.actor_kind != ActorKind::Player
            || !callback.requires_world_admission
            || !callback.has_state_writes()
            || callback.reversible
            || callback.lever.is_some()
            || callback.teleport.is_some()
            || callback.selector.position.is_some()
            || callback.selector.native.is_some()
            || callback.selector.unique.is_some()
            || callback.selector.action.is_some()
            || callback.selector.appearance.is_some()
            || callback.failure_teleport.is_some()
            || callback.experience.is_some()
            || callback.monk_reward.is_some()
            || !callback.passages.is_empty()
            || !callback.offerings.is_empty()
            || !callback.world_requirements.is_empty()
            || **effects != isolated
            || callback.item_on_target.as_ref().is_none_or(|source| {
                !source.selected_instance
                    || source.count != 1
                    || source.replacement.is_some()
                    || source.target_replacement.is_some()
                    || source.target_remove
                    || !source.ingredients.is_empty()
            })
        {
            return false;
        }
    }
    let deployment = effects.encounter_deployment.as_ref();
    let inputs = &effects.carried_inputs;
    let unique: BTreeSet<_> = inputs.iter().map(|input| &input.item).collect();
    if effects.target_magic.is_some_and(|effect| {
        effect == 0
            || effect > super::MAX_MAGIC_EFFECT
            || (callback.selector.target_definition.is_none()
                && super::super::live_targets::of(&callback.key).is_none())
    }) || inputs.len() > 8
        || unique.len() != inputs.len()
        || inputs.iter().any(|input| {
            input.count == 0
                || input.count > 100
                || (input.fluid_subtype.is_some() && (deployment.is_none() || input.count != 1))
                || !super::super::valid_quest_key(&input.item)
                || callback
                    .item_on_target
                    .as_ref()
                    .is_some_and(|target| target.item == input.item)
        })
        || (!inputs.is_empty()
            && ((!matches!(callback.trigger, Trigger::Use | Trigger::StepIn)
                && deployment.is_none())
                || !callback.has_state()
                || callback.is_read_only()
                || (effects.scene.is_some() && !callback.has_fenced_scene())
                || effects.portals.is_some()
                || (effects.encounter.is_some() && deployment.is_none())
                || effects.item_cycle.is_some()))
    {
        return false;
    }
    if effects
        .scene
        .as_ref()
        .is_some_and(|scene| !super::scene::valid_scene(callback, scene))
    {
        return false;
    }
    if effects.source_appearance.is_some_and(|appearance| {
        appearance == 0
            || callback.trigger != Trigger::Use
            || !callback.requires_world_admission
            || callback.selector.native.is_none()
            || callback.selector.position.is_some()
            || callback.selector.action.is_some()
            || callback.selector.unique.is_some()
            || callback.lever.is_some()
            || callback.teleport.is_some()
            || callback.remote_teleport.is_some()
            || !callback.passages.is_empty()
            || effects
                .transform
                .is_none_or(|replacement| replacement == appearance)
            || effects.reset_after_ms.is_some()
            || effects.target_transform.is_some()
            || effects.encounter.is_some()
            || effects.scene.is_some()
            || effects.item_presence.is_some()
            || effects.portals.is_some()
            || effects.item_cycle.is_some()
    }) || effects.mount_filtered_rewards.as_ref().is_some_and(|pool| {
        callback.trigger != Trigger::Use
            || !callback.requires_world_admission
            || effects.source_appearance.is_none()
            || effects.item_reward_cycle.is_some()
            || effects.item_reward_per_use
            || callback.reversible
            || callback.lever.is_some()
            || !callback
                .state_operations
                .iter()
                .any(|operation| callback.clock_reward_epoch(&operation.track))
            || effects
                .item_reward
                .as_ref()
                .is_none_or(|reward| !pool.valid(reward))
    }) {
        return false;
    }
    let paid_craft = effects
        .item_reward_cycle
        .as_deref()
        .is_some_and(|track| callback.craft_reward_epoch(track));
    if effects.item_reward.as_ref().is_some_and(|reward| {
        (callback.trigger != Trigger::Use && !callback.has_fenced_step_reward())
            || callback.is_read_only()
            || (!callback.offerings.is_empty() && !paid_craft && !callback.pays_once())
            || callback.item_on_target.as_ref().is_some_and(|input| {
                (input.reusable
                    && !super::super::threatened_dreams::retains_panpipes(callback)
                    && !retains_marapur_knife(callback, reward)
                    && !(input.selected_instance
                        && (callback.requires_world_admission
                            || callback.selector.native.is_some())))
                    || input.replacement.is_some()
                    || input.target_replacement.is_some()
            })
            || !callback.has_state()
            || (!callback.has_repeating_clock()
                && !super::per_use_reward::admitted(callback)
                && !callback.has_fenced_regrowth_reward()
                && !super::super::lightbearer::annual_reward(callback)
                && !paid_craft
                && callback
                    .storage
                    .iter()
                    .all(|s| s.preserve || (s.minimum..=s.maximum).contains(&s.set)))
            || !super::super::reward_callbacks::valid_item_reward(reward)
    }) || (callback.completes && (!callback.has_state() || callback.is_read_only()))
    {
        return false;
    }

    let personal_portal = matches!(
        effects.step_in_transition,
        Some(StepInTransition::Teleport { destination })
            if callback.personal_room_entry().is_some()
                && effects.encounter.as_ref().is_some_and(|encounter| {
                    matches!(encounter.players.as_slice(), [member] if member.to == destination)
                })
                && callback.teleport == Some(destination)
    );
    if let Some(transition) = effects.step_in_transition
        && (callback.trigger != Trigger::StepIn
            || callback.actor_kind != ActorKind::Player
            || callback.teleport.is_none()
            || callback.selector.native.as_ref().is_none_or(|source| {
                callback.selector.position != Some(source.position)
                    || !callback.selector.position_aliases.is_empty()
                    || callback.selector.unique.is_some()
                    || callback.selector.action.is_some()
                    || callback.selector.appearance.is_some()
                    || callback.selector.ordinal.is_some()
            })
            || match transition {
                StepInTransition::FloorChange => {
                    callback.has_state() || !callback.world_requirements.is_empty()
                }
                StepInTransition::Teleport { destination } => {
                    !(-15..=0).contains(&destination.floor)
                        || (effects.scripted_teleport && callback.teleport != Some(destination))
                        || (!callback.is_read_only()
                            && !personal_portal
                            && effects.base_vocation.is_none()
                            && !effects.scripted_teleport
                            && !super::character_requirements::marapur_dive(callback)
                            && callback.key != super::super::make_believe::CULT_PORTAL)
                        || !callback.return_on_failure
                }
            })
    {
        return false;
    }
    if (effects.force_failure_teleport
        && (callback.trigger != Trigger::StepIn
            || callback.actor_kind != ActorKind::Player
            || !callback.is_read_only()
            || !callback.return_on_failure
            || callback.failure_teleport.is_none()))
        || effects.failure_magic.is_some_and(|effect| {
            effect == 0 || effect > super::MAX_MAGIC_EFFECT || !effects.force_failure_teleport
        })
    {
        return false;
    }
    if effects.scripted_teleport
        && (callback.teleport.is_none()
            || callback.selector.native.is_none()
            || callback.actor_kind != ActorKind::Player)
    {
        return false;
    }
    if effects.requires_boss_ready.as_ref().is_some_and(|boss| {
        !boss.starts_with("oteryn:boss.")
            || !super::super::valid_quest_key(boss)
            || !callback.requires_world_admission
            || !(callback.trigger == Trigger::Use
                || (callback.trigger == Trigger::StepIn && callback.return_on_failure))
            || !callback.has_state_writes()
            || callback.selector.native.is_none()
            || callback.teleport.is_none()
    }) {
        return false;
    }
    if effects.requires_no_pz_lock
        && (callback.teleport.is_none() || callback.actor_kind != ActorKind::Player)
    {
        return false;
    }
    if effects.reward_lifetime_ms.is_some_and(|ms| {
        ms == 0
            || !callback.has_repeating_clock()
            || !effects.item_reward_per_use
            || effects.item_reward.as_ref().is_none_or(|r| r.count != 1)
    }) || (effects.requires_live_item
        && !callback
            .item_on_target
            .as_ref()
            .is_some_and(|i| i.selected_instance))
        || effects.renew_item_ms.is_some_and(|ms| {
            ms == 0
                || ms % 1000 != 0
                || !effects.requires_live_item
                || !callback.item_on_target.as_ref().is_some_and(|i| i.reusable)
        })
    {
        return false;
    }
    if !effects.alternative_rewards.is_empty()
        && (!effects.item_reward_per_use
            || effects.alternative_rewards.len() > 7
            || callback.item_reward.is_some()
            || (!callback.state_operations.is_empty() && effects.reward_lifetime_ms.is_none())
            || callback.storage.iter().any(|s| s.add.is_some())
            || !effects
                .alternative_rewards
                .iter()
                .all(super::super::reward_callbacks::valid_item_reward))
    {
        return false;
    }
    if !super::reward_draw::valid(callback) {
        return false;
    }
    if effects.achievement_at.as_ref().is_some_and(|guard| {
        callback.achievements.is_empty()
            || guard.minimum != guard.maximum
            || guard.minimum < 1
            || !callback.storage.iter().any(|s| {
                s.track == guard.track
                    && s.increment
                    && s.set == 1
                    && (s.minimum..=s.maximum).contains(&(guard.minimum - 1))
            })
    }) {
        return false;
    }
    if effects.remove_until_reset
        && !(super::per_use_reward::admitted(callback)
            && callback
                .selector
                .native
                .as_ref()
                .is_some_and(|site| effects.requires_form == Some(site.appearance))
            && effects.reset_after_ms.is_some()
            && effects.transform.is_none()
            && effects.scene.is_none()
            && callback.teleport.is_none()
            && callback.lever.is_none()
            && callback.passages.is_empty())
    {
        return false;
    }
    if (effects.item_reward_per_use && !super::per_use_reward::admitted(callback))
        || (effects.item_reward_cooldown.is_some()
            && !super::per_use_reward::admitted_cooldown(callback))
    {
        return false;
    }
    if effects
        .player_speech
        .as_ref()
        .is_some_and(|text| callback.actor_kind != ActorKind::Player || !valid_player_speech(text))
    {
        return false;
    }
    if let Some(chance) = &effects.reward_chance
        && !valid_reward_chance(callback, chance)
    {
        return false;
    }
    if effects
        .wave
        .as_ref()
        .is_some_and(|wave| !wave.valid(callback))
    {
        return false;
    }
    if effects
        .clear_area
        .as_ref()
        .is_some_and(|area| !area.valid(callback))
    {
        return false;
    }
    if effects
        .requires_item_disguise
        .as_ref()
        .is_some_and(|required| {
            !required.item.starts_with("oteryn:item.tibia.i")
                || required.item.len() > 128
                || !(required.condition.starts_with("quest.")
                    || super::condition::valid_source(&required.condition))
                || required.condition.len() > 128
                || callback.trigger != Trigger::StepIn
                || callback.actor_kind != ActorKind::Player
                || callback.teleport.is_none()
                || !callback.has_personal_state()
        })
        || (effects.restore_disguise
            && (callback.trigger != Trigger::StepIn
                || callback.actor_kind != ActorKind::Player
                || callback.teleport.is_none()))
    {
        return false;
    }
    if effects.completes_quest
        && (!callback.requires_world_admission
            || callback.actor_kind != ActorKind::Player
            || callback.reversible
            || callback.opening_only
            || callback.storage.iter().all(|state| state.preserve)
            || effects.quest_completion.is_some()
            || effects.item_reward_cycle.is_some())
    {
        return false;
    }
    if effects.item_reward_cycle.as_ref().is_some_and(|track| {
        effects.item_reward.is_none()
            || !callback.storage.iter().any(|state| {
                state.track == *track
                    && state.preserve
                    && !state.increment
                    && !state.at_least
                    && state.minimum >= 0
            }) && !callback.clock_reward_epoch(track)
                && !callback.craft_reward_epoch(track)
    }) {
        return false;
    }
    if effects
        .quest_completion
        .as_ref()
        .and_then(QuestCompletion::child_quest)
        .is_some_and(|quest| {
            !super::super::valid_quest_key(quest)
                || !quest.starts_with(FACTS.quest_prefix)
                || quest == callback.quest
                || callback.trigger != Trigger::Use
                || callback.reversible
                || callback.opening_only
                || callback.actor_kind != ActorKind::Player
                || effects.item_reward.is_none()
                || effects.item_reward_cycle.is_some()
                || callback.storage.iter().all(|s| s.preserve)
        })
    {
        return false;
    }
    let pos = |p: Position| (-15..=0).contains(&p.floor);
    let lever = callback.trigger == Trigger::Use && callback.lever.is_some();
    if callback.item_reward().as_ref().is_some_and(|reward| {
        let item = |key: &str, count: u16| {
            key.len() <= 256
                && key.strip_prefix("oteryn:item.").is_some_and(|tail| {
                    !tail.is_empty()
                        && tail.bytes().all(|b| {
                            b.is_ascii_lowercase() || b.is_ascii_digit() || b"._/:-".contains(&b)
                        })
                })
                && (1..=100).contains(&count)
        };
        (callback.trigger != Trigger::Use && !callback.has_fenced_step_reward())
            || !callback.has_personal_state()
            || (!effects.item_reward_per_use
                && !callback.has_fenced_regrowth_reward()
                && !super::super::lightbearer::annual_reward(callback)
                && (callback
                    .storage
                    .iter()
                    .all(|s| s.preserve || (s.minimum..=s.maximum).contains(&s.set))
                    && !callback.operations().any(|operation| {
                        matches!(
                            operation.effect,
                            crate::quest::reward_callbacks::StateMutation::SetNow
                                | crate::quest::reward_callbacks::StateMutation::Add { value: 1.. }
                                | crate::quest::reward_callbacks::StateMutation::Add {
                                    value: ..=-1
                                }
                        )
                    })
                    && !effects
                        .item_reward_cycle
                        .as_deref()
                        .is_some_and(|track| callback.craft_reward_epoch(track))))
            || !item(&reward.item, reward.count)
            || !reward.valid_literal_text()
            || reward.additional.len() > 19
            || reward
                .additional
                .iter()
                .any(|c| !item(&c.item, c.count) || c.fluid_subtype.is_some())
            || reward.contents.len() > 20
            || reward.contents.iter().any(|c| {
                !item(&c.item, c.count) || c.fluid_subtype.is_some_and(|f| f == 0 || c.count != 1)
            })
    }) || (callback.facing.is_some() && effects.facing.is_some())
        || effects.outfit_reward.as_ref().is_some_and(|r| {
            callback.trigger != Trigger::Use
                || !callback.has_state()
                || callback
                    .storage
                    .iter()
                    .all(|s| s.preserve || (s.minimum..=s.maximum).contains(&s.set))
                || r.addons > 3
                || r.outfit.len() > 160
                || !r.outfit.strip_prefix("oteryn:outfit.").is_some_and(|tail| {
                    !tail.is_empty()
                        && tail
                            .bytes()
                            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
                })
        })
        || effects.mount_reward.as_ref().is_some_and(|r| {
            !callback.requires_world_admission
                || callback.trigger != Trigger::Use
                || callback.storage.is_empty()
                || callback
                    .storage
                    .iter()
                    .all(|s| s.preserve || (s.minimum..=s.maximum).contains(&s.set))
                || r.achievement.as_ref().is_some_and(|key| {
                    key.len() > 160
                        || !key.strip_prefix("oteryn:achievement/").is_some_and(|tail| {
                            !tail.is_empty()
                                && tail.bytes().all(|b| {
                                    b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'
                                })
                        })
                })
                || r.mount.len() > 160
                || !r
                    .mount
                    .strip_prefix("oteryn:content.mount.")
                    .is_some_and(|tail| {
                        !tail.is_empty()
                            && tail
                                .bytes()
                                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
                    })
        })
        || effects.random_relocation.is_some_and(|rule| {
            !callback.key.starts_with(FACTS.charge_prefix)
                || callback.trigger != Trigger::Use
                || callback.actor_kind != ActorKind::Player
                || !callback.requires_world_admission
                || callback.teleport.is_some()
                || callback.remote_teleport.is_some()
                || !callback.item_on_target.as_ref().is_some_and(|tool| {
                    tool.selected_instance
                        && (tool.replacement.as_deref() == Some(FACTS.charge_tool)
                            || tool.item == FACTS.charge_tool)
                })
                || rule.minimum.x > rule.maximum.x
                || rule.minimum.y > rule.maximum.y
                || rule.minimum.floor > rule.maximum.floor
                || rule.minimum.floor < -15
                || rule.maximum.floor > 0
                || !(1..=100).contains(&rule.chance_percent)
                || !(1..=20).contains(&rule.attempts)
        })
        || effects.random_reset_seconds.is_some_and(|[min, max]| {
            !callback.key.starts_with(FACTS.keeper_prefix)
                || min == 0
                || min >= max
                || max > 3600
                || callback.actor_kind != ActorKind::Player
                || callback.trigger != Trigger::Use
                || callback.reversible
                || callback.lever.is_some()
                || effects.transform.is_none()
                || effects.reset_after_ms.is_some()
                || effects.target_transform.is_some()
                || effects.portals.is_some()
                || effects.item_presence.is_some()
                || effects.item_cycle.is_some()
                || effects.encounter.is_some()
                || !callback.passages.is_empty()
        })
        || effects.magic_repeat_after_ms.is_some_and(|delay| {
            !(1..=3_600_000).contains(&delay) || effects.magic.is_none() || callback.reversible
        })
        || effects.reset_after_ms.is_some_and(|delay| {
            !(1..=3_600_000).contains(&delay)
                || callback.actor_kind != ActorKind::Player
                || (effects.transform.is_none()
                    && !effects.remove_until_reset
                    && callback.lever.is_none()
                    && !callback.item_on_target.as_ref().is_some_and(|tool| {
                        tool.target_replacement.is_some()
                            || (tool.selected_instance
                                && tool.target_remove
                                && (!tool.reusable
                                    || (callback.requires_world_admission
                                        && callback.trigger == Trigger::Use
                                        && callback.passages.is_empty())))
                    }))
                || (callback
                    .item_on_target
                    .as_ref()
                    .is_some_and(|tool| tool.target_remove)
                    && (callback.reversible
                        || callback.lever.is_some()
                        || !callback.passages.is_empty()))
                || effects.portals.is_some()
                || effects.item_presence.is_some()
                || effects.item_cycle.is_some()
                || effects.encounter.is_some()
                || (!callback.passages.is_empty() && effects.passages_reset_after_ms.is_none())
        })
        || effects.passages_reset_after_ms.is_some_and(|delay| {
            !(1..=3_600_000).contains(&delay)
                || callback.actor_kind != ActorKind::Player
                || callback.trigger != Trigger::Use
                || (callback.reversible && !callback.chayenne_timed_lever())
                || callback.passages.is_empty()
                || callback
                    .passages
                    .iter()
                    .any(|p| p.create_on_close.is_some())
                || effects.portals.is_some()
                || effects.item_presence.is_some()
                || effects.item_cycle.is_some()
                || effects.encounter.is_some()
        })
        || effects.mount_reward.as_ref().is_some_and(|r| {
            !callback.requires_world_admission
                || callback.trigger != Trigger::Use
                || callback.storage.is_empty()
                || callback
                    .storage
                    .iter()
                    .all(|s| s.preserve || (s.minimum..=s.maximum).contains(&s.set))
                || r.achievement.as_ref().is_some_and(|key| {
                    key.len() > 160
                        || !key.strip_prefix("oteryn:achievement/").is_some_and(|tail| {
                            !tail.is_empty()
                                && tail.bytes().all(|b| {
                                    b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'
                                })
                        })
                })
                || r.mount.len() > 160
                || !r
                    .mount
                    .strip_prefix("oteryn:content.mount.")
                    .is_some_and(|tail| {
                        !tail.is_empty()
                            && tail
                                .bytes()
                                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
                    })
        })
        || effects.target_transform.as_ref().is_some_and(|target| {
            !pos(target.position)
                || target.from == 0
                || target.to == 0
                || target.from == target.to
                || ((target.reset_after_ms == 0) != deployment.is_some())
                || target.reset_after_ms > 3_600_000
                || callback.actor_kind != ActorKind::Player
                || (callback.trigger != Trigger::Use
                    && !callback.has_fenced_step_reward()
                    && deployment.is_none())
                || !callback.has_personal_state()
                || (callback.item_on_target.is_none()
                    && !callback.has_fenced_step_reward()
                    && deployment.is_none())
                || callback
                    .selector
                    .native
                    .as_ref()
                    .is_none_or(|source| source.position == target.position)
                || callback.lever.is_some()
                || callback.reversible
                || !callback.passages.is_empty()
                || effects.transform.is_some()
                || effects.reset_after_ms.is_some()
                || effects.portals.is_some()
                || effects.item_presence.is_some()
                || effects.item_cycle.is_some()
                || (effects.encounter.is_some() && deployment.is_none())
        })
        || effects.transform == Some(0)
        || (effects.facing.is_some() && callback.teleport.is_none())
        || effects.magic.as_ref().is_some_and(|m| {
            m.effect == 0
                || m.position.map_or_else(
                    || {
                        effects.direct_use_area.is_none()
                            && !super::super::threatened_dreams::light_charge_cue(
                                callback, m.effect,
                            )
                    },
                    |at| !pos(at),
                )
        })
        || (callback.trigger == Trigger::StepOut && callback.return_on_failure)
    {
        return false;
    }
    if effects.item_presence.as_ref().is_some_and(|presence| {
        !pos(presence.position)
            || presence.appearance == 0
            || (callback.has_state()
                && !callback.requires_world_admission
                && !callback.opening_only)
            || effects.portals.is_some()
            || effects.item_cycle.is_some()
            || effects.encounter.is_some()
    }) {
        return false;
    }
    if effects
        .merchant_entrance
        .is_some_and(|entrance| !pos(entrance) || !callback.starts_merchant_wave())
    {
        return false;
    }
    let mission_active = || {
        callback.storage.iter().any(|track| {
            track.track == FACTS.merchant_mission
                && track.minimum == FACTS.mission_stage
                && track.maximum == FACTS.mission_stage
                && track.preserve
        })
    };
    if effects.loot_merchant
        && (callback.trigger != Trigger::Use
            || callback.actor_kind != ActorKind::Player
            || !callback.requires_world_admission
            || !mission_active()
            || callback.selector.appearance != Some(FACTS.corpse_appearance)
            || callback.selector.native.is_some()
            || callback.selector.ordinal.is_some()
            || callback.selector.unique.is_some()
            || callback.selector.action.is_some()
            || callback.item_on_target.is_some()
            || !callback.offerings.is_empty()
            || callback.teleport.is_some()
            || callback.lever.is_some()
            || callback.reversible
            || effects.place_item.is_some()
            || !callback.storage.iter().any(|track| {
                track.track == FACTS.corpse_track
                    && [track.minimum, track.maximum, track.set] == FACTS.corpse_bounds
                    && track.add == Some(FACTS.corpse_increment)
            })
            || callback.item_reward().as_ref().is_none_or(|reward| {
                reward.item != FACTS.coin
                    || reward.count != FACTS.coin_count
                    || !reward.contents.is_empty()
                    || !reward.additional.is_empty()
                    || !reward.backpack_outputs.is_empty()
            }))
    {
        return false;
    }
    let merchant_wave = callback.starts_merchant_wave();
    if effects.direct_use_area.is_none()
        && effects.place_item.is_some_and(|appearance| {
            appearance != FACTS.placed_net
                || callback.selector.appearance != Some(FACTS.trap_target)
                || callback.trigger != Trigger::Use
                || callback.actor_kind != ActorKind::Player
                || !callback.requires_world_admission
                || !mission_active()
                || !callback.storage.iter().any(|track| {
                    let bounds = if merchant_wave {
                        FACTS.wave_bounds
                    } else {
                        FACTS.trap_bounds
                    };
                    track.track == FACTS.trap_track
                        && [track.minimum, track.maximum, track.set] == bounds
                        && track.add == Some(FACTS.trap_increment)
                })
                || callback.reversible
                || callback.opening_only
                || callback.item_on_target.as_ref().is_none_or(|item| {
                    item.item != FACTS.net
                        || !item.selected_instance
                        || item.reusable
                        || item.count != FACTS.net_count
                        || item.replacement.is_some()
                        || item.target_replacement.is_some()
                        || item.target_remove
                })
                || callback.lever.is_some()
                || (callback.teleport.is_some() && !merchant_wave)
                || !callback.passages.is_empty()
                || (effects.encounter.is_some() && !merchant_wave)
                || effects.item_cycle.is_some()
                || effects.item_presence.is_some()
                || effects.portals.is_some()
                || effects.scene.is_some()
                || effects.transform.is_some()
                || effects.target_transform.is_some()
        })
    {
        return false;
    }
    let operations = usize::from(effects.portals.is_some())
        + usize::from(effects.item_cycle.is_some())
        + usize::from(effects.encounter.is_some())
        + usize::from(effects.scene.is_some())
        + usize::from(effects.reward_door.is_some())
        + usize::from(effects.party_transfer.is_some());
    if let Some(claimed_rewards) = effects
        .quest_completion
        .as_ref()
        .and_then(QuestCompletion::claimed_rewards)
    {
        let unique: std::collections::BTreeSet<_> = claimed_rewards.iter().collect();
        if claimed_rewards.len() > 8
            || unique.len() != claimed_rewards.len()
            || claimed_rewards.iter().any(|key| {
                !super::super::valid_quest_key(key) || !key.starts_with("oteryn:reward-claim.")
            })
            || callback.storage.is_empty()
            || callback.storage.iter().all(|storage| {
                storage.preserve || (storage.minimum..=storage.maximum).contains(&storage.set)
            })
            || callback.reversible
            || callback.native_rule.is_some()
            || operations > 0
            || effects.outfit_reward.is_some()
            || callback.monk_reward.is_some()
        {
            return false;
        }
    }
    let native_party_lever = super::super::make_believe::mimar_encounter(callback)
        || super::super::make_believe::maior_encounter(callback)
        || super::super::make_believe::phosphorus_encounter(callback)
        || super::timira_group::native_lever(callback);
    let shared_offering = callback.shared_encounter_offering().is_some();
    let room_lever = callback.trigger == Trigger::Use
        && !callback.has_state()
        && callback.selector.position.is_some()
        && matches!(
            effects
                .encounter
                .as_ref()
                .and_then(|room| room.phase.as_ref()),
            Some(EncounterPhase::RoomDeaths { .. } | EncounterPhase::GraveDanger(_))
        );
    let personal_encounter = effects.encounter.as_ref().is_some_and(|encounter| {
        callback.has_personal_state()
            && callback.requires_world_admission
            && callback.actor_kind == ActorKind::Player
            && matches!(callback.trigger, Trigger::Use | Trigger::StepIn)
            && callback.lever.is_none()
            && !callback.opening_only
            && !callback.reversible
            && (callback.offerings.is_empty()
                || (callback.vampire_coffin_fallback().is_some()
                    && callback.offerings.len() == FACTS.garlic_offerings
                    && callback.offerings.iter().all(|offering| {
                        offering.item == FACTS.garlic && offering.count == FACTS.garlic_count
                    })))
            && (callback.item_on_target.is_none() || deployment.is_some())
            && (encounter.players.len() == 1
                || deployment.is_some()
                || (callback.trigger == Trigger::Use
                    && callback.selector.native.is_some()
                    && matches!(encounter.phase, Some(EncounterPhase::WaveSequence(_)))))
            && (encounter.timing.is_none() || super::personal_trial::solo_room(callback))
            && effects.item_reward.is_none()
            && effects.outfit_reward.is_none()
    });
    let native_ward_lever = effects.encounter.as_ref().is_some_and(|encounter| {
        matches!(encounter.phase, Some(EncounterPhase::WardWaves(_)))
            && callback.trigger == Trigger::Use
            && callback.actor_kind == ActorKind::Player
            && callback.selector.native.is_some()
            && !callback.has_state()
            && !callback.reversible
            && callback.lever.is_none()
            && callback.offerings.is_empty()
            && callback.item_on_target.is_none()
            && callback.native_rule.is_none()
    });
    // An object that only starts the fight of the room it stands in.
    let open_room = effects.encounter.as_ref().is_some_and(|encounter| {
        matches!(&encounter.phase, Some(EncounterPhase::BossRoom(room)) if room.open)
            && callback.trigger == Trigger::Use
            && callback
                .selector
                .position
                .is_some_and(|at| encounter.contains(at))
            && !callback.has_state()
            && !callback.reversible
            && callback.lever.is_none()
            && callback.offerings.is_empty()
            && callback.item_on_target.is_none()
            && callback.native_rule.is_none()
    });
    let sequence = effects
        .encounter
        .as_ref()
        .and_then(|room| room.sequence.as_ref());
    if let Some(recovery) = effects.encounter_recovery
        && (!personal_encounter
            || callback.personal_room_entry().is_none()
            || !(1..=3_600_000).contains(&recovery.timeout_ms)
            || !pos(recovery.return_to)
            || effects.encounter.as_ref().is_none_or(|room| {
                room.monsters.len() != 1
                    || (recovery.return_to.floor == room.room_min.floor
                        && (room.room_min.x..=room.room_max.x).contains(&recovery.return_to.x)
                        && (room.room_min.y..=room.room_max.y).contains(&recovery.return_to.y))
            }))
    {
        return false;
    }
    if let Some(source) = &effects.encounter_victory
        && (!super::super::valid_quest_key(source)
            || callback.trigger != Trigger::StepIn
            || callback.actor_kind != ActorKind::Player
            || !callback.requires_world_admission
            || !callback.has_personal_state()
            || callback.teleport.is_none()
            || operations != 0)
    {
        return false;
    }
    if operations > 1
        || (operations > 0
            && ((!personal_encounter
                && !native_party_lever
                && !room_lever
                && !super::personal_trial::admitted(callback)
                && super::spike_mound::chances(callback).is_none()
                && !super::court_warlock::exact(callback)
                && !exact_arbaziloth
                && !exact_cradle
                && !exact_library
                && !super::exact_timed_encounter(callback)
                && !effects
                    .encounter
                    .as_ref()
                    .is_some_and(|e| e.skirmish.is_some())
                && !native_ward_lever
                && !open_room
                && !podzilla_room
                && !callback.starts_merchant_wave()
                && !shared_offering
                && sequence.is_none()
                && effects.scene.is_none()
                && (!lever || (effects.party_transfer.is_none() && callback.has_state())))
                || !callback.passages.is_empty()
                || (callback.teleport.is_some()
                    && !merchant_wave
                    && !personal_portal
                    && !callback.has_fenced_scene()))
            && !(effects.encounter.is_some() && super::asura_authored::admitted(callback)))
    {
        return false;
    }
    if effects
        .party_transfer
        .as_ref()
        .is_some_and(|party| !valid_party_transfer(callback, party))
    {
        return false;
    }
    if let Some(door) = &effects.reward_door
        && (!super::super::valid_quest_key(&door.claim)
            || !door.claim.starts_with("oteryn:reward-claim.")
            || !callback.reversible
            || callback.selector.action.is_none()
            || !callback.offerings.is_empty()
            || callback.item_on_target.is_some()
            || effects.outfit_reward.is_some()
            || effects.transform.is_some()
            || effects.facing.is_some()
            || effects.magic.is_some())
    {
        return false;
    }
    if let Some(pair) = &effects.portals
        && (pair.appearance == 0
            || pair.lifetime_us == Some(0)
            || pair.portals[0].position == pair.portals[1].position
            || pair
                .portals
                .iter()
                .any(|p| !pos(p.position) || !pos(p.destination)))
    {
        return false;
    }
    if let Some(cycle) = &effects.item_cycle
        && (!pos(cycle.position)
            || cycle.remove == 0
            || cycle.create == 0
            || cycle.remove == cycle.create)
    {
        return false;
    }
    if deployment.is_some()
        && !(effects.encounter.is_some()
            && callback.requires_world_admission
            && callback.has_state_writes()
            && callback.actor_kind == ActorKind::Player
            && matches!(callback.trigger, Trigger::Use | Trigger::StepIn)
            && !callback.reversible
            && !callback.opening_only
            && callback.lever.is_none()
            && callback.offerings.is_empty()
            && callback.passages.is_empty()
            && callback.teleport.is_none()
            && callback.item_reward().is_none()
            && effects.outfit_reward.is_none()
            && effects.mount_reward.is_none()
            && callback.item_on_target.as_ref().is_none_or(|item| {
                item.selected_instance && !item.target_remove && item.target_replacement.is_none()
            }))
    {
        return false;
    }
    if !super::ambush::valid(callback) {
        return false;
    }
    if let Some(spawn) = &effects.actor_relative_spawn
        && (callback.trigger != Trigger::Use
            || callback.actor_kind != super::ActorKind::Player
            || !callback.requires_world_admission
            || !callback.has_personal_state()
            || !callback.has_state_writes()
            || callback.opening_only
            || callback
                .item_on_target
                .as_ref()
                .is_some_and(|tool| !tool.selected_instance)
            || effects.encounter.is_some()
            || !super::super::valid_quest_key(&spawn.creature)
            || !spawn.creature.starts_with("oteryn:creature.")
            || spawn
                .resolve(Position {
                    x: 8,
                    y: 8,
                    floor: 0,
                })
                .is_none())
    {
        return false;
    }
    if let Some(encounter) = &effects.encounter {
        let in_room = |p: Position| encounter.contains(p);

        let unique_from: BTreeSet<_> = encounter.players.iter().map(|p| p.from).collect();
        let unique_to: BTreeSet<_> = encounter.players.iter().map(|p| p.to).collect();
        let unique_monsters: BTreeSet<_> = encounter.monsters.iter().map(|p| p.position).collect();
        let tbi_lever = callback.key == TBI_TECHNOMANCER_LEVER;
        let source_party = encounter.phase.is_some();
        let court = encounter.phase == Some(EncounterPhase::CourtWarlock);
        // A weekday rotation keeps its monsters beside each fight.
        let rotating = matches!(&encounter.phase, Some(EncounterPhase::BossRoom(room))
            if !room.rotation.is_empty());
        let open = matches!(&encounter.phase, Some(EncounterPhase::BossRoom(room)) if room.open);
        if open && !open_room {
            return false;
        }
        let delayed =
            court || rotating || open || (exact_library && callback.key.ends_with("/finale"));
        if let Some(EncounterPhase::Rebirth(phase)) = &encounter.phase
            && (encounter
                .monsters
                .first()
                .is_none_or(|boss| boss.creature != phase.boss)
                || !(1..=8).contains(&phase.vulnerable_forms.len())
                || encounter.monsters.len() != 1 + phase.vulnerable_forms.len()
                || phase.dormant_forms.len() != phase.vulnerable_forms.len()
                || phase
                    .vulnerable_forms
                    .iter()
                    .chain(&phase.dormant_forms)
                    .any(|key| {
                        !key.starts_with("oteryn:creature.") || !super::super::valid_quest_key(key)
                    })
                || !in_room(phase.refuge)
                || !in_room(phase.return_to)
                || phase.refuge == phase.return_to
                || !pos(phase.exit)
                || in_room(phase.exit)
                || !(1..=1_000_000).contains(&phase.heal)
                || !(1..=60_000).contains(&phase.window_ms)
                || !(phase.window_ms..=3_600_000).contains(&phase.attempt_ms))
        {
            return false;
        }
        if let Some(deployment) = deployment {
            if !encounter.players.is_empty() || encounter.timing.is_some() || source_party {
                return false;
            }
            match *deployment {
                EncounterDeployment::InPlace { ref on_clear, .. } => {
                    if !callback.selector.position.is_some_and(in_room)
                        || on_clear.as_ref().is_some_and(|wave| {
                            !pos(wave.destination)
                                || wave.destination.floor == encounter.room_min.floor
                                || !(1..=8).contains(&wave.monsters.len())
                                || wave
                                    .monsters
                                    .iter()
                                    .map(|monster| monster.position)
                                    .collect::<BTreeSet<_>>()
                                    .len()
                                    != wave.monsters.len()
                                || wave.monsters.iter().any(|monster| {
                                    let at = monster.position;
                                    at == wave.destination
                                        || at.floor != wave.destination.floor
                                        || at.x.abs_diff(wave.destination.x) >= 32
                                        || at.y.abs_diff(wave.destination.y) >= 32
                                        || !super::super::valid_quest_key(&monster.creature)
                                })
                        })
                    {
                        return false;
                    }
                }
                EncounterDeployment::Area {
                    minimum,
                    maximum,
                    destination,
                } => {
                    if !pos(minimum)
                        || minimum.floor != maximum.floor
                        || minimum.x > maximum.x
                        || minimum.y > maximum.y
                        || maximum.x - minimum.x >= 32
                        || maximum.y - minimum.y >= 32
                        || !in_room(destination)
                        || in_room(minimum)
                        || unique_monsters.contains(&destination)
                    {
                        return false;
                    }
                }
            }
        }
        let foreign_podzilla = !podzilla_room
            && encounter
                .phase
                .as_ref()
                .is_some_and(|phase| super::super::podzilla::room(phase).is_some());
        if let Some(EncounterPhase::TimedInteraction(timed)) = &encounter.phase
            && (encounter.monsters.len() != 1
                || !pos(timed.exit)
                || in_room(timed.exit)
                || !(1..=3_600_000).contains(&timed.limit_ms)
                || timed.victory_grace_ms > timed.limit_ms
                || match &timed.mechanic {
                    TimedMechanic::TileWindow {
                        tiles,
                        presses,
                        reuse_ms,
                        window_ms,
                        resets,
                        reset_percent,
                    } => {
                        !(1..=32).contains(&tiles.len())
                            || !(1..=32).contains(presses)
                            || !tiles.iter().all(|tile| pos(*tile) && in_room(*tile))
                            || tiles.iter().collect::<BTreeSet<_>>().len() != tiles.len()
                            || !(1..=timed.limit_ms).contains(reuse_ms)
                            || !(1..=timed.limit_ms).contains(window_ms)
                            || *resets > 8
                            || !(1..=99).contains(reset_percent)
                    }
                    TimedMechanic::Curse {
                        pole,
                        eject,
                        first_ms,
                        second_ms,
                        cast_interval_ms,
                        pole_reuse_ms,
                    } => {
                        !pos(pole.position)
                            || !in_room(pole.position)
                            || !pos(*eject)
                            || in_room(*eject)
                            || pole.appearance == 0
                            || [first_ms, second_ms, cast_interval_ms, pole_reuse_ms]
                                .into_iter()
                                .any(|time| !(1..=timed.limit_ms).contains(time))
                    }
                })
        {
            return false;
        }
        let opposed = encounter.phase == Some(EncounterPhase::OpposedForces);
        let sequence_invalid = encounter.sequence.as_ref().is_some_and(|sequence| {
            callback.trigger != Trigger::Use
                || callback.has_personal_state()
                || !callback.offerings.is_empty()
                || callback.item_on_target.is_some()
                || !sequence.valid(encounter, in_room)
                || super::super::source_deaths::rule(&sequence.death_transition).is_none_or(
                    |rule| {
                        !rule.encounter_only
                            || rule.quest != callback.quest
                            || sequence.waves.last().is_none_or(|wave| {
                                !rule.matches_creature(&wave.monsters[0].creature)
                            })
                    },
                )
        });
        if sequence_invalid
            || foreign_podzilla
            || encounter.busy.as_deref().is_some_and(|words| !super::boss_room::text(words))
            || matches!(encounter.phase, Some(EncounterPhase::RoomDeaths {
            timeout_ms, after_kill_ms, exit, ..
        }) if !(1..=3_600_000).contains(&timeout_ms) || after_kill_ms > timeout_ms || !pos(exit) || in_room(exit)
            || encounter.delayed_link_ms().is_some_and(|delay| delay >= timeout_ms))
            || (encounter.delayed_link_ms().is_some_and(|delay| {
                encounter.monsters.len() != 2 || !(1..=60_000).contains(&delay)
            }))
            || matches!(&encounter.phase, Some(EncounterPhase::WardWaves(waves))
            if callback.trigger != Trigger::Use || !waves.valid(encounter, in_room))
            || matches!(&encounter.phase, Some(EncounterPhase::BossRoom(room))
            if callback.trigger != Trigger::Use
                || callback.actor_kind != ActorKind::Player
                || !room.valid(encounter, &in_room))
            || matches!(&encounter.phase, Some(EncounterPhase::GraveDanger(grave))
            if callback.trigger != Trigger::Use || !grave.valid(encounter, in_room))
            || matches!(&encounter.phase, Some(EncounterPhase::CracklerVortex(room))
            if callback.trigger != Trigger::Use || !room.valid(encounter, in_room))
            || opposed != encounter.skirmish.is_some()
            || encounter.skirmish.as_ref().is_some_and(|s| {
                s.defenders == 0
                    || s.defenders >= encounter.monsters.len()
                    || s.strike_max_damage.contains(&0)
                    || !(500..=10_000).contains(&s.strike_period_ms)
                    || !(s.strike_period_ms..=3_600_000).contains(&s.deadline_ms)
                    || !pos(s.exit)
                    || in_room(s.exit)
                    || s.boss.position == s.escort.position
                    || [&s.boss, &s.escort].into_iter().any(|m| {
                        !in_room(m.position) || !super::super::valid_quest_key(&m.creature)
                    })
                    || callback.trigger != Trigger::Use
                    || callback.actor_kind != ActorKind::Player
                    || callback.has_state()
                    || encounter.players.len() > 5
            })
            || (encounter.visit_timeout.is_some() && encounter.return_after_ms.is_some())
            || encounter.visit_timeout.is_some_and(|timeout| {
                !personal_encounter
                    || source_party
                    || callback.trigger != Trigger::StepIn
                    || !callback.return_on_failure
                    || !callback.has_repeating_clock()
                    || timeout.victory_index.is_some_and(|index| {
                        index >= encounter.monsters.len() || encounter.phase.is_some()
                    })
                    || !(1..=3_600).contains(&timeout.seconds)
                    || !pos(timeout.exit)
                    || in_room(timeout.exit)
                    || !matches!(encounter.players.as_slice(), [player]
                        if callback.selector.native.as_ref().is_some_and(|source| source.position == player.from))
            })
            || encounter.return_after_ms.is_some_and(|delay| {
                !(1..=3_600_000).contains(&delay)
                    || source_party
                    || (callback.personal_room_entry().is_none()
                        && !((personal_encounter || native_party_lever)
                            && encounter.return_position.is_some()))
            })
            || encounter.return_position.is_some_and(|destination| {
                encounter.return_after_ms.is_none() || !pos(destination) || in_room(destination)
            })
            || encounter.phase.as_ref().is_some_and(|phase| {
                let EncounterPhase::WaveSequence(sequence) = phase else {
                    return false;
                };
                !(1..=3600).contains(&sequence.timeout_seconds)
                    || !pos(sequence.exit)
                    || in_room(sequence.exit)
                    || sequence.waves.len() > 8
                    || (sequence.waves.is_empty() && encounter.monsters.len() != 1)
                    || sequence
                        .waves
                        .last()
                        .is_some_and(|wave| wave.monsters.len() != 1 || wave.morph.is_some())
                    || sequence.waves.iter().any(|wave| {
                        !(if wave.linked_health { 2 } else { 1 }..=8).contains(&wave.monsters.len())
                            || (wave.linked_health
                                && wave
                                    .monsters
                                    .windows(2)
                                    .any(|pair| pair[0].creature != pair[1].creature))
                            || wave.morph.as_ref().is_some_and(|morph| {
                                !pos(morph.tile)
                                    || !in_room(morph.tile)
                                    || morph.appearance == 0
                                    || !super::super::valid_quest_key(&morph.creature)
                                    || wave.monsters.len() != 1
                            })
                            || wave.monsters.iter().any(|monster| {
                                !pos(monster.position)
                                    || !in_room(monster.position)
                                    || !super::super::valid_quest_key(&monster.creature)
                            })
                            || wave
                                .monsters
                                .iter()
                                .map(|monster| monster.position)
                                .collect::<BTreeSet<_>>()
                                .len()
                                != wave.monsters.len()
                    })
            })
            || (court && !super::court_warlock::exact(callback))
            || (encounter.phase == Some(EncounterPhase::Cradle) && !exact_cradle)
            || (encounter.phase == Some(EncounterPhase::SecretLibrary) && !exact_library)
            || (encounter.phase == Some(EncounterPhase::Arbaziloth) && !exact_arbaziloth)
            || (encounter.minimum_level == 0
                && !source_party
                && deployment.is_none()
                && encounter.group_lease.is_none()
                && !callback.starts_merchant_wave()
                && !shared_offering)
            || if let Some(timing) = encounter.timing {
                (if let Some(exit) = timing.eject_to {
                    !super::personal_trial::solo_room(callback)
                        || timing.spawn_after_ms != 0
                        || !pos(exit)
                        || in_room(exit)
                } else {
                    !encounter.players.is_empty() || !(1..=60_000).contains(&timing.spawn_after_ms)
                }) || !callback.offerings.is_empty()
                    || (callback.item_on_target.is_some()
                        && !callback.starts_merchant_wave()
                        && !super::personal_trial::damselfly_lure(callback)
                        && super::spike_mound::chances(callback).is_none()
                        && !shared_offering)
                    || callback.experience.is_some()
                    || callback.monk_reward.is_some()
                    || callback.native_rule.is_some()
                    || callback.item_reward().is_some()
                    || effects.outfit_reward.is_some()
                    || effects.mount_reward.is_some()
                    || timing.reset_after_ms <= timing.spawn_after_ms
                    || timing.reset_after_ms > 3_600_000
                    || (u64::from(encounter.room_max.x.saturating_sub(encounter.room_min.x)) + 1)
                        * (u64::from(encounter.room_max.y.saturating_sub(encounter.room_min.y)) + 1)
                        > 4096
            } else if let Some(group) = &encounter.group_lease {
                !encounter.players.is_empty()
                    || callback.trigger != Trigger::Use
                    || callback.actor_kind != ActorKind::Player
                    || callback.lever.is_none()
                    || !callback.reversible
                    || callback.has_state()
                    || callback.native_rule.is_some()
                    || callback.item_on_target.is_some()
                    || !callback.offerings.is_empty()
                    || source_party
                    || group.boss_forms.len() > 8
                    || group.boss_forms.iter().collect::<BTreeSet<_>>().len()
                        != group.boss_forms.len()
                    || group
                        .boss_forms
                        .iter()
                        .any(|form| !super::super::valid_quest_key(form))
                    || group.boss_forms.first().is_some_and(|first| {
                        encounter
                            .monsters
                            .iter()
                            .filter(|monster| monster.creature == *first)
                            .count()
                            != 1
                            || encounter
                                .monsters
                                .iter()
                                .any(|monster| group.boss_forms[1..].contains(&monster.creature))
                    })
                    || !pos(group.staging_min)
                    || !pos(group.staging_max)
                    || !group.contains(group.staging_max)
                    || !in_room(group.arrival)
                    || unique_monsters.contains(&group.arrival)
                    || !(1..=3_600_000).contains(&group.duration_ms)
                    || (group.staging_min.floor == encounter.room_min.floor
                        && group.staging_min.x <= encounter.room_max.x
                        && encounter.room_min.x <= group.staging_max.x
                        && group.staging_min.y <= encounter.room_max.y
                        && encounter.room_min.y <= group.staging_max.y)
            } else if tbi_lever {
                !encounter.players.is_empty()
                    || callback.quest != FACTS.secret_service
                    || callback.selector.position != Some(FACTS.technomancer_position)
                    || callback.has_state()
                    || callback.lever != Some(FACTS.lever_appearances)
                    || !callback.reversible
                    || callback.trigger != Trigger::Use
                    || callback.actor_kind != ActorKind::Player
                    || callback.item_on_target.is_some()
                    || callback.native_rule.is_some()
                    || !callback.offerings.is_empty()
                    || deployment.is_some()
                    || source_party
                    || encounter.monsters.len() != FACTS.technomancer_count
            } else {
                deployment.is_none()
                    && !open
                    && !(1..=if encounter.phase.is_some() { 16 } else { 8 })
                        .contains(&encounter.players.len())
            }
            || (!tbi_lever && !(usize::from(!delayed)..=if source_party { 16 } else { 8 })
                .contains(&encounter.monsters.len()))
            || (tbi_lever && (encounter.timing.is_some() || encounter.group_lease.is_some()))
            || (encounter.phase.is_some() && encounter.timing.is_some())
            || (encounter.group_lease.is_some() && encounter.timing.is_some())
            || (callback.reversible && !source_party && encounter.group_lease.is_none() && !tbi_lever)
            || unique_from.len() != encounter.players.len()
            || (unique_to.len() != encounter.players.len() && !source_party)
            || (!tbi_lever && unique_monsters.len() != encounter.monsters.len())
            || !unique_to.is_disjoint(&unique_monsters)
            || encounter.spectator_bounds.is_some_and(|[min, max]| {
                !pos(min)
                    || !pos(max)
                    || min.floor != encounter.room_min.floor
                    || max.floor != min.floor
                    || min.x > max.x
                    || min.y > max.y
            })
            || !pos(encounter.room_min)
            || !pos(encounter.room_max)
            || encounter.room_min.floor != encounter.room_max.floor
            || encounter.room_min.x > encounter.room_max.x
            || encounter.room_min.y > encounter.room_max.y
            || encounter.players.iter().any(|p| {
                !pos(p.from)
                    || !pos(p.to)
                    || !in_room(p.to)
                    || (in_room(p.from) && callback.personal_room_entry() != Some(p.from))
            })
            || encounter.monsters.iter().any(|m| {
                !pos(m.position)
                    || !in_room(m.position)
                    || !super::super::valid_quest_key(&m.creature)
                    || (!m.alternatives.is_empty()
                        && (!personal_encounter
                            || callback.trigger != Trigger::StepIn
                            || m.alternatives.len() > 3
                            || m.alternatives
                                .iter()
                                .chain([&m.creature])
                                .collect::<BTreeSet<_>>()
                                .len()
                                != m.alternatives.len() + 1
                            || m.alternatives.iter().any(|key| {
                                !super::super::valid_quest_key(key)
                                    || !key.starts_with("oteryn:creature.")
                            })))
            })
        {
            return false;
        }
    }
    true
}

#[cfg(test)]
include!("effects_tests.rs");

fn valid_player_speech(text: &str) -> bool {
    !text.is_empty()
        // CHAT0-RL-01: 255 Unicode scalars, each at most four UTF-8 bytes.
        && text.len() <= 1_020
        && text.chars().count() <= 255
        && text.trim() == text
        && !text.chars().any(char::is_control)
}

fn valid_reward_chance(callback: &Callback, chance: &RewardChance) -> bool {
    // Only a personal, once-only item grant and its storage writes may be
    // rolled. Miss receipts can therefore skip all mutable callback effects.
    let effects = &*callback.effects;
    chance.numerator > 0
        && chance.numerator < chance.denominator
        && chance.success_effect != 0
        && chance.retry_effect != 0
        && valid_player_speech(&chance.success_speech)
        && valid_player_speech(&chance.retry_speech)
        && effects.item_reward.is_some()
        && *effects
            == (CallbackEffects {
                item_reward: effects.item_reward.clone(),
                reward_chance: effects.reward_chance.clone(),
                ..CallbackEffects::default()
            })
        && callback.item_reward.is_none()
        && callback.requires_world_admission
        && callback.trigger == Trigger::Use
        && callback.actor_kind == ActorKind::Player
        && !callback.reversible
        && !callback.opening_only
        && callback.lever.is_none()
        && callback.passages.is_empty()
        && callback.teleport.is_none()
        && callback.remote_teleport.is_none()
        && callback.disguise.is_none()
        && callback.offerings.is_empty()
        && callback.item_on_target.is_none()
        && callback.operation_count() == 0
        && callback.native_rule.is_none()
        && callback.world_change.is_none()
        && callback.experience.is_none()
        && callback.success_message.is_none()
        && !callback.completes
        && callback.monk_reward.is_none()
        && callback.achievements.is_empty()
        && callback.storage.iter().all(|state| {
            !state.read_only
                && !state.increment
                && !state.at_least
                && state.set_if.is_none()
                && state.add.is_none()
        })
        && callback
            .storage
            .iter()
            .any(|state| !state.preserve && !(state.minimum..=state.maximum).contains(&state.set))
}

#[cfg(test)]
mod boss_phase_tests;

#[cfg(test)]
#[path = "passage_window_tests.rs"]
mod passage_window_tests;
