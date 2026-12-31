//! What everybody near a player hears and sees when a food, a potion or a drink is used up.
//! Crystal 201189f8 `data/scripts/actions/items/foods.lua:151-153`, `potions.lua:87-130` and
//! `data-global/scripts/actions/other/fluids.lua:14-36,130-138`.

use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::chat_intent::ChatRuntime;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::Effect;
pub use oteryn_gameplay_items::food_words::food_words;
use oteryn_gameplay_progression::condition_potions::{ConditionPotion, PotionCondition};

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
