//! The analyser settings that a character gets back at the next login.
use crate::play::{PlayLink, mailbox::lock};
use oteryn_client_ui::analyser::{
    display::{Rate, Section},
    tracking::MAX_TRACKED,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Remembered {
    targets: BTreeMap<String, u64>,
    hidden: BTreeSet<String>,
    impact_session: bool,
    input_session: bool,
    boss_name_order: bool,
    auto_track_value: u64,
    /// The items tracked by hand; automatic ones belong to one hunt.
    tracked: BTreeSet<u32>,
    only_tracked: bool,
}

impl PlayLink {
    /// `None` until the server has opened the analysers.
    pub(crate) fn analyser_settings(&self) -> Option<serde_json::Value> {
        let panel = &lock(&self.mailbox).analyser;
        if !panel.selected {
            return None;
        }
        let display = &panel.display;
        let settings = Remembered {
            targets: display
                .targets
                .iter()
                .map(|(rate, target)| (format!("{rate:?}"), *target))
                .collect(),
            hidden: display
                .hidden
                .iter()
                .map(|section| format!("{section:?}"))
                .collect(),
            impact_session: display.impact_session,
            input_session: display.input_session,
            boss_name_order: display.boss_name_order,
            auto_track_value: panel.auto_track_value,
            tracked: panel
                .loot_tracked
                .difference(&panel.auto_tracked)
                .copied()
                .collect(),
            only_tracked: panel.loot_only_tracked,
        };
        serde_json::to_value(settings).ok()
    }

    /// A line in the game window, for the player who has no report open.
    pub(crate) fn analyser_notice(&self, text: String) {
        use crate::play::feature_local_text_messages::view::NoticeKind;
        lock(&self.mailbox).window_notice(NoticeKind::System, text);
    }

    pub(crate) fn analyser_restore_settings(&self, saved: serde_json::Value) {
        let Ok(saved) = serde_json::from_value::<Remembered>(saved) else {
            return;
        };
        let panel = &mut lock(&self.mailbox).analyser;
        let display = &mut panel.display;
        display.targets = Rate::CONTROLS
            .iter()
            .filter_map(|(_, rate, _)| {
                let target = saved.targets.get(&format!("{rate:?}"))?;
                (*target > 0).then_some((*rate, *target))
            })
            .collect();
        display.hidden = Section::CONTROLS
            .iter()
            .map(|(_, section, _)| *section)
            .filter(|section| saved.hidden.contains(&format!("{section:?}")))
            .collect();
        display.impact_session = saved.impact_session;
        display.input_session = saved.input_session;
        display.boss_name_order = saved.boss_name_order;
        panel.auto_track_value = saved.auto_track_value;
        panel.loot_only_tracked = saved.only_tracked;
        panel.loot_tracked.extend(
            saved
                .tracked
                .into_iter()
                .filter(|item| *item != 0)
                .take(MAX_TRACKED),
        );
    }
}
