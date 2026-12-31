use oteryn_client_runtime::raw_feature::{
    CommandStatus, FeatureCommand, GatedCommandResult, house_wrap as wire,
};
use oteryn_client_ui::house_furniture_wrap::{Intent, Panel};

pub(in crate::play) fn command(panel: &Panel, intent: Intent) -> Result<FeatureCommand, String> {
    let page = panel
        .catalogue
        .as_ref()
        .map_or(0, |catalogue| catalogue.page);
    let payload = match intent {
        Intent::Refresh => {
            wire::encode_catalogue_query(page).ok_or(tr!("Invalid furniture page"))?
        }
        Intent::Previous => wire::encode_catalogue_query(page.saturating_sub(1))
            .ok_or(tr!("Invalid furniture page"))?,
        Intent::Next => {
            if !panel
                .catalogue
                .as_ref()
                .is_some_and(|catalogue| catalogue.more)
            {
                return Err(tr!("No more furniture").into());
            }
            wire::encode_catalogue_query(page.checked_add(1).ok_or(tr!("Invalid furniture page"))?)
                .ok_or(tr!("Invalid furniture page"))?
        }
        Intent::Apply => {
            let index = if let Some(clicked) = panel.clicked {
                panel.handles.iter().position(|handle| *handle == Some(clicked))
                    .ok_or(tr!("The clicked item is not on this furniture page. Change page or click it again"))?
            } else {
                panel
                    .choice
                    .trim()
                    .parse::<usize>()
                    .ok()
                    .and_then(|value| value.checked_sub(1))
                    .ok_or(tr!("Choose a furniture number from the list"))?
            };
            let request = panel
                .catalogue
                .as_ref()
                .and_then(|catalogue| catalogue.request(index))
                .ok_or(tr!("Refresh and choose furniture from the list"))?;
            if panel.handles_selected {
                let handle = panel.handles.get(index).copied().flatten().ok_or(tr!(
                    "This furniture has no current item handle. Refresh the list"
                ))?;
                request.encode_with_handle(handle)
            } else {
                request.encode()
            }
        }
    };
    Ok(FeatureCommand {
        capability: 207,
        kind: wire::COMMAND_WRAP,
        payload,
    })
}
pub(in crate::play) fn apply(
    panel: &mut Panel,
    command: &FeatureCommand,
    result: &GatedCommandResult,
) -> bool {
    if !panel.pending || panel.pending_payload != command.payload {
        return false;
    }
    panel.pending = false;
    panel.pending_payload.clear();
    let accepted = matches!(
        result.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    );
    if wire::decode_catalogue_query(&command.payload).is_some() && accepted {
        let decoded = if panel.handles_selected {
            wire::Catalogue::decode_with_handles(&result.payload)
        } else {
            wire::Catalogue::decode(&result.payload).map(|catalogue| (catalogue, Vec::new()))
        };
        if let Some((catalogue, handles)) = decoded
            && wire::decode_catalogue_query(&command.payload) == Some(catalogue.page)
        {
            panel.catalogue = Some(catalogue);
            panel.choice.clear();
            panel.handles = handles;
            panel.feedback = match panel.clicked {
                Some(clicked) if panel.handles.contains(&Some(clicked)) => {
                    tr!("Clicked furniture selected. Press Wrap / place to review")
                }
                Some(_) => tr!(
                    "The clicked item is not on this furniture page. Change page or click it again"
                ),
                None => tr!("Choose furniture from the list"),
            }
            .into();
        } else {
            panel.catalogue = None;
            panel.handles.clear();
            panel.feedback = tr!("Invalid furniture catalogue").into();
        }
        return false;
    }
    let mut committed = false;
    panel.feedback = match wire::Reply::decode(&result.payload) {
        Some(wire::Reply::Committed(revision))
            if accepted
                && (wire::Request::decode(&command.payload).is_some()
                    || wire::Request::decode_with_handle(&command.payload).is_some()) =>
        {
            committed = true;
            panel.direct = false;
            panel.catalogue = None;
            panel.handles.clear();
            lfmt!(
                "Furniture updated (revision {revision}). Refresh the list",
                revision = revision
            )
        }
        Some(wire::Reply::Refused(reason))
            if matches!(
                result.status,
                CommandStatus::Rejected | CommandStatus::DuplicateReplay
            ) =>
        {
            panel.catalogue = None;
            panel.handles.clear();
            refusal_feedback(reason).into()
        }
        None if result.status == CommandStatus::Rejected && result.payload.is_empty() => {
            panel.catalogue = None;
            panel.handles.clear();
            tr!("The server refused the request").into()
        }
        None if result.status == CommandStatus::DuplicateOutcomeExpired => {
            panel.catalogue = None;
            panel.handles.clear();
            tr!("The furniture result expired. Refresh the list to check what changed").into()
        }
        _ => tr!("Invalid furniture response").into(),
    };
    committed
}

fn refusal_feedback(reason: wire::Refusal) -> &'static str {
    match reason {
        wire::Refusal::NotInHouse => tr!("Enter your house first"),
        wire::Refusal::NoAccess => tr!("You cannot edit this house"),
        wire::Refusal::NotWrapable => tr!("This item cannot be wrapped or placed"),
        wire::Refusal::Stale => tr!("Furniture or house access changed. Refresh the list"),
        wire::Refusal::Blocked => {
            tr!("The placement is blocked. Move and refresh the list")
        }
        wire::Refusal::InventoryFull => tr!("Your backpack is full"),
    }
}

#[cfg(any(test, feature = "test-support"))]
#[path = "tests/e2e_i10.rs"]
mod e2e_i10;
