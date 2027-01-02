//! What everybody near a player hears and sees when a food, a potion or a drink is used up.
//! Crystal 201189f8 `data/scripts/actions/items/foods.lua:151-153`, `potions.lua:87-130` and
//! `data-global/scripts/actions/other/fluids.lua:14-36,130-138`.

use crate::durability::item_transfer::InventoryItem;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::chat_intent::ChatRuntime;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::Effect;
pub use oteryn_gameplay_items::food_words::food_words;
use oteryn_gameplay_progression::condition_potions::{ConditionPotion, PotionCondition};
use oteryn_protocol_oteryn::world_object::UseDisposition;

// Crystal src/utils/utils_definitions.hpp:68-70,93, CONST_ME_*.
const MAGIC_BLUE: u16 = 13;
const MAGIC_RED: u16 = 14;
const MAGIC_GREEN: u16 = 15;
const ENERGY_AREA: u16 = 38;
// Crystal src/creatures/creatures_definitions.hpp:1420,1436, SoundEffect_t.
const ITEM_USE_POTION: u16 = 2787;
const ACTION_EAT: u16 = 2803;

/// `effect` and `sound` are 0 when there is none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cue {
    pub words: Option<&'static str>,
    pub effect: u16,
    pub sound: u16,
}

/// The words of a potion are its utterance in the result of the use.
const fn potion(effect: u16) -> Cue {
    Cue {
        words: None,
        effect,
        sound: ITEM_USE_POTION,
    }
}

pub const fn of_use(effect: &Effect) -> Cue {
    match effect {
        Effect::Food { speech, .. } => Cue {
            words: *speech,
            effect: 0,
            sound: ACTION_EAT,
        },
        Effect::Potion { .. } => potion(MAGIC_BLUE),
    }
}

pub const fn of_condition(condition: PotionCondition) -> Cue {
    potion(match condition {
        PotionCondition::Skill(ConditionPotion::Berserk | ConditionPotion::Transcendence) => {
            MAGIC_RED
        }
        PotionCondition::Skill(ConditionPotion::Mastermind) | PotionCondition::Antidote => {
            MAGIC_BLUE
        }
        PotionCondition::Skill(ConditionPotion::Bullseye) => MAGIC_GREEN,
        PotionCondition::MagicShield => ENERGY_AREA,
    })
}

/// A drink from a vessel with the modern fluid subtype `fluid`.
pub const fn of_drink(fluid: u8) -> Cue {
    Cue {
        words: Some(match fluid {
            // Wine, beer, rum and mead.
            2 | 3 | 13 | 16 => "Aah...",
            // Slime, urine and ink.
            6 | 8 | 18 => "Urgh!",
            // Mana and life fluid.
            10 | 11 => "Aaaah...",
            // Lemonade, fruit juice, coconut milk, candy fluid and chocolate.
            12 | 14 | 15 | 19 | 20 => "Mmmh.",
            _ => "Gulp.",
        }),
        effect: if matches!(fluid, 10 | 11) {
            MAGIC_BLUE
        } else {
            0
        },
        sound: 0,
    }
}

/// Only after the use committed. Best effort: a cue that cannot be shown changes nothing.
/// A staff ghost shows none: the others must not learn who stands there.
pub fn publish(
    chat: &ChatRuntime,
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
    cue: Cue,
) {
    let ghost = runtime.actor_staff_visibility(actor);
    if states.is_dead(actor) || ghost.is_ok_and(|(ghost, _, _)| ghost) {
        return;
    }
    if let Some(words) = cue.words {
        chat.publish_quest_speech(runtime, actor, session, words);
    }
    if let Ok(at) = runtime.read_actor_position(actor) {
        let at = at.position();
        states
            .sounds
            .record_item_effect(runtime, actor, at, cue.effect, false);
        states.sounds.record(runtime, actor, at, cue.sound, 0);
    }
}

/// Words that the player says over its head, in a house or on the open map.
pub fn say(
    chat: &ChatRuntime,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
    words: &str,
) {
    let ghost = runtime.actor_staff_visibility(actor);
    if ghost.is_ok_and(|(ghost, _, _)| ghost) {
        return;
    }
    if runtime.house_actor_state(actor, session).is_ok() {
        chat.publish_house_decoration_speech(runtime, actor, session, words);
    } else {
        chat.publish_quest_speech(runtime, actor, session, words);
    }
}

/// The word of a gourmet dish (`hireling_foods.lua:28-38`).
pub const fn dish_word(item: u32) -> Option<&'static str> {
    Some(match item {
        29408 | 29415 => "Chomp.",
        29409 | 29412 => "Yummm.",
        29410 | 29411 | 29414 => "Munch.",
        29413 => "Mmmmm.",
        29416 => "Blurg.",
        _ => return None,
    })
}

/// What the player says over a potion that it may not drink (`potions.lua:45-68,76-79`).
const fn potion_refusal(item: u32) -> Option<&'static str> {
    Some(match item {
        236 => "Only knights, monks and paladins of level 50 or above may drink this fluid.",
        237 => "Only players of level 50 or above may drink this fluid.",
        238 => "Only players of level 80 or above may drink this fluid.",
        239 => "Only knights of level 80 or above may drink this fluid.",
        7439 => "Only knights may drink this potion.",
        7440 => "Only sorcerers and druids may drink this potion.",
        7443 => "Only paladins may drink this potion.",
        7642 => "Only monks and paladins of level 80 or above may drink this fluid.",
        7643 => "Only knights of level 130 or above may drink this fluid.",
        23373 => "Only druids and sorcerers of level 130 or above may drink this fluid.",
        23374 => "Only monks and paladins of level 130 or above may drink this fluid.",
        23375 => "Only knights of level 200 or above may drink this fluid.",
        35563 => "Only sorcerers and druids of level 14 or above may drink this potion.",
        53162 => {
            "Only paladins, monks, sorcerers and druids of level 100 or above may drink this fluid."
        }
        53163 => "Only players of level 130 or above may drink this fluid.",
        53164 => "Only players of level 200 or above may drink this fluid.",
        _ => return None,
    })
}

/// Refuses an item whose level or vocation the player does not have; a potion says why.
pub fn unmet<T>(
    chat: &ChatRuntime,
    runtime: &ChannelRuntimeV1,
    (actor, session): (ExactActorRef, GameSessionId),
    item: &InventoryItem,
) -> Result<T, UseDisposition> {
    let key = &item.definition.production_key;
    let id = key.strip_prefix("oteryn:item.tibia.i");
    if let Some(words) = id.and_then(|id| potion_refusal(id.parse().ok()?)) {
        say(chat, runtime, actor, session, words);
    }
    Err(UseDisposition::RequirementNotMet)
}

/// The cue of a drunk fluid, after its effect was applied.
pub fn publish_drink(
    chat: &ChatRuntime,
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
    fluid: u8,
) {
    publish(chat, runtime, states, actor, session, of_drink(fluid));
}

#[test]
fn a_drink_says_the_words_of_its_fluid() {
    let words = [
        "Gulp.", "Gulp.", "Aah...", "Aah...", "Gulp.", "Gulp.", "Urgh!", "Gulp.", "Urgh!", "Gulp.",
        "Aaaah...", "Aaaah...", "Mmmh.", "Aah...", "Mmmh.", "Mmmh.", "Aah...", "Gulp.", "Urgh!",
        "Mmmh.", "Mmmh.",
    ];
    for (fluid, words) in (0_u8..).zip(words) {
        let effect = if matches!(fluid, 10 | 11) { 13 } else { 0 };
        assert_eq!(
            of_drink(fluid),
            Cue {
                words: Some(words),
                effect,
                sound: 0
            },
            "fluid {fluid}"
        );
    }
}

#[test]
fn a_potion_shows_its_effect_and_food_says_its_word() {
    let restore = Effect::Potion {
        restores: Vec::new(),
        percent: 100,
    };
    assert_eq!(of_use(&restore), potion(13));
    for (id, effect) in [
        (7439, 14),
        (7440, 13),
        (7443, 15),
        (7644, 13),
        (35563, 38),
        (49271, 14),
    ] {
        let condition = PotionCondition::from_key(&format!("oteryn:item.tibia.i{id}"));
        assert_eq!(condition.map(of_condition), Some(potion(effect)), "{id}");
    }
    let food = Effect::Food {
        seconds: 180,
        speech: Some("Munch."),
    };
    assert_eq!(
        of_use(&food),
        Cue {
            words: Some("Munch."),
            effect: 0,
            sound: 2803
        }
    );
}

#[test]
fn every_gourmet_dish_and_restricted_potion_has_its_words() {
    use crate::durability::item_use::gourmet::gourmet_item_id;
    for item in 29_400..29_420_u32 {
        let dish = gourmet_item_id(&format!("oteryn:item.tibia.i{item}"));
        assert_eq!(dish_word(item).is_some(), dish.is_some(), "{item}");
    }
    let said = |item| potion_refusal(item).unwrap_or_default();
    assert!(said(236).starts_with("Only knights, monks and paladins of level 50"));
    assert!(said(35_563).ends_with("level 14 or above may drink this potion."));
    // The health and mana potion have no requirement.
    assert_eq!((potion_refusal(266), potion_refusal(268)), (None, None));
}
