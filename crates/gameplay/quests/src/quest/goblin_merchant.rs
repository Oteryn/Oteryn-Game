//! Pinned Canary rafzane_elevator.lua: calls clear the departure tile;
//! riding uses the same platform batch with the source player as passenger.
use super::world_callbacks::{Callback, Position};

crate::quest::native_facts::objects::facts!("goblin-merchant.json",
    upper_key: &'static str => text,
    lower_key: &'static str => text,
    source: &'static str => text,
    upper: Position => position,
    lower_floor: i8 => i8,
    quest: &'static str => text,
    down: &'static str => text,
    up: &'static str => text,
    step_inside: &'static str => text,
    upper_exit_y: u16 => u16,
    lower_exit_y: u16 => u16,
    sound_x: u16 => u16,
    platform: u16 => u16,
    switch: u16 => u16,
    upper_winching: u16 => u16,
    lower_winching: u16 => u16,
    upper_handle: u16 => u16,
    lower_handle: u16 => u16,
);

pub const UPPER_KEY: &str = FACTS.upper_key;
pub const LOWER_KEY: &str = FACTS.lower_key;
pub const UPPER: Position = FACTS.upper;
pub const LOWER: Position = Position {
    floor: FACTS.lower_floor,
    ..UPPER
};
pub const UPPER_WINCH: u16 = FACTS.upper_handle;
pub const LOWER_WINCH: u16 = FACTS.lower_handle;
pub const PLATFORM: u16 = FACTS.platform;
pub const RAIL: u16 = FACTS.switch;
pub const UPPER_RAIL: u16 = FACTS.upper_winching;
pub const LOWER_RAIL: u16 = FACTS.lower_winching;
pub const WINCH_X: u16 = FACTS.sound_x;
pub const UPPER_EXIT_Y: u16 = FACTS.upper_exit_y;
pub const LOWER_EXIT_Y: u16 = FACTS.lower_exit_y;
pub const DOWN_SOUND: &str = FACTS.down;
pub const UP_SOUND: &str = FACTS.up;
pub const REFUSAL: &str = FACTS.step_inside;
const SOURCE: &str = FACTS.source;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transform {
    pub position: Position,
    pub before: u16,
    pub after: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trip {
    pub from: Position,
    pub to: Position,
    pub evacuate: Position,
    pub items: [u16; 2],
    pub transforms: [Transform; 2],
    pub riding: bool,
    pub sound: &'static str,
    pub sound_position: Position,
}

pub fn trip(key: &str, platform_here: bool, rider_here: bool) -> Result<Trip, &'static str> {
    let down = match key {
        UPPER_KEY => platform_here,
        LOWER_KEY => !platform_here,
        _ => return Err("unknown elevator"),
    };
    if platform_here && !rider_here {
        return Err(FACTS.step_inside);
    }
    Ok(if down {
        Trip {
            from: UPPER,
            to: LOWER,
            evacuate: Position {
                y: FACTS.upper_exit_y,
                ..UPPER
            },
            items: [FACTS.platform, FACTS.switch],
            transforms: [
                Transform {
                    position: UPPER,
                    before: FACTS.switch,
                    after: FACTS.upper_winching,
                },
                Transform {
                    position: LOWER,
                    before: FACTS.switch,
                    after: FACTS.lower_winching,
                },
            ],
            riding: platform_here,
            sound: FACTS.down,
            sound_position: Position {
                x: FACTS.sound_x,
                ..UPPER
            },
        }
    } else {
        Trip {
            from: LOWER,
            to: UPPER,
            evacuate: Position {
                y: FACTS.lower_exit_y,
                ..LOWER
            },
            items: [FACTS.platform, FACTS.lower_winching],
            // The pinned source intentionally applies both transforms on the upper tile.
            transforms: [
                Transform {
                    position: UPPER,
                    before: FACTS.upper_winching,
                    after: FACTS.switch,
                },
                Transform {
                    position: UPPER,
                    before: FACTS.lower_winching,
                    after: FACTS.switch,
                },
            ],
            riding: platform_here,
            sound: FACTS.up,
            sound_position: Position {
                x: FACTS.sound_x,
                ..LOWER
            },
        }
    })
}

pub fn callbacks() -> Result<Vec<Callback>, String> {
    let callbacks = [(UPPER_KEY, UPPER, FACTS.upper_handle), (LOWER_KEY, LOWER, FACTS.lower_handle)].map(|(key, pos, appearance)| {
        serde_json::json!({
            "key":key,"quest":FACTS.quest,"trigger":"use",
            "selector":{"position":{"x":FACTS.sound_x,"y":pos.y,"floor":pos.floor},"unique":null,"action":null,"appearance":appearance},
            "lever":null,"reversible":false,"passages":[],"teleport":null,
            "storage":[],"offerings":[],"return_on_failure":false,"failure_message":null,"sources":[SOURCE]
        })
    });
    super::world_callbacks::parse(
        &serde_json::json!({"schema":1,"callbacks":callbacks}).to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qm50_goblin_elevator_binds_both_source_winches_and_selects_call_or_ride()
    -> Result<(), String> {
        let callbacks = callbacks()?;
        assert_eq!(callbacks.len(), 2);
        for (callback, appearance, position) in
            [(&callbacks[0], 17940, UPPER), (&callbacks[1], 17944, LOWER)]
        {
            assert_eq!(
                callback.selector.position,
                Some(Position {
                    x: position.x + 1,
                    ..position
                })
            );
            assert_eq!(callback.selector.appearance, Some(appearance));
            assert!(!callback.has_personal_state());
        }
        let down = trip(UPPER_KEY, true, true)?;
        assert_eq!((down.from, down.to), (UPPER, LOWER));
        assert!(down.riding);
        let up = trip(LOWER_KEY, true, true)?;
        assert_eq!((up.from, up.to), (LOWER, UPPER));
        assert_eq!(trip(UPPER_KEY, false, false)?.from, LOWER);
        assert_eq!(trip(LOWER_KEY, false, false)?.from, UPPER);
        assert!(!trip(UPPER_KEY, false, false)?.riding);
        assert!(trip(UPPER_KEY, true, false).is_err());
        assert!(trip("unknown", false, false).is_err());
        assert_eq!(up.transforms[0].position, UPPER);
        assert_eq!(up.transforms[1].position, UPPER);
        Ok(())
    }
}
