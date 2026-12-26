//! Core part of `gameplay_transport::world_respawns::secret_chamber_blooms`, moved unchanged from `oteryn-gameplay-dispatch`.

use oteryn_gameplay_quests::quest::world_callbacks::Callback;
use oteryn_gameplay_quests::quest::world_callbacks::Position;

pub struct Bloom {
    callback: &'static str,
    pub pos: Position,
    pub appearance: u16,
    pub fleeting: bool,
}

pub const BLOOMS: [Bloom; 3] = [
    Bloom {
        callback: "oteryn:quest-callback/authored-within-the-tides/dawnfire-blossoms",
        pos: Position {
            x: 33279,
            y: 32785,
            floor: -7,
        },
        appearance: 38644,
        fleeting: true,
    },
    Bloom {
        callback: "oteryn:quest-callback/authored-within-the-tides/frost-flowers",
        pos: Position {
            x: 32082,
            y: 31527,
            floor: -7,
        },
        appearance: 38648,
        fleeting: true,
    },
    Bloom {
        callback: "oteryn:quest-callback/authored-within-the-tides/midnight-flowers",
        pos: Position {
            x: 33262,
            y: 31735,
            floor: -10,
        },
        appearance: 38850,
        fleeting: false,
    },
];

pub(in crate::gameplay_transport) fn matches_source(
    callback: &Callback,
    position: Position,
    appearance: u16,
) -> bool {
    BLOOMS.iter().any(|bloom| {
        bloom.callback == callback.key && bloom.pos == position && bloom.appearance == appearance
    })
}
