//! Focus follows an accepted delivery shortcut while its originating window stays active.
use super::{MarketPanel, shortcut_book};
use crate::bevy_shell::ui::window_layout::{WindowLayer, WindowStack};
use bevy::{ecs::system::SystemParam, prelude::*};

#[derive(Resource, Default)]
pub(in crate::bevy_shell::game_ui) struct ShortcutFocus(Option<Request>);

struct Request {
    generation: u64,
    window: Option<&'static str>,
    focus: Option<Entity>,
    previous_book: Option<(u32, u64)>,
    market_was_open: bool,
    stale: bool,
}

pub(super) enum Reply {
    Focus,
    KeepMarketClosed((u32, u64)),
}

#[derive(SystemParam)]
pub(in crate::bevy_shell::game_ui) struct Navigation<'w, 's> {
    request: Option<ResMut<'w, ShortcutFocus>>,
    stack: Option<Res<'w, WindowStack>>,
    layers: Query<'w, 's, &'static WindowLayer>,
    parents: Query<'w, 's, &'static ChildOf>,
}

impl Navigation<'_, '_> {
    fn window_of(&self, entity: Entity) -> Option<&'static str> {
        std::iter::once(entity)
            .chain(self.parents.iter_ancestors(entity))
            .find_map(|entity| self.layers.get(entity).ok().map(|layer| layer.0))
    }

    fn front(&self) -> Option<&'static str> {
        self.stack
            .as_ref()?
            .front()
            .and_then(|entity| self.window_of(entity))
    }

    pub(in crate::bevy_shell::game_ui) fn requested(
        &mut self,
        generation: u64,
        row: Entity,
        focus: Option<Entity>,
        market: &MarketPanel,
    ) {
        let request = Request {
            generation,
            window: self.front().or_else(|| self.window_of(row)),
            focus,
            previous_book: market.details.shortcut_book,
            market_was_open: market.open,
            stale: false,
        };
        if let Some(slot) = &mut self.request {
            slot.0 = Some(request);
        }
    }

    pub(super) fn resolve(
        &mut self,
        generation: u64,
        focus: Option<Entity>,
        panel: &MarketPanel,
    ) -> Option<Reply> {
        self.request.as_ref()?.0.as_ref()?;
        let front = self.front();
        let focused_window = focus.and_then(|entity| self.window_of(entity));
        let slot = &mut self.request.as_mut()?.0;
        if slot.as_ref()?.generation != generation {
            *slot = None;
            return None;
        }
        let request = slot.as_mut()?;
        request.stale |= front.is_some() && front != request.window
            || focus.is_some() && focus != request.focus && focused_window != request.window;
        // Leaving Weekly or closing Task Board cancels the shortcut in the mailbox.
        if panel.details.open_book_on_reply {
            return None;
        }
        let request = slot.take()?;
        let book = panel.details.shortcut_book?;
        if Some(book) == request.previous_book
            || book.1 != panel.details.open_revision
            || shortcut_book(panel).is_none()
        {
            return None;
        }
        if !request.stale {
            Some(Reply::Focus)
        } else {
            (!request.market_was_open).then_some(Reply::KeepMarketClosed(book))
        }
    }
}
