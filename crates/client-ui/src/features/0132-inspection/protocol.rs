#[path = "protocol/catalogue.rs"]
mod catalogue_queries;
use super::*;
use oteryn_client_runtime::server_mechanic::{
    CommandStatus, ServerMechanicCommand, ServerMechanicResponse,
};
pub fn request(panel: &mut Panel, request: Request) -> Option<ServerMechanicCommand> {
    if !panel.selected || panel.pending {
        return None;
    }
    let command = encode_command(request)?;
    if matches!(request, Request::Permission { action: 6, .. }) {
        panel.permission_requests = None;
    }
    // An item that is asked again stays on show until the answer.
    if panel.last_request != Some(request) || !matches!(request, Request::Item(_)) {
        panel.reply = None;
        panel.player_description = None;
    }
    panel.last_request = Some(request);
    panel.pending = true;
    panel.feedback = tr!("Waiting for the server").into();
    Some(command)
}
/// An item for the equipment tracker, while the panel goes on to show what it shows.
pub fn request_aside(panel: &Panel, request: Request) -> Option<ServerMechanicCommand> {
    if !panel.selected || panel.pending {
        return None;
    }
    encode_command(request)
}
fn encode_command(request: Request) -> Option<ServerMechanicCommand> {
    let payload = encode_request(request).ok()?;
    Some(ServerMechanicCommand {
        capability: 132,
        command_type: 153,
        payload,
    })
}
pub fn request_equipment(panel: &mut Panel) -> Option<ServerMechanicCommand> {
    if !panel.catalogue_open || !panel.selected || panel.pending {
        return None;
    }
    let id = panel
        .catalogue
        .keys()
        .find(|id| !panel.equipment_details.contains_key(id))
        .copied()?;
    let command = encode_command(Request::Catalogue(id))?;
    panel.equipment_details.insert(id, None);
    panel.equipment_pending = Some(id);
    panel.pending = true;
    Some(command)
}
pub fn request_page(panel: &mut Panel, next: bool) -> Option<ServerMechanicCommand> {
    if !panel.selected || panel.pending {
        return None;
    }
    let after = if next {
        let previous = panel.catalogue_query?;
        if previous.search() != panel.search || previous.category() != panel.category {
            panel.feedback = "Refresh the catalogue after changing filters".into();
            return None;
        }
        panel.catalogue_page.as_ref()?.next?
    } else {
        0
    };
    let Ok(query) = catalogue::PageQuery::new(after, &panel.search, &panel.category) else {
        panel.feedback = "Use a name of at most 48 bytes and category of at most 32 bytes".into();
        return None;
    };
    request(panel, Request::CataloguePage(query))
}
pub fn request_sources(panel: &mut Panel, next: bool) -> Option<ServerMechanicCommand> {
    if !panel.selected || panel.pending {
        return None;
    }
    let Some(definition) = panel
        .catalogue_definition
        .parse::<u32>()
        .ok()
        .filter(|id| panel.catalogue.contains_key(id))
    else {
        panel.feedback = "Select a catalogue item".into();
        return None;
    };
    let after = if next {
        if panel.catalogue_source_definition != definition {
            return None;
        }
        panel.catalogue_source_next?
    } else {
        0
    };
    request(panel, Request::CatalogueSources { definition, after })
}
fn accept_sources(panel: &mut Panel, definition: u32, after: u32, reply: &Reply) -> bool {
    let Some(page) = &reply.catalogue else {
        panel.feedback = "Invalid item source reply".into();
        return false;
    };
    let [item] = reply.items.as_slice() else {
        panel.feedback = "Invalid item source reply".into();
        return false;
    };
    if item.definition_ref != definition
        || !page.categories.is_empty()
        || page.next.is_some_and(|next| next <= after)
        || item.attributes.len() > catalogue::SOURCES_PER_PAGE
        || item
            .attributes
            .iter()
            .any(|(label, _)| label != "Dropped by")
    {
        panel.feedback = "Invalid item source reply".into();
        return false;
    }
    panel.catalogue_sources = item
        .attributes
        .iter()
        .map(|(_, name)| name.clone())
        .collect();
    panel.catalogue_source_next = page.next;
    panel.catalogue_source_definition = definition;
    true
}
pub fn apply_result(panel: &mut Panel, response: &ServerMechanicResponse) {
    if !panel.pending {
        return;
    }
    panel.pending = false;
    if let Some(id) = panel.equipment_pending.take() {
        if matches!(
            response.status,
            CommandStatus::Accepted | CommandStatus::DuplicateReplay
        ) && let Ok(reply) = decode_reply(&response.payload)
            && reply.status == 1
            && let [item] = reply.items.as_slice()
            && item.definition_ref == id
        {
            panel.equipment_details.insert(id, Some(item.clone()));
        } else {
            panel.feedback = "Equipment details unavailable. Browse again to retry.".into();
        }
        return;
    }
    if matches!(
        response.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) && let Ok((mut reply, description)) = decode_player_reply(&response.payload)
    {
        if description.is_some() && !matches!(panel.last_request, Some(Request::Player(_))) {
            panel.feedback = "Unexpected player description".into();
            return;
        }
        if reply.catalogue.is_some()
            && !matches!(
                panel.last_request,
                Some(Request::CataloguePage(_) | Request::CatalogueSources { .. })
            )
        {
            panel.feedback = "Unexpected catalogue reply".into();
            return;
        }
        if reply.status == 1
            && let Some(Request::CataloguePage(query)) = panel.last_request
        {
            let Some(page) = &reply.catalogue else {
                panel.feedback = "Catalogue browsing unavailable on this server".into();
                return;
            };
            if page.next.is_some_and(|next| next <= query.after())
                || reply.items.iter().any(|item| {
                    item.definition_ref <= query.after()
                        || page.next.is_some_and(|next| item.definition_ref > next)
                })
            {
                panel.feedback = "Invalid catalogue continuation".into();
                return;
            }
            panel.catalogue.clear();
            panel.catalogue_query_categories.clear();
            panel.catalogue_items_query = None;
            panel.catalogue_next = None;
            panel.catalogue_drop_next = None;
            panel.catalogue_market = None;
            panel.catalogue_loaded = true;
            panel.clear_sources();
            panel.catalogue_query = Some(query);
            for item in &reply.items {
                panel.catalogue.insert(item.definition_ref, item.clone());
            }
            for category in &page.categories {
                if panel.catalogue_categories.len() < catalogue::MAX_CATEGORIES {
                    panel.catalogue_categories.insert(category.clone());
                }
            }
            if !panel
                .catalogue_definition
                .parse::<u32>()
                .ok()
                .is_some_and(|id| panel.catalogue.contains_key(&id))
            {
                panel.catalogue_definition = reply
                    .items
                    .first()
                    .map_or_else(String::new, |item| item.definition_ref.to_string());
            }
            panel.catalogue_page = Some(page.clone());
        }
        if reply.status == 1
            && let Some(Request::CatalogueSources { definition, after }) = panel.last_request
            && !accept_sources(panel, definition, after, &reply)
        {
            return;
        }
        if reply.status == 1 && matches!(panel.last_request, Some(Request::Catalogue(_))) {
            panel.clear_sources();
        }
        if reply.status == 1
            && let Err(message) = catalogue_queries::apply(panel, &mut reply)
        {
            panel.feedback = message.into();
            return;
        }
        if reply.status == 8 {
            if matches!(
                panel.last_request,
                Some(Request::Permission { action: 6, .. })
            ) {
                panel.permission_requests = Some(reply.requests.clone());
            } else if let Some(Request::Permission {
                action: action @ (2 | 3 | 7 | 8),
                target: Some(target),
            }) = panel.last_request
            {
                if matches!(action, 2 | 3)
                    && let Some(requests) = &mut panel.permission_requests
                {
                    requests.retain(|requester| *requester != target);
                }
                if action == 7 && panel.confirmed_grants.contains(&target) {
                    panel.wheel_grants.insert(target);
                } else {
                    panel.wheel_grants.remove(&target);
                    if action == 2 {
                        panel.confirmed_grants.insert(target);
                    } else if action == 3 {
                        panel.confirmed_grants.remove(&target);
                    }
                }
            }
        }
        panel.feedback = match reply.status {
            1 => tr!("Inspection received"),
            2 => tr!("Unavailable"),
            3 => tr!("Not visible"),
            4 => tr!("Too far away"),
            5 => tr!("Please wait before inspecting again"),
            6 => tr!("Permission denied"),
            7 => tr!("Permission requested"),
            8 => tr!("Permission updated"),
            _ => tr!("Unknown inspection status"),
        }
        .into();
        panel.player_description = description;
        panel.reply = Some(reply);
        return;
    }
    panel.feedback = tr!("Inspection refused or invalid reply; try again").into();
}
