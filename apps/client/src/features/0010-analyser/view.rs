use crate::play::{PlayLink, mailbox::lock};
impl PlayLink {
    pub fn analyser_text(&self) -> String {
        let mailbox = lock(&self.mailbox);
        panel_text(&mailbox, mailbox.analyser.tool)
    }
    #[cfg(bevy_shell)]
    pub(crate) fn analyser_text_for(&self, tool: oteryn_client_ui::analyser::Tool) -> String {
        panel_text(&lock(&self.mailbox), tool)
    }
    #[cfg(all(bevy_shell, test))]
    pub(crate) fn take_tracked_drop_alert(&self) -> Option<String> {
        self.take_tracked_drop_alerts(oteryn_client_ui::analyser::tracking::MAX_TRACKED)
    }

    #[cfg(bevy_shell)]
    pub(crate) fn take_tracked_drop_alerts(&self, limit: usize) -> Option<String> {
        let mut mailbox = lock(&self.mailbox);
        let drops = mailbox.analyser.pending_drop_alerts.take_batch(limit);
        if drops.is_empty() {
            return None;
        }
        let races = &mailbox.properties.charm_progression.selector.races;
        let lines: Vec<_> = drops
            .iter()
            .map(|drop| {
                let item = mailbox.analyser.item_info.get(&drop.item).map_or_else(
                    || std::borrow::Cow::Owned(lfmt!("Item #{item}", item = drop.item)),
                    |info| std::borrow::Cow::Borrowed(info.name.as_str()),
                );
                let creature = drop.race.map_or_else(
                    || std::borrow::Cow::Borrowed(tr!("Creature (race unavailable)")),
                    |race| {
                        races.iter().find(|card| u32::from(card.race) == race.get()).map_or_else(
                            || std::borrow::Cow::Owned(lfmt!("Creature race #{race}", race = race)),
                            |card| std::borrow::Cow::Borrowed(card.name.as_str()),
                        )
                    },
                );
                lfmt!("Tracked drop: {item} from {creature}", item = item, creature = creature)
            })
            .collect();
        Some(lines.join("\n"))
    }
    #[cfg(bevy_shell)]
    pub(crate) fn loot_prices(&self) -> std::sync::Arc<std::collections::BTreeMap<u32, u64>> {
        crate::play::mailbox::lock(&self.mailbox)
            .analyser
            .loot_prices
            .clone()
    }
    pub fn analyser_panel(&self) -> oteryn_client_ui::analyser::Panel {
        lock(&self.mailbox).analyser.clone()
    }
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
        let mut panel = mailbox.analyser.clone();
        panel.tool = tool;
        if tool == oteryn_client_ui::analyser::Tool::LootTracker {
            panel.drop_race_names = mailbox
                .properties
                .charm_progression
                .selector
                .races
                .iter()
                .map(|card| (u32::from(card.race), card.name.clone()))
                .collect();
        }
        oteryn_client_ui::analyser::panel_text(&panel)
    }
}

/// Auxiliary windows borrow the mailbox; only the shell's PlayLink owns session teardown.
#[cfg(test)]
pub(in crate::play) fn open_shared(
    shared: &std::sync::Arc<std::sync::Mutex<crate::play::mailbox::Mailbox>>,
    commands: &tokio::sync::mpsc::UnboundedSender<crate::combat_input::PlayCommand>,
) -> bool {
    let ready = super::input::begin_shared_window(&mut lock(shared), commands);
    // Unit tests exercise the same mailbox transition without creating OS windows.
    ready
}
