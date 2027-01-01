use crate::play::feature_0115_mail::protocol::{accepted, uuid};
use oteryn_client_runtime::{
    character_info_panel as wire,
    raw_feature::{CommandStatus, FeatureCommand, GatedCommandResult},
};
use oteryn_client_ui::character_info::{Intent, Panel};

fn operation(panel: &Panel, intent: Intent) -> Result<wire::CharacterInfoOperation, String> {
    use wire::CharacterInfoOperation as Op;
    let page = || {
        let offset = if panel.fields[0].trim().is_empty() {
            0
        } else {
            panel.fields[0]
                .trim()
                .parse()
                .map_err(|_| tr!("Enter a valid page offset"))?
        };
        let limit = if panel.fields[1].trim().is_empty() {
            50
        } else {
            panel.fields[1]
                .trim()
                .parse()
                .map_err(|_| tr!("Enter a valid page size"))?
        };
        wire::PageRequest::new(offset, limit)
            .ok_or_else(|| tr!("Page size must be 1-50").to_owned())
    };
    let title = || {
        let id = panel.fields[3]
            .trim()
            .parse::<u8>()
            .map_err(|_| tr!("Enter a valid title ID"))?;
        if id == 0 {
            Ok(None)
        } else {
            wire::CharacterTitle::from_id(id)
                .map(Some)
                .ok_or_else(|| tr!("Unknown title ID").to_owned())
        }
    };
    let player = || {
        if panel.fields[2].trim().is_empty() {
            return Err(tr!("Choose a player from the list first").to_owned());
        }
        uuid(&panel.fields[2])
    };
    Ok(match intent {
        Intent::Query => Op::QuerySelf(page()?),
        Intent::Visible => Op::QueryVisible {
            character: player()?,
            page: page()?,
        },
        Intent::Look => Op::LookVisible {
            character: player()?,
        },
        Intent::Unlock => Op::Unlock(title()?.ok_or(tr!("Choose a title to unlock"))?),
        Intent::Select => Op::Select(title()?),
    })
}
pub(in crate::play) fn command(panel: &Panel, intent: Intent) -> Result<FeatureCommand, String> {
    operation(panel, intent).map(sent)
}
pub(super) fn sent(operation: wire::CharacterInfoOperation) -> FeatureCommand {
    FeatureCommand {
        capability: wire::CAPABILITY_CHARACTER_INFO_V1,
        kind: wire::COMMAND_TYPE_CHARACTER_INFO,
        payload: wire::encode_operation(operation),
    }
}
/// The read of the player's own titles, which come with every page.
pub(super) fn own_titles() -> Result<wire::CharacterInfoOperation, String> {
    wire::PageRequest::new(0, 1)
        .map(wire::CharacterInfoOperation::QuerySelf)
        .ok_or_else(|| tr!("Page size must be 1-50").to_owned())
}
pub(in crate::play) fn apply(
    panel: &mut Panel,
    command: &FeatureCommand,
    result: &GatedCommandResult,
) {
    if !panel.pending || panel.pending_kind != command.kind {
        return;
    }
    panel.pending = false;
    if std::mem::take(&mut panel.refreshing) {
        if accepted(result)
            && let Ok(operation) = own_titles()
        {
            oteryn_client_ui::character_info::apply_title_reply(panel, operation, &result.payload);
        }
        return;
    }
    if panel.title_refusal_selected
        && matches!(
            result.status,
            CommandStatus::Rejected | CommandStatus::DuplicateReplay
        )
        && matches!(command.payload.as_slice(), [3, id]
            if wire::decode_ineligible_title(&result.payload).is_some_and(|title| title.id() == *id))
    {
        panel.feedback = tr!("Locked or ineligible").into();
        return;
    }
    if !accepted(result) {
        let feedback = if result.payload == [wire::CharacterInfoRefusal::AuthorizationDenied as u8]
        {
            tr!("Permission denied")
        } else {
            tr!("The server refused the request")
        };
        panel.feedback = feedback.into();
        return;
    }
    // Draft fields cannot change while pending. Match the sent operation tag.
    let intent = match command.payload.first() {
        Some(0) => Intent::Query,
        Some(1) => Intent::Visible,
        Some(2) => Intent::Unlock,
        Some(3) => Intent::Select,
        Some(4) => Intent::Look,
        _ => {
            panel.feedback = tr!("Invalid request").into();
            return;
        }
    };
    // The titles are read without the fields.
    let operation = own_titles()
        .ok()
        .filter(|own| sent(*own).payload == command.payload)
        .or_else(|| operation(panel, intent).ok());
    let text = operation.and_then(|op| wire::result_text(op, &result.payload));
    if let Some(text) = text {
        if let Some(operation) = operation {
            oteryn_client_ui::character_info::apply_title_reply(panel, operation, &result.payload);
        }
        panel.summary = text;
        panel.feedback = tr!("Character information updated").into();
    } else {
        panel.feedback = tr!("Invalid character information reply").into();
    }
}

#[cfg(any(test, feature = "test-support"))]
#[path = "tests/e2e_n07a.rs"]
mod e2e_n07a;
#[cfg(any(test, feature = "test-support"))]
#[path = "tests/e2e_p12a.rs"]
mod e2e_p12a;
#[cfg(any(test, feature = "test-support"))]
#[path = "tests/e2e_p12c.rs"]
mod e2e_p12c;

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl crate::play::Outbox {
    /// Admits character information (97) for the Bevy titles window tests.
    pub fn bevy_character_info_selected(&self) {
        crate::play::mailbox::lock(&self.0)
            .properties
            .character_info
            .selected = true;
    }
}
