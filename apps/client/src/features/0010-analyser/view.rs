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
    #[cfg(bevy_shell)]
    pub(crate) fn analyser_boss_report(
        &self,
    ) -> (String, oteryn_client_ui::boss_encounter::BossEncounterPanel) {
        let mailbox = lock(&self.mailbox);
        (
            panel_text(&mailbox, oteryn_client_ui::analyser::Tool::Bosses),
            mailbox.boss_encounter.clone(),
        )
    }

    #[cfg(bevy_shell)]
    pub(crate) fn take_tracked_drop_alert(&self) -> Option<String> {
        const ALERTS_PER_BATCH: usize = 4;
        let mut mailbox = lock(&self.mailbox);
        let (drops, additional) = mailbox.analyser.pending_drop_alerts.take_batch(ALERTS_PER_BATCH);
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
                        races.iter().find(|card| u32::from(card.race) == race.get()).map_or_else(
                            || std::borrow::Cow::Owned(lfmt!("Creature race #{race}", race = race)),
                            |card| std::borrow::Cow::Borrowed(card.name.as_str()),
                        )
                    },
                );
                lfmt!("Tracked drop: {item} from {creature}", item = item, creature = creature)
            })
            .collect();
        if additional != 0 {
            lines.push(lfmt!("Additional tracked drops: {count}", count = additional));
        }
        Some(lines.join("\n"))
    }
    #[cfg(bevy_shell)]
    pub(crate) fn loot_prices(&self) -> std::sync::Arc<std::collections::BTreeMap<u32, u64>> {
        crate::play::mailbox::lock(&self.mailbox)
            .analyser
            .loot_prices
            .clone()
    }
    #[cfg(bevy_shell)]
    pub(crate) fn analyser_catalogue_progress(&self) -> Option<(usize, usize, Option<u32>)> {
        use oteryn_client_ui::analyser::protocol::{catalogue_progress, needs_supply_quotes};

        let mailbox = lock(&self.mailbox);
        let panel = &mailbox.analyser;
        let next = catalogue_progress(panel).map(|(_, item)| item);
        if next.is_none() && !(panel.open && needs_supply_quotes(panel)) {
            return None;
        }
        Some((panel.item_info.len(), panel.supply_quotes.len(), next))
    }

    #[cfg(bevy_shell)]
    pub(crate) fn open_analyser_panel(&self) -> Option<oteryn_client_ui::analyser::Panel> {
        let mailbox = lock(&self.mailbox);
        (mailbox.analyser.selected && mailbox.analyser.open).then(|| mailbox.analyser.clone())
    }

    pub fn analyser_panel(&self) -> oteryn_client_ui::analyser::Panel {
        lock(&self.mailbox).analyser.clone()
    }
}
#[cfg(bevy_shell)]
impl AsRef<std::sync::atomic::AtomicU64> for crate::play::feature_local_game_notifications::state::Owned {
    fn as_ref(&self) -> &std::sync::atomic::AtomicU64 {
        &self.screen_dismissals
    }
}

#[cfg(bevy_shell)]
impl crate::play::PlayView {
    pub(crate) fn bind_tracked_drop_dismissals(&self, link: &PlayLink) {
        // Share the chord's counter so arrivals between input and HUD projection get the new epoch.
        use std::sync::{Arc, atomic::AtomicU64};
        let source: Arc<dyn AsRef<AtomicU64> + Send + Sync> = self.game_notifications.0.clone();
        let mut mailbox = lock(&link.mailbox);
        mailbox.connection.analyser_dismissals = Some(Arc::downgrade(&source));
        mailbox.bind_analyser_dismissals();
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
