//! One cooperative journey per World reset occurrence.
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    pub quest: String,
    pub crew_size: u8,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub preparation: Vec<String>,
    pub enrollment: String,
    pub objectives: Vec<String>,
    pub reward: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Prepare,
    Enroll,
    Objective(usize),
    Reward,
}

impl Scenario {
    pub(crate) fn keys(&self) -> impl Iterator<Item = &str> {
        self.preparation
            .iter()
            .map(String::as_str)
            .chain(std::iter::once(self.enrollment.as_str()))
            .chain(self.objectives.iter().map(String::as_str))
            .chain(std::iter::once(self.reward.as_str()))
    }

    pub(crate) fn is_valid(&self) -> bool {
        let mut unique = BTreeSet::new();
        let valid_key = |key: &str| {
            key.starts_with("oteryn:quest")
                && key.len() <= 256
                && key.bytes().all(|byte| {
                    byte.is_ascii_lowercase() || byte.is_ascii_digit() || b":./_-".contains(&byte)
                })
        };
        valid_key(&self.quest)
            && (2..=16).contains(&self.crew_size)
            && self.preparation.len() <= 16
            && (1..=16).contains(&self.objectives.len())
            && self
                .keys()
                .all(|key| key != self.quest && valid_key(key) && unique.insert(key))
    }

    pub fn action(&self, transition: &str) -> Option<Action> {
        if transition == self.enrollment {
            Some(Action::Enroll)
        } else if transition == self.reward {
            Some(Action::Reward)
        } else if self.preparation.iter().any(|key| key == transition) {
            Some(Action::Prepare)
        } else {
            self.objectives
                .iter()
                .position(|key| key == transition)
                .map(Action::Objective)
        }
    }

    /// The shared counter first counts distinct crew members and then completed
    /// objectives. Individual enrollment is proven by the current save receipt.
    pub fn advance(&self, progress: i64, action: Action, enrolled: bool) -> Option<i64> {
        let crew = i64::from(self.crew_size);
        let final_step = crew + i64::try_from(self.objectives.len()).ok()?;
        if !(0..=final_step).contains(&progress) {
            return None;
        }
        match action {
            Action::Prepare if progress < crew && !enrolled => Some(progress),
            Action::Enroll if progress < crew && !enrolled => Some(progress + 1),
            Action::Objective(index)
                if enrolled
                    && index < self.objectives.len()
                    && progress == crew + i64::try_from(index).ok()? =>
            {
                Some(progress + 1)
            }
            Action::Reward if enrolled && progress == final_step => Some(progress),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cooperative_scenario_requires_distinct_crew_and_ordered_objectives() {
        let scenario = Scenario {
            quest: "oteryn:quest.test".into(),
            crew_size: 2,
            preparation: vec!["oteryn:quest/prepare".into()],
            enrollment: "oteryn:quest/enroll".into(),
            objectives: vec!["oteryn:quest/deck".into(), "oteryn:quest/hold".into()],
            reward: "oteryn:quest/reward".into(),
        };
        assert!(scenario.is_valid());
        assert_eq!(scenario.advance(0, Action::Enroll, false), Some(1));
        assert_eq!(scenario.advance(1, Action::Enroll, true), None);
        assert_eq!(scenario.advance(1, Action::Objective(0), true), None);
        assert_eq!(scenario.advance(1, Action::Enroll, false), Some(2));
        assert_eq!(scenario.advance(2, Action::Enroll, false), None);
        assert_eq!(scenario.advance(2, Action::Objective(1), true), None);
        assert_eq!(scenario.advance(2, Action::Objective(0), false), None);
        assert_eq!(scenario.advance(2, Action::Objective(0), true), Some(3));
        assert_eq!(scenario.advance(3, Action::Reward, true), None);
        assert_eq!(scenario.advance(3, Action::Objective(0), true), None);
        assert_eq!(scenario.advance(3, Action::Objective(1), true), Some(4));
        assert_eq!(scenario.advance(4, Action::Reward, false), None);
        assert_eq!(scenario.advance(4, Action::Reward, true), Some(4));
    }
}

#[cfg(test)]
#[test]
fn cooperative_scenario_uses_the_reset_weekday_and_day_window()
-> Result<(), crate::rules::RuleError> {
    use crate::{
        daily,
        rules::{Catalogue, Schedule},
    };
    let catalogue = Catalogue::embedded()?;
    let world = [4; 16];
    let definition = catalogue
        .definitions()
        .iter()
        .find(|definition| definition.key == "pirate_lighthouse")
        .ok_or(crate::rules::RuleError::Definition)?;
    let Schedule::Cooperative {
        weekday,
        first_day,
        last_day,
        ..
    } = definition.schedule
    else {
        return Err(crate::rules::RuleError::Schedule);
    };
    for (day, weekday, selected) in [
        (first_day - 1, weekday, false),
        (first_day, weekday, true),
        (last_day, weekday, true),
        (last_day + 1, weekday, false),
        (first_day, weekday + 1, false),
    ] {
        let native = daily::roll_calendar(&world, 1, 12, day);
        assert_eq!(
            definition.selected_on(&world, 1, 12, day, weekday, &native),
            selected
        );
    }
    let native = daily::roll_calendar(&world, 1, 3, first_day);
    assert!(!definition.selected_on(&world, 1, 3, first_day, weekday, &native));
    Ok(())
}
