use super::*;
use offline_admin::{
    CharacterContext, LogoutRequest, RelocateRequest, SanctionProfile, SanctionRequest, TempleMap,
};
use oteryn_game_server::{
    character_recovery_fence::CharacterRecoveryStore,
    map::BundlePins,
    node::{
        StartupError,
        config::{MAX_CONFIG_BYTES, NodeConfig},
        read_file,
    },
};

pub(super) fn parse(arguments: &mut Arguments) -> Result<WorldAction, Failure> {
    match arguments.words.as_slice() {
        [_, group, action]
            if group == "character"
                && matches!(action.as_str(), "kick-release" | "force-logout") =>
        {
            Ok(WorldAction::Logout {
                request: LogoutRequest {
                    require_kick: action == "kick-release",
                    character: arguments.take("character")?,
                    session: arguments.take("session")?,
                    generation: super::super::parse_u64(
                        "generation",
                        &arguments.take("generation")?,
                    )?,
                },
            })
        }
        [_, group, action] if group == "character" && action == "relocate-temple" => {
            Ok(WorldAction::Relocate {
                request: RelocateRequest {
                    character: arguments.take("character")?,
                    channel: arguments.take("channel")?,
                    character_revision: super::super::parse_u64(
                        "character-revision",
                        &arguments.take("character-revision")?,
                    )?,
                    lease_generation: super::super::parse_u64(
                        "lease-generation",
                        &arguments.take("lease-generation")?,
                    )?,
                    write_sequence: super::super::parse_u64(
                        "write-sequence",
                        &arguments.take("write-sequence")?,
                    )?,
                    node_config: arguments.take("node-config")?,
                    bundle_digest: arguments.take("bundle-digest")?,
                    recovery_event: arguments.take("recovery-event")?,
                },
            })
        }
        [_, group, action]
            if group == "sanction" && matches!(action.as_str(), "apply" | "revoke") =>
        {
            let revoke = action == "revoke";
            let profile = match arguments.take("profile")?.as_str() {
                "ban-account" => {
                    return Err(Failure::Usage(
                        "account bans are Platform-owned; use the enforcement stream",
                    ));
                }
                "ban-character" => SanctionProfile::BanCharacter,
                "mute" => SanctionProfile::Mute,
                _ => {
                    return Err(Failure::Usage("sanction --profile ban-character|mute"));
                }
            };
            let (prior, start, end) = if revoke {
                (Some(number(&arguments.take("prior")?)?), None, None)
            } else {
                (
                    None,
                    Some(number(&arguments.take("effective-ms")?)?),
                    arguments
                        .take_optional("expires-ms")
                        .as_deref()
                        .map(number)
                        .transpose()?,
                )
            };
            let mute_policy = if profile == SanctionProfile::Mute {
                Some(number(&arguments.take("policy-revision")?)?)
            } else {
                None
            };
            let mute_reason_code = if profile == SanctionProfile::Mute {
                Some(
                    arguments
                        .take("reason-code")?
                        .parse()
                        .map_err(|_| Failure::Input("reason-code".into()))?,
                )
            } else {
                None
            };
            Ok(WorldAction::Sanction {
                decision: SanctionRequest {
                    profile,
                    account: arguments.take_optional("account"),
                    character: arguments.take_optional("character"),
                    stream: arguments.take("stream")?,
                    revision: number(&arguments.take("revision")?)?,
                    prior,
                    start,
                    end,
                    mute_policy,
                    mute_reason_code,
                },
            })
        }
        _ => Err(Failure::Usage(
            "offline world maintenance-set|maintenance-clear, status, character kick-release|force-logout|relocate-temple, or sanction apply|revoke; commands require --world --reason --request",
        )),
    }
}

fn number(value: &str) -> Result<i64, Failure> {
    value
        .parse::<i64>()
        .map_err(|_| Failure::Input("invalid sanction integer".into()))
}

pub(super) async fn execute(
    executor: &offline_admin::OfflineWorldExecutor,
    config: &OpsConfig,
    request: &WorldRequest,
    closed: impl std::future::Future<Output = ()>,
    accept: impl std::future::Future<Output = std::io::Result<()>>,
) -> worker::Reply {
    tokio::pin!(closed);
    let result = if let WorldAction::Relocate { request: relocate } = &request.action {
        match executor.execute(request, None, closed.as_mut()).await {
            Err(offline_admin::Failure::NotIssued(offline_admin::Refusal::MissingTemple)) => {
                relocate_with_context(executor, config, request, relocate, closed.as_mut(), accept)
                    .await
            }
            outcome => outcome,
        }
    } else {
        executor
            .execute_when_ready(request, None, closed, accept)
            .await
    };
    use offline_admin::{Failure, Refusal};
    match result {
        Ok(receipt) => worker::Reply::Committed(receipt),
        Err(Failure::Checkout(oteryn_game_server::durability::DurabilityError::HolderBusy(_))) => {
            worker::Reply::NotIssued(Refusal::Busy)
        }
        Err(Failure::NotIssued(reason)) => worker::Reply::NotIssued(reason),
        Err(Failure::Checkout(_) | Failure::ReadFailed) => worker::Reply::ReadFailed,
        Err(Failure::IssuedUnknown) => worker::Reply::IssuedUnknown,
    }
}

async fn relocate_with_context(
    executor: &offline_admin::OfflineWorldExecutor,
    config: &OpsConfig,
    request: &WorldRequest,
    relocate: &RelocateRequest,
    closed: impl std::future::Future<Output = ()>,
    accept: impl std::future::Future<Output = std::io::Result<()>>,
) -> Result<Committed, offline_admin::Failure> {
    use offline_admin::{Failure, Refusal};
    if !config
        .offline_node_configs
        .iter()
        .any(|path| path == Path::new(&relocate.node_config))
    {
        return Err(Failure::NotIssued(Refusal::MissingTemple));
    }
    let map = temple_map(config, request, relocate)?;
    let fence = &config.character;
    let store = CharacterRecoveryStore::open_owned_by(
        &fence.fence_directory,
        fence.authority_scope_id.clone(),
        fence.issuer_identity.clone(),
        config.operator.service_uid,
    )
    .map_err(|_| Failure::ReadFailed)?;
    let seal = store.seal_current().map_err(|_| Failure::ReadFailed)?;
    executor
        .execute_when_ready(
            request,
            Some(CharacterContext {
                seal: &seal,
                map: &map,
            }),
            closed,
            accept,
        )
        .await
}

fn temple_map(
    config: &OpsConfig,
    request: &WorldRequest,
    relocate: &RelocateRequest,
) -> Result<TempleMap, offline_admin::Failure> {
    let missing = || offline_admin::Failure::NotIssued(offline_admin::Refusal::MissingTemple);
    let data = read_file(
        "--node-config",
        Path::new(&relocate.node_config),
        FileClass::Trusted,
        config.operator.service_uid,
        MAX_CONFIG_BYTES,
    )
    .map_err(temple_file_failure)?;
    let node = NodeConfig::parse(&data).map_err(|_| missing())?;
    let bundle = node
        .world_bundle
        .filter(|bundle| bundle.digest == relocate.bundle_digest)
        .ok_or_else(missing)?;
    if node.scope.world_id != request.world_id || node.scope.channel_id != relocate.channel {
        return Err(missing());
    }
    let pins = BundlePins {
        digest: bundle.digest_bytes().ok_or_else(missing)?,
        project_format_version: bundle.project_format_version,
        world_schema_version: bundle.world_schema_version,
        content_revision: bundle.content_revision,
        production: bundle.production,
    };
    let bytes = read_file(
        "world_bundle.path",
        &bundle.path,
        FileClass::Trusted,
        config.operator.service_uid,
        oteryn_world_bundle::bundle::READ_CAPS.file_bytes,
    )
    .map_err(temple_file_failure)?;
    TempleMap::read(&bytes, &pins).map_err(|_| missing())
}

fn temple_file_failure(error: StartupError) -> offline_admin::Failure {
    match error {
        StartupError::File {
            error: FileError::Missing | FileError::Unavailable,
            ..
        } => offline_admin::Failure::ReadFailed,
        _ => offline_admin::Failure::NotIssued(offline_admin::Refusal::MissingTemple),
    }
}

#[cfg(test)]
mod relocation_input_tests {
    use super::*;

    #[test]
    fn offline_relocation_read_failure_is_retryable() {
        for key in ["--node-config", "world_bundle.path"] {
            for error in [FileError::Unavailable, FileError::Missing] {
                let failure = temple_file_failure(StartupError::File { key, error });
                assert!(
                    matches!(failure, offline_admin::Failure::ReadFailed),
                    "{key}: {failure:?}"
                );
            }
        }
    }
}
