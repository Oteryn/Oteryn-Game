use super::*;

impl PlayLink {
    #[cfg(bevy_shell)]
    pub fn cyclopedia_badge_filter(&self, filter: BadgeFilter) {
        lock(&self.mailbox).cyclopedia_character.badge_filter = filter;
    }

    /// True when the intent was sent, queued, or covered by a matching request.
    pub fn cyclopedia_character_request(&self, intent: Intent) -> bool {
        let mut mailbox = lock(&self.mailbox);
        submit(&mut mailbox, &self.commands, intent)
    }
    #[cfg(bevy_shell)]
    pub fn outfit_gallery_request(&self, intent: Intent) {
        submit_from(
            &mut lock(&self.mailbox),
            &self.commands,
            intent,
            Window::Outfit,
        );
    }

    #[cfg(bevy_shell)]
    pub fn outfit_gallery(&self) -> (oteryn_client_ui::cyclopedia_character::Gallery, Option<u64>) {
        let mailbox = lock(&self.mailbox);
        let opening = Window::Outfit.opening(&mailbox).map(|opening| opening.id);
        (mailbox.cyclopedia_character.gallery.clone(), opening)
    }

    #[cfg(bevy_shell)]
    pub fn outfit_gallery_page(
        &self,
        displayed_opening: u64,
        displayed: &oteryn_client_ui::cyclopedia_character::Gallery,
        intent: Intent,
    ) {
        use oteryn_client_runtime::cyclopedia_character::gallery::PAGE_SIZE;

        let mut mailbox = lock(&self.mailbox);
        let live = &mailbox.cyclopedia_character;
        let Some(opening) = Window::Outfit.opening(&mailbox) else {
            return;
        };
        let Some(page) = displayed.page.as_ref() else {
            return;
        };
        if mailbox.world_input_blocked()
            || mailbox.scope_initialize
            || mailbox.activity_reset_commands
            || opening.id != displayed_opening
            || live.gallery.owned_selected != displayed.owned_selected
            || live.gallery.outfit_source != displayed.outfit_source
            || live
                .gallery
                .page
                .as_ref()
                .is_none_or(|current| current.offset != page.offset)
            || (intent == Intent::GalleryNext
                && usize::from(page.offset) + PAGE_SIZE >= usize::from(page.total))
        {
            return;
        }
        let Some(prepared) = PreparedRequest::character(live, intent) else {
            return;
        };
        if mailbox.cyclopedia_active.as_ref().is_some_and(|active| {
            active.entry.context.opening == Some(opening)
                && active.entry.prepared.command() == prepared.command()
        }) {
            return;
        }
        submit_request(
            &mut mailbox,
            &self.commands,
            Kind::OutfitGalleryPage(discriminant(&intent)),
            Some(opening),
            prepared,
        );
    }

    #[cfg(bevy_shell)]
    pub fn catalogue_character_request(&self, intent: Intent) -> bool {
        submit_from(
            &mut lock(&self.mailbox),
            &self.commands,
            intent,
            Window::Catalogue,
        )
    }

    #[cfg(bevy_shell)]
    pub fn market_character_request(&self, intent: Intent) -> bool {
        submit_from(
            &mut lock(&self.mailbox),
            &self.commands,
            intent,
            Window::Market,
        )
    }

    /// Whether the Adventurer's Blessing protects the character now. The server tells it only when
    /// asked and the blessing ends at level 21, so a lower level asks again every minute.
    #[cfg(bevy_shell)]
    pub fn adventurers_blessing(&self) -> bool {
        const AGAIN: std::time::Duration = std::time::Duration::from_secs(60);
        let mut mailbox = lock(&self.mailbox);
        let level = mailbox
            .skill_progress
            .complete
            .as_ref()
            .map(|complete| complete.level)
            .or(mailbox.hud_resource.level);
        let Some(level) = level.filter(|level| *level <= 20) else {
            return false;
        };
        let panel = &mailbox.cyclopedia_character;
        let due = panel
            .protection
            .asked
            .is_none_or(|(asked, at)| asked != level || at.elapsed() >= AGAIN);
        if due
            && panel.selected
            && !panel.open
            && !panel.blessings.open
            && mailbox.cyclopedia_active.is_none()
            && mailbox.cyclopedia_requests.is_empty()
        {
            mailbox.cyclopedia_character.protection.asked =
                Some((level, std::time::Instant::now()));
            submit(&mut mailbox, &self.commands, Intent::Protection);
        }
        mailbox
            .cyclopedia_character
            .protection
            .forecast
            .is_some_and(|forecast| forecast.adventurer && forecast.level == level)
    }

    pub fn blessings_set_open(&self, open: bool) {
        let mut mailbox = lock(&self.mailbox);
        if open && !mailbox.cyclopedia_character.blessings.open {
            mailbox.cyclopedia_openings.begin(Window::Blessings);
        }
        mailbox.cyclopedia_character.blessings.open = open;
    }

    pub fn cyclopedia_character_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if oteryn_client_ui::cyclopedia_character::blessings_key(events) {
            self.blessings_set_open(true);
            self.blessings_request();
            return true;
        }
        if !oteryn_client_ui::cyclopedia_character::open_key(events) {
            return false;
        }
        let mut mailbox = lock(&self.mailbox);
        if !mailbox.cyclopedia_character.open {
            mailbox.cyclopedia_openings.begin(Window::Character);
            mailbox.cyclopedia_character.open = true;
            #[cfg(bevy_shell)]
            if mailbox.shared_frontend
                && (mailbox.cyclopedia_character.selected
                    || mailbox.scope_initialize
                    || mailbox.scope_pending)
            {
                let opening = Window::Character.opening(&mailbox);
                let intent = Intent::SelectTab(CharacterTab::GeneralStats);
                mailbox.cyclopedia_visible_tab =
                    Some(FeedbackTab::Character(CharacterTab::GeneralStats));
                if enqueue_request(
                    &mut mailbox,
                    &self.commands,
                    intent.into(),
                    opening,
                    QueuedRequest::FromCurrentCapabilities(intent),
                ) {
                    mailbox.cyclopedia_openings.initial_read = opening;
                    mailbox.drain_panel_reads();
                }
            }
        }
        true
    }
    #[cfg(bevy_shell)]
    pub fn cyclopedia_project_initial_read(&self, intent: Intent) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if let Some(opening) = mailbox.cyclopedia_openings.initial_read.take()
            && opening.is_current(&mailbox)
            && intent == Intent::SelectTab(CharacterTab::GeneralStats)
        {
            return true;
        }
        submit(&mut mailbox, &self.commands, intent)
    }

    /// Open the remote custody summary and request the buyer's Store claim entries.
    pub fn store_inbox_set_open(&self, open: bool) {
        let mut mailbox = lock(&self.mailbox);
        if open && !mailbox.cyclopedia_character.inbox_items.open {
            mailbox.cyclopedia_openings.begin(Window::Inbox);
        }
        let panel = &mut mailbox.cyclopedia_character;
        panel.inbox_items.open = open;
        if !open {
            mailbox
                .cyclopedia_requests
                .retain(|entry| !matches!(entry.context.kind, Kind::StoreInbox(_)));
            mailbox.store_inbox_query_queued = false;
            return;
        }
        panel.inbox_items.page = None;
        panel.inbox_items.refused_request = None;
        panel.inbox_items.filtered_unavailable = false;
        submit_inbox(&mut mailbox, &self.commands, Intent::Items, None);
        #[cfg(bevy_shell)]
        {
            mailbox.store_inbox_list_revision = mailbox.store_inbox_list_revision.wrapping_add(1);
        }
        mailbox.store.inbox = Default::default();
        mailbox.store.inbox_page_cursor = None;
        self.store_inbox_refresh_locked(&mut mailbox);
    }

    pub(in crate::play) fn pump_store_inbox_refresh(&self) {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.store_inbox_query_queued
            && mailbox.store.selected
            && !mailbox.store.pending
            && !mailbox.scope_pending
            && !mailbox.scope_initialize
            && !mailbox.activity_reset_commands
        {
            mailbox.store_inbox_query_queued = false;
            if mailbox.cyclopedia_character.inbox_items.open {
                self.store_inbox_refresh_locked(&mut mailbox);
            }
        }
    }
}

impl PlayLink {
    pub fn cyclopedia_holdings_filter(&self, search: &str, location: Option<Location>) -> bool {
        self.submit_holdings(search, location, None)
    }

    #[cfg(bevy_shell)]
    pub fn cyclopedia_submit_holdings(
        &self,
        search: &str,
        location: Option<Location>,
        edit_generation: u64,
    ) -> bool {
        self.submit_holdings(search, location, Some(edit_generation))
    }

    fn submit_holdings(
        &self,
        search: &str,
        location: Option<Location>,
        edit_generation: Option<u64>,
    ) -> bool {
        use oteryn_client_runtime::cyclopedia_character::items::filtered::MAX_SEARCH_BYTES;

        let mut mailbox = lock(&self.mailbox);
        let opening = Window::Character.opening(&mailbox);
        mailbox.cyclopedia_character.items.search_too_long = search.len() > MAX_SEARCH_BYTES;
        let Some(prepared) = PreparedRequest::holdings(
            &mailbox.cyclopedia_character,
            search,
            location,
            edit_generation,
        ) else {
            return false;
        };
        submit_request(
            &mut mailbox,
            &self.commands,
            Kind::HoldingsFilter,
            opening,
            prepared,
        )
    }

    #[cfg(bevy_shell)]
    pub fn cyclopedia_page_request(&self, intent: Intent, displayed: &CyclopediaCharacterPanel) {
        use oteryn_client_ui::{combat_occurrences::Page, cyclopedia_character::AugmentIntent};

        let mut mailbox = lock(&self.mailbox);
        if displayed.target != mailbox.cyclopedia_character.target {
            return;
        }
        let Some(opening) = Window::Character.opening(&mailbox) else {
            return;
        };
        if matches!(intent, Intent::ItemsNext | Intent::ItemsPrevious) {
            let (search, location) = holdings_input(&mailbox);
            if search != displayed.items.search || location != displayed.items.location {
                return;
            }
        }
        if matches!(intent, Intent::GalleryNext | Intent::GalleryPrevious) {
            let source = mailbox
                .cyclopedia_requests
                .iter()
                .rev()
                .filter(|entry| entry.context.opening == Some(opening))
                .filter_map(|entry| entry.prepared.captured())
                .chain(
                    mailbox
                        .cyclopedia_active
                        .iter()
                        .filter(|active| active.entry.context.opening == Some(opening))
                        .map(|active| &active.entry.prepared),
                )
                .find_map(PreparedRequest::gallery_query)
                .map_or(
                    mailbox.cyclopedia_character.gallery.outfit_source,
                    |query| query.outfit_source,
                );
            if source != displayed.gallery.outfit_source {
                return;
            }
        }
        let Some(prepared) = PreparedRequest::character(displayed, intent) else {
            return;
        };
        if matches!(
            intent,
            Intent::ItemsNext
                | Intent::ItemsPrevious
                | Intent::GalleryNext
                | Intent::GalleryPrevious
                | Intent::HistoryPage { .. }
                | Intent::SpellAugments(AugmentIntent::Next | AugmentIntent::Previous)
                | Intent::KillCredits(Page::Next | Page::Previous)
        ) && mailbox
            .cyclopedia_active
            .as_ref()
            .is_some_and(|active| active.matches_page(opening, &prepared))
        {
            return;
        }
        submit_request(
            &mut mailbox,
            &self.commands,
            intent.into(),
            Some(opening),
            prepared,
        );
    }

    #[cfg(bevy_shell)]
    pub fn store_inbox_summary_request(
        &self,
        intent: Intent,
        displayed: Option<&CyclopediaCharacterPanel>,
    ) {
        submit_inbox(&mut lock(&self.mailbox), &self.commands, intent, displayed);
    }

    #[cfg(bevy_shell)]
    pub fn cyclopedia_visible_tab(&self, tab: FeedbackTab) {
        lock(&self.mailbox).cyclopedia_visible_tab = Some(tab);
    }

    #[cfg(bevy_shell)]
    pub fn cyclopedia_character_with_holdings_input(
        &self,
    ) -> (
        oteryn_client_ui::cyclopedia_character::CyclopediaCharacterPanel,
        (String, Option<Location>),
    ) {
        let mailbox = lock(&self.mailbox);
        (
            mailbox.cyclopedia_character.clone(),
            holdings_input(&mailbox),
        )
    }

    /// Whether a question of these windows is on its way or waits for its turn.
    #[cfg(bevy_shell)]
    pub fn cyclopedia_request_waiting(&self) -> bool {
        let mailbox = lock(&self.mailbox);
        !mailbox.cyclopedia_requests.is_empty()
            || mailbox.cyclopedia_active.is_some()
            || mailbox.cyclopedia_character.request_pending()
    }

    #[cfg(bevy_shell)]
    pub fn cyclopedia_holdings_input(&self) -> (String, Option<Location>) {
        holdings_input(&lock(&self.mailbox))
    }

    pub fn blessings_request(&self) {
        let mut mailbox = lock(&self.mailbox);
        if !mailbox.cyclopedia_character.blessings.pending
            && let Some(prepared) = PreparedRequest::blessings(&mailbox.cyclopedia_character)
        {
            let opening = Window::Blessings.opening(&mailbox);
            submit_request(
                &mut mailbox,
                &self.commands,
                Kind::Blessings,
                opening,
                prepared,
            );
        }
    }
}

#[cfg(bevy_shell)]
fn holdings_input(mailbox: &Mailbox) -> (String, Option<Location>) {
    let items = &mailbox.cyclopedia_character.items;
    let input = Window::Character.opening(mailbox).and_then(|opening| {
        mailbox
            .cyclopedia_requests
            .iter()
            .rev()
            .filter(|entry| {
                entry.context.kind == Kind::HoldingsFilter && entry.context.opening == Some(opening)
            })
            .filter_map(|entry| entry.prepared.captured())
            .chain(
                mailbox
                    .cyclopedia_active
                    .iter()
                    .filter(|active| {
                        active.entry.context.kind == Kind::HoldingsFilter
                            && active.entry.context.opening == Some(opening)
                    })
                    .map(|active| &active.entry.prepared),
            )
            .find_map(PreparedRequest::holdings_input)
    });
    let (search, location) = input.unwrap_or((&items.search, items.location));
    (search.to_owned(), location)
}
