//! The seven tutorial transitions in runtime coordinates (Tibia z, 0..=15).
//! Membership and current Character facts come from owners.

// These coordinates also appear in dispatch patterns. Use the same fixed-schema
// const reader as the quest module without adding a dependency on its runtime.
#[path = "../quest/const_facts.rs"]
#[allow(unused_macros, unused_imports, dead_code)]
mod islet_json;
type Point = (i32, i32, i16);
const ISLET: (Point, Point, Point, &str) = {
    const fn point(r: &mut islet_json::Reader, field: &str) -> Point {
        r.field(field);
        r.token("[");
        let Ok(x) = i32::from_str_radix(r.number(), 10) else {
            unreachable!()
        };
        r.token(",");
        let Ok(y) = i32::from_str_radix(r.number(), 10) else {
            unreachable!()
        };
        r.token(",");
        let Ok(z) = i16::from_str_radix(r.number(), 10) else {
            unreachable!()
        };
        r.token("]");
        r.token(",");
        (x, y, z)
    }
    let mut r = islet_json::Reader(include_str!(
        "../../../../../content/starter/tutorial-islet.json"
    ));
    r.token("{");
    let temple = point(&mut r, "islet_temple");
    let hole = point(&mut r, "islet_hole");
    let arrival = point(&mut r, "forcefield_arrival");
    r.field("hole_text");
    let text = r.text();
    r.finish();
    (temple, hole, arrival, text)
};
pub const ISLET_TEMPLE: (i32, i32, i16) = ISLET.0;
pub const ISLET_HOLE: (i32, i32, i16) = ISLET.1;
pub const FORCEFIELD_ARRIVAL: (i32, i32, i16) = ISLET.2;
pub const HOLE_TEXT: &str = ISLET.3;

#[test]
fn loads_tutorial_islet() -> Result<(), serde_json::Error> {
    let data: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../content/starter/tutorial-islet.json"
    ))?;
    assert_eq!(
        data,
        serde_json::json!({
            "islet_temple": ISLET_TEMPLE, "islet_hole": ISLET_HOLE,
            "forcefield_arrival": FORCEFIELD_ARRIVAL, "hole_text": HOLE_TEXT
        })
    );
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TutorialStep {
    Islet,
    Island,
    Departed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TutorialProgress {
    pub step: TutorialStep,
    pub hunting: bool,
    pub corruptor: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TutorialEvent {
    Login,
    Forcefield,
    Hunting,
    Corruptor,
    Death,
    Departure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TutorialTransition {
    pub progress: TutorialProgress,
    pub place_islet: bool,
    pub hint: Option<u8>,
    pub grant_corruptor_loot: bool,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Hints<'a> {
    #[serde(borrow)]
    vocations: [(&'a str, &'a str, u8); 5],
    forcefield: u8,
}

// Invalid embedded content is a build defect. Never use a partial catalogue.
#[allow(clippy::expect_used)]
static HINTS: std::sync::LazyLock<Hints<'static>> = std::sync::LazyLock::new(|| {
    let data: Hints = serde_json::from_str(include_str!(
        "../../../../../content/starter/tutorial-hints.json"
    ))
    .expect("invalid tutorial-hints content");
    assert!(data.vocations.iter().all(|row| row.2 > 0) && data.forcefield > 0);
    data
});

#[test]
fn loads_hints() {
    std::sync::LazyLock::force(&HINTS);
}

/// Base and promoted vocation keys share the client's existing hint IDs.
pub(super) fn vocation_hint(vocation: &str) -> Option<u8> {
    HINTS
        .vocations
        .iter()
        .find_map(|&(base, promoted, id)| (vocation == base || vocation == promoted).then_some(id))
}

/// `enabled` is the Newhaven-start gate, independent of the player's current position.
/// An unchanged event is a replay and requests no write. Login and death never place
/// access Characters; the hole and forcefield movement themselves remain world rules.
pub fn tutorial_transition(
    enabled: bool,
    stored: Option<TutorialProgress>,
    event: TutorialEvent,
    vocation: &str,
    access: bool,
) -> Option<TutorialTransition> {
    if !enabled {
        return None;
    }
    let vocationless = vocation == "none";
    let mut next = TutorialTransition {
        progress: stored.unwrap_or(TutorialProgress {
            step: TutorialStep::Departed,
            hunting: false,
            corruptor: false,
        }),
        place_islet: false,
        hint: None,
        grant_corruptor_loot: false,
    };
    match event {
        TutorialEvent::Login
            if vocationless
                && !access
                && stored.is_none_or(|row| row.step == TutorialStep::Departed) =>
        {
            next.progress.step = TutorialStep::Islet;
            next.progress.hunting = false;
            next.progress.corruptor = false;
            next.place_islet = true;
        }
        TutorialEvent::Forcefield if stored.is_none_or(|row| row.step == TutorialStep::Islet) => {
            next.progress = TutorialProgress {
                step: TutorialStep::Island,
                hunting: true,
                corruptor: true,
            };
            next.hint = vocationless.then_some(HINTS.forcefield);
        }
        TutorialEvent::Hunting if next.progress.hunting => {
            next.hint = vocation_hint(vocation);
            next.hint?;
            next.progress.hunting = false;
        }
        TutorialEvent::Corruptor if next.progress.corruptor => {
            next.progress.corruptor = false;
            next.grant_corruptor_loot = true;
        }
        TutorialEvent::Death
            if vocationless && !access && next.progress.step != TutorialStep::Departed =>
        {
            next.progress.step = TutorialStep::Islet;
            next.place_islet = true;
        }
        TutorialEvent::Departure if stored.is_some() => {
            next.progress = TutorialProgress {
                step: TutorialStep::Departed,
                hunting: false,
                corruptor: false,
            };
        }
        _ => return None,
    }
    if stored == Some(next.progress) {
        return None;
    }
    Some(next)
}
