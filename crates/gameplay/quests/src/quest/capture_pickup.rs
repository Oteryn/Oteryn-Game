//! Personal progress from exact movement-capture pickups.

use super::{
    QuestComparison, QuestEffect, QuestEffectKind, QuestStateCatalogue, QuestTrack, QuestTransition,
};

crate::quest::const_profile::profile! { "capture-pickup.json";
    pub OVERHUNTING_TRAP: u16 = overhunting_trap: word,
    pub OVERHUNTING_CREATURE: &'static str = overhunting_creature: text,
    pub OVERHUNTING_CAPTURE: u16 = overhunting_capture: word,
    pub TRANSITION_PREFIX: &'static str = transition_prefix: text,
    SOURCE: &'static str = source: text,
    ITEM: &'static str = item: text,
    QUEST: &'static str = quest: text,
    DAY: &'static str = day: text,
    COUNT: &'static str = count: text,
    REPORTED: &'static str = reported: text,
    TARGET: i64 = target: number,
}

#[derive(Debug, Clone, Copy)]
pub struct CapturePickupRule {
    pub source: &'static str,
    pub creature: &'static str,
    pub appearance: u16,
    pub item: &'static str,
    pub quest: &'static str,
    pub day: &'static str,
    pub count: &'static str,
    pub reported: &'static str,
    pub target: i64,
}

pub const OVERHUNTING: CapturePickupRule = CapturePickupRule {
    source: SOURCE,
    creature: OVERHUNTING_CREATURE,
    appearance: OVERHUNTING_CAPTURE,
    item: ITEM,
    quest: QUEST,
    day: DAY,
    count: COUNT,
    reported: REPORTED,
    // The pinned chosen recipe specifies five captures per daily run.
    target: TARGET,
};

pub fn rule(appearance: u16) -> Option<CapturePickupRule> {
    (appearance == OVERHUNTING.appearance).then_some(OVERHUNTING)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureProgress {
    Start,
    Pickup,
    Report,
}

impl CapturePickupRule {
    pub fn transition_key(self, step: CaptureProgress) -> String {
        let action = match step {
            CaptureProgress::Start => "start",
            CaptureProgress::Pickup => "pickup",
            CaptureProgress::Report => "report",
        };
        format!("{TRANSITION_PREFIX}{}/{action}", self.source)
    }

    pub fn dialogue(
        self,
        now: i64,
        day: i64,
        count: i64,
        reported: i64,
    ) -> Option<CaptureProgress> {
        if now > day {
            return Some(CaptureProgress::Start);
        }
        (now == day && count == self.target && reported == 0).then_some(CaptureProgress::Report)
    }

    pub fn earns_pickup(self, now: i64, day: i64, count: i64) -> bool {
        now > 0 && day == now && (0..self.target).contains(&count)
    }

    pub fn catalogue(
        self,
        revision: &str,
    ) -> Result<QuestStateCatalogue, super::QuestCatalogueError> {
        use CaptureProgress::{Pickup, Report, Start};
        use QuestComparison::{Any, Eq, Lt};
        use QuestEffectKind::{Add, Set, SetNow};
        // This catalogue is evaluated with the locked World save number as its
        // clock, so the start transition records the active save in one receipt.
        let track = |key: &str, max| QuestTrack {
            key: key.into(),
            quest: self.quest.into(),
            initial: 0,
            min: 0,
            max,
        };
        let effect = |track: &str, from, effect| QuestEffect {
            track: track.into(),
            from,
            effect,
        };
        let transition = |step, effects| QuestTransition {
            key: self.transition_key(step),
            quest: self.quest.into(),
            effects,
            completes: step == Report,
            experience: None,
            world_change: None,
        };
        QuestStateCatalogue::new(
            revision,
            vec![
                track(self.day, i64::MAX),
                track(self.count, self.target),
                track(self.reported, 1),
            ],
            vec![
                transition(
                    Start,
                    vec![
                        effect(self.day, Any, SetNow),
                        effect(self.count, Any, Set(0)),
                        effect(self.reported, Any, Set(0)),
                    ],
                ),
                transition(Pickup, vec![effect(self.count, Lt(self.target), Add(1))]),
                transition(
                    Report,
                    vec![
                        effect(self.count, Eq(self.target), Add(0)),
                        effect(self.reported, Eq(0), Set(1)),
                    ],
                ),
            ],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn capture_pickup_requires_open_daily_run_and_five_distinct_credits() -> Result<(), String> {
        let binding = OVERHUNTING;
        let catalogue = binding
            .catalogue("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let mut stored = BTreeMap::new();
        let mut apply = |step, day| -> Result<(), String> {
            let key = binding.transition_key(step);
            let transition = catalogue.transition(&key).ok_or("capture transition")?;
            for change in catalogue
                .evaluate(transition, &stored, day)
                .map_err(|error| format!("{error:?}"))?
            {
                stored.insert(change.track, change.after);
            }
            Ok(())
        };
        assert!(!binding.earns_pickup(1, 0, 0));
        assert_eq!(binding.dialogue(1, 0, 0, 0), Some(CaptureProgress::Start));
        apply(CaptureProgress::Start, 1)?;
        for count in 0..binding.target {
            assert!(binding.earns_pickup(1, 1, count));
            assert_eq!(binding.dialogue(1, 1, count, 0), None);
            apply(CaptureProgress::Pickup, 1)?;
        }
        assert!(!binding.earns_pickup(1, 1, binding.target));
        assert_eq!(
            binding.dialogue(1, 1, binding.target, 0),
            Some(CaptureProgress::Report)
        );
        apply(CaptureProgress::Report, 1)?;
        assert_eq!(binding.dialogue(1, 1, binding.target, 1), None);
        assert!(!binding.earns_pickup(2, 1, 0));
        assert_eq!(
            binding.dialogue(2, 1, binding.target, 1),
            Some(CaptureProgress::Start)
        );
        apply(CaptureProgress::Start, 2)?;
        assert_eq!(stored[binding.count], 0);
        assert_eq!(stored[binding.reported], 0);
        assert_eq!(stored[binding.day], 2);
        assert!(rule(OVERHUNTING_TRAP).is_none());
        Ok(())
    }
}
