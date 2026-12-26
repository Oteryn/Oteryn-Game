//! The charges of a wielded weapon, as an enchanted sword has them. Crystal takes one for each
//! creature that a swing is used on (`weapons.cpp:446-451`) and one for each cast of a spell that
//! says so (`weapons.cpp:543-548`), and turns the weapon into what it decays to when none is left
//! (`Game::transformItem`, `game.cpp:3084-3111`).
//!
//! A hit only counts here, in memory. Each round of the saver puts the count of a weapon into the
//! list of the Channel as one entry, so a crash gives back one round and no more. The entry never
//! takes the last charge of the row: the clock of the worn items ends the weapon when its count is
//! saved. A weapon whose content names nothing that it turns into keeps its last charge.
//!
//! A Channel without a list (`background_save = false`) writes the count by itself, at most once in
//! [`UNLISTED_EVERY`] and before whatever the list would have been saved for: the end of the
//! session, a command on stored items and a death.

/// The spells of Crystal with `COMBAT_PARAM_USECHARGES` (`data/scripts/spells/attack/`). The one
/// of Inflict Wound is misspelled there and does nothing.
pub const SPELLS_THAT_USE_A_CHARGE: [&str; 8] = [
    "candidate:spell/annihilation",
    "candidate:spell/berserk",
    "candidate:spell/brutal_strike",
    "candidate:spell/fierce_berserk",
    "candidate:spell/front_sweep",
    "candidate:spell/groundshaker",
    "candidate:spell/lesser_front_sweep",
    "candidate:spell/whirlwind_throw",
];

pub fn spell_uses_a_charge(key: &str) -> bool {
    SPELLS_THAT_USE_A_CHARGE.contains(&key)
}
