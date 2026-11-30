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
        format!("{}/quest-grant", self.mount)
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

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CallbackEffects {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub annual_window: Option<AnnualWindow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub add_item: Option<GroundAddItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offering_fluid_subtype: Option<u8>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub offering_accepts_splash: bool,
    /// Distinct carried definitions consumed atomically by the Quest receipt owner.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub carried_inputs: Vec<super::super::reward_callbacks::ItemAmount>,
    /// Opt in to source-script displacement onto a present blocked pad.
    #[serde(default, skip_serializing_if = "is_false")]
    pub scripted_teleport: bool,
    /// Source actions that refuse an active PZ lock even on a non-PZ landing.
    #[serde(default, skip_serializing_if = "is_false")]
    pub requires_no_pz_lock: bool,
    /// Route access gated by the Character's current boss cooldown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires_boss_ready: Option<String>,
    /// Current native occupants must be absent before a previously started stage commits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clear_area: Option<ClearArea>,
    /// Once claims that must already belong to this character.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_claimed_rewards: Vec<String>,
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
    /// An existing, preserved local quest epoch; commands never create reward cycles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_reward_cycle: Option<String>,
    /// Source-authored renewable pickup: one mint for each admitted USE command.
    #[serde(default, skip_serializing_if = "is_false")]
    pub item_reward_per_use: bool,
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
    /// Source-authored public player MONSTER_SAY, emitted only after commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub player_speech: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub survey: Option<super::survey::SurveyTool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub startup_transform: Option<StartupTransform>,
    pub transform: Option<u16>,
    /// One of two mutually exclusive effects for an exact live tool target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub random_outcome: Option<RandomOutcome>,
    /// Restore the exact source revision after a transform or selected-tool removal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_after_ms: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_transform: Option<TargetTransform>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_decay: Option<TargetDecay>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carried_target_transform: Option<CarriedTargetTransform>,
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
    /// One cue at a committed landing, or at the restored STEP origin on refusal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub teleport_effect: Option<u16>,
    /// Override the visual cue at the restored origin of a refused StepIn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure_teleport_effect: Option<u16>,
    pub portals: Option<PortalPair>,
    pub item_cycle: Option<ItemCycle>,
    /// Create one volatile trap at the selected world target after its item debit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place_item: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merchant_entrance: Option<Position>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub loot_merchant: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_presence: Option<ItemPresence>,
    pub encounter: Option<Encounter>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_trial: Option<SharedTrial>,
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
    pub position: Position,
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
    /// A value-free source switch schedules native monsters without moving a party.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timing: Option<EncounterTiming>,
    /// Source phases run on the shared encounter owner after atomic party admission.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<EncounterPhase>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub enum EncounterPhase {
    #[serde(rename = "court_warlock")]
    CourtWarlock,
    #[serde(rename = "arbaziloth")]
    Arbaziloth,
    #[serde(rename = "cults_boss_phase_closures")]
    Cults,
    #[serde(rename = "podzilla_coin_toss")]
    PodzillaCoinToss,
    #[serde(rename = "podzilla_rootkraken")]
    PodzillaRootkraken,
    #[serde(rename = "podzilla_roots")]
    PodzillaRoots,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct EncounterTiming {
    pub spawn_after_ms: u32,
    pub reset_after_ms: u32,
    /// Immediate solo admission uses the normal encounter commit and this exit deadline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eject_to: Option<Position>,
}

/// A source rite transports the exact players on bounded stations. The initiator
/// may stand elsewhere; no social party or monster room is inferred.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PartyTransfer {
    /// Run the rite only after the lever changes to this source appearance.
    pub activation_appearance: u16,
    pub stations: Vec<PartyStation>,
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
        && callback.offerings.len() == party.stations.len()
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
                && callback
                    .offerings
                    .iter()
                    .filter(|o| o.position == station.offering && o.count == 1)
                    .count()
                    == 1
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
    if effects.annual_window.is_some_and(|window| !window.valid()) {
        return false;
    }

    let exact_arbaziloth = super::arbaziloth::exact(callback);
    let podzilla_room = effects.encounter.as_ref().is_some_and(|encounter| {
        encounter.phase.is_some_and(|phase| {
            super::super::podzilla::room(phase).is_some()
                && callback.key == super::super::podzilla::entry(phase)
                && callback.quest == super::super::podzilla::QUEST
                && callback.trigger == Trigger::Use
                && !callback.has_personal_state()
                && encounter.players.len() == 1
        })
    });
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
    let inputs = &effects.carried_inputs;
    let unique: BTreeSet<_> = inputs.iter().map(|input| &input.item).collect();
    if inputs.len() > 8
        || unique.len() != inputs.len()
        || inputs.iter().any(|input| {
            input.count == 0
                || input.count > 100
                || !super::super::valid_quest_key(&input.item)
                || callback
                    .item_on_target
                    .as_ref()
                    .is_some_and(|target| target.item == input.item)
        })
        || (!inputs.is_empty()
            && (callback.trigger != Trigger::Use
                || !callback.has_state()
                || callback.is_read_only()
                || effects.scene.is_some()
                || effects.portals.is_some()
                || effects.encounter.is_some()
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
    let paid_craft = effects
        .item_reward_cycle
        .as_deref()
        .is_some_and(|track| callback.craft_reward_epoch(track));
    if effects.item_reward.as_ref().is_some_and(|reward| {
        (callback.trigger != Trigger::Use && !callback.has_fenced_step_reward())
            || callback.is_read_only()
            || (!callback.offerings.is_empty() && !paid_craft)
            || callback.item_on_target.as_ref().is_some_and(|input| {
                input.reusable || input.replacement.is_some() || input.target_replacement.is_some()
            })
            || !callback.has_state()
            || (!callback.has_repeating_clock()
                && !super::per_use_reward::admitted(callback)
                && !callback.has_fenced_regrowth_reward()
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
    if (effects.item_reward_per_use && !super::per_use_reward::admitted(callback))
        || (effects.item_reward_cooldown.is_some()
            && !super::per_use_reward::admitted_cooldown(callback))
    {
        return false;
    }
    if effects.player_speech.as_ref().is_some_and(|text| {
        callback.actor_kind != ActorKind::Player
            || text.is_empty()
            // CHAT0-RL-01: 255 Unicode scalars, each at most four UTF-8 bytes.
            || text.len() > 1_020
            || text.chars().count() > 255
            || text.trim() != text.as_str()
            || text.chars().any(char::is_control)
    }) {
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
                || !required.condition.starts_with("quest.")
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
        || effects.reset_after_ms.is_some_and(|delay| {
            !(1..=3_600_000).contains(&delay)
                || callback.actor_kind != ActorKind::Player
                || (effects.transform.is_none()
                    && callback.lever.is_none()
                    && !callback.item_on_target.as_ref().is_some_and(|tool| {
                        tool.selected_instance
                            && tool.target_remove
                            && (!tool.reusable
                                || (callback.requires_world_admission
                                    && callback.trigger == Trigger::Use
                                    && callback.passages.is_empty()))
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
                || callback.reversible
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
                || !(1..=3_600_000).contains(&target.reset_after_ms)
                || callback.actor_kind != ActorKind::Player
                || (callback.trigger != Trigger::Use && !callback.has_fenced_step_reward())
                || !callback.has_personal_state()
                || (callback.item_on_target.is_none() && !callback.has_fenced_step_reward())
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
                || effects.encounter.is_some()
        })
        || effects.transform == Some(0)
        || (effects.facing.is_some() && callback.teleport.is_none())
        || effects
            .magic
            .as_ref()
            .is_some_and(|m| !pos(m.position) || m.effect == 0)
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
    if effects.place_item.is_some_and(|appearance| {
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
    }) {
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
            && callback.item_on_target.is_none()
            && encounter.players.len() == 1
            && (encounter.timing.is_none() || super::personal_trial::solo_room(callback))
            && effects.item_reward.is_none()
            && effects.outfit_reward.is_none()
    });
    if operations > 1
        || (operations > 0
            && ((!personal_encounter
                && !super::personal_trial::admitted(callback)
                && !super::court_warlock::exact(callback)
                && !exact_arbaziloth
                && !podzilla_room
                && !callback.starts_merchant_wave()
                && (!lever
                    || (effects.scene.is_none()
                        && effects.party_transfer.is_none()
                        && callback.has_state())))
                || !callback.passages.is_empty()
                || (callback.teleport.is_some() && !callback.starts_merchant_wave()))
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
    if let Some(encounter) = &effects.encounter {
        let in_room = |p: Position| {
            p.floor == encounter.room_min.floor
                && (encounter.room_min.x..=encounter.room_max.x).contains(&p.x)
                && (encounter.room_min.y..=encounter.room_max.y).contains(&p.y)
        };
        let unique_from: BTreeSet<_> = encounter.players.iter().map(|p| p.from).collect();
        let unique_to: BTreeSet<_> = encounter.players.iter().map(|p| p.to).collect();
        let unique_monsters: BTreeSet<_> = encounter.monsters.iter().map(|p| p.position).collect();
        let source_party = encounter.phase.is_some();
        let delayed = encounter.phase == Some(EncounterPhase::CourtWarlock);
        let foreign_podzilla = !podzilla_room
            && encounter
                .phase
                .is_some_and(|phase| super::super::podzilla::room(phase).is_some());
        if foreign_podzilla
            || (delayed && !super::court_warlock::exact(callback))
            || (encounter.phase == Some(EncounterPhase::Arbaziloth) && !exact_arbaziloth)
            || (encounter.minimum_level == 0 && !source_party && !callback.starts_merchant_wave())
            || if let Some(timing) = encounter.timing {
                (if let Some(exit) = timing.eject_to {
                    !super::personal_trial::solo_room(callback)
                        || timing.spawn_after_ms != 0
                        || !pos(exit)
                        || in_room(exit)
                } else {
                    !encounter.players.is_empty() || !(1..=60_000).contains(&timing.spawn_after_ms)
                }) || !callback.offerings.is_empty()
                    || (callback.item_on_target.is_some() && !callback.starts_merchant_wave())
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
            } else {
                !(1..=if encounter.phase.is_some() { 16 } else { 8 })
                    .contains(&encounter.players.len())
            }
            || !(usize::from(!delayed)..=if encounter.phase.is_some() { 16 } else { 8 })
                .contains(&encounter.monsters.len())
            || (encounter.phase.is_some() && encounter.timing.is_some())
            || (callback.reversible && !source_party)
            || unique_from.len() != encounter.players.len()
            || (unique_to.len() != encounter.players.len() && !source_party)
            || unique_monsters.len() != encounter.monsters.len()
            || !unique_to.is_disjoint(&unique_monsters)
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
    use super::*;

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
mod phase_tests {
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
