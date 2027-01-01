//! What moves on while a page is open: the counting texts change in place, and a page whose
//! skills, look or potions changed is drawn again.
use super::{CyclopediaCharacterPanel, State, Tab, stats};
use crate::{bevy_shell::owner::HostOwner, play::PlayLink};
use bevy::prelude::*;
use oteryn_client_runtime::{cyclopedia_character::CharacterTab, skill_display::SkillDisplay};
use std::time::Instant;

/// A text that the client keeps current by itself.
#[derive(Component, Clone, Copy)]
pub(super) enum Live {
    /// The time left until then.
    Until(Instant),
    /// One of `PlayLink::skill_resource_values`, written by `stats::resource`.
    Resource(usize),
}
impl Live {
    pub fn clock(self, now: Instant) -> String {
        let Self::Until(ends) = self else {
            return String::new();
        };
        let left = ends.saturating_duration_since(now).as_millis();
        let seconds = left.div_ceil(1000);
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}

pub(super) fn tick(owner: NonSend<HostOwner>, mut texts: Query<(&Live, &mut Text)>) {
    if texts.is_empty() {
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    let (now, values) = (Instant::now(), play.link.skill_resource_values());
    for (live, mut text) in &mut texts {
        let current = match *live {
            Live::Until(_) => Some(live.clock(now)),
            Live::Resource(index) => stats::resource(index, &values),
        };
        if let Some(current) = current.filter(|current| *current != text.0) {
            text.0 = current;
        }
    }
}

/// What the open page shows from other answers of the server than its own.
#[derive(Clone, PartialEq)]
pub(super) struct Shown {
    skills: Option<SkillDisplay>,
    /// The experience rate and its boost.
    rate: [Option<i64>; 2],
    potions: Vec<(u32, Instant)>,
    about: stats::About,
}
impl Shown {
    pub fn read(tab: Tab, link: &PlayLink, panel: &CyclopediaCharacterPanel) -> Option<Self> {
        let own = panel.target.is_none();
        let stats = matches!(
            tab,
            Tab::General | Tab::Character(CharacterTab::GeneralStats)
        );
        let profile = tab == Tab::Character(CharacterTab::Inspection);
        if !own || !(stats || profile || tab == Tab::Character(CharacterTab::Misc)) {
            return None;
        }
        let [rate, boost, ..] = link.skill_resource_values();
        Some(Self {
            skills: link.skill_progress_panel().complete.filter(|_| stats),
            rate: if stats { [rate, boost] } else { [None; 2] },
            potions: stats::concoctions(link)
                .into_iter()
                .filter(|_| !profile)
                .map(|potion| (potion.item, potion.ends))
                .collect(),
            about: if stats || profile {
                stats::About::read(link)
            } else {
                stats::About::default()
            },
        })
    }
}
impl State {
    /// Whether the page must be drawn again. A press in progress is never interrupted.
    pub(super) fn moved_on(
        &self,
        shown: &Option<Shown>,
        mouse: Option<&ButtonInput<MouseButton>>,
    ) -> bool {
        self.live != *shown && mouse.is_none_or(|mouse| mouse.get_pressed().next().is_none())
    }
}

#[test]
fn the_time_left_counts_down_to_zero() {
    let now = Instant::now();
    let live = Live::Until(now + std::time::Duration::from_millis(61_500));
    assert_eq!(live.clock(now), "1:02");
    assert_eq!(live.clock(now + std::time::Duration::from_secs(70)), "0:00");
}
