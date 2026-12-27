//! Core part of `gameplay_transport::monster_ai_cycle::companion::welter`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::super::Digest;
use super::*;
use oteryn_gameplay_encounters::bosses::the_welter::native_owner::WelterConsumeLedger;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WelterPresentation {
    pub line: String,
    #[serde(rename = "speaker")]
    _speaker: serde::de::IgnoredAny,
    pub egg: String,
    pub spawn: String,
    pub healing: String,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
pub static PRESENTATION: std::sync::LazyLock<WelterPresentation> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../../content/encounters/bosses/welter-presentation.json"
    ))
    .expect("invalid embedded encounters/bosses/welter-presentation.json")
});

#[cfg(test)]
#[test]
fn loads_presentation() {
    assert!(!PRESENTATION.line.is_empty() && CUES.healing > 0);
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BroodRules {
    pub hatch_us: u64,
    pub hatch_retry_us: u64,
    pub lay_percent: u64,
    pub brood: usize,
    pub brood_tiles: u16,
    pub lay: String,
    pub hatch: String,
    pub followup: String,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
pub static BROOD_RULES: std::sync::LazyLock<BroodRules> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../../content/encounters/bosses/welter-brood.json"
    ))
    .expect("invalid embedded encounters/bosses/welter-brood.json")
});

#[cfg(test)]
#[test]
fn loads_brood_rules() {
    assert!(
        BROOD_RULES.lay_percent <= 100
            && BROOD_RULES.hatch_us > 0
            && BROOD_RULES.hatch_retry_us > 0
    );
}

pub struct BroodEffects {
    pub spawn: u16,
    pub lay: u16,
    pub followup: u16,
    pub healing: u16,
    pub egg: u16,
    pub hatch: u16,
}

/// Parses the large embedded content of this module before the node serves.
pub fn preload_content() {
    std::sync::LazyLock::force(&CUES);
}
// Resolve the same client bindings once, outside the per-creature loop.
#[allow(clippy::expect_used)]
pub static CUES: std::sync::LazyLock<BroodEffects> = std::sync::LazyLock::new(|| {
    let bindings: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../../content/presentations/bindings/client-ids.json"
    ))
    .expect("client bindings");
    let records = bindings["records"]
        .as_array()
        .expect("presentation records");
    let effect = |alias: &str| {
        records
            .iter()
            .find(|row| row["kind"] == "effect" && row["key"] == alias)
            .and_then(|row| row["client_id"].as_u64())
            .and_then(|id| u16::try_from(id).ok())
            .expect("Welter effect")
    };
    BroodEffects {
        spawn: effect(&PRESENTATION.spawn),
        lay: effect(&BROOD_RULES.lay),
        followup: effect(&BROOD_RULES.followup),
        healing: effect(&PRESENTATION.healing),
        egg: effect(&PRESENTATION.egg),
        hatch: effect(&BROOD_RULES.hatch),
    }
});

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WelterRules {
    pub interval_micros: u64,
    pub chance_ppm: u64,
    pub participants: [(String, String, String); 3],
    #[serde(rename = "health")]
    _health: serde::de::IgnoredAny,
    #[serde(rename = "range")]
    _range: serde::de::IgnoredAny,
}

impl WelterRules {
    pub fn welter(&self) -> &str {
        &self.participants[0].0
    }
    pub fn egg(&self) -> &str {
        &self.participants[1].0
    }
    pub fn spawn(&self) -> &str {
        &self.participants[2].0
    }
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
pub static WELTER_RULES: std::sync::LazyLock<WelterRules> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../../content/encounters/bosses/welter.json"
    ))
    .expect("invalid embedded encounters/bosses/welter.json")
});

#[cfg(test)]
#[test]
fn loads_welter_rules() {
    assert!(
        WELTER_RULES.interval_micros > 0
            && WELTER_RULES.chance_ppm <= 1_000_000
            && WELTER_RULES.chance_ppm.is_multiple_of(10_000)
    );
}

/// When each Welter defends itself next and when each egg hatches. Only these have an entry.
#[derive(Debug, Default)]
pub struct WelterBrood {
    pub welters: BTreeMap<u32, (ExactActorRef, u64)>,
    pub eggs: BTreeMap<u32, (ExactActorRef, u64)>,
    pub devoured: WelterConsumeLedger,
}

impl WelterBrood {
    /// Notes the thinks of this turn; the Welters whose defences are due.
    pub fn due(
        &mut self,
        runtime: &ChannelRuntimeV1,
        thought: &[ExactActorRef],
        now: u64,
    ) -> Vec<ExactActorRef> {
        for held in [&mut self.welters, &mut self.eggs] {
            held.retain(|_, (actor, _)| runtime.contains_live_creature(*actor));
        }
        let mut due = Vec::new();
        for actor in thought {
            if runtime.matches_live_creature_identity(*actor, WELTER_RULES.welter().as_bytes()) {
                let (_, next) = self
                    .welters
                    .entry(actor.actor_local_id())
                    .or_insert((*actor, now.saturating_add(WELTER_RULES.interval_micros)));
                if now >= *next {
                    *next = now.saturating_add(WELTER_RULES.interval_micros);
                    due.push(*actor);
                }
            } else if runtime.matches_live_creature_identity(*actor, WELTER_RULES.egg().as_bytes())
            {
                self.eggs
                    .entry(actor.actor_local_id())
                    .or_insert((*actor, now.saturating_add(BROOD_RULES.hatch_us)));
            }
        }
        due
    }

    pub fn take_hatching(&mut self, now: u64) -> Vec<ExactActorRef> {
        let hatching = self
            .eggs
            .values()
            .filter(|(_, at)| now >= *at)
            .map(|(actor, _)| *actor)
            .collect::<Vec<_>>();
        self.eggs.retain(|_, (_, at)| now < *at);
        hatching
    }

    /// Keeps an egg whose spawn found no room.
    pub fn hatch_later(&mut self, egg: ExactActorRef, now: u64) {
        self.eggs.insert(
            egg.actor_local_id(),
            (egg, now.saturating_add(BROOD_RULES.hatch_retry_us)),
        );
    }
}
