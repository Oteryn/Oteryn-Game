//! Bounded world effects. The Quest writer owns durable outfit grants; Channel owns projections.
use super::*;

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
        self.dormant != 0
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
        "oteryn:quest-callback/authored-shards/cut-tide-veil" => {
            (53542, "oteryn:item.tibia.i53692")
        }
        "oteryn:quest-callback/authored-shards/cut-whisper-reed" => {
            (53532, "oteryn:item.tibia.i53693")
        }
        _ => return false,
    };
    callback.quest == "oteryn:quest.authored.shards_of_a_broken_moon_quest"
        && callback.requires_world_admission
        && callback
            .selector
            .native
            .as_ref()
            .is_some_and(|target| target.appearance == appearance)
        && reward.item == sample
        && reward.count == 1
        && reward.additional.is_empty()
        && callback.item_on_target.as_ref().is_some_and(|tool| {
            tool.item == "oteryn:item.tibia.i9594"
                && tool.count == 1
                && tool.selected_instance
                && tool.reusable
                && !tool.target_remove
                && tool.ingredients.is_empty()
                && tool
                    .alternatives
                    .iter()
                    .map(String::as_str)
                    .eq(["oteryn:item.tibia.i9596", "oteryn:item.tibia.i9598"])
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

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CallbackEffects {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eject_players: Option<super::EjectPlayers>,
    /// The appearance the selected placement must show now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires_form: Option<u16>,
    /// A tile swap the callback needs to be open; it does not match otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires_swap: Option<String>,
    /// The form `reset_after_ms` restores instead of the form before this callback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_to: Option<u16>,
    /// Alternative Use rows of one source, told apart by disjoint stored values.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub storage_branch: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timed_swap: Option<super::TimedSwap>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timed_swap_close: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub add_item: Option<GroundAddItem>,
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
    /// A successful selected weapon roll transforms the source and attempts this spawn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weapon_destruction: Option<EncounterMonster>,
    pub transform: Option<u16>,
    /// One of two mutually exclusive effects for an exact live tool target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub random_outcome: Option<RandomOutcome>,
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
    /// Base vocation checked by the fenced writer, including promoted characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_vocation: Option<String>,
    /// Resolve a value-free step landing through the current Character hometown owner.
    #[serde(default, skip_serializing_if = "is_false")]
    pub return_home: bool,
    /// Empty the exact selected vessel only when this liquid is present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pour_fluid: Option<u8>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_ritual: Option<super::SharedRitual>,
    /// Stage an immediate native wave with the fenced source callback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encounter_deployment: Option<EncounterDeployment>,
    /// Independent creature spawn at an offset from the player who committed the Use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor_relative_spawn: Option<ActorRelativeSpawn>,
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
    pub fn overlaps_room(&self, other: &Self) -> bool {
        self.room_min.floor == other.room_min.floor
            && self.room_min.x <= other.room_max.x
            && other.room_min.x <= self.room_max.x
            && self.room_min.y <= other.room_max.y
            && other.room_min.y <= self.room_max.y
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
    pub seconds: u32,
    pub exit: Position,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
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
            && self.transition.starts_with("oteryn:quest-transition/")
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
        self.effects.place_item == Some(12187)
            && self.trigger == Trigger::Use
            && self.teleport.is_some()
            && self.effects.merchant_entrance.is_some()
            && self.effects.encounter.as_ref().is_some_and(|encounter| {
                encounter.monsters.len() == 7
                    && encounter
                        .timing
                        .is_some_and(|timing| timing.reset_after_ms == 300_000)
                    && encounter
                        .monsters
                        .iter()
                        .all(|monster| monster.creature == "oteryn:creature.travelling_merchant")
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
        && add
            .magic
            .iter()
            .all(|cue| (1..=255).contains(&cue.effect) && (-15..=0).contains(&cue.position.floor))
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
pub const TBI_TECHNOMANCER_LEVER: &str =
    "oteryn:quest-callback/secret-service-tbi-technomancer-lever";

pub(super) fn valid(callback: &Callback) -> bool {
    if callback
        .effects
        .shared_trial
        .as_ref()
        .is_some_and(|trial| !trial.valid(callback))
    {
        return false;
    }
    let effects = &callback.effects;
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
    if effects.base_vocation.as_deref().is_some_and(|vocation| {
        !matches!(
            vocation,
            "druid" | "sorcerer" | "paladin" | "knight" | "monk"
        ) || callback.trigger != Trigger::Use
            || !callback.requires_world_admission
            || !(effects.paired_transform.is_some()
                || callback
                    .item_on_target
                    .as_ref()
                    .is_some_and(|input| input.selected_instance))
    }) {
        return false;
    }
    if effects.return_home
        && (callback.actor_kind != ActorKind::Player
            || callback.trigger != Trigger::StepIn
            || callback.selector.native.is_none()
            || callback.teleport.is_some()
            || callback.remote_teleport.is_some()
            || callback.has_state()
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
    if effects.floor_reward.as_ref().is_some_and(|item| {
        effects.transient_spawn.is_none()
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
        effect == 0 || effect > 255 || callback.selector.target_definition.is_none()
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
            && ((callback.trigger != Trigger::Use && deployment.is_none())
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
            || (!callback.offerings.is_empty() && !paid_craft)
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
        || effects
            .failure_magic
            .is_some_and(|effect| effect == 0 || effect > 255 || !effects.force_failure_teleport)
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
            || callback.trigger != Trigger::Use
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
    if !effects.alternative_rewards.is_empty()
        && (!effects.item_reward_per_use
            || effects.alternative_rewards.len() > 7
            || callback.item_reward.is_some()
            || !callback.state_operations.is_empty()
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
                || !quest.starts_with("oteryn:quest.")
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
            !callback
                .key
                .starts_with("oteryn:quest-callback/spike-daily/middle-charge-")
                || callback.trigger != Trigger::Use
                || callback.actor_kind != ActorKind::Player
                || !callback.requires_world_admission
                || callback.teleport.is_some()
                || callback.remote_teleport.is_some()
                || !callback.item_on_target.as_ref().is_some_and(|tool| {
                    tool.selected_instance
                        && (tool.replacement.as_deref() == Some("oteryn:item.tibia.i19216")
                            || (tool.reusable && tool.item == "oteryn:item.tibia.i19216"))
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
            !callback
                .key
                .starts_with("oteryn:quest-callback/bigfoot-daily/crystal-keeper-")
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
        track.track == "oteryn:quest-progress/crystalserver/quest/u8_7/rottin_wood_and_the_married_men/mission03"
            && track.minimum == 1 && track.maximum == 1 && track.preserve
    })
    };
    if effects.loot_merchant
        && (callback.trigger != Trigger::Use
            || callback.actor_kind != ActorKind::Player
            || !callback.requires_world_admission
            || !mission_active()
            || callback.selector.appearance != Some(12189)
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
                track.track == "oteryn:quest-progress/crystalserver/kv/rottinwood-corpsecount"
                    && track.minimum == 0
                    && track.maximum == 4
                    && track.add == Some(1)
                    && track.set == 5
            })
            || callback.item_reward().as_ref().is_none_or(|reward| {
                reward.item != "oteryn:item.tibia.i3035"
                    || reward.count != 1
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
            appearance != 12187
                || callback.selector.appearance != Some(10480)
                || callback.trigger != Trigger::Use
                || callback.actor_kind != ActorKind::Player
                || !callback.requires_world_admission
                || !mission_active()
                || !callback.storage.iter().any(|track| {
                    let bounds = if merchant_wave { (4, 4, 5) } else { (0, 3, 4) };
                    track.track == "oteryn:quest-progress/crystalserver/kv/rottinwood-trap-count"
                        && (track.minimum, track.maximum, track.set) == bounds
                        && track.add == Some(1)
                })
                || callback.reversible
                || callback.opening_only
                || callback.item_on_target.as_ref().is_none_or(|item| {
                    item.item != "oteryn:item.tibia.i12186"
                        || !item.selected_instance
                        || item.reusable
                        || item.count != 1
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
            Some(EncounterPhase::RoomDeaths { .. })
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
                    && callback.offerings.len() == 3
                    && callback.offerings.iter().all(|offering| {
                        offering.item == "oteryn:item.tibia.i3083" && offering.count == 1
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
        let in_room = |p: Position| {
            p.floor == encounter.room_min.floor
                && (encounter.room_min.x..=encounter.room_max.x).contains(&p.x)
                && (encounter.room_min.y..=encounter.room_max.y).contains(&p.y)
        };

        let unique_from: BTreeSet<_> = encounter.players.iter().map(|p| p.from).collect();
        let unique_to: BTreeSet<_> = encounter.players.iter().map(|p| p.to).collect();
        let unique_monsters: BTreeSet<_> = encounter.monsters.iter().map(|p| p.position).collect();
        let tbi_lever = callback.key == TBI_TECHNOMANCER_LEVER;
        let source_party = encounter.phase.is_some();
        let court = encounter.phase == Some(EncounterPhase::CourtWarlock);
        let delayed = court || (exact_library && callback.key.ends_with("/finale"));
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
            || matches!(encounter.phase, Some(EncounterPhase::RoomDeaths {
            timeout_ms, after_kill_ms, exit, ..
        }) if !(1..=3_600_000).contains(&timeout_ms) || after_kill_ms > timeout_ms || !pos(exit) || in_room(exit)
            || encounter.delayed_link_ms().is_some_and(|delay| delay >= timeout_ms))
            || (encounter.delayed_link_ms().is_some_and(|delay| {
                encounter.monsters.len() != 2 || !(1..=60_000).contains(&delay)
            }))
            || matches!(&encounter.phase, Some(EncounterPhase::WardWaves(waves))
            if callback.trigger != Trigger::Use || !waves.valid(encounter, in_room))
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
                    || callback.quest != "oteryn:quest.secret_service_quest"
                    || callback.selector.position != Some(Position { x: 32576, y: 31862, floor: -14 })
                    || callback.has_state()
                    || callback.lever != Some([2772, 2773])
                    || !callback.reversible
                    || callback.trigger != Trigger::Use
                    || callback.actor_kind != ActorKind::Player
                    || callback.item_on_target.is_some()
                    || callback.native_rule.is_some()
                    || !callback.offerings.is_empty()
                    || deployment.is_some()
                    || source_party
                    || encounter.monsters.len() != 19
            } else {
                deployment.is_none()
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
mod reward_door_tests {
    use super::*;

    #[test]
    fn reward_door_checks_the_claim_without_shadow_progress_or_other_effects() -> Result<(), String>
    {
        let callback = super::super::load()?
            .into_iter()
            .find(|row| row.key == "oteryn:quest-callback/annihilator-reward-door")
            .ok_or("reward door")?;
        assert!(valid(&callback));
        for change in 0..5 {
            let mut invalid = callback.clone();
            match change {
                0 => {
                    invalid.effects.reward_door.as_mut().ok_or("door")?.claim =
                        "oteryn:quest.shadow".into()
                }
                1 => invalid.reversible = false,
                2 => invalid.selector.action = None,
                3 => invalid.effects.transform = Some(5114),
                _ => invalid.storage.push(Storage {
                    set_if: None,
                    track: "oteryn:quest.shadow".into(),
                    minimum: 0,
                    maximum: 1,
                    set: 0,
                    preserve: true,
                    increment: false,
                    at_least: false,
                    add: None,
                    read_only: false,
                }),
            }
            assert!(!valid(&invalid));
        }
        Ok(())
    }
}

#[cfg(test)]
mod party_transfer_tests {
    use super::*;

    #[test]
    fn source_party_rite_is_bounded_and_exclusive() -> Result<(), String> {
        let source = super::super::load()?
            .into_iter()
            .find(|row| row.key.ends_with("desert-dungeon-party-rite"))
            .ok_or("source rite")?;
        assert!(valid(&source));
        for change in 0..8 {
            let mut row = source.clone();
            match change {
                0 => row
                    .effects
                    .party_transfer
                    .as_mut()
                    .ok_or("party")?
                    .stations
                    .clear(),
                1 => {
                    let party = row.effects.party_transfer.as_mut().ok_or("party")?;
                    party.stations[1].to = party.stations[0].to;
                }
                2 => {
                    row.effects.party_transfer.as_mut().ok_or("party")?.stations[0].vocation =
                        "none".into()
                }
                3 => {
                    row.effects
                        .party_transfer
                        .as_mut()
                        .ok_or("party")?
                        .activation_appearance = 2774
                }
                4 => row.offerings.pop().map(|_| ()).ok_or("offering")?,
                5 => row.storage.clear(),
                6 => {
                    row.effects.encounter = super::super::load()?
                        .into_iter()
                        .find(|row| row.key.ends_with("annihilator-entry"))
                        .ok_or("encounter")?
                        .effects
                        .encounter
                        .clone()
                }
                7 => row.reversible = false,
                _ => unreachable!(),
            }
            assert!(!valid(&row), "invalid party change {change}");
        }
        Ok(())
    }
}

#[cfg(test)]
mod speech_tests {
    use super::*;

    #[test]
    fn qm46_public_speech_is_bounded_and_player_only() -> Result<(), String> {
        let original = super::super::load()?
            .into_iter()
            .find(|c| c.key == "oteryn:quest-callback/children-grease")
            .ok_or("grease callback")?;
        assert!(valid(&original));
        for text in [
            String::new(),
            "x".repeat(256),
            " whitespace ".into(),
            "tab\t".into(),
            "line\nbreak".into(),
            "nul\0".into(),
        ] {
            let mut callback = original.clone();
            callback.effects.player_speech = Some(text);
            assert!(!valid(&callback));
        }
        let mut monster = original;
        monster.actor_kind = ActorKind::Monster;
        assert!(!valid(&monster));
        Ok(())
    }
}

#[cfg(test)]
mod unicode_speech_tests {
    #[test]
    fn qm46_authored_public_speech_accepts_chat_unicode_boundaries() -> Result<(), String> {
        let mut callback = super::super::load()?
            .into_iter()
            .find(|c| c.key == "oteryn:quest-callback/children-grease")
            .ok_or("grease callback")?;
        for scalar in ["x", "é", "界", "🦋"] {
            callback.effects.player_speech = Some(scalar.repeat(255));
            let document = serde_json::json!({"schema": 1, "callbacks": [&callback]});
            super::super::parse(&document.to_string())?;
            callback.effects.player_speech = Some(scalar.repeat(256));
            let document = serde_json::json!({"schema": 1, "callbacks": [&callback]});
            assert!(super::super::parse(&document.to_string()).is_err());
        }
        Ok(())
    }
}

#[cfg(test)]
mod phase_tests {
    #[test]
    fn drume_source_registers_opposed_forces_and_fugue_entry() -> Result<(), String> {
        let callbacks = super::super::load()?;
        let drume = callbacks
            .iter()
            .find(|row| row.key.ends_with("lion-drume-entry"))
            .ok_or("Drume entry")?;
        let encounter = drume.effects.encounter.as_ref().ok_or("Drume room")?;
        let battle = encounter.skirmish.as_ref().ok_or("opposed forces")?;
        assert_eq!(encounter.phase, Some(super::EncounterPhase::OpposedForces));
        assert!(
            encounter
                .monsters
                .iter()
                .all(|monster| monster.creature != battle.boss.creature)
        );
        assert!(drume.selector.native.is_some());
        let mut invalid = drume.clone();
        invalid
            .effects
            .encounter
            .as_mut()
            .ok_or("room")?
            .skirmish
            .as_mut()
            .ok_or("battle")?
            .defenders = encounter.monsters.len();
        assert!(!super::valid(&invalid));
        for row in callbacks
            .iter()
            .filter(|row| row.key.contains("lion-fugue-entry"))
        {
            assert!(super::super::personal_trial::admitted(row));
        }
        super::super::super::loader::load_embedded_quest_state("drume-test")
            .map_err(|err| format!("{err:?}"))?;
        Ok(())
    }

    #[test]
    fn production_cults_callback_is_source_qualified() -> Result<(), String> {
        let callbacks = super::super::load()?;
        let callback = callbacks
            .iter()
            .find(|c| c.key == "oteryn:quest-callback/engenc2/cults-essence")
            .ok_or("Cults callback is not registered")?;
        let encounter = callback
            .effects
            .encounter
            .as_ref()
            .ok_or("Cults encounter missing")?;
        assert_eq!(encounter.phase, Some(super::EncounterPhase::Cults));
        assert_eq!(encounter.players.len(), 5);
        assert_eq!(encounter.monsters.len(), 10);
        assert!(
            encounter
                .players
                .iter()
                .all(|p| p.to == encounter.players[0].to)
        );
        Ok(())
    }

    #[test]
    fn cults_phase_is_an_authored_encounter_input() -> Result<(), serde_json::Error> {
        let encounter: super::Encounter = serde_json::from_value(serde_json::json!({
            "minimum_level": 0, "players": [], "monsters": [],
            "room_min": {"x":33084,"y":31907,"floor":-15},
            "room_max": {"x":33114,"y":31933,"floor":-15},
            "phase": "cults_boss_phase_closures"
        }))?;
        let encoded = serde_json::to_value(encounter)?;
        assert_eq!(encoded["phase"], "cults_boss_phase_closures");
        Ok(())
    }
}

#[cfg(test)]
mod timed_item_placement_tests {
    use super::*;

    #[test]
    fn timed_item_placement_requires_selected_payment_and_journal_write() -> Result<(), String> {
        let source = super::super::load()?
            .into_iter()
            .find(|row| row.key.ends_with("thieves-guild-cathedral-note"))
            .ok_or("Cathedral note")?;
        let placement = source
            .effects
            .timed_item_placement
            .ok_or("wall note placement")?;
        assert_eq!(
            (placement.appearance, placement.lifetime_ms),
            (7872, 300_000)
        );
        assert!(valid(&source));

        let mut invalid = source.clone();
        invalid
            .item_on_target
            .as_mut()
            .ok_or("note payment")?
            .selected_instance = false;
        assert!(!valid(&invalid));

        let mut invalid = source.clone();
        invalid.storage.clear();
        assert!(!valid(&invalid));

        let mut invalid = source;
        invalid.effects.shared.timed_item_placement = Some(TimedItemPlacement {
            lifetime_ms: 0,
            ..placement
        });
        assert!(!valid(&invalid));
        Ok(())
    }
}

#[cfg(test)]
mod hidden_threats_tests {
    use super::*;

    #[test]
    fn q115_hidden_threats_carried_transforms_are_disjoint_and_fenced() -> Result<(), String> {
        let callbacks = super::super::load()?;
        let find = |name: &str| {
            callbacks
                .iter()
                .find(|callback| {
                    callback
                        .key
                        .strip_prefix("oteryn:quest-callback/hidden-threats/")
                        == Some(name)
                })
                .ok_or_else(|| format!("missing Hidden Threats callback {name}"))
        };
        let left = find("merge-27265")?;
        let right = find("merge-27266")?;
        assert!(disjoint_operands(left, right));
        assert!(!disjoint_operands(left, left));
        assert!(valid(left));
        for change in 0..4 {
            let mut invalid = left.clone();
            match change {
                0 => invalid.requires_world_admission = false,
                1 => {
                    invalid
                        .item_on_target
                        .as_mut()
                        .ok_or("tool")?
                        .selected_instance = false
                }
                2 => invalid.item_on_target.as_mut().ok_or("tool")?.count = 2,
                _ => invalid.effects.transform = Some(7823),
            }
            assert!(!valid(&invalid));
        }
        let mut heat = find("heat-first")?.clone();
        assert!(disjoint_operands(&heat, find("heat-second")?));
        assert!(
            heat.effects.target_decay.is_none(),
            "the donor lava has no decay definition"
        );
        heat.effects.target_decay = Some(TargetDecay {
            to: 7824,
            after_ms: 1000,
        });
        assert!(valid(&heat));
        heat.effects.target_decay.as_mut().ok_or("decay")?.after_ms = 0;
        assert!(!valid(&heat));
        Ok(())
    }

    #[test]
    fn q115_hidden_threats_has_both_questline_claims_and_retained_room_routes() -> Result<(), String>
    {
        let callbacks = super::super::load()?;
        let catalogue = super::super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        for callback in callbacks
            .iter()
            .filter(|c| c.key.contains("/hidden-threats/"))
        {
            assert_eq!(callback.quest, "oteryn:quest.tibia_tales");
            assert!(
                catalogue.catalogue().transition(&callback.key).is_some(),
                "{}",
                callback.key
            );
        }
        let old_pin = crate::quest::published_quest_pins::hash(
            b"3e47096ea96ec29008c3666724672aeea3489bcd8e02ce3131c5be0a2837f05f",
        );
        assert!(
            crate::quest::npc_rules::legacy_defaults(
                catalogue.catalogue(),
                "oteryn:quest.tibia_tales",
                &old_pin,
            )
            .is_some(),
            "an existing Tibia Tales character must still be admitted"
        );
        let exits: Vec<_> = callbacks
            .iter()
            .filter(|c| c.key.contains("/hidden-threats/fragments-"))
            .collect();
        assert_eq!(exits.len(), 5);
        assert!(
            exits
                .iter()
                .all(|exit| exit.effects.required_claimed_rewards.len() == 2)
        );
        let rooms: Vec<_> = callbacks
            .iter()
            .filter(|c| c.key.contains("/hidden-threats/cave-spider-"))
            .collect();
        assert_eq!(rooms.len(), 2);
        assert!(
            rooms
                .iter()
                .all(|room| room.personal_room_entry().is_some())
        );
        Ok(())
    }
}

#[cfg(test)]
mod king_zelos_tests {
    use super::*;

    #[test]
    fn king_zelos_ritual_is_loaded_from_the_grave_danger_lever() -> Result<(), String> {
        let rows = super::super::load()?;
        let lever = rows
            .iter()
            .find(|row| row.key.ends_with("questpc7-grave-zelos-lever"))
            .ok_or("King Zelos lever")?;
        let encounter = lever
            .effects
            .encounter
            .as_ref()
            .ok_or("King Zelos encounter")?;
        assert_eq!(encounter.phase, Some(EncounterPhase::KingZelos));
        assert!(
            encounter
                .monsters
                .iter()
                .any(|monster| monster.creature == "oteryn:creature.king_zelos")
        );
        let objective = crate::quest::death_objectives::load()?
            .iter()
            .find(|rule| rule.key == crate::quest::grave_danger::ZELOS_DEATH)
            .ok_or("King Zelos death objective")?;
        assert!(objective.guardian.is_none());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn q115_elemental_machine_routes_and_latch_load() -> Result<(), String> {
        let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = crate::quest::world_callbacks::load_for(loaded.catalogue())?;
        let elemental: Vec<_> = callbacks
            .iter()
            .filter(|callback| callback.quest == crate::quest::elemental_spheres::QUEST)
            .collect();
        let transport: Vec<_> = elemental
            .iter()
            .filter(|row| row.effects.paired_transform.is_some() && row.teleport.is_some())
            .collect();
        assert_eq!(transport.len(), 8);
        for route in transport {
            let book = crate::quest::world_callbacks::primary_transition(route)?;
            assert!(matches!(book.effects.as_slice(), [effect]
                if matches!(effect.effect, crate::quest::QuestEffectKind::AddWithBinding { delta: -20, .. })));
            assert!(elemental.iter().any(|fallback| {
                fallback.selector == route.selector
                    && fallback.teleport.is_none()
                    && fallback.effects.paired_transform == route.effects.paired_transform
                    && crate::quest::world_callbacks::phase::exclusive(route, fallback)
            }));
        }
        let switches: Vec<_> = elemental
            .iter()
            .filter_map(|row| row.effects.shared_latch.as_ref().map(|latch| (row, latch)))
            .collect();
        assert_eq!(switches.len(), 4);
        let (_, latch) = switches[0];
        assert!(
            switches
                .iter()
                .all(|(row, config)| *config == latch && latch.valid(row))
        );
        assert_eq!(
            switches
                .iter()
                .flat_map(|(row, _)| row.effects.scene.iter().flat_map(|scene| &scene.open))
                .map(|edit| edit.position)
                .collect::<BTreeSet<_>>()
                .len(),
            20
        );
        Ok(())
    }
}

#[cfg(test)]
mod group_lease_tests {
    #[test]
    fn wrath_payback_group_lease_validates_source_and_modes()
    -> Result<(), Box<dyn std::error::Error>> {
        let document =
            include_str!("../../../../../../content/quests/world-callbacks/wrath-payback.json");
        let callback = super::super::parse_with_provenance(document, true)?
            .into_iter()
            .find(|callback| callback.key.ends_with("wrath-payback"))
            .ok_or("Payback lever")?;
        let encounter = callback
            .effects
            .encounter
            .as_ref()
            .ok_or("Payback encounter")?;
        let group = encounter.group_lease.as_ref().ok_or("Payback lease")?;
        assert!(group.contains(group.staging_min));
        assert!(group.contains(group.staging_max));
        assert!(!group.contains(group.arrival));
        assert!(encounter.overlaps_room(encounter));

        let malformed = [
            ("duration_ms", serde_json::json!(0)),
            ("staging_max", serde_json::json!(group.arrival)),
            ("arrival", serde_json::json!(encounter.monsters[0].position)),
            ("boss_forms", serde_json::json!([group.boss_forms.last()])),
        ];
        let source = serde_json::to_value(callback)?;
        for (field, value) in malformed {
            let mut bad = source.clone();
            bad["effects"]["encounter"]["group_lease"][field] = value;
            let bad = serde_json::json!({"schema": 1, "callbacks": [bad]});
            assert!(
                super::super::parse_with_provenance(&bad.to_string(), true).is_err(),
                "{field}"
            );
        }
        Ok(())
    }

    #[test]
    fn wrath_payback_loads_with_existing_crystal_and_reward_tracks()
    -> Result<(), Box<dyn std::error::Error>> {
        let published = super::super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = published.catalogue();
        let callbacks = super::super::load_for(catalogue)?;
        for key in [
            "authored-wrath-crystal-4",
            "authored-wrath-payback-entrance",
            "authored-wrath-payback",
            "authored-wrath-payback-exit",
            "l1-wayfarer-wardrobe",
        ] {
            assert!(callbacks.iter().any(|row| row.key.ends_with(key)), "{key}");
        }
        assert!(
            super::super::super::death_objectives::load()?
                .iter()
                .any(|row| {
                    row.key == "oteryn:quest-death/authored-wrath-payback-zalamon"
                        && row.required == 2
                })
        );
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn foolish_transient_spawn_requires_once_only_native_use() -> Result<(), Box<dyn std::error::Error>>
{
    let mut data = serde_json::json!({
        "key":"oteryn:quest-callback/transient-test",
        "quest":"oteryn:quest.transient_test",
        "trigger":"use",
        "selector":{"native":{"position":{"x":100,"y":100,"floor":-7},"ordinal":1,"appearance":122}},
        "requires_world_admission":true,
        "reversible":false,"passages":[],
        "storage":[{"track":"oteryn:quest-progress/transient-test/stage","minimum":0,"maximum":0,"set":1}],
        "offerings":[], "return_on_failure":false,"sources":["test"],
        "effects":{
            "floor_reward":"oteryn:item.tibia.i123",
            "transient_spawn":{"creature":"oteryn:creature.cat","direction":"south","lifetime_ms":10000}
        }
    });
    assert!(valid(&serde_json::from_value(data.clone())?));
    data["effects"]["floor_reward"] = "oteryn:item.tibia.i0".into();
    assert!(!valid(&serde_json::from_value(data.clone())?));
    data["effects"]["floor_reward"] = "oteryn:item.tibia.i123".into();
    data["storage"][0]["set"] = 0.into();
    assert!(!valid(&serde_json::from_value(data.clone())?));
    data["storage"][0]["set"] = 1.into();
    data["effects"]["transient_spawn"]["lifetime_ms"] = 0.into();
    assert!(!valid(&serde_json::from_value(data)?));
    Ok(())
}

#[cfg(test)]
#[test]
fn foolish_basket_and_bozo_programme_load() -> Result<(), String> {
    let loaded = crate::quest::loader::load_embedded_quest_state("foolish-quest")
        .map_err(|error| format!("{error:?}"))?;
    let basket = super::load()?
        .into_iter()
        .find(|callback| callback.key == "oteryn:quest-callback/foolish-cat-basket")
        .ok_or("basket callback")?;
    assert!(loaded.catalogue().transition(&basket.key).is_some());
    assert!(basket.effects.floor_reward.is_some());
    for name in [
        "cut_flower",
        "watch_era",
        "shave_emperor",
        "crate_swapped",
        "collect_sulphur",
    ] {
        let track = format!("oteryn:quest-progress/quest/u8_1/what_afoolish_quest/{name}");
        assert_eq!(
            loaded.catalogue().track(&track).map(|track| track.initial),
            Some(0)
        );
    }
    let final_stage = loaded
        .catalogue()
        .transition("oteryn:quest-reward/foolish-stage-35")
        .ok_or("Bozo finale")?;
    assert!(final_stage.completes);
    Ok(())
}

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
mod probability_tests {
    use super::*;

    #[test]
    fn drefia_amphora_is_admitted_as_a_fenced_world_callback() -> Result<(), String> {
        let callbacks = super::super::load()?;
        let amphora = callbacks
            .iter()
            .find(|callback| callback.key == "oteryn:quest-callback/gravedigger-amphora")
            .ok_or("missing amphora callback")?;
        assert!(amphora.requires_world_admission);
        assert!(amphora.item_reward().is_some());
        let chance = amphora
            .effects
            .reward_chance
            .as_ref()
            .ok_or("missing odds")?;
        assert_eq!((chance.numerator, chance.denominator), (1, 30));
        assert_eq!((1..=30).filter(|&draw| chance.wins(draw)).count(), 1);
        assert!(!chance.wins(0));
        assert!(!chance.wins(31));

        let mut invalid = amphora.clone();
        invalid.requires_world_admission = false;
        assert!(!valid_reward_chance(&invalid, chance));
        invalid.requires_world_admission = true;
        invalid.completes = true;
        assert!(!valid_reward_chance(&invalid, chance));
        Ok(())
    }

    #[test]
    fn drefia_heart_progress_is_available_to_omrabas() -> Result<(), String> {
        let loaded = crate::quest::loader::load_embedded_quest_state("drefia-test")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        let callbacks = super::super::load()?;
        let amphora = callbacks
            .iter()
            .find(|callback| callback.key == "oteryn:quest-callback/gravedigger-amphora")
            .ok_or("amphora")?;
        let [accepted, found] = amphora.storage.as_slice() else {
            return Err("amphora guards".to_owned());
        };
        let transition = catalogue
            .transition(&amphora.key)
            .ok_or("search transition")?;
        assert_eq!(
            catalogue.evaluate(transition, &Default::default(), 0),
            Err(crate::quest::QuestRefusal::StageMismatch)
        );
        let stored = std::collections::BTreeMap::from([(accepted.track.clone(), accepted.set)]);
        let changes = catalogue
            .evaluate(transition, &stored, 0)
            .map_err(|error| format!("{error:?}"))?;
        let hand_in = "oteryn:quest-reward/gravedigger-of-drefia/mission07";
        let return_heart = catalogue
            .transition(hand_in)
            .ok_or("heart hand-in transition")?;
        assert_eq!(
            catalogue.evaluate(return_heart, &stored, 0),
            Err(crate::quest::QuestRefusal::StageMismatch)
        );
        let success = changes
            .into_iter()
            .map(|change| (change.track, change.after))
            .collect();
        assert!(catalogue.evaluate(return_heart, &success, 0).is_ok());
        assert_eq!(success.get(&found.track), Some(&found.set));
        Ok(())
    }

    #[test]
    fn drefia_registered_progress_reaches_the_final_reward() -> Result<(), String> {
        let loaded = crate::quest::loader::load_embedded_quest_state("drefia-test")
            .map_err(|error| format!("{error:?}"))?;
        let catalogue = loaded.catalogue();
        let quest = "oteryn:quest.the_gravedigger_of_drefia_quest";
        let mut stages: Vec<_> = catalogue
            .transitions
            .values()
            .filter(|stage| {
                stage.quest == quest
                    && (stage
                        .key
                        .starts_with("oteryn:quest-reward/gravedigger-of-drefia/")
                        || stage.key.starts_with("oteryn:quest-callback/gravedigger-")
                        || stage.key == "oteryn:quest-death/gravedigger-necromancer-servant")
            })
            .collect();
        let mut stored = std::collections::BTreeMap::new();
        let finish = "oteryn:quest-reward/gravedigger-of-drefia/mission76";
        loop {
            let Some((index, changes)) = stages.iter().enumerate().find_map(|(index, stage)| {
                catalogue
                    .evaluate(stage, &stored, 0)
                    .ok()
                    .map(|changes| (index, changes))
            }) else {
                return Err(format!("Drefia progression stopped at {stored:?}"));
            };
            let stage = stages.remove(index);
            if stage.key == finish {
                assert!(stage.completes);
                break;
            }
            stored.extend(
                changes
                    .into_iter()
                    .map(|change| (change.track, change.after)),
            );
        }
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn q115_generated_arenas_load_and_bad_timed_selectors_are_refused() -> Result<(), String> {
    let document = super::DREAM_COURTS_ENCOUNTERS;
    let callbacks = super::parse(document)?;
    assert_eq!(callbacks.len(), 2);
    assert!(
        super::load()?
            .iter()
            .filter(|callback| callbacks.contains(callback))
            .count()
            == 2
    );
    let mut invalid: serde_json::Value =
        serde_json::from_str(document).map_err(|error| error.to_string())?;
    let tiles = &mut invalid["callbacks"][0]["effects"]["encounter"]["phase"]["timed_interaction"]
        ["mechanic"]["tile_window"]["tiles"];
    tiles[1] = tiles[0].clone();
    assert!(super::parse(&invalid.to_string()).is_err());
    Ok(())
}

#[cfg(test)]
mod ward_waves_tests {
    use super::*;

    #[test]
    fn ward_waves_embedded_finale_uses_the_existing_quest_catalogue() -> Result<(), String> {
        let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = super::super::load_for(loaded.catalogue())?;
        let lever = callbacks
            .iter()
            .find(|callback| callback.key.ends_with("/brainstealer-lever"))
            .ok_or("lever binding")?;
        let encounter = lever.effects.encounter.as_ref().ok_or("ward encounter")?;
        let Some(EncounterPhase::WardWaves(config)) = &encounter.phase else {
            return Err("ward waves missing".into());
        };
        assert_eq!(config.thresholds, [50, 25]);
        assert_eq!(config.wards.len(), 2);
        let mut invalid = lever.clone();
        let invalid_config = invalid
            .effects
            .encounter
            .as_mut()
            .and_then(|e| e.phase.as_mut());
        if let Some(EncounterPhase::WardWaves(waves)) = invalid_config {
            waves.thresholds.reverse();
        }
        assert!(!valid(&invalid));
        let access = callbacks
            .iter()
            .find(|callback| callback.key.ends_with("/brainstealer-access"))
            .ok_or("access binding")?;
        assert!(access.is_read_only() && access.effects.scripted_teleport);
        for key in [
            "oteryn:quest-transition/too-hot/brainstealer-defeated",
            "oteryn:quest-reward/too-hot-brainstealer-hand-in",
        ] {
            assert!(loaded.catalogue().transition(key).is_some(), "{key}");
        }
        Ok(())
    }
}

#[cfg(test)]
mod encounter_deployment_tests {
    #[test]
    fn blood_brothers_deployments_require_an_admitted_world_write() -> Result<(), String> {
        let callbacks = super::super::load()?;
        let mut checked = 0;
        for row in callbacks.into_iter().filter(|callback| {
            callback.key.contains("blood-brothers-")
                && callback.effects.encounter_deployment.is_some()
        }) {
            let mut document = serde_json::json!({"schema": 1, "callbacks": [row]});
            super::super::parse(&document.to_string())?;
            document["callbacks"][0]["requires_world_admission"] = serde_json::json!(false);
            assert!(super::super::parse(&document.to_string()).is_err());
            checked += 1;
        }
        assert!(checked >= 2);
        Ok(())
    }

    #[test]
    fn blood_brothers_native_catalogue_has_the_ash_and_crest_transitions() -> Result<(), String> {
        let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        for row in crate::quest::reward_callbacks::load_for(loaded.catalogue())?
            .into_iter()
            .filter(|row| row.key.contains("questpc7-blood-brothers-"))
        {
            let transition = loaded.catalogue().transition(&row.key).ok_or(&row.key)?;
            assert_eq!(transition.completes, row.key.ends_with("report-10"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod boss_phase_tests {
    use super::*;

    // The filled examples of the content contract, with the donor values.
    const DUKE_KRULE: &str = r#"{"minimum_level":250,"players":[{"from":{"x":33455,"y":31493,"floor":-13},"to":{"x":33455,
"y":31464,"floor":-13}},{"from":{"x":33456,"y":31493,"floor":-13},"to":{"x":33455,"y":31464,
"floor":-13}},{"from":{"x":33457,"y":31493,"floor":-13},"to":{"x":33455,"y":31464,"floor":-13}},
{"from":{"x":33458,"y":31493,"floor":-13},"to":{"x":33455,"y":31464,"floor":-13}},
{"from":{"x":33459,"y":31493,"floor":-13},"to":{"x":33455,"y":31464,"floor":-13}}],
"monsters":[{"creature":"oteryn:creature.duke_krule","position":{"x":33456,"y":31473,
"floor":-13}}],"room_min":{"x":33447,"y":31464,"floor":-13},"room_max":{"x":33464,"y":31481,
"floor":-13},"phase":{"grave_danger":{"exit":{"x":32347,"y":32167,"floor":-12},
"limit_ms":1200000,"after_kill_ms":60000,"fight":{"duke_krule":{"first_cycle_ms":3000,
"cycle_ms":16000,"active_ms":6000,"pulse_ms":2000,"pulses":3,"radius_squared":10,
"min_damage":1100,"max_damage":2000,"fire_look":49,"water_look":286}}}}}"#;
    const EARL_OSAM: &str = r#"{"minimum_level":250,"players":[{"from":{"x":33516,"y":31444,"floor":-13},"to":{"x":33488,
"y":31430,"floor":-13}},{"from":{"x":33517,"y":31444,"floor":-13},"to":{"x":33488,"y":31430,
"floor":-13}},{"from":{"x":33518,"y":31444,"floor":-13},"to":{"x":33488,"y":31430,"floor":-13}},
{"from":{"x":33519,"y":31444,"floor":-13},"to":{"x":33488,"y":31430,"floor":-13}},
{"from":{"x":33520,"y":31444,"floor":-13},"to":{"x":33488,"y":31430,"floor":-13}}],
"monsters":[{"creature":"oteryn:creature.earl_osam","position":{"x":33488,"y":31441,
"floor":-13}}],"room_min":{"x":33479,"y":31429,"floor":-13},"room_max":{"x":33497,"y":31446,
"floor":-13},"phase":{"grave_danger":{"exit":{"x":33261,"y":31986,"floor":-8},
"limit_ms":1200000,"after_kill_ms":60000,"fight":{"earl_osam":{"center":{"x":33488,"y":31438,
"floor":-13},"channel_creature":"oteryn:creature.channeling_earl_osam",
"sphere_creature":"oteryn:creature.magical_sphere","spheres":[{"x":33480,"y":31438,"floor":-13},
{"x":33488,"y":31430,"floor":-13},{"x":33496,"y":31438,"floor":-13},{"x":33488,"y":31446,
"floor":-13}],"threshold_percent":15,"step_ms":4000,"sphere_heal":80000,"return_after_ms":3000,
"scatter_radius":4}}}}}"#;
    const LORD_AZARAM: &str = r#"{"minimum_level":250,"players":[{"from":{"x":33422,"y":31493,"floor":-13},"to":{"x":33423,
"y":31465,"floor":-13}},{"from":{"x":33423,"y":31493,"floor":-13},"to":{"x":33423,"y":31465,
"floor":-13}},{"from":{"x":33424,"y":31493,"floor":-13},"to":{"x":33423,"y":31465,"floor":-13}},
{"from":{"x":33425,"y":31493,"floor":-13},"to":{"x":33423,"y":31465,"floor":-13}},
{"from":{"x":33426,"y":31493,"floor":-13},"to":{"x":33423,"y":31465,"floor":-13}}],
"monsters":[{"creature":"oteryn:creature.lord_azaram","position":{"x":33424,"y":31473,
"floor":-13}}],"room_min":{"x":33416,"y":31463,"floor":-13},"room_max":{"x":33432,"y":31481,
"floor":-13},"phase":{"grave_danger":{"exit":{"x":32192,"y":31819,"floor":-8},
"limit_ms":1200000,"after_kill_ms":60000,
"fight":{"lord_azaram":{"soul_creature":"oteryn:creature.azaram_s_soul",
"splinter_creature":"oteryn:creature.tainted_soul_splinter","splinters":[{"x":33422,"y":31470,
"floor":-13},{"x":33427,"y":31470,"floor":-13},{"x":33422,"y":31476,"floor":-13},{"x":33427,
"y":31476,"floor":-13}],"threshold_percent":20,"soul_health_percent":30,"absorbs":3,
"return_after_ms":500}}}}}"#;
    const SCARLETT_ETZEL: &str = r#"{"minimum_level":0,"players":[{"from":{"x":33395,"y":32661,"floor":-6},"to":{"x":33396,
"y":32651,"floor":-6}},{"from":{"x":33394,"y":32662,"floor":-6},"to":{"x":33396,"y":32651,
"floor":-6}},{"from":{"x":33396,"y":32662,"floor":-6},"to":{"x":33396,"y":32651,"floor":-6}},
{"from":{"x":33395,"y":32662,"floor":-6},"to":{"x":33396,"y":32651,"floor":-6}},
{"from":{"x":33395,"y":32663,"floor":-6},"to":{"x":33396,"y":32651,"floor":-6}}],
"monsters":[{"creature":"oteryn:creature.scarlett_etzel","position":{"x":33396,"y":32643,
"floor":-6}}],"room_min":{"x":33385,"y":32638,"floor":-6},"room_max":{"x":33406,"y":32660,
"floor":-6},"phase":{"grave_danger":{"exit":{"x":33395,"y":32665,"floor":-6},"limit_ms":1200000,
"after_kill_ms":60000,"fight":{"scarlett_etzel":{"armor":{"x":33398,"y":32640,"floor":-6},
"armor_item":31482,"armor_cooldown_ms":20000,"window_ms":2000,"shuffle_after_ms":10000,
"squares_min":{"x":33390,"y":32642,"floor":-6},"square_size":4,"squares":3,"mirrors":[31474,
31475,31476,31477],"reduction_percent":99,"lock_ms":4000,"burst_health_percent":25,
"blast_damage":7500}}}}}"#;
    const CRACKLER: &str = r#"{"minimum_level":0,"players":[{"from":{"x":32079,"y":31313,"floor":-13},"to":{"x":32219,
"y":31325,"floor":-14}},{"from":{"x":32079,"y":31314,"floor":-13},"to":{"x":32219,"y":31325,
"floor":-14}},{"from":{"x":32079,"y":31315,"floor":-13},"to":{"x":32219,"y":31325,"floor":-14}},
{"from":{"x":32079,"y":31316,"floor":-13},"to":{"x":32219,"y":31325,"floor":-14}},
{"from":{"x":32079,"y":31317,"floor":-13},"to":{"x":32219,"y":31325,"floor":-14}}],
"monsters":[{"creature":"oteryn:creature.crackler","position":{"x":32200,"y":31322,
"floor":-14}},{"creature":"oteryn:creature.crackler","position":{"x":32202,"y":31327,
"floor":-14}},{"creature":"oteryn:creature.crackler","position":{"x":32199,"y":31330,
"floor":-14}},{"creature":"oteryn:creature.crackler","position":{"x":32201,"y":31334,
"floor":-14}},{"creature":"oteryn:creature.crackler","position":{"x":32207,"y":31335,
"floor":-14}},{"creature":"oteryn:creature.crackler","position":{"x":32211,"y":31334,
"floor":-14}},{"creature":"oteryn:creature.crackler","position":{"x":32215,"y":31332,
"floor":-14}},{"creature":"oteryn:creature.crackler","position":{"x":32208,"y":31327,
"floor":-14}},{"creature":"oteryn:creature.crackler","position":{"x":32207,"y":31323,
"floor":-14}},{"creature":"oteryn:creature.crackler","position":{"x":32213,"y":31323,
"floor":-14}}],"room_min":{"x":32192,"y":31311,"floor":-14},"room_max":{"x":32225,"y":31343,
"floor":-14},"phase":{"crackler_vortex":{"exit":{"x":32078,"y":31320,"floor":-13},
"limit_ms":900000,"minimum_players":4,"rotation_ms":10000,"pad_sets":[[{"x":32197,"y":31322,
"floor":-14},{"x":32202,"y":31328,"floor":-14},{"x":32208,"y":31324,"floor":-14},{"x":32210,
"y":31334,"floor":-14}],[{"x":32202,"y":31325,"floor":-14},{"x":32201,"y":31334,"floor":-14},
{"x":32215,"y":31332,"floor":-14},{"x":32208,"y":31320,"floor":-14}],[{"x":32199,"y":31329,
"floor":-14},{"x":32207,"y":31335,"floor":-14},{"x":32208,"y":31327,"floor":-14},{"x":32213,
"y":31322,"floor":-14}],[{"x":32203,"y":31319,"floor":-14},{"x":32205,"y":31325,"floor":-14},
{"x":32212,"y":31330,"floor":-14},{"x":32219,"y":31328,"floor":-14}]],"pad_active_item":23471,
"pad_idle_item":23051,"polarized_creature":"oteryn:creature.depolarized_crackler","kills":10,
"transition":"oteryn:quest-transition/heart-destruction/crackler-charges"}}}"#;

    /// The verdict on a lever's encounter; a JSON the schema refuses is invalid.
    fn accepted(encounter: serde_json::Value) -> bool {
        let Ok(encounter) = serde_json::from_value::<Encounter>(encounter) else {
            return false;
        };
        let (min, max) = (encounter.room_min, encounter.room_max);
        let inside = |at: Position| {
            at.floor == min.floor
                && (min.x..=max.x).contains(&at.x)
                && (min.y..=max.y).contains(&at.y)
        };
        match &encounter.phase {
            Some(EncounterPhase::GraveDanger(plan)) => plan.valid(&encounter, inside),
            Some(EncounterPhase::CracklerVortex(plan)) => plan.valid(&encounter, inside),
            _ => false,
        }
    }

    fn refuses(example: &str, field: &str, bad: &str) -> Result<(), serde_json::Error> {
        let mut encounter: serde_json::Value = serde_json::from_str(example)?;
        assert!(accepted(encounter.clone()), "{field}: the example is valid");
        if let Some(value) = encounter.pointer_mut(field) {
            *value = serde_json::from_str(bad)?;
        }
        assert!(!accepted(encounter), "{field} = {bad} is refused");
        Ok(())
    }

    #[test]
    fn each_boss_phase_example_loads_and_refuses_a_bad_value() -> Result<(), serde_json::Error> {
        refuses(
            DUKE_KRULE,
            "/phase/grave_danger/fight/duke_krule/min_damage",
            r#"2001"#,
        )?;
        refuses(
            EARL_OSAM,
            "/phase/grave_danger/fight/earl_osam/spheres",
            r#"[{"x":33488,"y":31438,"floor":-13}]"#,
        )?;
        refuses(
            LORD_AZARAM,
            "/phase/grave_danger/fight/lord_azaram/absorbs",
            r#"5"#,
        )?;
        refuses(
            SCARLETT_ETZEL,
            "/phase/grave_danger/fight/scarlett_etzel/mirrors",
            r#"[31474,31474,31476,31477]"#,
        )?;
        refuses(CRACKLER, "/phase/crackler_vortex/pad_idle_item", r#"23471"#)?;
        Ok(())
    }
}
