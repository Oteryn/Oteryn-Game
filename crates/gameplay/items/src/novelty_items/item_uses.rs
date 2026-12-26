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

pub(super) type Cue = (&'static str, u16);

const LOSE_ENERGY: Cue = ("canary.appearance:effect/loseenergy", 2);
const POFF: Cue = ("canary.appearance:effect/poff", 3);
const EXPLOSION_HIT: Cue = ("canary.appearance:effect/explosionhit", 6);
const FIRE_AREA: Cue = ("canary.appearance:effect/firearea", 7);
const MAGIC_BLUE: Cue = ("canary.appearance:effect/magic-blue", 13);
const MAGIC_RED: Cue = ("canary.appearance:effect/magic-red", 14);
const MAGIC_GREEN: Cue = ("canary.appearance:effect/magic-green", 15);
const SOUND_YELLOW: Cue = ("canary.appearance:effect/sound-yellow", 22);

const DAY_MS: u64 = 86_400_000;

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
            line("Fchhhhhh!", None, None),
            line("Zchhhhhh!", None, None),
            line("Grooaaaaar*cough*", Some(POFF), None),
            line("Aaa... CHOO!", Some(FIRE_AREA), None),
            line("You... will.... burn!!", Some(EXPLOSION_HIT), Some(1)),
        ],
        ..doll(6566, None, None, &[])
    }
}

fn dolls() -> Vec<ItemUse> {
    vec![
        burning_dragon(),
        doll(
            6387,
            None,
            Some(SOUND_YELLOW),
            &["Merry Christmas |PLAYERNAME|."],
        ),
        doll(5080, None, None, &["Hug me!"]),
        doll(
            5668,
            Some(5669),
            Some(MAGIC_RED),
            &[
                "It's not winning that matters, but winning in style.",
                "Today's your lucky day. Probably.",
                "Do not meddle in the affairs of dragons, for you are crunchy and taste good with ketchup.",
                "That is one stupid question.",
                "You'll need more rum for that.",
                "Do or do not. There is no try.",
                "You should do something you always wanted to.",
                "If you walk under a ladder and it falls down on you it probably means bad luck.",
                "Never say 'oops'. Always say 'Ah, interesting!'",
                "Five steps east, fourteen steps south, two steps north and seventeen steps west!",
            ],
        ),
        doll(
            6511,
            None,
            None,
            &[
                "Ho ho ho",
                "Jingle bells, jingle bells...",
                "Have you been naughty?",
                "Have you been nice?",
                "Merry Christmas!",
                "Can you stop squeezing me now... I'm starting to feel a little sick.",
            ],
        ),
        doll(
            8146,
            None,
            None,
            &["ARE YOU PREPARED TO FACE YOUR DESTINY?"],
        ),
        doll(
            8149,
            None,
            None,
            &[
                "Weirdo, you're a weirdo! Actually all of you are!",
                "Pie for breakfast, pie for lunch and pie for dinner!",
                "All hail the control panel!",
                "I own, god owns, perfect match!",
                "Hug me! Feed me! Hail me!",
            ],
        ),
        doll(
            8153,
            None,
            None,
            &[
                "It's news to me.",
                "News, updated as infrequently as possible!",
                "Extra! Extra! Read all about it!",
                "Fresh off the press!",
            ],
        ),
        doll(8154, None, None, &["Hail!", "So cold.", "Run, mammoth!"]),
        doll(
            9144,
            Some(9145),
            None,
            &[
                "Hail |PLAYERNAME|! Hail!",
                "Hauopa!",
                "WHERE IS MY HYDROMEL?!",
                "Yala Boom",
            ],
        ),
        doll(
            12_043,
            None,
            None,
            &["For zze emperor!", "Hail!", "Hail |PLAYERNAME|!"],
        ),
        doll(
            12_904,
            Some(12_905),
            None,
            &[
                "Mhausheausheu! What a FAIL! Mwahaha!",
                "Hail |PLAYERNAME|! You are wearing old socks!",
                "You are so unpopular even your own shadow refuses to follow you.",
                "Have fun!",
            ],
        ),
        doll(
            14_764,
            Some(14_765),
            None,
            &["My powers are limitless!", "Hail!"],
        ),
        doll(
            18_343,
            None,
            None,
            &[
                "Hail!",
                "Shhhhhh, please be quiet!",
                "Books are great!! Aren't they?",
            ],
        ),
        doll(
            21_435,
            Some(21_436),
            None,
            &[
                "I can hear their whisperings... Revenge!",
                "You shall feel pain and terror, |PLAYERNAME|",
                "I do not need a sword to slaughter you",
                "My sword is broken, but my spirit is not dead",
                "I can say 469 and more...",
                "My dark magic lies on the world",
            ],
        ),
        doll(
            21_947,
            None,
            None,
            &[
                "Hail!",
                "Don't be afraid of the darkness!",
                "Feel lucky, |PLAYERNAME|!",
                "Purrrrrrr!",
            ],
        ),
        doll(
            21_962,
            None,
            None,
            &[
                "Hail! (União&Força)",
                "Hail |PLAYERNAME|! (União&Força)",
                "Only the real killers can touch me!",
                "The path of assassin is found in death, DIE!",
                "<FART...> Ahhh... silent and deadly...",
            ],
        ),
        doll(
            22_120,
            Some(22_121),
            None,
            &[
                "Silence! I smell something!",
                "Let me guide you, |PLAYERNAME|!",
                "I have a bad feeling about this.",
                "Watch your steps - we found the pit latrine.",
            ],
        ),
    ]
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
        id: 10_422,
        donor: "data/scripts/actions/items/clay_lump.lua:1-43",
        private: true,
        outcomes: vec![
            Outcome {
                achievement: Some("oteryn:achievement/clay_fighter"),
                progress: Some(("oteryn:achievement/clay_to_fame", 5)),
                ..statue(110, 10_425)
            },
            statue(942, 10_424),
            statue(2486, 10_423),
            Outcome {
                weight: 6462,
                fate: Fate::Removed,
                cue: Some(POFF),
                speech: Some("Aw man. That did not work out too well."),
                ..NOTHING
            },
        ],
    }
}

/// piggy_bank.lua:3-15. The bank that survives is written as a new instance beside its coin.
fn piggy_bank() -> ItemUse {
    ItemUse {
        id: 2995,
        donor: "data/scripts/actions/items/piggy_bank.lua:3-15",
        private: false,
        outcomes: vec![
            Outcome {
                fate: Fate::Becomes(2996),
                gift: Some((3031, 1)),
                cue: Some(POFF),
                progress: Some(("oteryn:achievement/allowance_collector", 50)),
                ..NOTHING
            },
            Outcome {
                weight: 5,
                fate: Fate::Becomes(2995),
                gift: Some((3035, 1)),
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
            22_769,
            Outcome {
                fate: Fate::Becomes(22_770),
                gift: Some((23_373, 10)),
                cue: Some(MAGIC_RED),
                speech: Some(
                    "Magical sparks whirl around the keg as you open the spigot and you fill ten empty vials with mana fluid.",
                ),
                ..NOTHING
            },
        ),
        keg(
            22_770,
            Outcome {
                speech: Some(
                    "You are tired of the last use of the mana keg, rest your arms for a moment.",
                ),
                ..NOTHING
            },
        ),
    ]
}

/// data/scripts/actions/items/blessing_charms.lua and data/libs/systems/blessing.lua:188-207.
/// The durable owner keeps the charm when its blessing is already held.
fn blessing_charms() -> impl Iterator<Item = ItemUse> {
    [
        (
            10_341,
            "oteryn:blessing.the_spark_of_the_phoenix",
            "The Spark of the Phoenix protects you.",
        ),
        (
            10_342,
            "oteryn:blessing.the_embrace_of_tibia",
            "The Embrace of Tibia protects you.",
        ),
        (
            10_343,
            "oteryn:blessing.the_spiritual_shielding",
            "The Spiritual Shielding protects you.",
        ),
        (
            10_344,
            "oteryn:blessing.the_fire_of_the_suns",
            "The Fire of the Suns protects you.",
        ),
        (
            10_345,
            "oteryn:blessing.the_wisdom_of_solitude",
            "The Wisdom of Solitude protects you.",
        ),
        (
            25_360,
            "oteryn:blessing.heart_of_the_mountain",
            "Heart of the Mountain protects you.",
        ),
        (
            25_361,
            "oteryn:blessing.blood_of_the_mountain",
            "Blood of the Mountain protects you.",
        ),
    ]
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
        id: 11_586,
        donor: "data/scripts/actions/items/pot_of_blackjack.lua:3-34",
        private: false,
        outcomes: vec![Outcome {
            fate: Fate::Removed,
            cue: Some(MAGIC_RED),
            speech: Some("Gulp."),
            notice: Some("You take a gulp from the large bowl."),
            change: Some(PersonalChange::Health(5000)),
            cooldown: Some((
                "special-foods",
                600_000,
                Some("You need to wait before using it again."),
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
        cooldown: Some((
            "ferumbras-amulet",
            DAY_MS,
            Some("You are tired of the last use of the amulet, you must wait for the recharge."),
        )),
        worn: Some((2, Some("You need to equip the amulet to try use it."))),
        ..NOTHING
    };
    ItemUse {
        id: 22_767,
        donor: "data/scripts/actions/items/ferumbras_amulet.lua:3-26",
        private: true,
        outcomes: vec![
            spark(
                PersonalChange::Health(1000),
                "Magical sparks whirl around the amulet as you use it and you was healed.",
            ),
            spark(
                PersonalChange::Mana(1000),
                "Magical sparks whirl around the amulet as you use it and you was restored.",
            ),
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
        cooldown: Some(("noxious-claw", rest_ms, None)),
        worn: Some((9, None)),
        ..NOTHING
    };
    ItemUse {
        id: 9392,
        donor: "data/scripts/actions/tools/claw_of_the_noxious_spawn.lua:12-32",
        private: true,
        outcomes: vec![
            Outcome {
                speech: Some("You are cursed by The Noxious Spawn!"),
                achievement: Some("oteryn:achievement/cursed"),
                ..claw(5, PersonalChange::Curse, MAGIC_RED, DAY_MS)
            },
            claw(95, PersonalChange::CurePoison, MAGIC_GREEN, 10_000),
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
        uses.extend([2974, 2980, 21_323].map(|id| ItemUse {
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
const KITS: [(u32, u32); 12] = [
    (37_562, 37_547),
    (37_563, 37_548),
    (37_564, 37_549),
    (37_565, 37_550),
    (37_566, 37_551),
    (37_567, 37_552),
    (37_568, 37_553),
    (37_569, 37_554),
    (37_570, 37_555),
    (37_571, 37_556),
    (37_717, 37_557),
    (39_695, 39_694),
];

pub(super) fn kit(key: &str) -> Option<(u32, u32)> {
    let id = key
        .strip_prefix("oteryn:item.tibia.i")?
        .parse::<u32>()
        .ok()?;
    KITS.into_iter().find(|(kit, _)| *kit == id)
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
#[path = "item_uses_tests.rs"]
mod tests;
