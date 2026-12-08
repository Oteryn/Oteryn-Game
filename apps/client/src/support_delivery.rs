//! Approved previews enter the same queue as other playable session commands.
use crate::combat_input::PlayCommand;
use oteryn_client_runtime::raw_feature::{CommandStatus, FeatureCommand, GatedCommandResult};
use oteryn_client_runtime::support_intake as wire;
use std::{
    io::{self, Read},
    path::{Path, PathBuf},
};

pub(crate) fn directory() -> Option<PathBuf> {
    crate::native_login::settings_path()
        .ok()?
        .parent()
        .map(Path::to_owned)
}
pub(crate) fn preview(text: &str) -> String {
    let reference = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!("Reference: {reference}\n{text}")
}
pub(crate) fn queue_support_at(
    commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
    directory: &Path,
) {
    for (name, kind) in [
        ("approved-crash.txt", wire::CRASH),
        ("approved-survey.txt", wire::SURVEY),
    ] {
        let path = directory.join(name);
        let Ok(text) = read(&path) else { continue };
        let Some(command) = oteryn_client_ui::support_intake::submission(kind, &text, true) else {
            continue;
        };
        let _ = commands.send(PlayCommand::SupportDelivery(command, path));
    }
}
fn read(path: &Path) -> io::Result<String> {
    let mut text = String::new();
    std::fs::File::open(path)?
        .take((wire::MAX_PREVIEW_BYTES + 1) as u64)
        .read_to_string(&mut text)?;
    if text.len() > wire::MAX_PREVIEW_BYTES {
        return Err(io::Error::other("Report is too large"));
    }
    Ok(text)
}
pub(crate) fn delivery_notice(
    path: &Path,
    command: &FeatureCommand,
    result: DeliveryResult,
) -> String {
    let subject = if command.kind == wire::CRASH {
        "Crash report"
    } else {
        "Survey"
    };
    match result {
        DeliveryResult::Reply(GatedCommandResult {
            status: CommandStatus::Accepted | CommandStatus::DuplicateReplay,
            payload,
            ..
        }) if payload == [1] => {
            if let Ok(approved) = wire::decode_submission(&command.payload)
                && read(path).is_ok_and(|current| current == approved)
                && std::fs::remove_file(path).is_err()
            {
                return format!("{subject} delivered. The client could not remove the local copy.");
            }
            format!("{subject} delivered.")
        }
        DeliveryResult::Reply(GatedCommandResult {
            status: CommandStatus::Rejected,
            ..
        }) => format!("{subject} was refused by the server. Saved for retry."),
        DeliveryResult::Reply(GatedCommandResult {
            status: CommandStatus::DuplicateOutcomeExpired,
            ..
        }) => format!("{subject} delivery receipt expired. Saved for retry."),
        DeliveryResult::Unavailable => {
            format!("{subject} delivery is unavailable in this session. Saved for retry.")
        }
        DeliveryResult::Reply(_) | DeliveryResult::Interrupted => {
            format!("{subject} delivery could not be confirmed. Saved for retry.")
        }
    }
}

pub(crate) enum DeliveryResult {
    Reply(GatedCommandResult),
    Unavailable,
    Interrupted,
}
