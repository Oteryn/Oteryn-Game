use crate::combat_input::PlayCommand;
use crate::play::{PlayLink, mailbox::lock};

#[cfg(all(test, bevy_shell))]
std::thread_local! {
    pub(in crate::play) static STORE_HISTORY_OPEN_BOUNDARY: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
    static STORE_OPEN_REPLY: std::cell::RefCell<Option<oteryn_client_runtime::server_mechanic::ServerMechanicResponse>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(all(test, bevy_shell))]
fn deliver_store_reply_before_open(store: &mut oteryn_client_ui::store::StorePanel) {
    if let Some(reply) = STORE_OPEN_REPLY.with(|reply| reply.borrow_mut().take()) {
        assert!(store.pending && !store.open);
        oteryn_client_ui::store::apply_result(store, &reply);
    }
}

impl PlayLink {
    /// Shared presentation uses the same server catalogue request as the native window.
    pub fn store_set_open(&self, open: bool) {
        self.store_change_open(|_| open);
    }

    #[cfg(bevy_shell)]
    pub(crate) fn store_toggle_open(&self) {
        self.store_change_open(|mailbox| !mailbox.store.open);
    }

    #[cfg(bevy_shell)]
    pub(crate) fn store_open_from_prey(&self) {
        self.store_change_open(|mailbox| {
            mailbox.prey.open = false;
            true
        });
    }

    #[cfg(bevy_shell)]
    pub(crate) fn store_open_history(&self) {
        {
            let mut mailbox = lock(&self.mailbox);
            self.store_change_open_locked(&mut mailbox, true);
            mailbox.store.page = oteryn_client_ui::store::StorePage::History;
            self.request_store_history_locked(&mut mailbox);
        }
        #[cfg(test)]
        STORE_HISTORY_OPEN_BOUNDARY.with(|hook| {
            if let Some(run) = hook.take() {
                run();
            }
        });
    }

    #[cfg(bevy_shell)]
    pub(crate) fn store_select_history(&self) -> bool {
        let mut mailbox = lock(&self.mailbox);
        mailbox.store.open = true;
        mailbox.store.page = oteryn_client_ui::store::StorePage::History;
        self.request_store_history_locked(&mut mailbox)
    }

    #[cfg(bevy_shell)]
    fn request_store_history_locked(&self, mailbox: &mut crate::play::mailbox::Mailbox) -> bool {
        use crate::play::activity_scope::PanelRead;
        mailbox.open_panel_read(PanelRead::StoreHistory, &self.commands, |mailbox, commands| {
            if let Some(command) = oteryn_client_ui::purchase_history::protocol::request(&mut mailbox.discovery.history, false)
                && commands.send(PlayCommand::ServerMechanic(command)).is_err()
            {
                mailbox.discovery.history.pending = false;
                mailbox.discovery.history.feedback = tr!("Session ended").into();
            }
        });
        mailbox.discovery.history.pending || mailbox.panel_read_pending(PanelRead::StoreHistory)
    }

    fn store_change_open(&self, open: impl FnOnce(&mut crate::play::mailbox::Mailbox) -> bool) {
        let mut mailbox = lock(&self.mailbox);
        let open = open(&mut mailbox);
        self.store_change_open_locked(&mut mailbox, open);
    }

    fn store_change_open_locked(&self, mailbox: &mut crate::play::mailbox::Mailbox, open: bool) {
        let store = &mut mailbox.store;
        // Admission and opening share this lock. A checkout refresh pending
        // at admission already owns the load for this open.
        let has_pending_load = store.pending;
        #[cfg(all(test, bevy_shell))]
        if open {
            deliver_store_reply_before_open(store);
        }
        store.open = open;
        if !open {
            store.gift_open = false;
            // The next opening starts on the products, not on a past tab or its lookup.
            store.page = oteryn_client_ui::store::StorePage::Catalogue;
            if store.browser.search
                == oteryn_client_runtime::cui3::store::CHARACTER_NAME_CHANGE_OFFER
            {
                store.browser.recent = store.home_supported;
                store.browser.category = "featured".into();
                store.browser.search.clear();
            }
            store.name_input = None;
            mailbox.discovery.history.open = false;
            #[cfg(bevy_shell)]
            mailbox.cancel_panel_read(crate::play::activity_scope::PanelRead::StoreHistory);
        } else if !has_pending_load && store.confirmed_purchase.is_none() {
            mailbox.request_panel_read(crate::play::activity_scope::PanelRead::Store, &self.commands, |mailbox, commands| {
                let store = &mut mailbox.store;
                if store.pending || store.confirmed_purchase.is_some() {
                    return;
                }
                let history_selected = mailbox.discovery.history.open
                    && store.page == oteryn_client_ui::store::StorePage::History;
                if store.home_supported {
                    Self::store_home_locked(store, commands);
                } else {
                    Self::store_refresh_products_locked(store, commands);
                }
                if history_selected {
                    store.page = oteryn_client_ui::store::StorePage::History;
                }
            });
        }
    }

    #[cfg(bevy_shell)]
    pub(crate) fn store_home(&self) -> bool {
        Self::store_home_locked(&mut lock(&self.mailbox).store, &self.commands)
    }

    fn store_home_locked(
        store: &mut oteryn_client_ui::store::StorePanel,
        commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
    ) -> bool {
        let Some(home) = oteryn_client_ui::store::home(store) else {
            return false;
        };
        for command in home {
            if commands.send(PlayCommand::ServerMechanic(command))
                .is_err()
            {
                store.abandon_browse();
                store.feedback = Some(tr!("The session has ended").into());
                return false;
            }
        }
        true
    }

    #[cfg(bevy_shell)]
    pub(crate) fn store_browse_recent(&self, search: &str, sort: u8, step: i8) {
        let mut mailbox = lock(&self.mailbox);
        if let Some(command) =
            oteryn_client_ui::store::browse_recent(&mut mailbox.store, search, sort, step)
            && self
                .commands
                .send(PlayCommand::ServerMechanic(command))
                .is_err()
        {
            mailbox.store.abandon_browse();
            mailbox.store.feedback = Some(tr!("The session has ended").into());
        }
    }

    #[cfg(bevy_shell)]
    pub(crate) fn store_validate_name(&self, name: &str) -> bool {
        use oteryn_client_ui::store::{self, NameInputStatus};
        let mut mailbox = lock(&self.mailbox);
        let Some(command) = store::name_input(&mut mailbox.store, name) else {
            return false;
        };
        if self
            .commands
            .send(PlayCommand::ServerMechanic(command))
            .is_err()
        {
            mailbox.store.pending = false;
            mailbox.store.name_input = Some((name.into(), NameInputStatus::Unavailable));
            return false;
        }
        true
    }

    pub fn store_open_xp_boost(&self) {
        self.store_open_products();
    }

    pub fn store_open_products(&self) {
        let mut mailbox = lock(&self.mailbox);
        mailbox.store.open = true;
        if let Err(message) = self.open_product_offers(&mut mailbox.store, "") {
            mailbox.store.feedback = Some(message.into());
        }
    }

    pub(in crate::play) fn open_product_offers(
        &self,
        store: &mut oteryn_client_ui::store::StorePanel,
        search: &str,
    ) -> Result<(), &'static str> {
        if !store.selected {
            return Err(tr!("Store unavailable in this session"));
        }
        if store.pending || store.confirmed_purchase.is_some() {
            return Err(tr!("Waiting for the server"));
        }
        let command = oteryn_client_ui::store::browse_shortcut(store, "featured", search)
            .ok_or(tr!("Store unavailable in this session"))?;
        if self
            .commands
            .send(PlayCommand::ServerMechanic(command))
            .is_err()
        {
            store.abandon_browse();
            return Err(tr!("The session has ended"));
        }
        store.open = true;
        store.page = oteryn_client_ui::store::StorePage::Catalogue;
        store.product_navigation = store.product_navigation.wrapping_add(1);
        Ok(())
    }

    #[cfg(bevy_shell)]
    pub(crate) fn store_open_blessings(&self) {
        let mut mailbox = lock(&self.mailbox);
        let store = &mut mailbox.store;
        if let Some(command) = oteryn_client_ui::store::open_blessings(store)
            && self
                .commands
                .send(PlayCommand::ServerMechanic(command))
                .is_err()
        {
            store.abandon_browse();
            store.feedback = Some(tr!("The session has ended").into());
        }
    }

    pub fn store_select_product(&self, index: usize) -> bool {
        oteryn_client_ui::store::select_product(&mut lock(&self.mailbox).store, index)
    }

    pub fn store_browse(&self, category: &str, search: &str, sort: u8, step: i8) {
        let mut mailbox = lock(&self.mailbox);
        if let Some(command) =
            oteryn_client_ui::store::browse(&mut mailbox.store, category, search, sort, step)
            && self
                .commands
                .send(PlayCommand::ServerMechanic(command))
                .is_err()
        {
            mailbox.store.abandon_browse();
            mailbox.store.feedback = Some("The session has ended".into());
        }
    }

    #[cfg(bevy_shell)]
    pub(crate) fn store_refresh_products(&self) {
        Self::store_refresh_products_locked(&mut lock(&self.mailbox).store, &self.commands);
    }

    fn store_refresh_products_locked(
        store: &mut oteryn_client_ui::store::StorePanel,
        commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
    ) {
        let (category, search, sort) = (
            store.browser.category.clone(),
            store.browser.search.clone(),
            store.browser.sort,
        );
        if let Some(command) =
            oteryn_client_ui::store::browse_products(store, &category, &search, sort)
            && commands.send(PlayCommand::ServerMechanic(command))
                .is_err()
        {
            store.abandon_browse();
            store.feedback = Some(tr!("The session has ended").into());
        }
    }

    #[cfg(bevy_shell)]
    pub(crate) fn store_open_cyclopedia_xp_boost(&self) {
        let mut mailbox = lock(&self.mailbox);
        let store = &mut mailbox.store;
        if let Some(command) =
            oteryn_client_ui::store::browse_shortcut(store, "featured", "XP Boost")
            && self
                .commands
                .send(PlayCommand::ServerMechanic(command))
                .is_err()
        {
            store.abandon_browse();
            store.feedback = Some(tr!("The session has ended").into());
        }
        #[cfg(all(test, bevy_shell))]
        deliver_store_reply_before_open(store);
        // This entry owns its Browse request and the window open.
        store.open = true;
    }

    #[cfg(bevy_shell)]
    pub(crate) fn store_browse_page(
        &self,
        displayed: &oteryn_client_ui::store::StorePanel,
        step: i8,
    ) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.world_input_blocked()
            || mailbox.scope_initialize
            || mailbox.activity_reset_commands
        {
            return false;
        }
        let store = &mut mailbox.store;
        let shown = &displayed.browser;
        let live = &store.browser;
        if !store.open
            || !store.selected
            || store.pending
            || store.gift.pending.is_some()
            || live.page_filter() != shown.page_filter()
            || live.cursors.last() != shown.cursors.last()
            || if step > 0 {
                live.page.as_ref().map(|page| &page.next)
                    != shown.page.as_ref().map(|page| &page.next)
            } else {
                live.cursors.iter().rev().nth(1) != shown.cursors.iter().rev().nth(1)
            }
        {
            return false;
        }
        let (recent, category, search, sort) = shown.page_filter();
        let command = if recent {
            oteryn_client_ui::store::browse_recent(store, search, sort, step)
        } else {
            oteryn_client_ui::store::browse(store, category, search, sort, step)
        };
        let Some(command) = command else {
            return false;
        };
        if self
            .commands
            .send(PlayCommand::ServerMechanic(command))
            .is_err()
        {
            store.abandon_browse();
            store.feedback = Some(tr!("The session has ended").into());
            return false;
        }
        true
    }

    /// Reads the shown page and its coin balance again without a player action.
    #[cfg(bevy_shell)]
    pub(crate) fn store_reload_page(&self) {
        let mut mailbox = lock(&self.mailbox);
        let store = &mut mailbox.store;
        if let Some(command) = oteryn_client_ui::store::reload_page(store)
            && self
                .commands
                .send(PlayCommand::ServerMechanic(command))
                .is_err()
        {
            store.abandon_browse();
            store.feedback = Some(tr!("The session has ended").into());
        }
    }

    /// Reads the token balance without a player action; the shown message stays.
    #[cfg(bevy_shell)]
    pub(crate) fn store_refresh_tokens(&self) {
        let mut mailbox = lock(&self.mailbox);
        let store = &mut mailbox.store;
        if !store.token_supported {
            return;
        }
        let Some(command) = oteryn_client_ui::store::command(6187, Vec::new())
            .and_then(|command| oteryn_client_ui::store::background(store, command))
        else {
            return;
        };
        store.token_balance_refresh = false;
        if self
            .commands
            .send(PlayCommand::ServerMechanic(command))
            .is_err()
        {
            store.pending = false;
            store.feedback = Some(tr!("The session has ended").into());
        }
    }

    /// Selects the Character Name Change offer, loading it unless the shown page has it.
    #[cfg(bevy_shell)]
    pub(crate) fn store_open_name_change(&self) -> bool {
        let mut mailbox = lock(&self.mailbox);
        let store = &mut mailbox.store;
        let shown = store.browser.page.as_ref().and_then(|page| {
            page.products.iter().position(|product| {
                product.offer.offer_key
                    == oteryn_client_runtime::cui3::store::CHARACTER_NAME_CHANGE_OFFER
            })
        });
        if let Some(index) = shown {
            return oteryn_client_ui::store::select_product(store, index);
        }
        let Some(command) = oteryn_client_ui::store::open_name_change(store) else {
            return false;
        };
        if self
            .commands
            .send(PlayCommand::ServerMechanic(command))
            .is_err()
        {
            store.abandon_browse();
            store.feedback = Some(tr!("The session has ended").into());
            return false;
        }
        true
    }

    /// A left History tab does not come back.
    #[cfg(bevy_shell)]
    pub(crate) fn store_leave_history(&self) {
        let store = &mut lock(&self.mailbox).store;
        if store.page == oteryn_client_ui::store::StorePage::History {
            store.page = oteryn_client_ui::store::StorePage::Catalogue;
        }
    }

    pub fn store_category(&self, key: &str) -> bool {
        let mut mailbox = lock(&self.mailbox);
        let Some(command) = oteryn_client_ui::store::select_category(&mut mailbox.store, key)
        else {
            return false;
        };
        if self
            .commands
            .send(PlayCommand::ServerMechanic(command))
            .is_err()
        {
            mailbox.store.pending = false;
            mailbox.store.feedback = Some("The session has ended".into());
            return false;
        }
        true
    }

    pub fn store_request(&self, command_type: u32, payload: Vec<u8>) {
        let mut mailbox = lock(&self.mailbox);
        if matches!(command_type, 6187 | 6188) && !mailbox.store.token_supported {
            return;
        }
        let Some(command) = oteryn_client_ui::store::command(command_type, payload) else {
            return;
        };
        let requested = if matches!(command_type, 6187 | 6188) {
            oteryn_client_ui::store_cosmetic_tokens::request(
                &mut mailbox.store,
                command_type,
                command.payload,
            )
        } else {
            oteryn_client_ui::store::request(&mut mailbox.store, command)
        };
        if requested.is_some() && command_type == 6187 {
            mailbox.store.token_balance_refresh = false;
        }
        if let Some(command) = requested {
            let opening = (command.command_type
                == oteryn_client_runtime::cui3::store::COMMAND_TYPE_STORE_INBOX_CLAIM)
                .then(|| {
                    crate::play::feature_0199_cyclopedia_character::input::Window::Inbox
                        .opening(&mailbox)
                })
                .flatten();
            if self
                .commands
                .send(PlayCommand::ServerMechanic(command))
                .is_ok()
            {
                mailbox.store_inbox_request_opening = opening;
            } else {
                mailbox.store.pending = false;
                mailbox.store.feedback = Some(tr!("The session has ended").into());
            }
        }
    }

    #[cfg(bevy_shell)]
    pub(crate) fn store_inbox_refresh(&self) {
        self.store_inbox_refresh_locked(&mut lock(&self.mailbox));
    }

    pub(in crate::play) fn store_inbox_refresh_locked(
        &self,
        mailbox: &mut crate::play::mailbox::Mailbox,
    ) {
        if !mailbox.store.selected
            || mailbox.store.pending
            || mailbox.scope_pending
            || mailbox.scope_initialize
            || mailbox.activity_reset_commands
        {
            mailbox.store_inbox_query_queued = true;
            return;
        }
        mailbox.store_inbox_query_queued = false;
        self.store_inbox_query_locked(mailbox, None);
    }

    #[cfg(bevy_shell)]
    pub(crate) fn store_inbox_claim(&self, revision: u64, index: usize) {
        use oteryn_client_runtime::cui3::store as wire;

        let mut mailbox = lock(&self.mailbox);
        if mailbox.store_inbox_list_revision != revision
            || !mailbox.cyclopedia_character.inbox_items.open
            || mailbox.cyclopedia_character.target.is_some()
            || mailbox.world_input_blocked()
            || mailbox.scope_initialize
            || mailbox.activity_reset_commands
            || mailbox.store.inbox.claims_require_channel
        {
            return;
        }
        if let Some(entry) = mailbox.store.inbox.entries.get(index)
            && let Ok(payload) = wire::encode_inbox_claim_request(&wire::StoreInboxClaimRequest {
                fulfilment_unit_id: entry.claim_key(),
            })
            && let Some(command) =
                oteryn_client_ui::store::command(wire::COMMAND_TYPE_STORE_INBOX_CLAIM, payload)
        {
            self.send_inbox_request(&mut mailbox, command);
        }
    }

    #[cfg(bevy_shell)]
    pub(crate) fn store_inbox_next_claim_page(&self) {
        let mut mailbox = lock(&self.mailbox);
        if let Some(after) = mailbox.store.inbox.next {
            self.store_inbox_query_locked(&mut mailbox, Some(after));
        }
    }

    fn store_inbox_query_locked(
        &self,
        mailbox: &mut crate::play::mailbox::Mailbox,
        after: Option<[u8; 16]>,
    ) {
        use oteryn_client_runtime::cui3::store::{
            COMMAND_TYPE_STORE_INBOX_CLAIM, encode_inbox_query,
        };
        let Some(command) = oteryn_client_ui::store::command(
            COMMAND_TYPE_STORE_INBOX_CLAIM,
            encode_inbox_query(after),
        ) else {
            return;
        };
        self.send_inbox_request(mailbox, command);
    }

    #[cfg(bevy_shell)]
    pub(crate) fn store_inbox_place_lamp(&self) {
        use oteryn_client_runtime::world_interaction::world_object as wire;
        let mut mailbox = lock(&self.mailbox);
        let Some(definition) = mailbox.store.inbox.lamp_definition else {
            return;
        };
        let Ok(payload) = wire::encode_item_use_intent(&wire::UseIntent {
            target: wire::UseTarget::ItemByDefinition(definition),
            use_with: None,
            use_with_map_item: None,
            use_with_position: None,
        }) else {
            return;
        };
        self.send_inbox_request(
            &mut mailbox,
            oteryn_client_runtime::server_mechanic::ServerMechanicCommand {
                capability: wire::CAPABILITY_ITEM_USE_V1,
                command_type: wire::COMMAND_TYPE_USE_INTENT,
                payload,
            },
        );
    }

    fn send_inbox_request(
        &self,
        mailbox: &mut crate::play::mailbox::Mailbox,
        command: oteryn_client_runtime::server_mechanic::ServerMechanicCommand,
    ) {
        let Some(command) = oteryn_client_ui::store::request(&mut mailbox.store, command) else {
            return;
        };
        if self
            .commands
            .send(PlayCommand::ServerMechanic(command))
            .is_ok()
        {
            mailbox.store_inbox_request_opening =
                crate::play::feature_0199_cyclopedia_character::input::Window::Inbox
                    .opening(mailbox);
        } else {
            mailbox.store.pending = false;
            mailbox.store.feedback = Some(tr!("The session has ended").into());
        }
    }

    pub fn store_payment(&self, tokens: bool) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if tokens && mailbox.store.token_supported && mailbox.store.cosmetic_tokens.is_none() {
            drop(mailbox);
            self.store_request(6187, Vec::new());
            return false;
        }
        oteryn_client_ui::store::choose_payment(&mut mailbox.store, tokens)
    }

    pub fn store_input(&self, events: &[oteryn_input_actions::NormalizedInputEvent]) -> bool {
        if !crate::input::store_key(events) {
            return false;
        }
        lock(&self.mailbox).store.open = true;
        true
    }
}

impl crate::play::PlayLink {
    pub fn coin_history(&self, next: bool) -> bool {
        let command = oteryn_client_ui::store::coin_history(&mut lock(&self.mailbox).store, next);
        command.is_some_and(|command| self.discovery_send(command))
    }
    pub fn coin_history_filter(&self, kind: &str, from: &str, until: &str) -> bool {
        oteryn_client_ui::store::coin_history_filter(
            &mut lock(&self.mailbox).store,
            kind,
            from,
            until,
        )
    }
}

#[cfg(any(test, bevy_shell))]
impl PlayLink {
    /// Called only after confirmation, with the exact displayed quote.
    pub fn store_confirm_purchase(
        &self,
        expected: &oteryn_client_runtime::cui3::store::StoreCataloguePage,
        name: &str,
        sex: &str,
        identity: &str,
    ) -> bool {
        let mut m = lock(&self.mailbox);
        if m.store.catalogue.as_ref() != Some(expected) || m.store.pending {
            return false;
        }
        super::view::native::customization(&mut m.store, name, sex, identity);
        let Some(command) = super::view::native::purchase(&mut m.store, 0, true) else {
            return false;
        };
        if self
            .commands
            .send(PlayCommand::ServerMechanic(command))
            .is_err()
        {
            m.store.pending = false;
            m.store.feedback =
                Some("The session has ended; retain the original request for retry".into());
            return false;
        }
        true
    }
}

#[cfg(bevy_shell)]
impl PlayLink {
    pub(crate) fn store_retry_purchase_bound(
        &self,
        expected: &oteryn_client_ui::store::StorePanel,
    ) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.activity_reset_commands
            || mailbox.world_input_blocked()
            || mailbox.server_modal.is_active()
            || self.commands.is_closed()
            || mailbox.store != *expected
            || !expected.open
            || !expected.selected
            || expected.pending
            || expected.gift.pending.is_some()
            || expected.gift.confirmed.is_some()
            || expected.hireling_modal_id.is_some()
            || expected.confirmed_purchase.is_none()
        {
            return false;
        }
        let mut prepared = expected.clone();
        prepared.purchase_confirmed = true;
        let Some(command) = oteryn_client_ui::store::purchase(&mut prepared) else {
            return false;
        };
        if self
            .commands
            .send(PlayCommand::ServerMechanic(command))
            .is_err()
        {
            return false;
        }
        mailbox.store = prepared;
        true
    }
}

#[path = "input/gift.rs"]
pub(in crate::play) mod gift;

#[cfg(all(test, bevy_shell))]
impl crate::play::Outbox {
    pub(crate) fn bevy_store_initialize(&self) {
        self.store_initialize(true, false);
        lock(&self.0).discovery.history.selected = true;
    }
    pub(crate) fn bevy_store_specialize(&self, tokens: bool, hireling_selection: bool) {
        self.store_initialize(true, hireling_selection);
        self.store_tokens_initialize(tokens);
    }
    pub(crate) fn bevy_store_cancel_activity(&self) {
        lock(&self.0).cancel_activity_requests();
    }
    pub(crate) fn bevy_store_home_initialize(&self) {
        self.bevy_store_initialize();
        self.store_extensions_initialize(true, false);
    }
    pub(crate) fn bevy_store_name_initialize(&self) {
        self.bevy_store_initialize();
        self.store_extensions_initialize(false, true);
    }
    pub(crate) fn bevy_store_paid_awaiting(&self) {
        lock(&self.0).store.paid_awaiting_delivery_supported = true;
    }
    pub(crate) fn bevy_store_refusal_reason(&self) {
        lock(&self.0).store.refusal_reason_supported = true;
    }
    pub(crate) fn bevy_store_modal_answered(
        &self,
        answer: oteryn_client_runtime::server_modal::Answer,
    ) {
        self.store_modal_answered(answer);
    }
    pub(crate) fn bevy_store_open_reply(
        &self,
        response: oteryn_client_runtime::server_mechanic::ServerMechanicResponse,
    ) {
        STORE_OPEN_REPLY.with(|reply| *reply.borrow_mut() = Some(response));
    }
    pub(crate) fn bevy_store_reply(
        &self,
        response: &oteryn_client_runtime::server_mechanic::ServerMechanicResponse,
    ) {
        self.store_result(response);
    }
    pub(crate) fn bevy_purchase_history_reply(
        &self,
        response: &oteryn_client_runtime::server_mechanic::ServerMechanicResponse,
    ) {
        oteryn_client_ui::purchase_history::protocol::apply_result(
            &mut lock(&self.0).discovery.history,
            response,
        );
    }
}
