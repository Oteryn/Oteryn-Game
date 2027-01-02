use crate::play::{PlayLink, mailbox::lock};
impl PlayLink {
    pub fn analyser_text(&self) -> String {
        let mailbox = lock(&self.mailbox);
        panel_text(&mailbox, mailbox.analyser.tool)
    }
    #[cfg(bevy_shell)]
    pub fn analyser_text_for(&self, tool: oteryn_client_ui::analyser::Tool) -> String {
        panel_text(&lock(&self.mailbox), tool)
    }
    #[cfg(bevy_shell)]
    pub fn analyser_boss_report(
        &self,
    ) -> (String, oteryn_client_ui::boss_encounter::BossEncounterPanel) {
        let mailbox = lock(&self.mailbox);
        (
            oteryn_client_ui::analyser::bosses::window_text(
                &mailbox.analyser,
                &mailbox.boss_encounter,
                &mailbox.boss_rewards,
            ),
            mailbox.boss_encounter.clone(),
        )
    }

    #[cfg(bevy_shell)]
    pub fn take_tracked_drop_alert(&self) -> Option<String> {
        const ALERTS_PER_BATCH: usize = 4;
        let mut mailbox = lock(&self.mailbox);
        let (drops, additional) = mailbox
            .analyser
            .pending_drop_alerts
            .take_batch(ALERTS_PER_BATCH);
        if drops.is_empty() && additional == 0 {
            return None;
        }
        let races = &mailbox.properties.charm_progression.selector.races;
        let mut lines: Vec<_> = drops
            .iter()
            .map(|drop| {
                let item = mailbox.analyser.item_info.get(&drop.item).map_or_else(
                    || std::borrow::Cow::Owned(lfmt!("Item #{item}", item = drop.item)),
                    |info| std::borrow::Cow::Borrowed(info.name.as_str()),
                );
                let creature = drop.race.map_or_else(
                    || std::borrow::Cow::Borrowed(tr!("Creature (race unavailable)")),
                    |race| {
                        races
                            .iter()
                            .find(|card| u32::from(card.race) == race.get())
                            .map_or_else(
                                || {
                                    std::borrow::Cow::Owned(lfmt!(
                                        "Creature race #{race}",
                                        race = race
                                    ))
                                },
                                |card| std::borrow::Cow::Borrowed(card.name.as_str()),
                            )
                    },
                );
                lfmt!(
                    "Tracked drop: {item} from {creature}",
                    item = item,
                    creature = creature
                )
            })
            .collect();
        if additional != 0 {
            lines.push(lfmt!(
                "Additional tracked drops: {count}",
                count = additional
            ));
        }
        Some(lines.join("\n"))
    }
    #[cfg(bevy_shell)]
    pub fn loot_prices(&self) -> std::sync::Arc<std::collections::BTreeMap<u32, u64>> {
        crate::play::mailbox::lock(&self.mailbox)
            .analyser
            .loot_prices
            .clone()
    }
    #[cfg(bevy_shell)]
    pub fn analyser_catalogue_progress(&self) -> Option<(usize, u32)> {
        oteryn_client_ui::analyser::protocol::catalogue_progress(&lock(&self.mailbox).analyser)
    }

    #[cfg(bevy_shell)]
    pub fn open_analyser_panel(&self) -> Option<oteryn_client_ui::analyser::Panel> {
        let mailbox = lock(&self.mailbox);
        (mailbox.analyser.selected && mailbox.analyser.open).then(|| named_panel(&mailbox))
    }

    pub fn analyser_panel(&self) -> oteryn_client_ui::analyser::Panel {
        named_panel(&lock(&self.mailbox))
    }
}
#[cfg(bevy_shell)]
impl AsRef<std::sync::atomic::AtomicU64>
    for crate::play::feature_local_game_notifications::state::Owned
{
    fn as_ref(&self) -> &std::sync::atomic::AtomicU64 {
        &self.screen_dismissals
    }
}

#[cfg(bevy_shell)]
impl crate::play::PlayView {
    pub fn bind_tracked_drop_dismissals(&self, link: &PlayLink) {
        // Share the chord's counter so arrivals between input and HUD projection get the new epoch.
        use std::sync::{Arc, atomic::AtomicU64};
        let source: Arc<dyn AsRef<AtomicU64> + Send + Sync> = self.game_notifications.0.clone();
        let mut mailbox = lock(&link.mailbox);
        mailbox.connection.analyser_dismissals = Some(Arc::downgrade(&source));
        mailbox.bind_analyser_dismissals();
    }
}

/// The analysers with the names of the creatures that they show.
fn named_panel(mailbox: &crate::play::mailbox::Mailbox) -> oteryn_client_ui::analyser::Panel {
    let mut panel = mailbox.analyser.clone();
    let mut races: std::collections::BTreeSet<u32> = panel
        .kills_by_race
        .keys()
        .chain(panel.kill_goals.keys())
        .chain(panel.input_sources.keys().map(|(_, race)| race))
        .copied()
        .collect();
    for report in panel.reports.values() {
        races.extend(report.kills_by_race.keys());
        races.extend(report.input_sources.keys().map(|(_, race)| race));
        races.extend(
            report
                .loot_drops
                .iter()
                .filter_map(|drop| drop.race)
                .map(u32::from),
        );
    }
    races.extend(
        panel
            .loot_drops
            .iter()
            .filter_map(|drop| drop.race)
            .map(u32::from),
    );
    panel.drop_race_names = mailbox
        .properties
        .charm_progression
        .selector
        .races
        .iter()
        .map(|card| (u32::from(card.race), &card.name))
        .filter(|(race, _)| races.contains(race))
        .map(|(race, name)| (race, name.clone()))
        .collect();
    panel
}

fn panel_text(
    mailbox: &crate::play::mailbox::Mailbox,
    tool: oteryn_client_ui::analyser::Tool,
) -> String {
    if mailbox.analyser.selected && tool == oteryn_client_ui::analyser::Tool::Bosses {
        oteryn_client_ui::analyser::bosses::text(
            &mailbox.analyser,
            &mailbox.boss_encounter,
            &mailbox.boss_rewards,
        )
    } else {
        let mut panel = named_panel(mailbox);
        panel.tool = tool;
        oteryn_client_ui::analyser::panel_text(&panel)
    }
}

/// Auxiliary windows borrow the mailbox; only the shell's PlayLink owns session teardown.
#[cfg(any(test, feature = "test-support"))]
pub(in crate::play) fn open_shared(
    shared: &std::sync::Arc<std::sync::Mutex<crate::play::mailbox::Mailbox>>,
    commands: &tokio::sync::mpsc::UnboundedSender<crate::combat_input::PlayCommand>,
) -> bool {
    let ready = super::input::begin_shared_window(&mut lock(shared), commands);
    // Unit tests exercise the same mailbox transition without creating OS windows.
    ready
}
