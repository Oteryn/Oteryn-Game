//! Core part of `gameplay_transport::npc_command::grizzly_shop`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

use super::*;

impl NpcConversations {
    pub fn refresh_grizzly_shop_context(
        &self,
        session: GameSessionId,
        points: Option<i64>,
        items: std::collections::BTreeSet<String>,
    ) {
        if let Ok(mut sessions) = self.sessions.lock() {
            let state = sessions.entry(session).or_default();
            state.grizzly_shop_points = points;
            state.grizzly_shop_items = items;
        }
    }

    pub fn open_window(
        &self,
        chat: &ChatRuntime,
        runtime: &ChannelRuntimeV1,
        session: GameSessionId,
        npc: EntityRef,
        items: Option<&ItemDefinitionIndex>,
        selection: TradeWindowSelection,
    ) -> Option<NpcTradeWindow> {
        let (book, items) = (chat.npc_talk()?, items?);
        let visible = runtime.visible_players_and_npcs();
        let placed = visible.npcs.iter().find(|placed| {
            placed.actor.placement_identity() == npc.identity && placed.generation == npc.generation
        })?;
        let key = runtime.npc_key(placed.actor)?;
        let entry = book.get(key)?;
        if self.shop_open(key).is_err() {
            return self.close_window(session, None);
        }
        let mut sessions = self.sessions.lock().ok()?;
        let state = sessions.get_mut(&session)?;
        let eligible: Vec<_> = entry
            .offers()
            .iter()
            .filter(|offer| {
                if !oteryn_gameplay_world_change::seasonal::offers::required_event(
                    key,
                    &offer.item.key,
                )
                .is_ok_and(|required| {
                    required.is_none_or(|event| runtime.seasonal_event_active(event))
                }) {
                    return false;
                }
                crate::content::npc_catalogue::grizzly_shop::visible(
                    key,
                    offer,
                    state.grizzly_shop_points,
                ) && super::quest_shop::visible(key, offer, &state.quest_shop_offers)
                    && (key != crate::content::npc_catalogue::grizzly_shop::NPC
                        || state.grizzly_shop_items.contains(&offer.item.key))
                    && !matches!(
                        selection,
                        TradeWindowSelection::Mordecai(category)
                            if !category.includes(&offer.item.key)
                    )
            })
            .cloned()
            .collect();
        let (shown, sources): (Vec<_>, Vec<_>) = projected(&eligible, items)
            .map(|(shown, source)| (shown, source.clone()))
            .unzip();
        if shown.is_empty() && matches!(selection, TradeWindowSelection::Ordinary) {
            let previous = state.window.take();
            state.window_offers.clear();
            return previous.map(|_| NpcTradeWindow::default());
        }
        if key == super::hive_shared::NPC {
            state.quest_dialogue.restart_topic();
        }
        state.window = Some((npc, selection));
        key.clone_into(&mut state.window_npc_key);
        state.window_offers = sources;
        Some(NpcTradeWindow {
            details: Vec::new(),
            open: Some((npc, book.catalogue_revision())),
            offers: shown,
        })
    }
}
