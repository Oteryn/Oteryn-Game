//! What a World's epoch says it serves against what this node or release serves: the named
//! boot refusal of a mismatch, and the inputs of `oteryn-game-ops world-reset`.
use super::*;
use crate::durability::world_reset::{BundleHouseCatalogue, WorldContentTuple, WorldCutover};
use crate::map::boot::CheckedBundle;
use crate::map::overlay::{TilePos, internal_map_revision};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;

/// The native gameplay manifest of this process: a World that has been reset serves the reset
/// target manifest, if one is set.
pub(super) fn native_manifest(after_reset: bool) -> Option<OsString> {
    after_reset
        .then(|| std::env::var_os("OTERYN_WORLD_RESET_TARGET_MANIFEST"))
        .flatten()
        .or_else(|| std::env::var_os("OTERYN_NATIVE_GAMEPLAY_MANIFEST"))
}

/// Native content as an epoch without a World bundle names it: its map is part of the server
/// content, so the caller names the revision.
fn native_content(
    world: WorldId,
    map_revision: String,
    after_reset: bool,
) -> Result<WorldContentTuple, BootError> {
    let room = world_reset::qualify_room(world, native_manifest(after_reset).as_deref())?;
    let server = room.compiled().server_digest();
    Ok(WorldContentTuple {
        target: server,
        map_revision,
        server,
        client: room.compiled().client_digest(),
        frame: room.frame_binding().digest(),
    })
}

fn bundle_content(
    world: WorldId,
    bundle: &CheckedBundle,
    after_reset: bool,
) -> Result<WorldContentTuple, BootError> {
    let (_, target) = bundle.encoded_bundle();
    let map_revision = internal_map_revision(&hex(&target));
    Ok(WorldContentTuple {
        target,
        ..native_content(world, map_revision, after_reset)?
    })
}

/// Refuses to boot a World whose RETIRING job or active epoch names other content than this
/// node serves. A World without an epoch boots as epoch zero.
pub(super) async fn check_epoch(
    root: &DurabilityRoot,
    config: &NodeConfig,
    world: WorldId,
    bundle: Option<&CheckedBundle>,
) -> Result<(), BootError> {
    use oteryn_error_codes::{FieldValue, Level, Line};
    let record = with_retries(
        root,
        (Step::ResetRecord, BootErrorKind::ReadinessFailed),
        config.boot_pass_deadline(),
        boot_step_retryable,
        root_busy,
        || root.world_epoch_record(world),
    )
    .await
    .map_err(|_| BootError::Readiness("World epoch record"))?;
    let Some(record) = record else {
        emit(
            PROCESS,
            &Line::new(Level::Warn, "node", "world_epoch_missing")
                .detail("run `oteryn-game-ops world-reset initialize`"),
        );
        return Ok(());
    };
    let after_reset = record.retiring || record.epoch > 0;
    let served = match bundle {
        Some(bundle) => bundle_content(world, bundle, after_reset)?,
        None => native_content(world, record.content.map_revision.clone(), after_reset)?,
    };
    let Some((field, expected, configured)) = record.content.first_difference(&served) else {
        return Ok(());
    };
    let phase = if record.retiring {
        "retiring"
    } else {
        "active"
    };
    emit(
        PROCESS,
        &Line::new(Level::Error, "node", "world_epoch_mismatch")
            .code(BootErrorKind::WorldEpochMismatch.code())
            .field("world_id", FieldValue::Token(&config.scope.world_id))
            .field("reset_epoch", FieldValue::U64(record.epoch))
            .field("phase", FieldValue::Token(phase))
            .field("field", FieldValue::Token(field))
            .field("expected_digest", FieldValue::Token(&expected))
            .field("configured_digest", FieldValue::Token(&configured)),
    );
    Err(BootError::WorldEpochMismatch {
        epoch: record.epoch,
        phase,
        field,
        expected,
        configured,
    })
}

/// The World release one node configuration selects, checked like a boot of that node.
pub struct WorldRelease {
    world: WorldId,
    bundle: CheckedBundle,
}

impl WorldRelease {
    /// `read` returns the bytes of the configured World bundle, which is required.
    pub fn read(
        config: &NodeConfig,
        read: impl FnOnce(&Path) -> Result<Vec<u8>, BootError>,
    ) -> Result<Self, BootError> {
        let world = super::super::uuid_bytes(&config.scope.world_id)
            .and_then(|id| WorldId::decode(&id).ok())
            .ok_or_else(|| invalid("scope.world_id"))?;
        let bundle = world_bundle_gate(config, read)?.ok_or_else(|| invalid("world_bundle"))?;
        Ok(Self { world, bundle })
    }

    #[must_use]
    pub const fn world(&self) -> WorldId {
        self.world
    }

    /// The content of an epoch this release serves: epoch zero, or one that a reset activated.
    pub fn content(&self, after_reset: bool) -> Result<WorldContentTuple, BootError> {
        bundle_content(self.world, &self.bundle, after_reset)
    }

    /// The cutover of `epoch` to this release. `installed` are the placement keys of the House
    /// decorations installed in that epoch.
    pub fn cutover(
        &self,
        epoch: u64,
        content: WorldContentTuple,
        installed: &[u64],
    ) -> Result<WorldCutover, BootError> {
        let refused = || BootError::Readiness("World cutover House catalogue");
        let (bytes, digest) = self.bundle.encoded_bundle();
        let houses = BundleHouseCatalogue::decode(bytes, digest).map_err(|_| refused())?;
        let by_tile: BTreeMap<TilePos, u32> = houses
            .tiles()
            .iter()
            .map(|&(floor, x, y, house)| (TilePos { x, y, floor }, house))
            .collect();
        let (records, keys) = public_house_catalogue::metadata_over(
            &content.map_revision,
            by_tile.values().copied(),
            |pos| by_tile.get(&pos).copied(),
        )
        .map_err(|()| refused())?;
        Ok(WorldCutover {
            epoch,
            content,
            house_tiles: houses.tiles().to_vec(),
            house_keys: keys
                .into_iter()
                .map(|(source, key)| (source.to_string(), key))
                .collect(),
            house_kinds: records
                .into_iter()
                .map(|(_, record)| (record.house_key, record.kind))
                .collect(),
            base_entries: base_entries(bytes, installed.iter().copied().collect())
                .map_err(|_| refused())?,
        })
    }
}

/// The base entry of `bundle` at each of `wanted`, by decimal placement key.
fn base_entries(
    bundle: &[u8],
    wanted: BTreeSet<u64>,
) -> Result<BTreeMap<String, String>, oteryn_world_bundle::Error> {
    let mut entries = BTreeMap::new();
    if wanted.is_empty() {
        return Ok(entries);
    }
    oteryn_world_bundle::bundle::visit(bundle, |manifest, sector| {
        for tile in sector.tiles.iter().filter(|tile| tile.house != 0) {
            let pos = TilePos {
                x: tile.x,
                y: tile.y,
                floor: sector.floor,
            };
            let top = tile.items.iter().filter(|item| item.depth == 0);
            for (ordinal, item) in (0..=u8::MAX).zip(top) {
                let key = crate::map::view::placement_key(pos, ordinal)
                    .filter(|key| wanted.contains(key));
                let route = usize::try_from(item.palette)
                    .ok()
                    .and_then(|index| manifest.palette.get(index));
                if let (Some(key), Some(route)) = (key, route) {
                    entries.insert(key.to_string(), route.key.clone());
                }
            }
        }
        Ok(())
    })?;
    Ok(entries)
}
