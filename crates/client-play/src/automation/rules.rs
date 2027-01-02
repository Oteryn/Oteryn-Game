//! What the `survey` step may use, press and open, and what it leaves alone with the reason. All
//! the lists are in this file. This module requires no renderer.
use super::survey::distance;
use crate::play::feature_local_spell_action_bar::view::{BarAction, ItemUseMode};
use oteryn_session::ActorPosition;
use std::num::NonZeroU32;

/// So many kinds of things on the map are looked at and used.
pub const MAP_KINDS: usize = 25;
/// So many kinds of own things are looked at and used.
pub const OWN_KINDS: usize = 25;
/// So many buttons of one window are pressed.
pub const BUTTONS: usize = 12;

/// The top item of a tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Thing {
    pub at: ActorPosition,
    pub definition: u32,
    pub appearance: u16,
    /// The client's item data marks it as something to use, to open or to use with something.
    pub usable: bool,
}

/// One thing of each kind: those made to be used first, then the nearest.
pub fn one_of_each(mut things: Vec<Thing>, own: ActorPosition) -> Vec<Thing> {
    things.sort_by_key(|thing| (!thing.usable, distance(thing.at, own)));
    let mut kinds = Vec::<Thing>::new();
    for thing in things {
        if !kinds.iter().any(|kind| kind.appearance == thing.appearance) {
            kinds.push(thing);
        }
    }
    kinds.truncate(MAP_KINDS);
    kinds
}

/// The tiles around `at`, the nearest to `own` first.
pub fn beside(at: ActorPosition, own: ActorPosition) -> Vec<ActorPosition> {
    let mut tiles = (-1..=1)
        .flat_map(|dx| (-1..=1).map(move |dy| (dx, dy)))
        .filter(|&step| step != (0, 0))
        .map(|(dx, dy)| ActorPosition {
            x: at.x.saturating_add(dx),
            y: at.y.saturating_add(dy),
            floor: at.floor,
        })
        .collect::<Vec<_>>();
    tiles.sort_by_key(|&tile| distance(tile, own));
    tiles
}

/// Words of a name, and why a thing with that name is only looked at.
const LEAVE: &[(&[&str], &str)] = &[
    (
        &[
            "stairs",
            "stairway",
            "staircase",
            "ladder",
            "ramp",
            "trapdoor",
            "hole",
            "pitfall",
            "grate",
            "teleport",
            "teleporter",
            "portal",
            "gateway",
            "forcefield",
            "elevator",
            "lift",
            "boat",
            "ship",
            "raft",
            "carpet",
            "cart",
            "wagon",
            "vortex",
        ],
        "it would take the character away",
    ),
    (
        &["bed", "hammock", "cot"],
        "sleeping in it ends the session",
    ),
    (&["mailbox", "letterbox"], "it sends things away"),
    (
        &["dice", "slot", "roulette", "blackjack", "gambling"],
        "it is a game for money",
    ),
    (
        &[
            "parcel", "present", "gift", "surprise", "chest", "coffer", "voucher", "scroll",
            "deed", "coin", "coins", "contract",
        ],
        "using it may not be undone",
    ),
    (
        &["dustbin", "trash", "garbage", "bomb", "barrel"],
        "it may destroy something",
    ),
    (
        &["dummy", "statue", "shrine", "obelisk"],
        "it starts a training or a purchase",
    ),
];

/// Why the thing that Look describes in this way is not used, or `None` when it may be. The
/// lists are English like the server's item names; without a name nothing is used.
pub fn leave_alone(look: &str) -> Option<&'static str> {
    let look = look.to_lowercase();
    if !look.starts_with("you see ") {
        return Some("its name is not known");
    }
    if look.contains("belongs to house") || look.contains("owns this house") {
        return Some("it belongs to a house");
    }
    // The name is in the first sentence; the weight and the description come after it.
    let name = look.split(['.', '(', '\n']).next().unwrap_or_default();
    let named = |word: &&str| {
        name.split(|letter: char| !letter.is_alphanumeric())
            .any(|part| part == *word)
    };
    LEAVE
        .iter()
        .find(|(words, _)| words.iter().any(named))
        .map(|(_, why)| *why)
}

/// The name in the answer of Look.
pub fn name(look: &str) -> &str {
    let look = look.trim();
    let look = look.strip_prefix("You see ").unwrap_or(look);
    look.split(['.', '\n'])
        .next()
        .unwrap_or_default()
        .trim_start_matches("a ")
        .trim_start_matches("an ")
}

/// Why an own item is not used. `consumed`: a use takes one piece, as with food and potions.
pub fn keep_own(look: &str, consumed: bool, count: u64) -> Option<&'static str> {
    leave_alone(look).or((consumed && count < 2).then_some("it is the last one"))
}

/// Why the key of this action is not pressed.
pub fn leave_shortcut(id: &str) -> Option<&'static str> {
    Some(match id {
        "0021-logout-logout-l" | "0021-logout-logout-q" | "utility-change-character" => {
            "it ends the session"
        }
        "utility-next-hotkey-preset" => "it gives the player other keys",
        "utility-toggle-fullscreen" => "it changes the screen of the player",
        _ => return None,
    })
}

/// Why the key of this action may do nothing that the survey could see.
pub fn may_be_silent(id: &str) -> Option<&'static str> {
    Some(match id {
        "0003-npc-service-open" => "no NPC is chosen",
        "0014-container-tree-ground-open" => "no container is on the tile",
        "0087-pvp-expert-open" => "only its picture changes",
        "0098-quick-loot-nearby" | "utility-quick-loot-area" => "nothing to loot is near",
        "utility-clear-oldest-message" => "the chat has no message",
        "utility-close-current-channel" => "this chat tab stays open",
        "utility-next-channel" | "utility-previous-channel" => "the chat has one tab",
        "0007-chat-default-channel" | "0007-chat-keybindings" | "0007-chat-temporary-on" => {
            "the chat is open already"
        }
        _ => return None,
    })
}

/// What is known when a button of the action bar is pressed.
pub struct Around<'a> {
    /// How many of an item definition the character carries.
    pub carried: &'a dyn Fn(u32) -> u64,
    /// Whether this item definition is a rune.
    pub rune: &'a dyn Fn(NonZeroU32) -> bool,
    /// An attack spell can hit nobody but a monster: one is the target, no other player is in
    /// view, or the character stands in a protection zone.
    pub may_attack: bool,
}

/// Why this button of the action bar is not pressed, or `None` when it is.
pub fn leave_button(action: &BarAction, around: &Around<'_>) -> Option<&'static str> {
    match action {
        BarAction::ToggleContainer { .. } => Some("it closes an open container"),
        BarAction::Special { .. } => Some("it changes the client and not the character"),
        BarAction::Equip { .. } => Some("it changes the worn items"),
        BarAction::Text { .. } => Some("it says something to others"),
        BarAction::ParameterSpell { .. } => Some("its spell may name another player"),
        BarAction::Passive { .. } => Some("a passive ability does nothing when pressed"),
        BarAction::Multi { actions } => actions
            .iter()
            .find_map(|action| leave_button(action, around)),
        BarAction::Spell { words, .. } => leave_spell(words, around.may_attack),
        BarAction::Use {
            definition, mode, ..
        } => {
            if (around.rune)(*definition) {
                (!around.may_attack || *mode == ItemUseMode::SelfActor)
                    .then_some("the rune could hit a player")
            } else {
                // The last one can lie in a closed bag, where the client does not see it.
                ((around.carried)(definition.get()) < 2).then_some("it may be the last one")
            }
        }
    }
}

/// Why the spell with these words is not cast.
pub fn leave_spell(words: &str, may_attack: bool) -> Option<&'static str> {
    const OTHERS: [(&str, &str); 9] = [
        ("adori", "it makes a rune"),
        ("adevo", "it makes a rune"),
        ("adura", "it makes a rune"),
        ("adana", "it makes a rune"),
        ("adeta", "it makes a rune"),
        ("exani", "it moves the character"),
        ("exiva", "it needs the name of a player"),
        ("aleta", "it is a house spell"),
        ("alana", "it is a house spell"),
    ];
    const OWN: [&str; 7] = [
        "exura", "exana", "utevo", "utani", "utamo", "utito", "utura",
    ];
    let words = words.trim().to_lowercase();
    if let Some((_, why)) = OTHERS.iter().find(|(start, _)| words.starts_with(start)) {
        return Some(why);
    }
    if words.split_whitespace().any(|word| word == "res") {
        return Some("it calls a creature");
    }
    if OWN.iter().any(|start| words.starts_with(start)) {
        return None;
    }
    (!may_attack).then_some("an attack spell could hit a player")
}

/// Parts of the captions of buttons that are never pressed, in English and Polish.
const NO_PRESS: &[(&[&str], &str)] = &[
    (
        &[
            "buy", "sell", "offer", "bid", "donat", "purchas", "pay", "gold", "coin", "kup",
            "sprzed", "ofert", "wpła", "wypła", "deposit", "withdraw", "transfer", "premium",
        ],
        "it may spend or move money",
    ),
    (
        &[
            "accept", "confirm", "ok", "okay", "apply", "save", "yes", "zatwierd", "potwierd",
            "zapisz", "tak", "zastosuj",
        ],
        "it confirms a change",
    ),
    (
        &[
            "delete",
            "remove",
            "clear",
            "reset",
            "destroy",
            "usuń",
            "wyczyść",
            "resetuj",
            "wyzeruj",
            "zniszcz",
        ],
        "it takes something away",
    ),
    (
        &[
            "logout", "log out", "exit", "quit", "leave", "kick", "wyloguj", "wyjd", "opuść",
        ],
        "it ends or leaves something",
    ),
    (
        &[
            "send",
            "invite",
            "report",
            "join",
            "apply for",
            "wyślij",
            "zaproś",
            "zgłoś",
            "dołącz",
        ],
        "other players would notice it",
    ),
    (
        &[
            "unlock",
            "transform",
            "forge",
            "fuse",
            "imbue",
            "claim",
            "collect",
            "reroll",
            "select prey",
            "upgrade",
            "convert",
            "redeem",
            "exchange",
            "swap",
            "renew",
            "activate",
            "equip",
            "trade",
            "drop",
            "attack",
            "challenge",
            "summon",
            "track",
            "learn",
            "start",
            "stop",
            "assign",
            "move",
            "stow",
            "odblok",
            "przekuj",
            "odbierz",
            "ulepsz",
            "przenieś",
            "rozpocznij",
        ],
        "it changes the character",
    ),
    (
        &["close", "cancel", "zamknij", "anuluj", "x"],
        "it closes the window",
    ),
    (
        &["http", "browser", "website", "discord", "przegląd", "stron"],
        "it opens another program",
    ),
];

/// Why the button with this caption is not pressed, or `None` when it is.
pub fn leave_caption(caption: &str) -> Option<&'static str> {
    let caption = caption.trim().to_lowercase();
    if !caption.chars().any(char::is_alphabetic) {
        return Some("it has no name");
    }
    NO_PRESS
        .iter()
        .find(|(parts, _)| {
            parts.iter().any(|part| {
                // Short parts would be found inside of other words.
                if part.chars().count() <= 3 {
                    caption
                        .split(|letter: char| !letter.is_alphanumeric())
                        .any(|word| word == *part)
                } else {
                    caption.contains(part)
                }
            })
        })
        .map(|(_, why)| *why)
}

/// Why no button inside of the window of this toolbar button is pressed.
pub fn read_only_window(id: &str) -> Option<&'static str> {
    const PARTS: &[(&[&str], &str)] = &[
        (
            &[
                "store",
                "market",
                "premium",
                "bank",
                "prey",
                "forge",
                "imbuing",
                "hireling",
                "npc",
                "house",
                "guild",
                "rewards",
                "depot",
                "stash",
                "wheel",
                "task",
                "bestiary",
                "bosstiary",
                "proficiency",
            ],
            "its buttons spend something or give up a choice",
        ),
        (
            &[
                "options", "manage", "hotkeys", "bars", "loot", "cast", "exiva", "outfit",
                "memorial", "vip", "friends",
            ],
            "its buttons change what the player has set",
        ),
        (
            &["bug", "report", "private", "party", "channel", "chat"],
            "its buttons reach other players",
        ),
    ];
    PARTS
        .iter()
        .find(|(parts, _)| parts.iter().any(|part| id.contains(part)))
        .map(|(_, why)| *why)
}

#[cfg(any(test, feature = "test-support"))]
mod tests {
    use super::*;
    use crate::play::feature_local_spell_action_bar::view::SpellAim;

    fn at(x: i32) -> ActorPosition {
        ActorPosition { x, y: 0, floor: 7 }
    }

    #[test]
    fn a_key_that_ends_the_session_is_left_alone() {
        assert!(leave_shortcut("0021-logout-logout-l").is_some());
        assert!(leave_shortcut("utility-change-character").is_some());
        assert_eq!(leave_shortcut("0279-skill-progress-open"), None);
        assert_eq!(may_be_silent("0279-skill-progress-open"), None);
        assert!(may_be_silent("0003-npc-service-open").is_some());
    }

    #[test]
    fn one_thing_of_each_kind_is_used_the_usable_ones_first() {
        let thing = |x, appearance, usable| Thing {
            at: at(x),
            definition: u32::from(appearance),
            appearance,
            usable,
        };
        let (wall, near, far, lamp) = (
            thing(0, 1, false),
            thing(1, 2, true),
            thing(5, 2, true),
            thing(3, 3, true),
        );
        assert_eq!(
            one_of_each(vec![wall, far, lamp, near], at(0)),
            [near, lamp, wall]
        );
        let many = (0..60).map(|kind| thing(1, kind, true)).collect();
        assert_eq!(one_of_each(many, at(0)).len(), MAP_KINDS);
        let tiles = beside(at(5), at(0));
        assert_eq!((tiles.len(), distance(tiles[0], at(0))), (8, 4));
    }

    #[test]
    fn harmful_things_are_only_looked_at() {
        for look in [
            "You see a wooden ladder.",
            "You see a bed.",
            "You see a mailbox.",
            "You see a closed door. It belongs to house 'Market Street 1'. Nobody owns this house.",
            "You see a magic forcefield.",
            "You see a chest (Vol:8).",
            "",
            "Widzisz marchew.",
        ] {
            assert!(leave_alone(look).is_some(), "{look}");
        }
        for look in [
            "You see a carrot.\nIt weighs 1.60 oz.",
            "You see a street lamp.",
            "You see an oven.",
            "You see a lever.",
            "You see a dead rat (Vol:5).",
            "You see a closed door.",
            "You see a table. There is a hole in it.",
        ] {
            assert_eq!(leave_alone(look), None, "{look}");
        }
        assert_eq!(name("You see a carrot.\nIt weighs 1.60 oz."), "carrot");
    }

    #[test]
    fn the_last_piece_of_food_is_kept() {
        let food = "You see a ham.";
        assert!(keep_own(food, true, 1).is_some());
        assert_eq!(keep_own(food, true, 2), None);
        assert_eq!(keep_own("You see a torch.", false, 1), None);
    }

    #[test]
    fn a_button_is_pressed_only_when_it_helps_the_character_itself()
    -> Result<(), std::num::TryFromIntError> {
        let pressed = |action: &BarAction, count: u64, may_attack| {
            let around = Around {
                rune: &|definition| definition.get() == 18_939,
                carried: &|_| count,
                may_attack,
            };
            leave_button(action, &around).is_none()
        };
        let spell = |words: &str| BarAction::Spell {
            name: words.into(),
            words: words.into(),
            aim: SpellAim::default(),
        };
        assert!(pressed(&spell("exura"), 0, false));
        assert!(pressed(&spell("utevo lux"), 0, false));
        assert!(!pressed(&spell("exori vis"), 0, false));
        assert!(pressed(&spell("exori vis"), 0, true));
        for words in ["adori gran", "utevo res", "exani hur", "exiva"] {
            assert!(!pressed(&spell(words), 0, true), "{words}");
        }
        let potion = BarAction::Use {
            definition: 266_u32.try_into()?,
            sub_type: None,
            mode: ItemUseMode::SelfActor,
        };
        assert!(pressed(&potion, 2, false));
        assert!(!pressed(&potion, 1, false));
        assert!(!pressed(&potion, 0, false));
        let rune = |mode| {
            Ok::<_, std::num::TryFromIntError>(BarAction::Use {
                definition: 18_939_u32.try_into()?,
                sub_type: None,
                mode,
            })
        };
        assert!(pressed(&rune(ItemUseMode::Target)?, 0, true));
        assert!(!pressed(&rune(ItemUseMode::Target)?, 9, false));
        assert!(!pressed(&rune(ItemUseMode::SelfActor)?, 9, true));
        let both = BarAction::Multi {
            actions: vec![spell("exura"), spell("exori vis")],
        };
        assert!(!pressed(&both, 2, false));
        Ok(())
    }

    #[test]
    fn buttons_that_spend_confirm_or_delete_are_not_pressed() {
        for caption in [
            "Buy",
            "Sell all",
            "Accept",
            "Ok",
            "Delete",
            "Log Out",
            "Claim",
            "Kup",
            "Usuń",
            "x",
            "250",
            "",
            "Reset session",
            "Wyzeruj sesję",
        ] {
            assert!(leave_caption(caption).is_some(), "{caption}");
        }
        for caption in ["Next", "Statistics", "Look at", "Books", "Show all"] {
            assert_eq!(leave_caption(caption), None, "{caption}");
        }
    }

    #[test]
    fn windows_that_hold_value_or_settings_are_only_read() {
        for id in ["store", "shell.options", "tibia.prey_widget", "guild_bank"] {
            assert!(read_only_window(id).is_some(), "{id}");
        }
        for id in ["quests", "highscores", "tibia.player_guide", "cyclopedia"] {
            assert_eq!(read_only_window(id), None, "{id}");
        }
    }
}
