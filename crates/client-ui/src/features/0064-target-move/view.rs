use super::WalkState;

pub fn feedback(state: &WalkState) -> Option<&'static str> {
    if state.selected
        && (state.pending || state.feedback == Some(tr!("Walk request accepted")))
        && let Some(hint) = state.goal.and_then(warning)
    {
        return Some(hint);
    }
    state.feedback
}

// Advisory only. The server validates the live placement and executes the
// scripted transition. Never route a click directly to the predicted landing.
use super::ActorPosition;

struct Edge {
    source: ActorPosition,
    landing: ActorPosition,
    en: &'static str,
    pl: &'static str,
}

const fn tile(x: i32, y: i32, floor: i16) -> ActorPosition {
    ActorPosition { x, y, floor }
}

// Mirror only the public movement hints, never ship the quest callback corpus.
const EDGES: &[Edge] = &[
    Edge {
        source: tile(32966, 32626, -5),
        landing: tile(32968, 32626, -5),
        en: "Waterfall edge: may move you to (32968, 32626, 5)",
        pl: "Krawędź wodospadu: możliwe przejście na (32968, 32626, 5)",
    },
    Edge {
        source: tile(32968, 32629, -7),
        landing: tile(32968, 32631, -8),
        en: "Waterfall cave: may move you to (32968, 32631, 8)",
        pl: "Jaskinia wodospadu: możliwe przejście na (32968, 32631, 8)",
    },
    Edge {
        source: tile(32967, 32630, -8),
        landing: tile(32971, 32620, -8),
        en: "Waterfall exit: may move you to (32971, 32620, 8)",
        pl: "Wyjście z jaskini: możliwe przejście na (32971, 32620, 8)",
    },
];

fn warning(goal: ActorPosition) -> Option<&'static str> {
    let edge = EDGES
        .iter()
        .find(|edge| edge.source == goal && edge.source != edge.landing)?;
    Some(
        if crate::localization::current() == crate::localization::Language::Pl {
            edge.pl
        } else {
            edge.en
        },
    )
}

#[cfg(test)]
#[path = "tests/forecast.rs"]
mod forecast;
