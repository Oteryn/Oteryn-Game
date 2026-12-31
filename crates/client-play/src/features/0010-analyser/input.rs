use crate::combat_input::PlayCommand;
use crate::play::PlayLink;
use crate::play::mailbox::{Mailbox, lock};
use oteryn_input_actions::NormalizedInputEvent;
#[cfg(any(test, feature = "test-support"))]
pub(in crate::play) fn select_tool(panel: &mut oteryn_client_ui::analyser::Panel, index: usize) {
    if let Some(tool) = oteryn_client_ui::analyser::Tool::CYCLOPEDIA.get(index) {
        panel.tool = *tool;
    } else if index == oteryn_client_ui::analyser::Tool::CYCLOPEDIA.len() {
        let tool = panel.tool;
        panel.tool = oteryn_client_ui::analyser::Tool::Session;
        oteryn_client_ui::analyser::protocol::reset_tool(panel);
        panel.tool = tool;
    }
}

use tokio::sync::mpsc::UnboundedSender;
#[cfg(any(test, feature = "test-support"))]
#[path = "input/bosses.rs"]
mod bosses;
#[path = "input/party_import.rs"]
mod party_import;
#[cfg(bevy_shell)]
#[path = "input/remembered.rs"]
mod remembered;
impl PlayLink {
    pub fn analyser_close(&self) {
        let mut mailbox = lock(&self.mailbox);
        let tool = mailbox.analyser.tool;
        mailbox.analyser.open_tools.retain(|open| *open != tool);
        mailbox.analyser.open = !mailbox.analyser.open_tools.is_empty();
    }
    pub fn analyser_boss_search(&self, search: &str) {
        lock(&self.mailbox).analyser.display.boss_search = search.to_owned();
    }
    pub fn analyser_boss_order(&self, name: bool) {
        lock(&self.mailbox).analyser.display.boss_name_order = name;
    }
    pub fn analyser_toggle(&self, section: oteryn_client_ui::analyser::display::Section) {
        let hidden = &mut lock(&self.mailbox).analyser.display.hidden;
        if !hidden.remove(&section) {
            hidden.insert(section);
        }
    }
    pub fn analyser_target(&self, rate: oteryn_client_ui::analyser::display::Rate, value: &str) {
        let panel = &mut lock(&self.mailbox).analyser;
        // Zero removes the target, as in `LootAnalyser:setTarget`.
        match value.trim().parse::<u64>() {
            Ok(0) => {
                panel.display.targets.remove(&rate);
                panel.feedback = None;
            }
            Ok(target) => {
                panel.display.targets.insert(rate, target);
                panel.feedback = None;
            }
            Err(_) => panel.feedback = Some("Enter a nonnegative whole-number rate target"),
        }
    }
    pub fn analyser_rate_mode(&self, tool: oteryn_client_ui::analyser::Tool) {
        let display = &mut lock(&self.mailbox).analyser.display;
        let session = if tool == oteryn_client_ui::analyser::Tool::Impact {
            &mut display.impact_session
        } else {
            &mut display.input_session
        };
        *session = !*session;
    }
    pub fn analyser_highs(&self) -> Option<(u64, [u64; 2])> {
        let panel = &lock(&self.mailbox).analyser;
        panel
            .selected
            .then_some((panel.high_revision, panel.impact_high))
    }
    pub fn analyser_restore_highs(&self, previous: [u64; 2]) -> [u64; 2] {
        let panel = &mut lock(&self.mailbox).analyser;
        for (high, saved) in panel.impact_high.iter_mut().zip(previous) {
            *high = (*high).max(saved);
        }
        panel.impact_high
    }
    pub fn analyser_reset_high(&self) {
        let mut mailbox = lock(&self.mailbox);
        mailbox.combat_capture.reset_impact_records();
        let panel = &mut mailbox.analyser;
        panel.impact_high = [0; 2];
        panel.high_revision = panel.high_revision.saturating_add(1);
    }
    pub fn analyser_start_hunt(&self) {
        let panel = &mut lock(&self.mailbox).analyser;
        if panel.selected && panel.open && panel.tool == oteryn_client_ui::analyser::Tool::Hunting {
            oteryn_client_ui::analyser::protocol::start_hunt(panel);
        }
    }

    pub fn analyser_reset(&self) {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.analyser.selected && mailbox.analyser.open {
            if mailbox.analyser.tool == oteryn_client_ui::analyser::Tool::Impact {
                mailbox.combat_capture.reset_impact_records();
            }
            if mailbox.analyser.tool == oteryn_client_ui::analyser::Tool::Party
                && mailbox.analyser.capabilities.party_interval
            {
                party_action(
                    &mut mailbox,
                    &self.commands,
                    oteryn_client_ui::analyser::party::Action::Reset,
                );
            } else {
                oteryn_client_ui::analyser::protocol::reset_tool(&mut mailbox.analyser);
            }
        }
    }

    /// Local tracker preferences never change confirmed drop measurements.
    pub fn analyser_track_item(&self, item: &str, tracked: bool) {
        let panel = &mut lock(&self.mailbox).analyser;
        if panel.selected
            && panel.open
            && panel.tool == oteryn_client_ui::analyser::Tool::LootTracker
        {
            oteryn_client_ui::analyser::tracking::select(panel, item, tracked);
        }
    }
    pub fn analyser_auto_value(&self, value: &str) {
        let panel = &mut lock(&self.mailbox).analyser;
        match value.trim().parse() {
            Ok(threshold) => {
                panel.auto_track_value = threshold;
                panel.feedback = None;
            }
            Err(_) => panel.feedback = Some("Enter a nonnegative whole-number unit value"),
        }
    }
    pub fn analyser_clear_tracked(&self) {
        let panel = &mut lock(&self.mailbox).analyser;
        if panel.selected
            && panel.open
            && panel.tool == oteryn_client_ui::analyser::Tool::LootTracker
        {
            oteryn_client_ui::analyser::tracking::clear_selection(panel, false);
        }
    }

    pub fn analyser_filter_tracked(&self) {
        let panel = &mut lock(&self.mailbox).analyser;
        if panel.selected
            && panel.open
            && panel.tool == oteryn_client_ui::analyser::Tool::LootTracker
        {
            panel.loot_only_tracked = !panel.loot_only_tracked;
        }
    }

    pub fn analyser_xp_goal(&self, value: &str) -> bool {
        oteryn_client_ui::analyser::set_xp_goal(
            &mut crate::play::mailbox::lock(&self.mailbox).analyser,
            value,
        )
    }
    /// Sets the kill goal of one creature race, or removes it without a target.
    pub fn analyser_kill_goal(&self, race: &str, target: Option<&str>) -> bool {
        oteryn_client_ui::analyser::kills::goal(
            &mut crate::play::mailbox::lock(&self.mailbox).analyser,
            race,
            target,
        )
    }
    pub fn analyser_item_price(&self, item: &str, price: &str) -> bool {
        oteryn_client_ui::analyser::set_item_price(
            &mut crate::play::mailbox::lock(&self.mailbox).analyser,
            item,
            price,
        )
    }
    #[cfg(bevy_shell)]
    pub fn analyser_item_price_for(
        &self,
        tool: oteryn_client_ui::analyser::Tool,
        item: &str,
        price: &str,
    ) -> bool {
        let mut mailbox = lock(&self.mailbox);
        // The party's valuation sends every price, and the server refuses all of them for one
        // number that is no item.
        if let Ok(id) = item.trim().parse::<u32>() {
            let panel = &mailbox.analyser;
            // What the character carries is priced for the marks of the loot style too.
            let carried = mailbox
                .inventory
                .inventory
                .iter()
                .flat_map(|inventory| {
                    inventory
                        .main_backpack
                        .iter()
                        .chain(&inventory.entries)
                        .chain(inventory.equipment.iter().map(|worn| &worn.item))
                })
                .chain(
                    mailbox
                        .containers
                        .views
                        .iter()
                        .flat_map(|views| &views.views)
                        .flat_map(|view| &view.entries),
                )
                .any(|item| item.item_definition_ref.get() == id);
            let seen = carried
                || panel.item_info.contains_key(&id)
                || panel.loot.contains_key(&id)
                || panel.supply.contains_key(&id);
            if !seen && !mailbox.discovery.inspection.catalogue.contains_key(&id) {
                mailbox.analyser.feedback = Some(tr!(
                    "Enter an item number from the analyser and its unit value"
                ));
                return false;
            }
        }
        let panel = &mut mailbox.analyser;
        let previous = panel.tool;
        panel.tool = tool;
        let saved = oteryn_client_ui::analyser::set_item_price(panel, item, price);
        panel.tool = previous;
        saved
    }
    pub fn analyser_resolve_items(&self) {
        resolve_items(&mut lock(&self.mailbox), &self.commands);
    }
    #[cfg(bevy_shell)]
    pub fn analyser_resolve_pending_drops(&self) {
        let mut mailbox = lock(&self.mailbox);
        if !mailbox.analyser.pending_drop_groups.is_empty() {
            resolve_items(&mut mailbox, &self.commands);
        }
    }
    pub fn analyser_select(&self, key: &str) -> bool {
        oteryn_client_ui::analyser::select_tool(
            &mut crate::play::mailbox::lock(&self.mailbox).analyser,
            key,
        )
    }
    pub fn analyser_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if !oteryn_client_ui::analyser::open_key(events) {
            return false;
        }
        self.analyser_open();
        true
    }
    pub fn analyser_open(&self) {
        self.analyser_resolve_items();
        let mut mailbox = lock(&self.mailbox);
        mailbox.analyser.open = true;
        let tool = mailbox.analyser.tool;
        if !mailbox.analyser.open_tools.contains(&tool) {
            mailbox.analyser.open_tools.push(tool);
        }
    }
}

pub(in crate::play) fn resolve_items(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
) {
    if let Some(command) =
        oteryn_client_ui::analyser::protocol::catalogue_request(&mut mailbox.analyser)
        && commands.send(PlayCommand::Feature(command)).is_err()
    {
        mailbox.analyser.catalogue_pending.clear();
        if std::mem::take(&mut mailbox.analyser.supply_quote_pending) {
            mailbox.analyser.npc_prices_pending.clear();
        }
        mailbox.analyser.feedback = Some(tr!("Session ended"));
    }
}

/// Preserve the seven cyclopedia selector actions alongside the expanded analytics controls.
#[cfg(any(test, feature = "test-support"))]
pub(in crate::play) fn submit(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    action: usize,
    values: Vec<String>,
) {
    use oteryn_client_ui::analyser::Tool;
    let tools = Tool::ALL.len();
    if action < Tool::CYCLOPEDIA.len() {
        select_tool(&mut mailbox.analyser, action);
    } else if let Some(tool) = Tool::ALL.get(action) {
        oteryn_client_ui::analyser::select_tool(&mut mailbox.analyser, tool.key());
    } else if action == tools {
        select_tool(&mut mailbox.analyser, Tool::CYCLOPEDIA.len());
    } else if action == tools + 1
        && let Some(value) = values.first()
    {
        oteryn_client_ui::analyser::set_xp_goal(&mut mailbox.analyser, value);
    } else if action == tools + 2
        && let [_, item, price, ..] = values.as_slice()
    {
        oteryn_client_ui::analyser::set_item_price(&mut mailbox.analyser, item, price);
    } else if action == tools + 3 {
        resolve_items(mailbox, commands);
    } else if action == tools + 5 {
        refresh_party(mailbox, commands);
    } else if action == tools + 6
        && let [_, item, price, ..] = values.as_slice()
    {
        let tool = mailbox.analyser.tool;
        mailbox.analyser.tool = Tool::Supplies;
        oteryn_client_ui::analyser::set_item_price(&mut mailbox.analyser, item, price);
        mailbox.analyser.tool = tool;
    } else if (action == tools + 7 || action == tools + 8)
        && let Some(item) = values.get(1)
    {
        oteryn_client_ui::analyser::tracking::select(
            &mut mailbox.analyser,
            item,
            action == tools + 7,
        );
    } else if action == tools + 9 {
        mailbox.analyser.loot_only_tracked = !mailbox.analyser.loot_only_tracked;
    } else if action == tools + 10
        && let [_, race, target, ..] = values.as_slice()
    {
        oteryn_client_ui::analyser::kills::goal(&mut mailbox.analyser, race, Some(target));
    } else if action == tools + 11
        && let Some(race) = values.get(1)
    {
        oteryn_client_ui::analyser::kills::goal(&mut mailbox.analyser, race, None);
    } else if action == tools + 12 {
        refresh_tasks(mailbox, commands);
    } else if (tools + 13..=tools + 17).contains(&action) {
        bosses::action(
            mailbox,
            commands,
            action - tools - 13,
            values.get(1).map(String::as_str),
        );
    } else if (tools + 20..=tools + 22).contains(&action)
        && let [_, name, cost, ..] = values.as_slice()
    {
        oteryn_client_ui::analyser::party::edit(
            &mut mailbox.analyser,
            name,
            (action == tools + 20).then_some(cost.as_str()),
            (action != tools + 20).then_some(action == tools + 21),
        );
    }
}

/// The player explicitly supplies a destination; remote identities never supply paths.
pub(in crate::play) fn save_session(
    panel: &oteryn_client_ui::analyser::Panel,
    path: &std::path::Path,
) -> std::io::Result<()> {
    if !panel.selected {
        return Err(std::io::Error::other(tr!("No active analyser session")));
    }
    std::fs::write(path, oteryn_client_ui::analyser::session_text(panel))
}

pub(in crate::play) fn refresh_party(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
) {
    party_action(
        mailbox,
        commands,
        oteryn_client_ui::analyser::party::Action::Refresh,
    );
}

fn party_action(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    action: oteryn_client_ui::analyser::party::Action,
) {
    use oteryn_client_ui::analyser::party::request_action;
    if !mailbox.party.selected {
        mailbox.analyser.party_feedback =
            Some(tr!("Party membership is unavailable in this session"));
        return;
    }
    // The server checks the current leader. The separately refreshed Party window
    // can still show the previous leader when a party changes hands.
    if let Some(command) = request_action(&mut mailbox.analyser, action)
        && commands.send(PlayCommand::Feature(command)).is_err()
    {
        mailbox.analyser.party_pending = false;
        mailbox.analyser.party_feedback = Some(tr!("Session ended"));
    }
}

impl PlayLink {
    pub fn analyser_party_refresh(&self) {
        refresh_party(&mut lock(&self.mailbox), &self.commands);
    }
    #[cfg(bevy_shell)]
    pub fn analyser_party_valuation(
        &self,
        source: oteryn_session::analyser_party::ValuationSource,
    ) {
        party_action(
            &mut lock(&self.mailbox),
            &self.commands,
            oteryn_client_ui::analyser::party::Action::Valuation(source),
        );
    }
    #[cfg(bevy_shell)]
    pub fn analyser_npc_prices(&self) {
        let mut mailbox = lock(&self.mailbox);
        if let Some(command) =
            oteryn_client_ui::analyser::protocol::npc_prices_request(&mut mailbox.analyser)
            && self.commands.send(PlayCommand::Feature(command)).is_err()
        {
            mailbox.analyser.npc_prices_pending.clear();
            mailbox.analyser.feedback = Some(tr!("Session ended"));
        }
    }
    pub fn analyser_save_session(&self, path: &std::path::Path) -> std::io::Result<()> {
        let panel = lock(&self.mailbox).analyser.clone();
        save_session(&panel, path)
    }
}

pub(in crate::play) fn refresh_tasks(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
) {
    let Some(command) = oteryn_client_ui::task_board::full_request(
        &mut mailbox.task_board,
        oteryn_client_ui::task_board::FullIntent::Refresh,
    ) else {
        mailbox.analyser.task_feedback = Some(tr!(
            "Hunting tasks unavailable or a request is already pending"
        ));
        return;
    };
    mailbox.analyser.task_feedback = Some(tr!("Reading confirmed hunting tasks"));
    if commands.send(PlayCommand::Feature(command)).is_err() {
        mailbox.task_board.pending = false;
        mailbox.analyser.task_feedback = Some(tr!("Session ended"));
    }
}
impl PlayLink {
    pub fn analyser_refresh_tasks(&self) {
        refresh_tasks(&mut lock(&self.mailbox), &self.commands);
    }
}

/// Prepare a window without constructing a second session-owning PlayLink.
#[cfg(any(test, feature = "test-support"))]
pub(in crate::play) fn begin_shared_window(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
) -> bool {
    if mailbox.analyser.open {
        return false;
    }
    resolve_items(mailbox, commands);
    mailbox.analyser.open = true;
    true
}

#[cfg(any(test, feature = "test-support"))]
pub(in crate::play) fn submit_shared(
    shared: &crate::play::mailbox::SharedMailbox,
    commands: &UnboundedSender<PlayCommand>,
    action: usize,
    values: Vec<String>,
) {
    let tools = oteryn_client_ui::analyser::Tool::ALL.len();
    if ![tools + 4, tools + 18, tools + 19].contains(&action) {
        submit(&mut lock(shared), commands, action, values);
        return;
    }
    // A mailbox belongs to one session. Work on a snapshot and recheck selection after I/O;
    // never replace measurements that the session published while the file was being read.
    let mut panel = {
        let mailbox = lock(shared);
        if !mailbox.analyser.selected {
            return;
        }
        mailbox.analyser.clone()
    };
    let imported = if action == tools + 4 {
        let Some(path) = values.get(3) else { return };
        panel.export_path = path.clone();
        panel.feedback = Some(match save_session(&panel, std::path::Path::new(path)) {
            Ok(()) => tr!("Session report exported"),
            Err(_) => tr!("Session export failed; choose a writable file path"),
        });
        false
    } else {
        party_import::submit(
            &mut panel,
            action == tools + 18,
            values.get(3).map(String::as_str),
        ) && action == tools + 18
    };
    let mut mailbox = lock(shared);
    if !mailbox.analyser.selected {
        return;
    }
    if imported {
        mailbox.analyser.party_import = panel.party_import;
        mailbox.analyser.party_import_newer = mailbox.analyser.party_pending;
        mailbox.analyser.tool = panel.tool;
    }
    mailbox.analyser.export_path = panel.export_path;
    mailbox.analyser.feedback = panel.feedback;
}
