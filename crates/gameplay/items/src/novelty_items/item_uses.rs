//! Ordinary item uses of Crystal 201189f8 data/scripts/actions/items and
//! data-global/scripts/actions/other/kits.lua.
//!
//! Each item is one row. The shared novelty owner writes the receipt, so a replay returns the
//! first roll and a consumed item never exists beside its product.
use super::{
    AchievementProgress, GroundEffect, NativeGameplayState, NoveltyCue, NoveltyEffects,
    NoveltyKind, NoveltyPlan, NoveltyRule, PersonalChange, PersonalCooldown, PersonalUse,
    TimedOutput, TypedDefinitionRef, WornUse, fireworks,
};
use oteryn_gameplay_content::content::ReferenceItemField;
use std::sync::OnceLock;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Lines<'a> {
    dragon_hiss: &'a str,
    dragon_snort: &'a str,
    dragon_cough: &'a str,
    dragon_sneeze: &'a str,
    dragon_burn: &'a str,
    clay_failure: &'a str,
    keg_fill: &'a str,
    keg_wait: &'a str,
    gulp: &'a str,
    drink: &'a str,
    drink_wait: &'a str,
    amulet_wait: &'a str,
    amulet_equip: &'a str,
    amulet_health: &'a str,
    amulet_mana: &'a str,
    curse: &'a str,
}

#[allow(
    clippy::expect_used,
    reason = "invalid embedded text is a build defect"
)]
static LINES: std::sync::LazyLock<Lines<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/items/novelty-speech.json"
    ))
    .expect("invalid novelty-speech text")
});

#[test]
fn embedded_novelty_speech_loads() {
    std::sync::LazyLock::force(&LINES);
}

pub(super) type Cue = (&'static str, u16);

const LOSE_ENERGY: Cue = ("canary.appearance:effect/loseenergy", 2);
const POFF: Cue = ("canary.appearance:effect/poff", 3);
const EXPLOSION_HIT: Cue = ("canary.appearance:effect/explosionhit", 6);
const FIRE_AREA: Cue = ("canary.appearance:effect/firearea", 7);
const MAGIC_BLUE: Cue = ("canary.appearance:effect/magic_blue", 13);
const MAGIC_RED: Cue = ("canary.appearance:effect/magic_red", 14);
const MAGIC_GREEN: Cue = ("canary.appearance:effect/magic_green", 15);
const SOUND_YELLOW: Cue = ("canary.appearance:effect/sound_yellow", 22);

oteryn_gameplay_domain::content_profile!(include_str!("../../../../../content/items/novelty-item-uses.json"),
    worn_item_rest_ms: u64,
    burning_dragon: u32,
    burning_dragon_damage: u32,
    clay_lump: u32,
    clay_failure_weight: u64,
    clay_achievement: Key,
    clay_progress: (Key, u32),
    piggy_bank: u32,
    piggy_bank_broken: u32,
    piggy_bank_last_coin: (u32, u32),
    piggy_bank_progress: (Key, u32),
    piggy_bank_kept_weight: u64,
    piggy_bank_kept_coin: (u32, u32),
    mana_keg_gift: (u32, u32),
    blackjack_pot: u32,
    blackjack_health: u32,
    blackjack_rest: (Key, u64),
    ferumbras_amulet: u32,
    amulet_health: u32,
    amulet_mana: u32,
    amulet_rest_key: Key,
    amulet_slot: u8,
    noxious_claw: u32,
    claw_rest_key: Key,
    claw_slot: u8,
    claw_curse_weight: u64,
    claw_curse_achievement: Key,
    claw_cure_weight: u64,
    claw_cure_rest_ms: u64,
    blessing_already_held: Key,
);

#[test]
fn loads_novelty_item_uses() -> Result<(), serde_json::Error> {
    let json: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../content/items/novelty-item-uses.json"
    ))?;
    assert_eq!(
        json,
        serde_json::json!({
            "worn_item_rest_ms": PROFILE.worn_item_rest_ms,
            "burning_dragon": PROFILE.burning_dragon,
            "burning_dragon_damage": PROFILE.burning_dragon_damage,
            "clay_lump": PROFILE.clay_lump,
            "clay_failure_weight": PROFILE.clay_failure_weight,
            "clay_achievement": PROFILE.clay_achievement,
            "clay_progress": PROFILE.clay_progress,
            "piggy_bank": PROFILE.piggy_bank,
            "piggy_bank_broken": PROFILE.piggy_bank_broken,
            "piggy_bank_last_coin": PROFILE.piggy_bank_last_coin,
            "piggy_bank_progress": PROFILE.piggy_bank_progress,
            "piggy_bank_kept_weight": PROFILE.piggy_bank_kept_weight,
            "piggy_bank_kept_coin": PROFILE.piggy_bank_kept_coin,
            "mana_keg_gift": PROFILE.mana_keg_gift,
            "blackjack_pot": PROFILE.blackjack_pot,
            "blackjack_health": PROFILE.blackjack_health,
            "blackjack_rest": PROFILE.blackjack_rest,
            "ferumbras_amulet": PROFILE.ferumbras_amulet,
            "amulet_health": PROFILE.amulet_health,
            "amulet_mana": PROFILE.amulet_mana,
            "amulet_rest_key": PROFILE.amulet_rest_key,
            "amulet_slot": PROFILE.amulet_slot,
            "noxious_claw": PROFILE.noxious_claw,
            "claw_rest_key": PROFILE.claw_rest_key,
            "claw_slot": PROFILE.claw_slot,
            "claw_curse_weight": PROFILE.claw_curse_weight,
            "claw_curse_achievement": PROFILE.claw_curse_achievement,
            "claw_cure_weight": PROFILE.claw_cure_weight,
            "claw_cure_rest_ms": PROFILE.claw_cure_rest_ms,
            "blessing_already_held": PROFILE.blessing_already_held,
        })
    );
    Ok(())
}

// GAME-ITEM-01 durable equipment keys. The embedded profile retains its source slot values.
pub const AMULET_SLOT: u8 = 7;
pub const CLAW_SLOT: u8 = 8;
const DAY_MS: u64 = PROFILE.worn_item_rest_ms;
pub(super) const BLESSING_ALREADY_HELD: &str = PROFILE.blessing_already_held;

/// What becomes of the used item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fate {
    Kept,
    Removed,
    /// It becomes this item, with the decay of its native definition when it has one.
    Becomes(u32),
    /// As `Becomes`, but only when the native definition turns it back; otherwise it is kept.
    /// The source has no way back for some of its dolls, which would silence them for good.
    Activates(u32),
}

#[derive(Clone, Copy, Debug)]
struct Outcome {
    /// Shares of `ItemUse::sides`.
    weight: u64,
    fate: Fate,
    /// One further carried stack.
    gift: Option<(u32, u32)>,
    cue: Option<Cue>,
    speech: Option<&'static str>,
    achievement: Option<&'static str>,
    progress: Option<(&'static str, u32)>,
    blessing: Option<&'static str>,
    damage: Option<u32>,
    change: Option<PersonalChange>,
    /// Key, milliseconds and the text of a use that comes too early.
    cooldown: Option<(&'static str, u64, Option<&'static str>)>,
    /// Slot and the text of a use from elsewhere.
    worn: Option<(u8, Option<&'static str>)>,
    /// A text for the user alone, beside a public `speech`.
    notice: Option<&'static str>,
}

impl Outcome {
    fn personal(&self) -> Option<PersonalUse> {
        let personal = PersonalUse {
            change: self.change,
            cooldown: self
                .cooldown
                .map(|(key, duration_ms, waiting)| PersonalCooldown {
                    key: key.into(),
                    duration_ms,
                    waiting: waiting.map(str::to_owned),
                }),
            worn: self.worn.map(|(slot, elsewhere)| WornUse {
                slot,
                elsewhere: elsewhere.map(str::to_owned),
            }),
            notice: self.notice.map(str::to_owned),
        };
        (personal != PersonalUse::default()).then_some(personal)
    }
}

const NOTHING: Outcome = Outcome {
    weight: 1,
    fate: Fate::Kept,
    gift: None,
    cue: None,
    speech: None,
    achievement: None,
    progress: None,
    blessing: None,
    damage: None,
    change: None,
    cooldown: None,
    worn: None,
    notice: None,
};

struct ItemUse {
    id: u32,
    donor: &'static str,
    /// The text is for the user alone.
    private: bool,
    outcomes: Vec<Outcome>,
}

impl ItemUse {
    fn sides(&self) -> u64 {
        self.outcomes.iter().map(|outcome| outcome.weight).sum()
    }

    fn outcome(&self, mut roll: u64) -> Option<&Outcome> {
        self.outcomes.iter().find(|outcome| {
            let hit = roll < outcome.weight;
            if !hit {
                roll -= outcome.weight;
            }
            hit
        })
    }
}

fn doll(id: u32, active: Option<u32>, cue: Option<Cue>, phrases: &[&'static str]) -> ItemUse {
    ItemUse {
        id,
        donor: "data/scripts/actions/items/dolls.lua:1-164",
        private: false,
        outcomes: phrases
            .iter()
            .map(|phrase| Outcome {
                fate: active.map_or(Fate::Kept, Fate::Activates),
                cue,
                speech: Some(phrase),
                ..NOTHING
            })
            .collect(),
    }
}

/// dolls.lua:15-22 and :123-133: this one coughs, burns and bites.
fn burning_dragon() -> ItemUse {
    let line = |speech, cue, damage| Outcome {
        speech: Some(speech),
        cue,
        damage,
        ..NOTHING
    };
    ItemUse {
        outcomes: vec![
            line(LINES.dragon_hiss, None, None),
            line(LINES.dragon_snort, None, None),
            line(LINES.dragon_cough, Some(POFF), None),
            line(LINES.dragon_sneeze, Some(FIRE_AREA), None),
            line(
                LINES.dragon_burn,
                Some(EXPLOSION_HIT),
                Some(PROFILE.burning_dragon_damage),
            ),
        ],
        ..doll(PROFILE.burning_dragon, None, None, &[])
    }
}

fn dolls() -> Vec<ItemUse> {
    std::iter::once(burning_dragon())
        .chain(
            CATALOGUE
                .dolls
                .iter()
                .map(|row| doll(row.id, row.active, row.cue, &row.phrases)),
        )
        .collect()
}

/// clay_lump.lua:1-6: 1.1 %, 9.42 %, 24.86 % and the rest.
fn clay_lump() -> ItemUse {
    let statue = |weight, id| Outcome {
        weight,
        fate: Fate::Becomes(id),
        cue: Some(POFF),
        ..NOTHING
    };
    ItemUse {
        id: PROFILE.clay_lump,
        donor: "data/scripts/actions/items/clay_lump.lua:1-43",
        private: true,
        outcomes: vec![
            Outcome {
                achievement: Some(PROFILE.clay_achievement),
                progress: Some(PROFILE.clay_progress),
                ..statue(CATALOGUE.statues[0].0, CATALOGUE.statues[0].1)
            },
            statue(CATALOGUE.statues[1].0, CATALOGUE.statues[1].1),
            statue(CATALOGUE.statues[2].0, CATALOGUE.statues[2].1),
            Outcome {
                weight: PROFILE.clay_failure_weight,
                fate: Fate::Removed,
                cue: Some(POFF),
                speech: Some(LINES.clay_failure),
                ..NOTHING
            },
        ],
    }
}

/// piggy_bank.lua:3-15. The bank that survives is written as a new instance beside its coin.
fn piggy_bank() -> ItemUse {
    ItemUse {
        id: PROFILE.piggy_bank,
        donor: "data/scripts/actions/items/piggy_bank.lua:3-15",
        private: false,
        outcomes: vec![
            Outcome {
                fate: Fate::Becomes(PROFILE.piggy_bank_broken),
                gift: Some(PROFILE.piggy_bank_last_coin),
                cue: Some(POFF),
                progress: Some(PROFILE.piggy_bank_progress),
                ..NOTHING
            },
            Outcome {
                weight: PROFILE.piggy_bank_kept_weight,
                fate: Fate::Becomes(PROFILE.piggy_bank),
                gift: Some(PROFILE.piggy_bank_kept_coin),
                cue: Some(SOUND_YELLOW),
                ..NOTHING
            },
        ],
    }
}

fn mana_keg() -> [ItemUse; 2] {
    const DONOR: &str = "data/scripts/actions/items/ferumbras_mana_keg.lua:3-15";
    let keg = |id, outcome| ItemUse {
        id,
        donor: DONOR,
        private: true,
        outcomes: vec![outcome],
    };
    [
        keg(
            CATALOGUE.kegs[0],
            Outcome {
                fate: Fate::Becomes(CATALOGUE.kegs[1]),
                gift: Some(PROFILE.mana_keg_gift),
                cue: Some(MAGIC_RED),
                speech: Some(LINES.keg_fill),
                ..NOTHING
            },
        ),
        keg(
            CATALOGUE.kegs[1],
            Outcome {
                speech: Some(LINES.keg_wait),
                ..NOTHING
            },
        ),
    ]
}

/// data/scripts/actions/items/blessing_charms.lua and data/libs/systems/blessing.lua:188-207.
/// The durable owner keeps the charm when its blessing is already held.
fn blessing_charms() -> impl Iterator<Item = ItemUse> {
    CATALOGUE
        .blessing_charms
        .into_iter()
        .map(|(id, blessing, speech)| ItemUse {
            id,
            donor: "data/libs/systems/blessing.lua:188-207",
            private: true,
            outcomes: vec![Outcome {
                fate: Fate::Removed,
                cue: Some(LOSE_ENERGY),
                speech: Some(speech),
                blessing: Some(blessing),
                ..NOTHING
            }],
        })
}

/// pot_of_blackjack.lua:3-34. The donor removes the pot with its first gulp, so the count of
/// the gulps that remain is never seen.
fn pot_of_blackjack() -> ItemUse {
    ItemUse {
        id: PROFILE.blackjack_pot,
        donor: "data/scripts/actions/items/pot_of_blackjack.lua:3-34",
        private: false,
        outcomes: vec![Outcome {
            fate: Fate::Removed,
            cue: Some(MAGIC_RED),
            speech: Some(LINES.gulp),
            notice: Some(LINES.drink),
            change: Some(PersonalChange::Health(PROFILE.blackjack_health)),
            cooldown: Some((
                PROFILE.blackjack_rest.0,
                PROFILE.blackjack_rest.1,
                Some(LINES.drink_wait),
            )),
            ..NOTHING
        }],
    }
}

/// ferumbras_amulet.lua:3-26. The donor turns the amulet into a spent one that has no time to
/// come back, although its text names a recharge. Here the amulet stays and recharges in a day.
fn ferumbras_amulet() -> ItemUse {
    let spark = |change, speech| Outcome {
        cue: Some(MAGIC_BLUE),
        speech: Some(speech),
        change: Some(change),
        cooldown: Some((PROFILE.amulet_rest_key, DAY_MS, Some(LINES.amulet_wait))),
        worn: Some((AMULET_SLOT, Some(LINES.amulet_equip))),
        ..NOTHING
    };
    ItemUse {
        id: PROFILE.ferumbras_amulet,
        donor: "data/scripts/actions/items/ferumbras_amulet.lua:3-26",
        private: true,
        outcomes: vec![
            spark(
                PersonalChange::Health(PROFILE.amulet_health),
                LINES.amulet_health,
            ),
            spark(PersonalChange::Mana(PROFILE.amulet_mana), LINES.amulet_mana),
        ],
    }
}

/// claw_of_the_noxious_spawn.lua:12-32. The used claw of the donor rests for 86400 s after a
/// curse and for 10 s after a cure; here the same claw rests, so no worn item changes.
fn claw_of_the_noxious_spawn() -> ItemUse {
    let claw = |weight, change, cue, rest_ms| Outcome {
        weight,
        cue: Some(cue),
        change: Some(change),
        cooldown: Some((PROFILE.claw_rest_key, rest_ms, None)),
        worn: Some((CLAW_SLOT, None)),
        ..NOTHING
    };
    ItemUse {
        id: PROFILE.noxious_claw,
        donor: "data/scripts/actions/tools/claw_of_the_noxious_spawn.lua:12-32",
        private: true,
        outcomes: vec![
            Outcome {
                speech: Some(LINES.curse),
                achievement: Some(PROFILE.claw_curse_achievement),
                ..claw(
                    PROFILE.claw_curse_weight,
                    PersonalChange::Curse,
                    MAGIC_RED,
                    DAY_MS,
                )
            },
            claw(
                PROFILE.claw_cure_weight,
                PersonalChange::CurePoison,
                MAGIC_GREEN,
                PROFILE.claw_cure_rest_ms,
            ),
        ],
    }
}

fn uses() -> &'static [ItemUse] {
    static USES: OnceLock<Vec<ItemUse>> = OnceLock::new();
    USES.get_or_init(|| {
        let mut uses = dolls();
        uses.extend([clay_lump(), piggy_bank()]);
        uses.extend([
            pot_of_blackjack(),
            ferumbras_amulet(),
            claw_of_the_noxious_spawn(),
        ]);
        uses.extend(mana_keg());
        uses.extend(blessing_charms());
        uses.extend(fireworks::ids().map(|id| ItemUse {
            id,
            donor: fireworks::DONOR,
            private: false,
            outcomes: vec![Outcome {
                fate: Fate::Removed,
                ..NOTHING
            }],
        }));
        // water_pipe.lua:3-8.
        uses.extend(CATALOGUE.water_pipes.map(|id| ItemUse {
            id,
            donor: "data/scripts/actions/items/water_pipe.lua:3-8",
            private: false,
            outcomes: vec![Outcome {
                cue: Some(POFF),
                ..NOTHING
            }],
        }));
        uses
    })
}

/// Do not turn a kept, worn or product-producing item into a loose consumable.
pub(super) fn consumed_on_ground(id: u32) -> Option<bool> {
    let item = use_of(id)?;
    Some(
        !item.outcomes.is_empty()
            && item.outcomes.iter().all(|outcome| {
                matches!(outcome.fate, Fate::Removed)
                    && outcome.gift.is_none()
                    && outcome.worn.is_none()
            }),
    )
}

fn use_of(id: u32) -> Option<&'static ItemUse> {
    uses().iter().find(|item| item.id == id)
}

/// The rule that admits these items to the novelty owner; [`plan`] decides the outcome.
pub(super) fn rule(id: u32) -> Option<&'static NoveltyRule> {
    static RULES: OnceLock<Vec<NoveltyRule>> = OnceLock::new();
    RULES
        .get_or_init(|| {
            uses()
                .iter()
                .map(|item| NoveltyRule {
                    item_ids: vec![item.id],
                    donor: item.donor.into(),
                    kind: NoveltyKind::ConsumeEffect,
                    cues: Vec::new(),
                    effect_ids: Vec::new(),
                    cue_origin: None,
                    dice_speech_range: None,
                    ground_cues: Vec::new(),
                    ground_effect_ids: Vec::new(),
                    costumes: Vec::new(),
                    duration_ms: None,
                    output: None,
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
                .collect()
        })
        .iter()
        .find(|rule| rule.item_ids == [id])
}

/// The decay that the native definition gives a fresh `id`.
fn native_decay(native: &NativeGameplayState, id: u32) -> Option<TimedOutput> {
    let record = native.item_policy_for_source_id(id)?.record();
    let ReferenceItemField::Known(temporal) = &record.semantics.temporal else {
        return None;
    };
    let (ReferenceItemField::Known(duration), ReferenceItemField::Known(target)) =
        (&temporal.duration, &temporal.decay_target)
    else {
        return None;
    };
    Some(TimedOutput {
        duration_ms: u32::try_from(duration.0).ok()?,
        decay_to: target
            .key
            .strip_prefix("oteryn:item.tibia.i")?
            .parse()
            .ok()?,
    })
}

pub(super) fn output(
    native: &NativeGameplayState,
    (id, count): (u32, u32),
) -> Option<(TypedDefinitionRef, u32)> {
    let record = native.item_policy_for_source_id(id)?.record();
    let definition = &record.production_definition;
    record.admission.materializable.then(|| {
        (
            TypedDefinitionRef {
                family: definition.family.clone(),
                production_key: definition.production_key.clone(),
                revision_ref: definition.revision_ref.clone(),
            },
            count,
        )
    })
}

pub(super) fn effects(
    kind: NoveltyKind,
    id: u32,
    donor: &str,
    ground: Option<GroundEffect>,
    cue: Option<Cue>,
) -> NoveltyEffects {
    NoveltyEffects {
        kind,
        source_item_id: id,
        donor: donor.into(),
        ground,
        cues: cue
            .into_iter()
            .map(|(binding, effect_id)| NoveltyCue {
                binding: binding.into(),
                effect_id,
            })
            .collect(),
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
    }
}

/// None for an item that has no row here. Some(None) refuses the use.
/// `ground` is the tile of an item that is not carried. Its product stays there, so an item
/// that also hands something out must be picked up first.
pub(super) fn plan(
    native: &NativeGameplayState,
    id: u32,
    ground: Option<GroundEffect>,
    mut draw: impl FnMut(u8, u64) -> Option<u64>,
) -> Option<Option<NoveltyPlan>> {
    let item = use_of(id)?;
    let on_ground = ground.is_some();
    let build = || {
        let outcome = item.outcome(draw(196, item.sides())?)?;
        if (on_ground && outcome.gift.is_some()) || !fireworks::may_start(id, on_ground) {
            return None;
        }
        let (next, decay, consumed) = match outcome.fate {
            Fate::Kept => (None, None, false),
            Fate::Removed => (None, None, true),
            Fate::Becomes(next) => (Some(next), native_decay(native, next), true),
            Fate::Activates(next) => match native_decay(native, next) {
                Some(decay) => (Some(next), Some(decay), true),
                None => (None, None, false),
            },
        };
        // The receipt qualifies one timed product per plan.
        if decay.is_some() && outcome.gift.is_some() {
            return None;
        }
        let kind = if next.is_some() {
            NoveltyKind::Transform
        } else {
            NoveltyKind::ConsumeEffect
        };
        let effects = NoveltyEffects {
            speech: outcome.speech.map(str::to_owned),
            private_speech: item.private,
            achievement: outcome.achievement.map(str::to_owned),
            achievement_progress: outcome
                .progress
                .into_iter()
                .map(|(key, target)| AchievementProgress {
                    key: key.into(),
                    target,
                })
                .collect(),
            timed_output: decay,
            blessing: outcome.blessing.map(str::to_owned),
            damage: outcome.damage,
            personal: outcome.personal(),
            ..effects(kind, id, item.donor, ground, outcome.cue)
        };
        Some(NoveltyPlan {
            recipe: format!(
                "oteryn:novelty-{}.i{id}.v1",
                if on_ground { "ground" } else { "item" }
            ),
            outputs: next
                .map(|next| (next, 1))
                .into_iter()
                .chain(outcome.gift)
                .map(|product| output(native, product))
                .collect::<Option<Vec<_>>>()?,
            consume_source: consumed,
            effects: serde_json::to_value(effects).ok()?,
        })
    };
    Some(build())
}

/// kits.lua:1-14.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalogue<'a> {
    #[serde(rename = "source")]
    _source: &'a str,
    kits: [(u32, u32); 12],
    #[serde(borrow)]
    dolls: Vec<Doll<'a>>,
    blessing_charms: [(u32, &'a str, &'a str); 7],
    water_pipes: [u32; 3],
    statues: [(u64, u32); 3],
    kegs: [u32; 2],
}

// A malformed embedded catalogue is a build defect.
#[allow(clippy::expect_used)]
static CATALOGUE: std::sync::LazyLock<Catalogue<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/items/novelty-uses.json"
    ))
    .expect("invalid embedded novelty-uses catalogue")
});

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Doll<'a> {
    id: u32,
    active: Option<u32>,
    #[serde(borrow)]
    cue: Option<(&'a str, u16)>,
    phrases: Vec<&'a str>,
}

pub(super) fn kit(key: &str) -> Option<(u32, u32)> {
    let id = key
        .strip_prefix("oteryn:item.tibia.i")?
        .parse::<u32>()
        .ok()?;
    CATALOGUE.kits.into_iter().find(|(kit, _)| *kit == id)
}

/// A kit on a House tile becomes its decoration in the same place.
pub(super) fn plan_kit(
    native: &NativeGameplayState,
    (id, decoration): (u32, u32),
    ground: GroundEffect,
    in_house: bool,
) -> Option<NoveltyPlan> {
    if !in_house {
        return None;
    }
    let effects = effects(
        NoveltyKind::HouseTransform,
        id,
        "data-global/scripts/actions/other/kits.lua:18-34",
        Some(ground),
        Some(POFF),
    );
    Some(NoveltyPlan {
        recipe: format!("oteryn:house-item.i{id}.v1"),
        outputs: vec![output(native, (decoration, 1))?],
        consume_source: true,
        effects: serde_json::to_value(effects).ok()?,
    })
}

#[cfg(test)]
#[test]
fn novelty_catalogue_invariants() {
    assert_eq!(CATALOGUE.kits.len(), 12);
    assert_eq!(CATALOGUE.dolls.len(), 17);
    // Only these rolls address the player. Keep the token for the speech renderer.
    let addressed: Vec<_> = CATALOGUE
        .dolls
        .iter()
        .flat_map(|doll| {
            doll.phrases
                .iter()
                .enumerate()
                .filter(|(_, line)| line.contains('|'))
                .map(move |(roll, line)| {
                    assert_eq!(line.matches('|').count(), 2);
                    assert!(line.contains("|PLAYERNAME|"));
                    (doll.id, roll)
                })
        })
        .collect();
    assert_eq!(
        addressed,
        [
            (6387, 0),
            (9144, 0),
            (12_043, 2),
            (12_904, 1),
            (21_435, 1),
            (21_947, 2),
            (21_962, 1),
            (22_120, 1)
        ]
    );
    assert_eq!(CATALOGUE.blessing_charms.len(), 7);
    assert_eq!(CATALOGUE.water_pipes.len(), 3);
    assert_eq!(CATALOGUE.statues.len(), 3);
    assert_eq!(CATALOGUE.kegs.len(), 2);
    assert_eq!(
        CATALOGUE
            .dolls
            .iter()
            .map(|r| r.id)
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        17
    );
    assert!(CATALOGUE.kits.windows(2).all(|w| w[0].0 < w[1].0));
}

#[cfg(test)]
#[path = "item_uses_tests.rs"]
mod tests;
