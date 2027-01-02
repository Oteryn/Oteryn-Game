//! The reads the open window starts itself, one at a time: the gold after each trade, the choices
//! made while an answer was on its way, and the next page of a list whose end comes into view.
use super::{
    state::{SIDES, busy},
    *,
};

/// With a hand filter, pages are read until this many rows fill the list.
const FULL: usize = 12;

pub fn drive(owner: NonSend<HostOwner>, mut state: ResMut<State>) {
    let (Some(key), Some(play)) = (state.key, &owner.play) else {
        return;
    };
    let panel = play.link.market_panel();
    if !panel.open
        || !panel.selected
        || owner.input_locked()
        || key.generation != owner.generation()
        || state.seen.as_ref() != Some(&panel)
        || play.link.market_shortcut_busy()
    {
        return;
    }
    let trading = panel.trade_pending();
    state.funds_due |= state.trading && !trading;
    state.trading = trading;
    if state.funds_due && !trading && !panel.funds_pending {
        state.funds_due = false;
        if play.link.market_refresh_funds() {
            return;
        }
        // No answer comes, so the old sum may not stay.
        state.changed = true;
    }
    if busy(&panel) {
        return;
    }
    if let Some(kind) = state.queued.take() {
        actions::perform(&owner, &mut state, Action { key, kind }, "");
        return;
    }
    if let Some(definition) = state.next.take() {
        play.link.market_open_catalogue_book(definition);
        return;
    }
    if let Some(filter) = state.want.take() {
        play.link
            .market_query(MarketQuery::Catalogue { filter, page: 0 });
        return;
    }
    if panel.view == MarketView::Browse {
        if next_page(&owner, &mut state, &panel, key) {
            return;
        }
        if let Some(definition) = panel
            .book_definition()
            .filter(|definition| state.details_tab || !state.names.contains_key(definition))
        {
            play.link.market_describe(definition);
        }
        return;
    }
    // Both tables show every offer, so the pages follow each other without a wait.
    let next = panel.page.saturating_add(1);
    // The last page the server serves (`market::encode_request`).
    let last = if panel.view == MarketView::Own {
        62
    } else {
        18
    };
    if panel.rows.len() == state::PAGE && next <= last && state.asked_personal != next {
        state.asked_personal = next;
        if play.link.market_next_personal_page() {
            return;
        }
    }
    let unknown = state
        .personal
        .iter()
        .filter(|row| SIDES.contains(&row.side))
        .map(|row| row.definition)
        .find(|definition| {
            !state.names.contains_key(definition) && !panel.described.contains_key(definition)
        });
    if let Some(definition) = unknown {
        play.link.market_describe(definition);
    }
}

fn next_page(owner: &HostOwner, state: &mut State, panel: &MarketPanel, key: Key) -> bool {
    let details = &panel.details;
    if std::mem::take(&mut state.more[1])
        && details.book_has_next
        && let Some(definition) = panel.book_definition()
        && state.asked_book != Some((definition, panel.page))
    {
        state.asked_book = Some((definition, panel.page));
        let kind = Kind::Book(1);
        return actions::perform(owner, state, Action { key, kind }, "");
    }
    let looked_up = details.items.iter().all(|ware| {
        panel.hand_positions.contains_key(&ware.definition)
            || panel.hand_failed.contains(&ware.definition)
    });
    let more = std::mem::take(&mut state.more[0]);
    if more {
        state.wanted = state.listed.len() + 1;
    }
    let more = if state.all_weapons {
        // A page without a weapon fills no row, so the next one follows it.
        let looked_up = looked_up || panel.hand_filter.is_none();
        looked_up && state.listed.len() < state.wanted.max(FULL)
    } else if panel.hand_filter.is_some() {
        looked_up && (more || state.listed.len() < FULL)
    } else {
        more
    };
    let asked = (details.filter.clone(), details.page);
    // A refused page is not asked for again until the filter changes.
    if more && details.has_next && state.asked_items.as_ref() != Some(&asked) {
        state.asked_items = Some(asked);
        let kind = Kind::Catalogue(1);
        return actions::perform(owner, state, Action { key, kind }, "");
    }
    false
}
