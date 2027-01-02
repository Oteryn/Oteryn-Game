//! Donor-authored novelty actions, selected before the shared consume/transform commit.
//! A receipt retains the complete outcome; replay never draws a second costume, die or doll.

use crate::reward_bag::reward_bag_bounded_draw;
use oteryn_gameplay_content::content::native_gameplay::NativeGameplayState;
use oteryn_gameplay_domain::domain::item_definition::TypedDefinitionRef;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

mod feroxa_trap;
mod ground_food;
pub use ground_food::ground_food;
mod fireworks;
mod item_uses;
mod party_animal;
mod personal;
mod repairs;
mod watering;

pub use fireworks::{
    BURN_MS, BURNING_ROCKET, IN_A_CONTAINER, Spark, SpecialFirework, is_special_firework,
    special_firework,
};
pub use item_uses::{AMULET_SLOT, CLAW_SLOT};
pub use personal::{PersonalChange, PersonalCooldown, PersonalUse, WornUse};
pub use repairs::{is_quest_recipe_target, is_repair_tool, plan_repair};
pub use watering::{WATERING_CAN, WATERING_RECIPE, WateringPlan, is_flower_pot, plan_watering};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NoveltyKind {
    Costume,
    Reward,
    Cosmetic,
    HouseTransform,
    Dice,
    Firework,
    Transform,
    CarriedTransform,
    EquippedEffect,
    ConsumeEffect,
    PlayerTargetEffect,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct AchievementProgress {
    pub key: String,
    pub target: u32,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Costume {
    pub colours: Option<[u16; 4]>,
    pub monster: String,
    pub look_type: u32,
    pub donor: String,
}

#[derive(Debug, Deserialize)]
pub struct NoveltyRule {
    pub item_ids: Vec<u32>,
    pub donor: String,
    pub kind: NoveltyKind,
    pub cues: Vec<String>,
    pub effect_ids: Vec<u16>,
    pub cue_origin: Option<String>,
    /// min/max X followed by min/max Y, including the donor spectator defaults.
    pub dice_speech_range: Option<[u32; 4]>,
    #[serde(default)]
    pub ground_cues: Vec<String>,
    #[serde(default)]
    pub ground_effect_ids: Vec<u16>,
    #[serde(default)]
    pub costumes: Vec<Costume>,
    pub duration_ms: Option<u32>,
    pub output: Option<u32>,
    pub decay_to: Option<u32>,
    pub damage: Option<u32>,
    pub speech: Option<String>,
    pub success_percent: Option<u32>,
    pub success_text: Option<String>,
    pub failure_text: Option<String>,
    pub achievement: Option<String>,
    pub achievement_progress: Option<AchievementProgress>,
    pub secondary_achievement_progress: Option<AchievementProgress>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct NoveltyCue {
    pub binding: String,
    pub effect_id: u16,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct CostumeEffect {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colours: Option<[u16; 4]>,
    pub monster: String,
    pub look_type: u32,
    pub duration_ms: u32,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct TimedOutput {
    pub duration_ms: u32,
    pub decay_to: u32,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct GroundEffect {
    pub x: i32,
    pub y: i32,
    pub floor: i16,
}

/// Server-authored effects retained in the same fenced receipt as item consumption.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct NoveltyEffects {
    pub kind: NoveltyKind,
    pub source_item_id: u32,
    pub donor: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground: Option<GroundEffect>,
    pub cues: Vec<NoveltyCue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speech: Option<String>,
    pub private_speech: bool,
    pub require_head: bool,
    pub require_player_target: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dice_value: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub costume: Option<CostumeEffect>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub damage: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub achievement: Option<String>,
    pub achievement_progress: Vec<AchievementProgress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timed_output: Option<TimedOutput>,
    /// Storage key of the blessing that the use grants.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blessing: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub personal: Option<PersonalUse>,
}

impl NoveltyEffects {
    /// Crystal data/libs/systems/blessing.lua:195-198: a charm for a blessing that the user
    /// already holds only says so and stays. None for effects without a blessing.
    pub fn blessing_already_held(&self) -> Option<Self> {
        self.blessing.as_ref()?;
        Some(Self {
            blessing: None,
            cues: Vec::new(),
            speech: Some(item_uses::BLESSING_ALREADY_HELD.into()),
            private_speech: false,
            ..self.clone()
        })
    }
}

#[derive(Debug)]
pub struct NoveltyPlan {
    pub recipe: String,
    pub outputs: Vec<(TypedDefinitionRef, u32)>,
    pub consume_source: bool,
    pub effects: serde_json::Value,
}

#[derive(Debug, PartialEq, Eq)]
pub struct NoveltySelection {
    pub output: Option<u32>,
    pub consume_source: bool,
    pub effects: NoveltyEffects,
}

pub fn rules() -> Option<&'static [NoveltyRule]> {
    #[derive(Deserialize)]
    struct Catalogue {
        schema: String,
        crystal_commit: String,
        rules: Vec<NoveltyRule>,
    }
    static RULES: OnceLock<Option<Vec<NoveltyRule>>> = OnceLock::new();
    RULES
        .get_or_init(|| {
            let mut catalogue: Catalogue = serde_json::from_str(include_str!(
                "../../../../tools/content-schema/native-gameplay/novelty-item-actions.json"
            ))
            .ok()?;
            catalogue.rules.extend(
                serde_json::from_str::<Vec<NoveltyRule>>(include_str!(
                    "../../../../content/items/quest-costumes.json"
                ))
                .ok()?,
            );
            let mut ids = std::collections::BTreeSet::new();
            if catalogue.schema != "OTERYN_NOVELTY_ITEM_ACTIONS/v1"
                || catalogue.crystal_commit != "201189f871d23597b82caf88fd611454a2ddefb8"
                || catalogue.rules.is_empty()
                || catalogue
                    .rules
                    .iter()
                    .any(|rule| !valid(rule) || rule.item_ids.iter().any(|id| !ids.insert(*id)))
            {
                return None;
            }
            Some(catalogue.rules)
        })
        .as_deref()
}

fn valid(rule: &NoveltyRule) -> bool {
    let positive = |value: Option<u32>| value.is_some_and(|v| v > 0);
    !rule.item_ids.is_empty()
        && !rule.item_ids.contains(&0)
        && !rule.donor.is_empty()
        && rule.cues.len() == rule.effect_ids.len()
        && rule
            .cues
            .iter()
            .all(|cue| cue.starts_with("appearance:effect/"))
        && rule.effect_ids.iter().all(|id| *id > 0)
        && rule
            .achievement_progress
            .iter()
            .chain(rule.secondary_achievement_progress.iter())
            .all(|progress| !progress.key.is_empty() && progress.target > 0)
        && match rule.kind {
            NoveltyKind::Reward | NoveltyKind::Cosmetic | NoveltyKind::HouseTransform => false,
            NoveltyKind::Costume => {
                positive(rule.duration_ms)
                    && !rule.costumes.is_empty()
                    && rule
                        .costumes
                        .iter()
                        .all(|c| !c.monster.is_empty() && c.look_type > 0 && !c.donor.is_empty())
            }
            NoveltyKind::Dice => {
                rule.item_ids.len() == 6
                    && rule
                        .dice_speech_range
                        .is_some_and(|range| range.into_iter().all(|value| value > 0))
                    && rule
                        .item_ids
                        .windows(2)
                        .all(|ids| ids[0].checked_add(1) == Some(ids[1]))
            }
            NoveltyKind::CarriedTransform => positive(rule.output),
            NoveltyKind::Transform => {
                positive(rule.output) && positive(rule.duration_ms) && positive(rule.decay_to)
            }
            NoveltyKind::PlayerTargetEffect => {
                rule.success_percent.is_some_and(|p| p <= 100)
                    && rule.success_text.is_some()
                    && rule.failure_text.is_some()
            }
            NoveltyKind::Firework => positive(rule.damage),
            NoveltyKind::EquippedEffect | NoveltyKind::ConsumeEffect => true,
        }
}

pub fn rule_for_key(key: &str) -> Option<&'static NoveltyRule> {
    let id = key
        .strip_prefix("oteryn:item.tibia.i")?
        .parse::<u32>()
        .ok()?;
    ghostsilver_lantern_rule(id)
        .or_else(|| rules()?.iter().find(|rule| rule.item_ids.contains(&id)))
        .or_else(|| item_uses::rule(id))
}

oteryn_gameplay_domain::content_profile!(include_str!("../../../../content/items/ghostsilver-lantern.json"),
    unlit: u32,
    keys: [Key;2],
    lit: u32,
    effect: u16,
    cue: Key,
);
pub const GHOSTSILVER_LANTERN_KEYS: [&str; 2] = PROFILE.keys;
pub const GHOSTSILVER_LANTERN_UNLIT: u32 = PROFILE.unlit;

#[test]
fn loads_lantern() -> Result<(), serde_json::Error> {
    let data: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../content/items/ghostsilver-lantern.json"
    ))?;
    assert_eq!(
        data["keys"],
        serde_json::json!(
            [PROFILE.unlit, PROFILE.lit].map(|id| format!("oteryn:item.tibia.i{id}"))
        )
    );
    Ok(())
}

pub fn is_ghostsilver_lantern(key: &str) -> bool {
    PROFILE.keys.contains(&key)
}

fn ghostsilver_lantern_rule(id: u32) -> Option<&'static NoveltyRule> {
    // Crystal 201189f8, data-global/scripts/quests/forgotten_knowledge/actions_lantern.lua:1-28.
    static RULES: OnceLock<[NoveltyRule; 2]> = OnceLock::new();
    RULES
        .get_or_init(|| {
            [
                (GHOSTSILVER_LANTERN_UNLIT, PROFILE.lit),
                (PROFILE.lit, GHOSTSILVER_LANTERN_UNLIT),
            ]
            .map(|(source, output)| NoveltyRule {
                item_ids: vec![source],
                donor: "data-global/scripts/quests/forgotten_knowledge/actions_lantern.lua:1-4"
                    .into(),
                kind: NoveltyKind::CarriedTransform,
                cues: if source == GHOSTSILVER_LANTERN_UNLIT {
                    vec![PROFILE.cue.into()]
                } else {
                    Vec::new()
                },
                effect_ids: if source == GHOSTSILVER_LANTERN_UNLIT {
                    vec![PROFILE.effect]
                } else {
                    Vec::new()
                },
                cue_origin: None,
                dice_speech_range: None,
                ground_cues: Vec::new(),
                ground_effect_ids: Vec::new(),
                costumes: Vec::new(),
                duration_ms: None,
                output: Some(output),
                decay_to: None,
                damage: None,
                speech: None,
                success_percent: None,
                success_text: None,
                failure_text: None,
                achievement: None,
                achievement_progress: None,
                secondary_achievement_progress: None,
            })
        })
        .iter()
        .find(|rule| rule.item_ids == [id])
}

pub fn is_novelty(key: &str) -> bool {
    rule_for_key(key).is_some()
}

/// The draw callback is bounded and independently domain-separated from reward tables.
pub fn select(
    rule: &NoveltyRule,
    item_id: u32,
    mut draw: impl FnMut(u8, u64) -> Option<u64>,
) -> Option<NoveltySelection> {
    if !valid(rule) || !rule.item_ids.contains(&item_id) {
        return None;
    }
    let mut effects = NoveltyEffects {
        kind: rule.kind,
        source_item_id: item_id,
        donor: rule.donor.clone(),
        ground: None,
        cues: rule
            .cues
            .iter()
            .zip(&rule.effect_ids)
            .map(|(binding, effect_id)| NoveltyCue {
                binding: binding.clone(),
                effect_id: *effect_id,
            })
            .collect(),
        speech: rule.speech.clone(),
        private_speech: rule.kind == NoveltyKind::PlayerTargetEffect,
        require_head: rule.kind == NoveltyKind::EquippedEffect,
        require_player_target: rule.kind == NoveltyKind::PlayerTargetEffect,
        dice_value: None,
        costume: None,
        damage: rule.damage,
        achievement: rule.achievement.clone(),
        achievement_progress: rule
            .achievement_progress
            .clone()
            .or_else(|| party_animal::trumpet_progress(item_id))
            .into_iter()
            .chain(rule.secondary_achievement_progress.iter().cloned())
            .collect(),
        timed_output: None,
        blessing: None,
        personal: None,
    };
    let output = match rule.kind {
        NoveltyKind::Reward | NoveltyKind::Cosmetic | NoveltyKind::HouseTransform => return None,
        NoveltyKind::Costume => {
            let upper = u64::try_from(rule.costumes.len()).ok()?;
            let index = draw(192, upper)?;
            if index >= upper {
                return None;
            }
            let costume = &rule.costumes[usize::try_from(index).ok()?];
            effects.costume = Some(CostumeEffect {
                monster: costume.monster.clone(),
                colours: costume.colours,
                look_type: costume.look_type,
                duration_ms: rule.duration_ms?,
            });
            None
        }
        NoveltyKind::Dice => {
            let upper = u64::try_from(rule.item_ids.len()).ok()?;
            let value = draw(193, upper)?;
            if value >= upper {
                return None;
            }
            effects.dice_value = Some(u32::try_from(value).ok()?.checked_add(1)?);
            Some(rule.item_ids[usize::try_from(value).ok()?])
        }
        NoveltyKind::CarriedTransform => rule.output,
        NoveltyKind::Transform => {
            effects.timed_output = Some(TimedOutput {
                duration_ms: rule.duration_ms?,
                decay_to: rule.decay_to?,
            });
            rule.output
        }
        NoveltyKind::PlayerTargetEffect => {
            let roll = draw(194, 100)?;
            if roll >= 100 {
                return None;
            }
            let success = roll < u64::from(rule.success_percent?);
            effects.speech = if success {
                rule.success_text.clone()
            } else {
                rule.failure_text.clone()
            };
            if !success {
                effects.cues.clear();
                effects.achievement = None;
            }
            None
        }
        NoveltyKind::Firework | NoveltyKind::EquippedEffect | NoveltyKind::ConsumeEffect => None,
    };
    Some(NoveltySelection {
        output,
        consume_source: !matches!(
            rule.kind,
            NoveltyKind::EquippedEffect | NoveltyKind::PlayerTargetEffect
        ),
        effects,
    })
}

pub fn plan(
    native: &NativeGameplayState,
    used: &TypedDefinitionRef,
    session: [u8; 16],
    command: u64,
    source: [u8; 16],
) -> Option<NoveltyPlan> {
    let record = native
        .item_policy(&used.production_key, &used.revision_ref)?
        .record();
    if record.production_definition.family != used.family || !record.admission.materializable {
        return None;
    }
    let id = used
        .production_key
        .strip_prefix("oteryn:item.tibia.i")?
        .parse::<u32>()
        .ok()?;
    if let Some(planned) = item_uses::plan(native, id, None, |domain, upper| {
        reward_bag_bounded_draw(session, command, source, domain, upper)
    }) {
        return planned;
    }
    let rule = rule_for_key(&used.production_key)?;
    let mut selected = select(rule, id, |domain, upper| {
        reward_bag_bounded_draw(session, command, source, domain, upper)
    })?;
    if rule.cue_origin.as_deref() == Some("wire_source") {
        selected.effects.cues.clear();
    }
    let outputs = selected
        .output
        .into_iter()
        .map(|id| {
            let record = native.item_policy_for_source_id(id)?.record();
            if !record.admission.materializable {
                return None;
            }
            let definition = &record.production_definition;
            Some((
                TypedDefinitionRef {
                    family: definition.family.clone(),
                    production_key: definition.production_key.clone(),
                    revision_ref: definition.revision_ref.clone(),
                },
                1,
            ))
        })
        .collect::<Option<Vec<_>>>()?;
    Some(NoveltyPlan {
        recipe: format!("oteryn:novelty-item.i{id}.v1"),
        outputs,
        consume_source: selected.consume_source,
        effects: serde_json::to_value(selected.effects).ok()?,
    })
}

#[derive(Debug, Deserialize)]
pub struct HouseTransformRule {
    pub item_id: u32,
    pub target: u32,
    pub donor: String,
}

pub fn house_transforms() -> Option<&'static [HouseTransformRule]> {
    #[derive(Deserialize)]
    struct Catalogue {
        schema: String,
        crystal_commit: String,
        house_transforms: Vec<HouseTransformRule>,
    }
    static RULES: OnceLock<Option<Vec<HouseTransformRule>>> = OnceLock::new();
    RULES
        .get_or_init(|| {
            let catalogue: Catalogue = serde_json::from_str(include_str!(
                "../../../../tools/content-schema/native-gameplay/novelty-item-actions.json"
            ))
            .ok()?;
            if catalogue.schema != "OTERYN_NOVELTY_ITEM_ACTIONS/v1"
                || catalogue.crystal_commit != "201189f871d23597b82caf88fd611454a2ddefb8"
                || catalogue.house_transforms.len() != 76
            {
                return None;
            }
            let unique = catalogue
                .house_transforms
                .iter()
                .map(|rule| rule.item_id)
                .collect::<std::collections::BTreeSet<_>>();
            if unique.len() != catalogue.house_transforms.len()
                || catalogue.house_transforms.iter().any(|rule| {
                    rule.item_id == 0
                        || rule.item_id == rule.target
                        || rule.donor.is_empty()
                        || !catalogue.house_transforms.iter().any(|reverse| {
                            reverse.item_id == rule.target && reverse.target == rule.item_id
                        })
                })
            {
                return None;
            }
            Some(catalogue.house_transforms)
        })
        .as_deref()
}

pub fn house_transform_for_key(key: &str) -> Option<&'static HouseTransformRule> {
    let id = key
        .strip_prefix("oteryn:item.tibia.i")?
        .parse::<u32>()
        .ok()?;
    house_transforms()?.iter().find(|rule| rule.item_id == id)
}

/// A decoration kit, which only turns into its decoration where it lies in a House.
pub fn is_decoration_kit(key: &str) -> bool {
    item_uses::kit(key).is_some()
}

/// Every item that changes in place and only in a House.
pub fn is_house_transform(key: &str) -> bool {
    house_transform_for_key(key).is_some() || is_decoration_kit(key)
}

impl NoveltyRule {
    /// Source-coloured disguise kits are activated by direct carried Use.
    pub fn carried_disguise(&self) -> bool {
        self.costumes
            .iter()
            .any(|costume| costume.colours.is_some())
    }
}

/// Only actions whose source is spent by a plain ground USE qualify for
/// materialization. A fixed prop, an equipped effect or a targeted action does not.
pub fn is_map_consumable(key: &str) -> bool {
    let Some(id) = key
        .strip_prefix("oteryn:item.tibia.i")
        .and_then(|id| id.parse().ok())
    else {
        return false;
    };
    if let Some(consumed) = item_uses::consumed_on_ground(id) {
        return consumed;
    }
    rule_for_key(key).is_some_and(|rule| {
        matches!(
            rule.kind,
            NoveltyKind::ConsumeEffect | NoveltyKind::Firework
        )
    })
}

#[test]
fn plain_ground_use_spends_the_blackjack_pot_but_not_equipment_or_a_piggy_bank() {
    assert!(is_map_consumable("oteryn:item.tibia.i11586"));
    assert!(!is_map_consumable("oteryn:item.tibia.i22767"));
    assert!(!is_map_consumable("oteryn:item.tibia.i2995"));
}

pub fn is_ground_action(key: &str) -> bool {
    if feroxa_trap::is_closed(key) {
        return true;
    }
    crate::event_items::is_event_reward(key)
        || is_house_transform(key)
        || rule_for_key(key).is_some_and(|rule| {
            rule.kind != NoveltyKind::EquippedEffect && !rule.carried_disguise()
        })
}

pub fn select_ground(
    rule: &NoveltyRule,
    item_id: u32,
    ground: GroundEffect,
    mut draw: impl FnMut(u8, u64) -> Option<u64>,
) -> Option<NoveltySelection> {
    if rule.kind == NoveltyKind::EquippedEffect || rule.carried_disguise() {
        return None;
    }
    let mut selected = select(rule, item_id, &mut draw)?;
    if rule.kind == NoveltyKind::CarriedTransform {
        // Ground receipts use the existing transform custody type. The
        // selected static transform still has no scheduled decay.
        selected.effects.kind = NoveltyKind::Transform;
    }
    if matches!(
        rule.kind,
        NoveltyKind::Dice
            | NoveltyKind::Firework
            | NoveltyKind::Transform
            | NoveltyKind::CarriedTransform
    ) {
        selected.effects.ground = Some(ground);
    }
    if rule.kind == NoveltyKind::Firework {
        if rule.ground_cues.len() != 3 || rule.ground_effect_ids.len() != 3 {
            return None;
        }
        let roll = draw(195, 3)?;
        if roll >= 3 {
            return None;
        }
        let index = usize::try_from(roll).ok()?;
        selected.effects.cues = vec![NoveltyCue {
            binding: rule.ground_cues[index].clone(),
            effect_id: rule.ground_effect_ids[index],
        }];
        selected.effects.damage = None;
        selected.effects.speech = None;
        selected.effects.achievement_progress = rule.achievement_progress.iter().cloned().collect();
    }
    Some(selected)
}

/// Source ground actions whose admission also depends on the actual actor position.
#[allow(
    clippy::too_many_arguments,
    reason = "the existing ground action inputs plus its current native actor position"
)]
pub fn plan_ground_for_actor(
    native: &NativeGameplayState,
    used: &TypedDefinitionRef,
    session: [u8; 16],
    command: u64,
    source: [u8; 16],
    ground: GroundEffect,
    in_house: bool,
    actor: GroundEffect,
) -> Option<NoveltyPlan> {
    if feroxa_trap::is_closed(&used.production_key) {
        return feroxa_trap::plan(native, used, ground, actor);
    }
    plan_ground(native, used, session, command, source, ground, in_house)
}

/// Ground toys retain their source tile and the ground-only rocket branch. A
/// balloon mapping additionally requires current source-tile House membership.
#[allow(clippy::too_many_arguments)]
pub fn plan_ground(
    native: &NativeGameplayState,
    used: &TypedDefinitionRef,
    session: [u8; 16],
    command: u64,
    source: [u8; 16],
    ground: GroundEffect,
    in_house: bool,
) -> Option<NoveltyPlan> {
    let id = used
        .production_key
        .strip_prefix("oteryn:item.tibia.i")?
        .parse::<u32>()
        .ok()?;
    let policy = native.item_policy(&used.production_key, &used.revision_ref)?;
    if !policy.record().admission.materializable
        || policy.record().production_definition.family != used.family
    {
        return None;
    }
    if let Some(food) = ground_food(native, used) {
        return ground_food::plan(id, food, ground);
    }
    if let Some(kit) = item_uses::kit(&used.production_key) {
        return item_uses::plan_kit(native, kit, ground, in_house);
    }
    if let Some(planned) = item_uses::plan(native, id, Some(ground.clone()), |domain, upper| {
        reward_bag_bounded_draw(session, command, source, domain, upper)
    }) {
        return planned;
    }
    let (selected, recipe) = if let Some(rule) = house_transform_for_key(&used.production_key) {
        if !in_house {
            return None;
        }
        (
            NoveltySelection {
                output: Some(rule.target),
                consume_source: true,
                effects: NoveltyEffects {
                    kind: NoveltyKind::HouseTransform,
                    source_item_id: id,
                    donor: rule.donor.clone(),
                    ground: Some(ground),
                    cues: Vec::new(),
                    speech: None,
                    private_speech: false,
                    require_head: false,
                    require_player_target: false,
                    dice_value: None,
                    costume: None,
                    damage: None,
                    achievement: None,
                    achievement_progress: Vec::new(),
                    timed_output: None,
                    blessing: None,
                    personal: None,
                },
            },
            format!("oteryn:house-item.i{id}.v1"),
        )
    } else {
        (
            select_ground(
                rule_for_key(&used.production_key)?,
                id,
                ground,
                |domain, upper| reward_bag_bounded_draw(session, command, source, domain, upper),
            )?,
            format!("oteryn:novelty-ground.i{id}.v1"),
        )
    };
    let outputs = selected
        .output
        .into_iter()
        .map(|id| {
            let record = native.item_policy_for_source_id(id)?.record();
            if !record.admission.materializable {
                return None;
            }
            let definition = &record.production_definition;
            Some((
                TypedDefinitionRef {
                    family: definition.family.clone(),
                    production_key: definition.production_key.clone(),
                    revision_ref: definition.revision_ref.clone(),
                },
                1,
            ))
        })
        .collect::<Option<Vec<_>>>()?;
    Some(NoveltyPlan {
        recipe,
        outputs,
        consume_source: selected.consume_source,
        effects: serde_json::to_value(selected.effects).ok()?,
    })
}

#[cfg(test)]
#[path = "novelty_items/tests.rs"]
mod tests;
