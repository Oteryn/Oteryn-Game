use super::protocol::exchange::StashExchange;
use crate::combat_input::PlayCommand;
use crate::play::{
    PlayLink, ReferencePreferences,
    mailbox::{Mailbox, lock},
    activity_scope::PanelRead,
};
use oteryn_client_ui::stash::{Intent, prepare_request};
use oteryn_input_actions::NormalizedInputEvent;

impl PlayLink {
    pub fn stash_reverse(&self) {
        let mut mailbox = lock(&self.mailbox);
        let previous = (mailbox.stash.reverse, mailbox.stash.last_server_page);
        mailbox.stash.reverse = !previous.0;
        mailbox.stash.last_server_page = None;
        let registered = prepare_request(&mut mailbox.stash, Intent::Filter)
            .and_then(|command| StashExchange::begin(&mailbox, command, Some(previous)))
            .and_then(|request| mailbox.register_fifo_exchange(&self.commands, request))
            .is_some();
        if registered {
            mailbox.stash.preferences_edit = crate::play::feature_0017_attack::view::next_edit();
        } else {
            (mailbox.stash.reverse, mailbox.stash.last_server_page) = previous;
        }
    }
    /// Asks for one order of the list, both parts of it in a single request.
    #[cfg(bevy_shell)]
    pub fn stash_order(&self, sort: oteryn_client_ui::stash::Sort, reverse: bool) {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.stash;
        if !panel.selected || panel.pending || (panel.sort, panel.reverse) == (sort, reverse) {
            return;
        }
        let previous = (panel.sort, panel.reverse, panel.last_server_page);
        panel.sort = sort;
        panel.reverse = reverse;
        panel.last_server_page = None;
        let registered = prepare_request(panel, Intent::Filter)
            .and_then(|command| {
                StashExchange::begin(&mailbox, command, Some((previous.1, previous.2)))
            })
            .and_then(|request| mailbox.register_fifo_exchange(&self.commands, request))
            .is_some();
        if registered {
            mailbox.stash.preferences_edit = crate::play::feature_0017_attack::view::next_edit();
        } else {
            let panel = &mut mailbox.stash;
            (panel.sort, panel.reverse, panel.last_server_page) = previous;
        }
    }
    pub fn stash_sort(&self) {
        Self::stash_enqueue_sort(&mut lock(&self.mailbox), &self.commands);
    }

    pub(in crate::play) fn stash_enqueue_sort(
        mailbox: &mut Mailbox,
        commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
    ) {
        use oteryn_client_ui::stash::Sort;
        if !mailbox.stash.selected || mailbox.stash.pending {
            return;
        }
        let previous = mailbox.stash.sort;
        mailbox.stash.sort = match previous {
            Sort::Name => Sort::Stock,
            Sort::Stock => Sort::Name,
        };
        if Self::stash_enqueue_request(mailbox, commands, Intent::Filter) {
            mailbox.stash.preferences_edit = crate::play::feature_0017_attack::view::next_edit();
        } else {
            mailbox.stash.sort = previous;
        }
    }

    pub(in crate::play) fn sync_stash_preferences(
        &self,
        preferences: &mut std::borrow::Cow<'_, ReferencePreferences>,
        edit: u64,
    ) -> Option<u64> {
        use oteryn_client_ui::stash::Sort;
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.stash;

        if panel.preferences_edit > edit {
            let preferences = preferences.to_mut();
            let saved = &mut preferences.stash_filters;
            preferences.stash_stock_order = panel.sort == Sort::Stock;
            saved.search.clone_from(&panel.query);
            saved.category.clone_from(&panel.category);
            saved.trader.clone_from(&panel.trader);
            saved.reverse = panel.reverse;
            return Some(panel.preferences_edit);
        }
        if panel.pending {
            return None;
        }
        let saved = &preferences.stash_filters;
        let sort = if preferences.stash_stock_order {
            Sort::Stock
        } else {
            Sort::Name
        };
        panel.preferences_edit = edit;
        if panel.sort != sort
            || panel.reverse != saved.reverse
            || panel.query != saved.search
            || panel.category != saved.category
            || panel.trader != saved.trader
        {
            panel.sort = sort;
            panel.reverse = saved.reverse;
            panel.query.clone_from(&saved.search);
            panel.category.clone_from(&saved.category);
            panel.trader.clone_from(&saved.trader);
            panel.last_server_page = None;
            if panel.open {
                Self::stash_enqueue_request(&mut mailbox, &self.commands, Intent::Filter);
            }
        }
        None
    }

    pub fn stash_stow_selected(
        &self,
        displayed: &[oteryn_client_runtime::depot::ItemEntry],
        row: usize,
    ) {
        Self::stash_enqueue_selected(&mut lock(&self.mailbox), &self.commands, displayed, row);
    }
    pub(in crate::play) fn stash_enqueue_selected(
        mailbox: &mut Mailbox,
        commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
        displayed: &[oteryn_client_runtime::depot::ItemEntry],
        row: usize,
    ) {
        if let Some(intent) =
            oteryn_client_ui::stash::carried_intent(&mailbox.stash, displayed, row)
        {
            Self::stash_enqueue_request(mailbox, commands, intent);
        }
    }

    pub fn stash_filter(&self, search: String, category: String, trader: String) {
        let mut mailbox = lock(&self.mailbox);
        Self::stash_enqueue_filter(&mut mailbox, &self.commands, search, category, trader);
    }
    pub(in crate::play) fn stash_enqueue_filter(
        mailbox: &mut Mailbox,
        commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
        search: String,
        category: String,
        trader: String,
    ) {
        if !mailbox.stash.selected || mailbox.stash.pending {
            return;
        }
        let previous = (
            std::mem::replace(&mut mailbox.stash.query, search.trim().into()),
            std::mem::replace(&mut mailbox.stash.category, category.trim().into()),
            std::mem::replace(&mut mailbox.stash.trader, trader.trim().into()),
        );
        let previous_page = mailbox.stash.last_server_page.take();
        if Self::stash_enqueue_request(mailbox, commands, Intent::Filter) {
            mailbox.stash.preferences_edit = crate::play::feature_0017_attack::view::next_edit();
        } else {
            (
                mailbox.stash.query,
                mailbox.stash.category,
                mailbox.stash.trader,
            ) = previous;
            mailbox.stash.last_server_page = previous_page;
        }
    }
    pub fn stash_request(&self, intent: Intent) {
        Self::stash_enqueue_request(&mut lock(&self.mailbox), &self.commands, intent);
    }
    #[cfg(bevy_shell)]
    pub fn stash_page(
        &self,
        displayed: &oteryn_client_ui::stash::StashPanel,
        intent: Intent,
    ) {
        let mut mailbox = lock(&self.mailbox);
        let live = &mailbox.stash;
        if mailbox.world_input_blocked()
            || mailbox.scope_initialize
            || mailbox.activity_reset_commands
            || !live.open
            || matches!(
                live.container_stow,
                oteryn_client_ui::stash::ContainerStow::Quoted { .. }
            )
            || !matches!(intent, Intent::Next | Intent::Previous)
            || (intent == Intent::Next && (!displayed.has_more || !live.has_more))
            || live.page != displayed.page
            || live.query != displayed.query
            || live.category != displayed.category
            || live.trader != displayed.trader
            || live.sort != displayed.sort
            || live.reverse != displayed.reverse
            || live.last_server_page != displayed.last_server_page
        {
            return;
        }
        Self::stash_enqueue_request(&mut mailbox, &self.commands, intent);
    }

    /// Close presentation without issuing a new gameplay request.
    pub fn stash_close(&self) {
        let mut mailbox = lock(&self.mailbox);
        mailbox.stash.open = false;
        mailbox.stash.row_abandoned = mailbox.stash.row_action.is_some();
        mailbox.stash.market_definition = None;
        mailbox.stash.cyclopedia_definition = None;
        mailbox.stash.container_stow.discard_quote();
        #[cfg(any(test, feature = "test-support", bevy_shell))]
        mailbox.invalidate_stash_prices();
    }

    /// Consent applies only to the exact panel that supplied the visible row.
    pub fn stash_request_bound(
        &self,
        expected: &oteryn_client_ui::stash::StashPanel,
        intent: Intent,
    ) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if &mailbox.stash != expected || !mailbox.stash.open {
            return false;
        }
        Self::stash_enqueue_request(&mut mailbox, &self.commands, intent)
    }

    /// Stow from the bound panel unless the carried item's appearance is known not to stack.
    pub fn stash_stow_bound(
        &self,
        expected: &oteryn_client_ui::stash::StashPanel,
        intent: Intent,
        stackable: Option<bool>,
    ) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if &mailbox.stash != expected || !mailbox.stash.open {
            return false;
        }
        if oteryn_client_ui::stash::refuse_unstackable(&mut mailbox.stash, stackable) {
            return false;
        }
        Self::stash_enqueue_request(&mut mailbox, &self.commands, intent)
    }

    pub(in crate::play) fn stash_enqueue_request(
        mailbox: &mut Mailbox,
        commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
        intent: Intent,
    ) -> bool {
        let Some(command) = prepare_request(&mut mailbox.stash, intent) else {
            return false;
        };
        let Some(request) = StashExchange::begin(mailbox, command, None) else {
            return false;
        };
        mailbox.register_fifo_exchange(commands, request).is_some()
    }
    pub fn stash_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if !oteryn_client_ui::stash::open_key(events) {
            return false;
        }
        self.open_stash();
        true
    }
    pub fn open_stash(&self) {
        Self::stash_open(&self.mailbox, &self.commands);
    }
    pub(in crate::play) fn stash_open(
        shared: &std::sync::Arc<std::sync::Mutex<Mailbox>>,
        commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
    ) {
        Self::stash_open_locked(&mut lock(shared), commands);
    }

    pub(in crate::play) fn stash_open_locked(
        mailbox: &mut Mailbox,
        commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
    ) {
        if mailbox.depot_shutdown {
            return;
        }
        mailbox.market_shortcut.cancel();
        mailbox.stash.container_stow.discard_quote();
        mailbox.stash.open = true;
        mailbox.request_panel_read(PanelRead::Stash, commands, |mailbox, commands| {
            Self::stash_enqueue_request(mailbox, commands, Intent::Refresh);
        });
    }
}
