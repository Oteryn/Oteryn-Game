use super::*;
use crate::character_recovery_fence::SealedCharacterRecoveryFence;
use crate::domain::CharacterId;
use crate::durability::{
    DurabilityError, SqlxFailureClass,
    character_last_position::LastPositionCell,
    fresh_admission::{FreshAdmissionStore, OfflineSessionRelease},
    offline_character::{OfflineCharacterError, OfflineTempleReset},
};
use crate::foundation::{ChannelId, GameSessionId};
use crate::map::BundlePins;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LogoutRequest {
    pub character: String,
    pub session: String,
    pub generation: u64,
    pub require_kick: bool,
}

impl LogoutRequest {
    pub(super) fn is_valid(&self) -> bool {
        v7(&self.character).is_some() && v7(&self.session).is_some() && self.generation > 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RelocateRequest {
    pub character: String,
    pub channel: String,
    pub character_revision: u64,
    pub lease_generation: u64,
    pub write_sequence: u64,
    pub bundle_digest: String,
    pub node_config: String,
    pub recovery_event: String,
}

impl RelocateRequest {
    pub(super) fn is_valid(&self, world: &str) -> bool {
        v7(&self.character).is_some()
            && v7(&self.channel).is_some()
            && self.channel != world
            && self.character_revision > 0
            && self.lease_generation > 0
            && self.write_sequence > 0
            && crate::node::operator_files::hex_bytes::<32>(&self.bundle_digest).is_ok()
            && crate::node::operator_files::hex_bytes::<16>(&self.recovery_event).is_ok()
            && !self.node_config.is_empty()
            && self.node_config.len() <= 4096
    }
}

pub struct TempleMap {
    digest: String,
    temples: Vec<(u32, LastPositionCell)>,
    default_town: u32,
}

impl TempleMap {
    #[cfg(test)]
    pub(crate) fn fixture(digest: String, cell: LastPositionCell) -> Self {
        Self {
            digest,
            temples: vec![(1, cell)],
            default_town: 1,
        }
    }

    pub(crate) fn qualified_temples(
        map: &crate::map::WorldBase,
    ) -> Option<(u32, Vec<(u32, LastPositionCell)>)> {
        let default_town = map.subareas.default_town?;
        let temples = map
            .subareas
            .areas
            .iter()
            .filter_map(|area| {
                let town = area
                    .town_id
                    .filter(|id| map.subareas.town(*id) == Some(area))?;
                let temple = area.temple?;
                let tile = map.tile(temple.x, temple.y, temple.floor)?;
                if !tile.protection_zone() || !tile.walkable() {
                    return None;
                }
                Some((
                    town,
                    LastPositionCell {
                        x: i32::from(temple.x),
                        y: i32::from(temple.y),
                        floor: -i16::from(temple.floor),
                    },
                ))
            })
            .collect();
        Some((default_town, temples))
    }

    pub fn read(data: &[u8], pins: &BundlePins) -> Result<Self, Refusal> {
        let map = crate::map::load(data, pins).map_err(|_| Refusal::MissingTemple)?;
        let (default_town, temples) =
            Self::qualified_temples(&map).ok_or(Refusal::MissingTemple)?;
        Ok(Self {
            digest: crate::node::operator_files::hex(&pins.digest),
            temples,
            default_town,
        })
    }
}

pub(super) async fn logout(
    tx: &mut PgTransaction<'_>,
    root: &DurabilityRoot,
    world: WorldId,
    request: &LogoutRequest,
    canonical: &[u8],
) -> Result<CharacterEffect, Failure> {
    let character = crate::foundation::CharacterId::decode(&checked_id(&request.character)?)
        .map_err(|_| Failure::NotIssued(Refusal::InvalidRequest))?;
    let session = GameSessionId::decode(&checked_id(&request.session)?)
        .map_err(|_| Failure::NotIssued(Refusal::InvalidRequest))?;
    let decided_at = FreshAdmissionStore::from_root(root.clone())
        .release_offline_session(
            tx,
            OfflineSessionRelease {
                world,
                character,
                session,
                connection_generation: request.generation,
                require_kick: request.require_kick,
            },
            canonical,
        )
        .await
        .map_err(owner_failed)?;
    Ok(CharacterEffect::SessionReleased {
        session_id: request.session.clone(),
        generation: request.generation,
        decided_at,
    })
}

pub(super) async fn relocate(
    tx: &mut PgTransaction<'_>,
    seal: &SealedCharacterRecoveryFence<'_>,
    map: &TempleMap,
    world: WorldId,
    request: &RelocateRequest,
    canonical: &[u8],
) -> Result<CharacterEffect, Failure> {
    require(map.digest == request.bundle_digest, Refusal::MissingTemple)?;
    require(
        crate::node::operator_files::hex(&seal.record().recovery_event_id)
            == request.recovery_event,
        Refusal::StaleTarget,
    )?;
    let character = CharacterId::from_bytes(checked_id(&request.character)?)
        .map_err(|_| Failure::NotIssued(Refusal::InvalidRequest))?;
    let channel = ChannelId::decode(&checked_id(&request.channel)?)
        .map_err(|_| Failure::NotIssued(Refusal::InvalidRequest))?;
    let cell = DurabilityRoot::relocate_offline_character(
        tx,
        seal,
        OfflineTempleReset {
            character,
            world,
            channel,
            expected_character_revision: request.character_revision,
            expected_position_key: crate::durability::character_last_position::LastPositionKey {
                character_lease_generation: request.lease_generation,
                write_sequence: request.write_sequence,
            },
            bundle_digest: crate::node::operator_files::hex_bytes::<32>(&map.digest)
                .map_err(|_| Failure::NotIssued(Refusal::MissingTemple))?,
            default_town: map.default_town,
            temples: &map.temples,
        },
        canonical,
    )
    .await
    .map_err(owner_failed)?;
    Ok(CharacterEffect::TempleRelocated {
        x: cell.x,
        y: cell.y,
        floor: cell.floor,
    })
}

fn checked_id(value: &str) -> Result<[u8; 16], Failure> {
    v7(value).ok_or(Failure::NotIssued(Refusal::InvalidRequest))
}

pub(super) fn owner_failed(error: OfflineCharacterError) -> Failure {
    match error {
        OfflineCharacterError::Read(DurabilityError::Database(
            SqlxFailureClass::RetryableStatement,
        ))
        | OfflineCharacterError::Write(DurabilityError::Database(
            SqlxFailureClass::RetryableStatement,
        )) => Failure::NotIssued(Refusal::Busy),
        OfflineCharacterError::Read(_) => Failure::ReadFailed,
        OfflineCharacterError::Write(_) => Failure::NotIssued(Refusal::WriteFailed),
        OfflineCharacterError::HeldWorld => Failure::NotIssued(Refusal::HeldWorld),
        OfflineCharacterError::UnknownWorld => Failure::NotIssued(Refusal::UnknownWorld),
        OfflineCharacterError::StaleTarget => Failure::NotIssued(Refusal::StaleTarget),
        OfflineCharacterError::MissingTemple => Failure::NotIssued(Refusal::MissingTemple),
    }
}
