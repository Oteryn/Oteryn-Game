use super::*;
use crate::character_selection::{ChannelChoice, TopologySelection, WorldChoice};
use oteryn_platform_client::{PlatformClient, PlatformClientError};
use oteryn_platform_contracts::{DirectorySnapshot, DirectoryWorld};

pub(super) fn client(config: &NativeLoginConfig) -> Result<PlatformClient, GameplayEntryError> {
    let platform = PlatformClientConfig::new(&config.platform_url)
        .map_err(|_| GameplayEntryError::InvalidConfiguration)?;
    PlatformClient::new(platform).map_err(|_| GameplayEntryError::InvalidConfiguration)
}

pub(super) fn refusal(error: PlatformClientError) -> GameplayEntryError {
    match error {
        PlatformClientError::HttpStatus(404) => GameplayEntryError::DirectoryDisabled,
        PlatformClientError::HttpStatus(503) => GameplayEntryError::DirectoryUnavailable,
        PlatformClientError::InvalidPayload
        | PlatformClientError::ForbiddenGameplayField
        | PlatformClientError::ResponseTooLarge => GameplayEntryError::DirectoryInvalid,
        PlatformClientError::Cancelled => rejected(PublicClass::RetryLogin),
        _ => GameplayEntryError::DirectoryRequestFailed,
    }
}

pub(super) fn resolve<'a>(
    directory: &'a DirectorySnapshot,
    target: &TopologySelection,
) -> Option<&'a DirectoryWorld> {
    let mut worlds = directory
        .worlds
        .iter()
        .filter(|world| world.world_ref.as_str() == target.world_id);
    let world = worlds.next()?;
    if worlds.next().is_some() {
        return None;
    }
    let mut channels = world
        .channels
        .iter()
        .filter(|channel| channel.channel_ref.as_str() == target.channel_id);
    (channels.next().is_some() && channels.next().is_none()).then_some(world)
}

/// Every World the directory names, for screens that show another World's name.
#[cfg(bevy_shell)]
pub(super) fn world_names(directory: &DirectorySnapshot) -> Vec<(String, String)> {
    let mut worlds: Vec<_> = directory
        .worlds
        .iter()
        .map(|world| {
            (
                world.world_ref.as_str().to_owned(),
                world.display_name.as_str().to_owned(),
            )
        })
        .filter(|(_, name)| !name.trim().is_empty())
        .collect();
    worlds.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    worlds
}

pub(super) async fn choose(
    directory: &DirectorySnapshot,
    config: &NativeLoginConfig,
    pinned: Option<&TopologySelection>,
    cancellation: &CancellationToken,
) -> Result<TopologySelection, GameplayEntryError> {
    if let Some(pinned) = pinned {
        return resolve(directory, pinned)
            .map(|_| pinned.clone())
            .ok_or(GameplayEntryError::TopologyUnavailable);
    }
    let worlds: Vec<_> = directory
        .worlds
        .iter()
        .filter_map(|world| {
            let world_id = world.world_ref.as_str();
            let channels = world
                .channels
                .iter()
                .filter(|channel| {
                    resolve(
                        directory,
                        &TopologySelection {
                            world_id: world_id.to_owned(),
                            channel_id: channel.channel_ref.as_str().to_owned(),
                        },
                    )
                    .is_some()
                })
                .map(ChannelChoice::from)
                .collect::<Vec<_>>();
            (!channels.is_empty()).then(|| WorldChoice {
                id: world_id.to_owned(),
                name: world.display_name.as_str().to_owned(),
                channels,
            })
        })
        .collect();
    if worlds.is_empty() {
        return Err(GameplayEntryError::DirectoryEmpty);
    }
    let Some(present) = &config.select_topology else {
        // A World with one Channel needs no OTERYN_CHANNEL.
        let channel_id = if config.channel_ref.is_empty() {
            worlds
                .iter()
                .find(|world| world.id == config.world_ref)
                .and_then(|world| match world.channels.as_slice() {
                    [only] => Some(only.id.clone()),
                    _ => None,
                })
        } else {
            Some(config.channel_ref.clone())
        };
        let Some(channel_id) = channel_id.filter(|_| !config.world_ref.is_empty()) else {
            for world in worlds {
                for channel in world.channels {
                    eprintln!(
                        "{} ({}) · {} ({})",
                        world.name,
                        world.id,
                        channel.label(),
                        channel.id
                    );
                }
            }
            return Err(GameplayEntryError::TopologySelectionRequired);
        };
        let selection = TopologySelection {
            world_id: config.world_ref.clone(),
            channel_id,
        };
        return resolve(directory, &selection)
            .map(|_| selection)
            .ok_or(GameplayEntryError::TopologyUnavailable);
    };
    let worlds = std::sync::Arc::new(worlds);
    let mut invalid = false;
    loop {
        if cancellation.is_cancelled() {
            return Err(rejected(PublicClass::RetryLogin));
        }
        let show = worlds.clone();
        let present = present.clone();
        let suggested_world = config.world_ref.clone();
        let cancel = cancellation.clone();
        let selection =
            tokio::task::spawn_blocking(move || present(&show, &suggested_world, invalid, cancel))
                .await
                .map_err(retry_login)?
                .ok_or_else(|| rejected(PublicClass::RetryLogin))?;
        if resolve(directory, &selection).is_some() {
            return Ok(selection);
        }
        invalid = true;
    }
}
