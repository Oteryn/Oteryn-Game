use super::{
    Arguments, DatabaseConfig, DurabilityRoot, Failure, OpsConfig, Outcome, event, uuid_text,
    uuid_v7,
};
use oteryn_game_server::node::offline_admin::{self, Committed, WorldAction, WorldRequest};
use oteryn_game_server::node::operator_files::MAX_OPERATOR_FILE_BYTES;
use oteryn_game_server::node::secure_file::{self, FileClass, FileError};
use rustix::fd::OwnedFd;
use std::path::Path;

pub(super) async fn dispatch(
    config: &OpsConfig,
    invoking: u32,
    arguments: Arguments,
    connect: impl AsyncFn(&DatabaseConfig) -> Result<DurabilityRoot, Failure>,
) -> Outcome {
    let receipt = execute(
        config,
        invoking,
        arguments,
        secure_file::open_state_directory,
        async |request| {
            // Connection failure cannot have issued the locally retained request.
            let root = connect(&config.database).await.map_err(|_| {
                Failure::Unavailable("ReadFailed: connecting to the durability owner".into())
            })?;
            offline_admin::submit(&root, request)
                .await
                .map_err(|failure| match failure {
                    offline_admin::Failure::NotIssued(reason) => {
                        Failure::Rejected(format!("NotIssued: {reason:?}"))
                    }
                    offline_admin::Failure::ReadFailed => {
                        Failure::Unavailable("ReadFailed: offline world state or receipt".into())
                    }
                    offline_admin::Failure::IssuedUnknown => Failure::Ambiguous(
                        "IssuedUnknown: use the same retained request to reconcile".into(),
                    ),
                })
        },
    )
    .await?;
    let json = serde_json::to_string(&receipt)
        .map_err(|_| Failure::Unavailable("Committed: could not encode the receipt".into()))?;
    event(&format!("Committed {json}"));
    Ok(())
}

async fn execute(
    config: &OpsConfig,
    invoking: u32,
    mut arguments: Arguments,
    open_state: impl FnOnce(&Path, u32) -> Result<OwnedFd, FileError>,
    submit: impl AsyncFn(&WorldRequest) -> Result<Committed, Failure>,
) -> Result<Committed, Failure> {
    let action = match arguments.words.as_slice() {
        [_, world, action]
            if world == "world"
                && matches!(action.as_str(), "maintenance-set" | "maintenance-clear") =>
        {
            WorldAction::Maintenance {
                enabled: action == "maintenance-set",
                expected_revision: arguments.take("expected-revision")?,
            }
        }
        [_, action] if action == "status" => WorldAction::Status,
        _ => {
            return Err(Failure::Usage(
                "offline world maintenance-set|maintenance-clear --expected-revision <revision> or offline status; both require --world <id> --reason <reason> --request <file>",
            ));
        }
    };
    let name = arguments.take("request")?;
    let mut request = WorldRequest {
        version: super::FILE_VERSION,
        operation_id: uuid_text(&uuid_v7().map_err(|_| Failure::Unavailable("randomness".into()))?),
        world_id: arguments.take("world")?,
        operator: config.database.username.clone(),
        reason: arguments.take("reason")?,
        action,
    };
    arguments.finish()?;
    if !request.is_valid() {
        return Err(Failure::Input("invalid offline world request".into()));
    }
    let state = open_state(&config.operator.state_directory, invoking)
        .map_err(|error| Failure::Input(format!("operator.state_directory: {error:?}")))?;
    let read = || {
        secure_file::read_in_owned_by_any(
            &state,
            &name,
            FileClass::Secret,
            &[invoking],
            MAX_OPERATOR_FILE_BYTES,
        )
    };
    match read() {
        Ok(bytes) => request = retained(&state, request, &bytes)?,
        Err(FileError::Missing) => {
            let bytes = serde_json::to_vec(&request)
                .map_err(|_| Failure::Input("encoding offline world request".into()))?;
            match secure_file::create_exclusive(&state, &name, None, &bytes) {
                Ok(()) => {}
                Err(FileError::Exists) => {
                    let bytes = read().map_err(|error| file_error(&name, error))?;
                    request = retained(&state, request, &bytes)?;
                }
                Err(error) => return Err(file_error(&name, error)),
            }
        }
        Err(error) => return Err(file_error(&name, error)),
    }
    submit(&request).await
}

fn retained(
    state: &OwnedFd,
    mut requested: WorldRequest,
    bytes: &[u8],
) -> Result<WorldRequest, Failure> {
    let retained: WorldRequest = serde_json::from_slice(bytes)
        .map_err(|_| Failure::Input("invalid retained offline request".into()))?;
    requested.operation_id.clone_from(&retained.operation_id);
    if requested != retained || !retained.is_valid() {
        return Err(Failure::Input(
            "inputs differ from retained offline request".into(),
        ));
    }
    // Another invocation may have opened the file just after publication.
    // The writer synced its contents before the rename. Sync the directory
    // before either invocation may issue the request.
    rustix::fs::fsync(state)
        .map_err(|_| Failure::Unavailable("syncing retained request directory".into()))?;
    Ok(retained)
}

fn file_error(name: &str, error: FileError) -> Failure {
    Failure::Input(format!("offline request {name}: {error:?}"))
}

#[cfg(test)]
mod tests;
