/// Persistent prompt shown after transient action feedback expires.
pub fn targeting_hint() -> String {
    tr!("Use with: choose a target (Escape cancels)").into()
}

/// The answer to a use or a look as Tibia tells it: nothing for what worked, and the game's own
/// words for a refusal. Any other text stays as it is.
pub fn spoken(text: &str) -> Option<&str> {
    const SORRY: &str = "Sorry, not possible.";
    let plain = |text: &str| {
        text.strip_suffix(" refused").is_some()
            || text.strip_suffix(" unavailable").is_some()
            || text == "Target changed"
    };
    let Some((action, outcome)) = text.split_once(": ") else {
        return Some(if plain(text) { SORRY } else { text });
    };
    if !matches!(
        action,
        "Use" | "Open" | "Use with" | "Bed" | "Look" | "Fishing" | "Coin conversion"
    ) {
        return Some(text);
    }
    Some(match outcome {
        "completed" | "you caught a fish" | "nothing caught" => return None,
        _ if action == "Coin conversion" && outcome.contains(" became ") => return None,
        "move closer" | "target is out of reach" => "Too far away.",
        "nothing to use here" | "requirements not met" => "You cannot use this object.",
        "exhausted" | "please wait before looking again" => "You are exhausted.",
        "already full" => "You are full.",
        "no target" => "You can only use it on creatures.",
        "illegal target or blocked line of sight" => "You cannot throw there.",
        "protection zone" => "This action is not permitted in a protection zone.",
        "locked" => "It is locked.",
        "wrong key" => "The key does not match.",
        "item cannot move" => "You cannot move this object.",
        "no room" => "There is not enough room.",
        "target changed"
        | "sealed"
        | "not possible"
        | "occupied"
        | "refused"
        | "unknown result"
        | "invalid target"
        | "target unavailable"
        | "target is not visible" => SORRY,
        _ => text,
    })
}

/// Why an item did not move or a container did not open, in the game's own words.
pub fn spoken_move(text: &str) -> &str {
    match text {
        "Too far away" | "Container is too far away" => "Too far away.",
        "There is not enough room" | "No backpack" => "There is not enough room.",
        "You cannot take this object" => "You cannot take this object.",
        "Item is no longer available"
        | "This item cannot be moved there"
        | "Item move refused"
        | "Cannot move this item there"
        | "Container is no longer visible"
        | "Container request refused"
        | "Not a container" => "Sorry, not possible.",
        _ => text,
    }
}

#[cfg(test)]
mod tests {
    use super::{spoken, spoken_move};

    #[test]
    fn a_refused_move_speaks_like_the_game() {
        assert_eq!(spoken_move("Item move refused"), "Sorry, not possible.");
        assert_eq!(spoken_move("No backpack"), "There is not enough room.");
        assert_eq!(
            spoken_move("You do not own this item"),
            "You do not own this item"
        );
    }

    #[test]
    fn a_use_is_silent_when_it_worked_and_speaks_as_the_game_when_it_did_not() {
        for silent in [
            "Use: completed",
            "Open: completed",
            "Coin conversion: 100 gold coins became 1 platinum coin",
        ] {
            assert_eq!(spoken(silent), None, "{silent}");
        }
        for (raw, told) in [
            ("Use: move closer", "Too far away."),
            ("Use: nothing to use here", "You cannot use this object."),
            ("Use with: not possible", "Sorry, not possible."),
            ("Use refused", "Sorry, not possible."),
            ("Use: exhausted", "You are exhausted."),
            ("Look: target is not visible", "Sorry, not possible."),
            ("You see grass.", "You see grass."),
            (
                "You see a sign. You read: completed",
                "You see a sign. You read: completed",
            ),
            ("You need a premium account.", "You need a premium account."),
        ] {
            assert_eq!(spoken(raw), Some(told));
        }
    }
}
