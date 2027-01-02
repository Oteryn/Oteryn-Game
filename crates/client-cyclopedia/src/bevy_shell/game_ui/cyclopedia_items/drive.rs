//! What the tab asks the server for, one request at a time: the chosen list first, then the
//! details of the chosen item, then what fills the rest of the view.
use super::*;

pub(super) fn drive(
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    areas: Query<(&ComputedNode, &ScrollPosition)>,
    mut fields: Query<&mut EditableText>,
) {
    let Some(play) = owner
        .play
        .as_ref()
        .filter(|_| owner.phase == Phase::Playing)
    else {
        return;
    };
    let Some(view) = state.view else {
        return;
    };
    let link = &play.link;
    let panel = link.inspection_panel();
    if !panel.catalogue_open || play.view.gameplay_input_blocked(link) {
        return;
    }
    if !panel.selected {
        let notice = caption("The item catalogue is unavailable in this session");
        if state.notice != notice {
            state.notice = notice.into();
        }
        return;
    }
    if let Some(chosen) = &mut state.chosen
        && !chosen.priced
    {
        chosen.priced = link.market_query(oteryn_client_ui::market::details::Query::Statistics {
            definition: chosen.id,
        });
    }
    if panel.pending {
        return;
    }
    let state = &mut *state;
    traced(state, &panel);
    unlisted(state, &panel);
    let searched = state.want.search.clone();
    let busy = browse(state, &panel, link);
    // The field names the search whose rows are listed.
    if state.want.search != searched
        && let Ok(mut field) = fields.get_mut(view.search)
    {
        field.editor_mut().set_text(&state.want.search);
    }
    if busy || details(state, &panel, link) {
        return;
    }
    let current = loaded(&panel).is_some_and(|loaded| loaded == state.want);
    if current && !state.want.is_empty() {
        if state.filters != Filters::default() {
            link.request_equipment_details();
            if link.inspection_panel().pending {
                return;
            }
        }
        // Rows come in pages; the next one is due when the last row is in view. A page that just
        // came is not shown yet, so what was in view before does not count for it.
        if (state.at_end || state.rows.len() < 4)
            && panel.catalogue_next.is_some()
            && panel.catalogue_next == state.next
        {
            state.paging = std::mem::take(&mut state.at_end);
            link.item_catalogue_request(1);
            return;
        }
    }
    let end = areas.get(view.details).is_ok_and(|(node, scroll)| {
        let factor = node.inverse_scale_factor();
        (node.content_size().y - node.size().y) * factor <= scroll.0.y + 4.
    });
    if end
        && let Some(chosen) = &mut state.chosen
        && chosen.traced
        && let Some(after) = panel.catalogue_drop_next
        && panel.catalogue_definition.parse() == Ok(chosen.id)
    {
        chosen.drops_after = Some(after);
        link.item_catalogue_continue_drops(chosen.id, after);
    }
}

/// The list the client holds.
pub(super) fn loaded(panel: &Panel) -> Option<Want> {
    let query = panel.catalogue_items_query?;
    let catalogue::Query::Items { category, .. } = query else {
        return None;
    };
    let category = match usize::from(category).checked_sub(1) {
        None => String::new(),
        Some(index) => panel.catalogue_query_categories.get(index)?.clone(),
    };
    Some(Want {
        category,
        search: catalogue::search(query).ok()?.trim().into(),
    })
}

/// Says why the last request brought nothing.
fn refused(notice: &mut String, panel: &Panel) {
    if notice.is_empty() && panel.reply.as_ref().is_none_or(|reply| reply.status != 1) {
        notice.clone_from(&panel.feedback);
    }
}

/// Asks for the chosen category or search; true while that decides what follows.
fn browse(state: &mut State, panel: &Panel, link: &crate::play::PlayLink) -> bool {
    if panel.catalogue_query_categories.is_empty() {
        if state.asked_categories {
            refused(&mut state.notice, panel);
            return false;
        }
        state.asked_categories = true;
        link.item_catalogue_filter("", "");
        link.item_catalogue_request(0);
        return true;
    }
    let listed = loaded(panel);
    if state.want.is_empty() || listed.as_ref() == Some(&state.want) {
        // Back at the list whose next page a request in between took away.
        if let Some((list, next)) = state.left.take()
            && listed.as_ref() == Some(&list)
        {
            link.item_catalogue_restore(&list.search, &list.category, next);
        }
        return false;
    }
    if state.asked.as_ref() == Some(&state.want) {
        // Refused: the list stays as it was, and a new click asks again.
        refused(&mut state.notice, panel);
        state.want = listed.unwrap_or_default();
        state.asked = None;
        state.choose_first = false;
        let next = state.left.take().and_then(|(_, next)| next);
        let list = &state.want;
        link.item_catalogue_restore(&list.search, &list.category, next);
        return false;
    }
    state.asked = Some(state.want.clone());
    // A second request before the first one was answered leaves the same list behind, whose next
    // page the first one already took away.
    if state.left.as_ref().map(|(list, _)| list) != listed.as_ref() {
        state.left = listed.map(|list| (list, panel.catalogue_next));
    }
    link.item_catalogue_filter(&state.want.search, &state.want.category);
    link.item_catalogue_request(0);
    true
}

/// An item opened from another window is in no list yet: without details, its refusal is the
/// end. Read before the next request replaces the answer.
fn unlisted(state: &mut State, panel: &Panel) {
    let Some(chosen) = &mut state.chosen else {
        return;
    };
    if chosen.asked
        && chosen.item.is_none()
        && panel.last_request == Some(Request::Catalogue(chosen.id))
        && panel.reply.as_ref().is_none_or(|reply| reply.status != 1)
    {
        chosen.refused = Some(panel.feedback.clone());
        refused(&mut state.notice, panel);
    }
}

/// Asks for the statistics and the first drop sources of the chosen item.
fn details(state: &mut State, panel: &Panel, link: &crate::play::PlayLink) -> bool {
    let Some(chosen) = &mut state.chosen else {
        return false;
    };
    if let Some(item) = panel
        .inspected_items
        .iter()
        .find(|item| item.definition_ref == chosen.id)
        && chosen.item.as_ref() != Some(item)
    {
        chosen.item = Some(item.clone());
    }
    if !panel.catalogue.contains_key(&chosen.id) {
        return false;
    }
    if panel.catalogue_definition.parse() != Ok(chosen.id) {
        link.item_catalogue_select(chosen.id);
    }
    if chosen.item.is_none() {
        if chosen.asked {
            refused(&mut state.notice, panel);
            if chosen.refused.is_none() {
                chosen.refused = Some(panel.feedback.clone());
            }
            return false;
        }
        chosen.asked = true;
        link.item_catalogue_request(6);
        return true;
    }
    if !chosen.traced {
        chosen.traced = true;
        chosen.drops_after = Some(0);
        link.item_catalogue_request(7);
        return true;
    }
    false
}

/// Adds the creatures of an answered drop page.
fn traced(state: &mut State, panel: &Panel) {
    let Some(chosen) = &mut state.chosen else {
        return;
    };
    let Some(after) = chosen.drops_after.take() else {
        return;
    };
    let asked = Request::CatalogueQuery(catalogue::Query::Drops {
        reference: chosen.id,
        after,
    });
    if panel.last_request != Some(asked) {
        return;
    }
    if panel.reply.as_ref().is_none_or(|reply| reply.status != 1) {
        // Without this an item that is dropped would look like one that is not.
        refused(&mut state.notice, panel);
        return;
    }
    let sources = panel.catalogue.get(&chosen.id).and_then(|item| {
        item.attributes
            .iter()
            .find(|(key, _)| key == "Drop sources")
            .map(|(_, value)| value)
    });
    // Each line reads "Race 12: Dragon"; the number means nothing to a player.
    let names = sources
        .into_iter()
        .flat_map(|value| value.lines())
        .filter_map(|line| line.split_once(": "))
        .map(|(_, name)| name.to_owned());
    chosen.drops.extend(names);
}

#[cfg(test)]
#[test]
fn a_refused_item_from_another_window_stops_loading() -> Result<(), Box<dyn std::error::Error>> {
    let mut panel = Panel {
        selected: true,
        ..default()
    };
    let mut state = State {
        chosen: Some(Chosen {
            id: 7,
            asked: true,
            ..default()
        }),
        ..default()
    };
    oteryn_client_ui::inspection::request(&mut panel, Request::Catalogue(7)).ok_or("not sent")?;
    panel.pending = false;
    panel.feedback = "Refused".into();
    unlisted(&mut state, &panel);
    // The categories asked for next answer well and say nothing about the item.
    panel.last_request = None;
    unlisted(&mut state, &panel);
    let chosen = state.chosen.as_ref().ok_or("no item")?;
    assert_eq!(show::status(chosen), "Refused");
    assert_eq!(state.notice, "Refused");
    Ok(())
}
