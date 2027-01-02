//! MAP-CUTOVER-1a: boot a World's Channel from a configured world bundle (MAP track packets
//! §2.3).
//!
//! [`check`] loads the bundle with the configured pins and refuses a `map_revision` other than
//! the one the bundle names and a start tile without walkable ground; [`CheckedBundle::boot`]
//! then resolves the palette against the served item definitions (MAP-CUTOVER-1b), refuses a
//! start tile a solid item blocks, and returns a [`BundleWorld`]: the shared base, the Channel's
//! map view (an empty overlay and the map facts) and the set of walkable tiles an entry blocks.
//! Nothing durable names the bundle; a restart rebuilds an equal World from the same pins.

use super::facts::{BundleFacts, FactsRefusal, ItemDefinition};
use super::floor::{FloorTable, Ground, palette_mask};
use super::overlay::{ChannelOverlay, TilePos, map_revision};
use super::spell_tiles::{BundleSpellTiles, SpellTilesBuilder};
use super::{BundlePins, LoadError, WorldBase};
use crate::content::static_cell_engine::{EngineeringStaticCellScope, StaticCellEngineError};
use crate::content::{
    CollisionClass, ContentError, CoordinateFrameRef, LogicalCell, MapRevisionRef,
    NativeEntryMovementCells,
};
use crate::foundation::{ChannelId, RuntimeScopeRefV1, WorldId};
use crate::movement::speed::GroundSpeedSource;
use oteryn_gameplay_content::content::{ProjectV2SpawnEligibility, ProjectV2SpawnPeriod};
use oteryn_gameplay_entities::carrier::ActivationSpawnPoint;
use oteryn_world_bundle::{bundle, layers::Selection};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;

mod library_bookstand;

/// The coordinate frame of a Channel's movement cells over a world bundle: native `x`, `y` and
/// legacy `z` (native floor `-z`).
pub const BUNDLE_FRAME: &str = "oteryn:frame/world-bundle-v3";

const BUNDLE_FRAME_BINDING_DOMAIN: &[u8] = b"OTERYN_WORLD_BUNDLE_FRAME_BINDING/v1\0";

/// The exact runtime frame binding for a World and an internal `sha256:<digest>` map revision.
pub fn bundle_frame_binding_digest(world: WorldId, map_revision: &str) -> [u8; 32] {
    let mut bytes = Vec::with_capacity(160);
    bytes.extend_from_slice(BUNDLE_FRAME_BINDING_DOMAIN);
    bytes.extend_from_slice(world.as_bytes());
    for part in [BUNDLE_FRAME, map_revision] {
        bytes.extend_from_slice(&(part.len() as u64).to_be_bytes());
        bytes.extend_from_slice(part.as_bytes());
    }
    Sha256::digest(&bytes).into()
}

/// What a World's configuration pins for its bundle: the load pins, the `map_revision` the
/// World's readiness names and the start tile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootPins {
    pub bundle: BundlePins,
    pub map_revision: String,
    pub start: TilePos,
}

/// Why a World refused to boot from its bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BootRefusal {
    /// The bundle failed to load (digest, schema, content revision, production or format).
    Load(LoadError),
    /// The configured `map_revision` is not the bundle's `sha256:<digest>`.
    MapRevision,
    /// The configured start tile cannot be entered.
    StartNotEnterable,
    /// A palette Item key the §1.6 item index lacks or places at another `id`.
    ItemReference,
    /// The bundle places no door a player can use (MAP-DOOR-1), which a preprod node refuses.
    NoDoors,
    /// MAP-FLOOR-1: a floor-change tile whose successive destinations never end.
    FloorChain(TilePos),
    /// MAP-FLOOR-1: a served bundle places no tile that changes floors, so its stairs,
    /// ladders and holes did not resolve against the content catalogue.
    NoFloorChanges,
}

impl fmt::Display for BootRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Load(error) => write!(f, "{error}"),
            Self::MapRevision => f.write_str("map_revision is not the world bundle's revision"),
            Self::StartNotEnterable => f.write_str("the world bundle start tile is not enterable"),
            Self::ItemReference => {
                f.write_str("a world bundle palette item does not match the item index")
            }
            Self::NoDoors => f.write_str("the world bundle places no usable door"),
            Self::NoFloorChanges => {
                f.write_str("a world bundle places no tile that changes floors")
            }
            Self::FloorChain(tile) => write!(
                f,
                "the world bundle floor change at ({}, {}, {}) never reaches a destination",
                tile.x, tile.y, tile.floor
            ),
        }
    }
}

impl std::error::Error for BootRefusal {}

impl From<LoadError> for BootRefusal {
    fn from(error: LoadError) -> Self {
        Self::Load(error)
    }
}

impl From<FactsRefusal> for BootRefusal {
    fn from(refusal: FactsRefusal) -> Self {
        match refusal {
            FactsRefusal::Load(error) => Self::Load(error),
            FactsRefusal::ItemReference => Self::ItemReference,
        }
    }
}

/// The production bundle Item lookup. A known pinned reference may have no
/// native profile: Crystal's collision facts then fill its solidity and sight,
/// and an Item without either stays blocking/non-pickupable. Terrain-backed
/// floor classification remains the map owner's existing qualified fallback.
pub fn native_item_definition(
    gameplay: Option<&crate::content::native_gameplay::NativeGameplayState>,
    key: &str,
) -> Option<ItemDefinition> {
    use crate::content::{ReferenceItemField, ReferenceItemType};
    let index = gameplay.and_then(|state| state.item_index())?;
    let revision = index.revision(key)?;
    let reference = index.definition_ref("Item", key, revision)?;
    let profile = gameplay
        .and_then(|state| state.item_policy(key, revision))
        .map(|policy| policy.record());
    let pickupable = profile.is_some_and(|profile| {
        matches!(
            &profile.semantics.physical, ReferenceItemField::Known(physical)
                if physical.pickupable == ReferenceItemField::Known(true)
        )
    });
    let door = profile.is_some_and(|profile| {
        matches!(
            &profile.semantics.classification, ReferenceItemField::Known(classification)
                if classification.item_type == ReferenceItemField::Known(ReferenceItemType::Door)
        )
    });
    let attributes = profile.map(|profile| &profile.attributes);
    let passable = library_bookstand::is_passable_scenery(key, revision);
    let projectile_clear = passable || library_bookstand::is_projectile_clear_floor(key, revision);
    let donor = oteryn_world_bundle::crystal_item_collision::for_key(key);
    Some(ItemDefinition {
        reference,
        solid: attributes
            .and_then(|attributes| attributes.blocks_movement)
            .or_else(|| passable.then_some(false))
            .or_else(|| donor.map(|item| item.solid)),
        blocks_projectile: attributes
            .and_then(|attributes| attributes.blocks_projectile)
            .or_else(|| projectile_clear.then_some(false))
            .or_else(|| donor.map(|item| item.blocks_projectile))
            .unwrap_or(true),
        pickupable,
        door,
    })
}

/// A Channel booted from a world bundle: the shared base, its empty overlay, the start tile and
/// the walkable tiles a wall or a solid item blocks.
#[derive(Debug)]
pub struct BundleWorld {
    recipes: super::daily::recipes::VariantProjection,
    source_bases: Arc<crate::content::QualifiedBundleSourceBases>,
    daily: Option<super::daily::DailyMap>,
    base: Arc<WorldBase>,
    map: Arc<BundleMap>,
    map_revision: String,
    start: TilePos,
    blocked: Arc<BTreeSet<TilePos>>,
    spawns: Arc<oteryn_world_bundle::spawn::Table>,
}

/// Two boots of the same pins are equal: the same bundle, revision, start, blocked tiles and
/// Channel; the overlays are both empty.
impl PartialEq for BundleWorld {
    fn eq(&self, other: &Self) -> bool {
        self.daily == other.daily
            && self.base.digest() == other.base.digest()
            && self.base.active_layers() == other.base.active_layers()
            && self.base.layer_epoch() == other.base.layer_epoch()
            && self.base.exit_layers() == other.base.exit_layers()
            && self.base.content_revision() == other.base.content_revision()
            && self.base.tile_count() == other.base.tile_count()
            && self.base.entry_count() == other.base.entry_count()
            && self.map_revision == other.map_revision
            && self.start == other.start
            && self.blocked == other.blocked
            && self.map.facts.doors().len() == other.map.facts.doors().len()
            && self.map.overlay.runtime_scope() == other.map.overlay.runtime_scope()
            && self.map.overlay.tiles().next().is_none()
            && other.map.overlay.tiles().next().is_none()
    }
}

impl Eq for BundleWorld {}

/// Boots `world_id`'s Channel `channel_id` from the bundle bytes: [`check`], then
/// [`CheckedBundle::boot`].
pub fn boot(
    data: &[u8],
    pins: &BootPins,
    world_id: WorldId,
    channel_id: ChannelId,
    item: impl Fn(&str) -> Option<ItemDefinition>,
) -> Result<BundleWorld, BootRefusal> {
    check(data.to_vec(), pins.clone())?.boot(world_id, channel_id, item)
}

/// The checks that need no item definition, which a node runs before any durable step: the
/// bundle loads with its pins, `map_revision` is the bundle's and the start tile's ground is
/// walkable.
pub fn check(data: Vec<u8>, pins: BootPins) -> Result<CheckedBundle, BootRefusal> {
    let (base, spawns) = super::load_spawns(&data, &pins.bundle)?;
    let base = Arc::new(base);
    let revision = map_revision(&base);
    if revision != pins.map_revision {
        return Err(BootRefusal::MapRevision);
    }
    if !enterable(&base, &BTreeSet::new(), pins.start) {
        return Err(BootRefusal::StartNotEnterable);
    }
    Ok(CheckedBundle {
        composition: None,
        data,
        base,
        map_revision: revision,
        start: pins.start,
        spawns,
        daily: None,
        pins: pins.bundle.clone(),
    })
}

/// A bundle that passed [`check`] and waits for the served item definitions.
#[derive(Debug)]
pub struct CheckedBundle {
    composition: Option<Selection>,
    daily: Option<super::daily::DailyMap>,
    pins: BundlePins,
    data: Vec<u8>,
    base: Arc<WorldBase>,
    map_revision: String,
    start: TilePos,
    spawns: oteryn_world_bundle::spawn::Table,
}

impl CheckedBundle {
    /// The checked, unprojected artifact used by the World reset qualifier.
    pub fn encoded_bundle(&self) -> (&[u8], [u8; 32]) {
        (&self.data, self.pins.digest)
    }

    /// Regional/fixture bundles omit changes outside their admitted geography.
    #[cfg(test)]
    fn compose_admitted_layers(self, keys: &[&str]) -> Result<Self, BootRefusal> {
        self.compose_admitted_layers_with_exits(keys, keys)
    }

    pub fn compose_admitted_layers_with_exits(
        self,
        keys: &[&str],
        exits: &[&str],
    ) -> Result<Self, BootRefusal> {
        let selected: Vec<_> = keys
            .iter()
            .copied()
            .filter(|key| self.base.admitted_layers.iter().any(|layer| layer == *key))
            .collect();
        let exit_selected: Vec<_> = exits
            .iter()
            .copied()
            .filter(|key| self.base.admitted_layers.iter().any(|layer| layer == *key))
            .collect();
        self.compose_layers_with_exits(&selected, &exit_selected)
    }

    /// Select compiler-admitted named layers before any map facts, movement or spawn admission.
    #[cfg(any(test, feature = "test-support"))]
    pub fn compose_layers(self, keys: &[&str]) -> Result<Self, BootRefusal> {
        self.compose_layers_with_exits(keys, keys)
    }

    /// Bind the actual boot composition to the independently resolved reset epoch.
    #[cfg(any(test, feature = "test-support"))]
    pub fn compose_epoch_layers(
        self,
        epoch: u64,
        keys: &[&str],
        exits: &[&str],
    ) -> Result<Self, BootRefusal> {
        self.compose_layers_with_exits(keys, exits)?
            .with_layer_epoch(epoch)
    }

    pub fn compose_epoch_admitted_layers(
        self,
        epoch: u64,
        keys: &[&str],
        exits: &[&str],
    ) -> Result<Self, BootRefusal> {
        self.compose_admitted_layers_with_exits(keys, exits)?
            .with_layer_epoch(epoch)
    }

    fn with_layer_epoch(mut self, epoch: u64) -> Result<Self, BootRefusal> {
        if epoch == 0 {
            return Err(LoadError::Bundle(oteryn_world_bundle::Error::Format(
                "zero world-change epoch".into(),
            ))
            .into());
        }
        let base = Arc::get_mut(&mut self.base).ok_or_else(|| {
            LoadError::Bundle(oteryn_world_bundle::Error::Format(
                "base shared before epoch binding".into(),
            ))
        })?;
        if base.layer_epoch.is_some() {
            return Err(LoadError::Bundle(oteryn_world_bundle::Error::Format(
                "composition already epoch-bound".into(),
            ))
            .into());
        }
        base.layer_epoch = Some(epoch);
        Ok(self)
    }

    /// Return metadata is admitted independently; an inactive Fury gate still has a safe exit.
    pub fn compose_layers_with_exits(
        mut self,
        keys: &[&str],
        exits: &[&str],
    ) -> Result<Self, BootRefusal> {
        let mut families = BTreeSet::new();
        if exits.len() > 16
            || !exits.iter().all(|key| {
                self.base.admitted_layers.iter().any(|layer| layer == *key)
                    && families.insert(key.rsplit_once('/').map_or(*key, |(family, _)| family))
            })
        {
            return Err(LoadError::Bundle(oteryn_world_bundle::Error::Key(
                "exit layer not compiled or ambiguous".into(),
            ))
            .into());
        }
        if keys.is_empty() {
            if !exits.is_empty() {
                Arc::get_mut(&mut self.base)
                    .ok_or_else(|| {
                        LoadError::Bundle(oteryn_world_bundle::Error::Format(
                            "base shared before composition".into(),
                        ))
                    })?
                    .exit_layers = exits.iter().map(|key| (*key).to_owned()).collect();
            }
            return Ok(self);
        }
        let (manifest, layers) = super::daily::manifest(&self.data).map_err(LoadError::from)?;
        let selection = Selection::new(manifest, &layers, keys).map_err(LoadError::from)?;
        let (mut base, _) = super::load_daily_spawns(
            &self.data,
            &self.pins,
            super::LOAD_LIMITS,
            Some(&selection),
            None,
        )?;
        base.active_layers = keys.iter().map(|key| (*key).to_owned()).collect();
        base.exit_layers = exits.iter().map(|key| (*key).to_owned()).collect();
        self.base = Arc::new(base);
        self.composition = Some(selection);
        Ok(self)
    }

    /// Builds the reset day's physical map before any collision or presentation owner exists.
    pub fn with_daily_map(mut self, daily: super::daily::DailyMap) -> Self {
        self.daily = Some(daily);
        self
    }

    /// Builds the World. `item` serves the definition of the Item a palette key names; a palette
    /// Item key it does not serve at its palette `id` refuses the boot (§1.6), and so does a
    /// start tile a solid item blocks.
    pub fn boot(
        self,
        world_id: WorldId,
        channel_id: ChannelId,
        item: impl Fn(&str) -> Option<ItemDefinition>,
    ) -> Result<BundleWorld, BootRefusal> {
        self.boot_for_scope(RuntimeScopeRefV1::channel(world_id, channel_id), item)
    }

    /// Builds fresh map facts and an empty overlay for the supplied runtime scope.
    /// The caller retains responsibility for its independent assignment and readiness.
    pub fn boot_for_scope(
        mut self,
        scope: RuntimeScopeRefV1,
        item: impl Fn(&str) -> Option<ItemDefinition>,
    ) -> Result<BundleWorld, BootRefusal> {
        let projection = self
            .daily
            .as_ref()
            .map(|daily| match &self.composition {
                Some(selection) => super::daily::Projection::from_manifest(
                    selection.manifest().clone(),
                    daily,
                    &item,
                ),
                None => super::daily::Projection::new(&self.data, daily, &item),
            })
            .transpose()
            .map_err(LoadError::from)?;
        if let Some(projection) = &projection {
            let (mut base, _) = super::load_daily_spawns(
                &self.data,
                &self.pins,
                super::LOAD_LIMITS,
                self.composition.as_ref(),
                Some(projection),
            )?;
            base.active_layers = self.base.active_layers().to_vec();
            base.exit_layers = self.base.exit_layers().to_vec();
            base.layer_epoch = self.base.layer_epoch();
            self.base = Arc::new(base);
        }
        let mut spell_tiles = SpellTilesBuilder::new(Arc::clone(&self.base));
        let (facts, blocked, floors) = scan(
            &self.data,
            self.composition.as_ref(),
            &item,
            &mut spell_tiles,
            projection.as_ref(),
        )?;
        let spell_tiles = Arc::new(spell_tiles.finish(facts.doors())?);
        let blocked = Arc::new(blocked);
        if !enterable(&self.base, &blocked, self.start) || facts.doors().blocks(self.start) {
            return Err(BootRefusal::StartNotEnterable);
        }
        floors
            .validate(|(x, y, z)| {
                let pos = u16::try_from(x)
                    .ok()
                    .zip(u16::try_from(y).ok())
                    .zip(i8::try_from(z).ok().filter(|z| (0..=15).contains(z)));
                match pos {
                    Some(((x, y), z)) => {
                        let pos = TilePos { x, y, floor: -z };
                        if self.base.tile(pos.x, pos.y, pos.floor).is_none() {
                            Ground::Absent
                        } else if enterable(&self.base, &blocked, pos) {
                            Ground::Walkable
                        } else {
                            Ground::Blocked
                        }
                    }
                    None => Ground::Absent,
                }
            })
            .map_err(BootRefusal::FloorChain)?;
        let source_bases =
            crate::content::qualify_bundle_source_bases(&self.data).map_err(LoadError::from)?;
        Ok(BundleWorld {
            source_bases: Arc::new(source_bases),
            daily: self.daily,
            recipes: projection.map(|p| p.recipes).unwrap_or_default(),
            map: BundleMap {
                entry_start: self.start,
                overlay: ChannelOverlay::for_scope(Arc::clone(&self.base), scope),
                facts,
                floors: Arc::new(floors),
                spell_tiles,
                herald_rune_fields: Default::default(),
            }
            .bind_phase_owner()?,
            base: self.base,
            map_revision: self.map_revision,
            start: self.start,
            blocked,
            spawns: Arc::new(self.spawns),
        })
    }
}

/// The map facts of the bundle, the walkable-or-not tiles one of whose top-level entries is
/// a `wall` Terrain or an Item whose definition is solid (a usable door is not among them, since
/// its state decides: [`BundleFacts::doors`]), and the tiles whose top-level entries carry a
/// catalogue `floor_change` fact (MAP-FLOOR-1) or a `teleport` attribute (NEWHAVEN-TELEPORT-1).
/// `spell_tiles` collects the spell tile facts of the same sectors (BUNDLE-TILES-1).
fn scan(
    data: &[u8],
    selection: Option<&Selection>,
    item: &impl Fn(&str) -> Option<ItemDefinition>,
    spell_tiles: &mut SpellTilesBuilder,
    daily: Option<&super::daily::Projection>,
) -> Result<(BundleFacts, BTreeSet<TilePos>, FloorTable), BootRefusal> {
    let mut facts = None;
    let mut masks: Vec<u8> = Vec::new();
    let mut floors = FloorTable::default();
    let mut refused = None;
    let mut blocked = BTreeSet::new();
    let mut scan_sector = |manifest: &bundle::Manifest, sector: &bundle::Sector| {
        if facts.is_none() {
            match BundleFacts::palette(manifest, item) {
                Ok(palette) => {
                    masks = manifest
                        .palette
                        .iter()
                        .map(|entry| palette_mask(entry.family, &entry.key))
                        .collect();
                    facts = Some(palette);
                }
                Err(refusal) => {
                    refused = Some(refusal);
                    return Err(oteryn_world_bundle::Error::Format(
                        "palette does not match the item index".into(),
                    ));
                }
            }
        }
        let Some(facts) = facts.as_mut() else {
            return Ok(());
        };
        for tile in &sector.tiles {
            let at = TilePos {
                x: tile.x,
                y: tile.y,
                floor: sector.floor,
            };
            if daily.is_some_and(|p| p.recipes.barrier(at)) {
                blocked.insert(at);
            }
            let mask = tile
                .items
                .iter()
                .filter(|item| item.depth == 0)
                .fold(0, |mask, item| {
                    mask | masks.get(item.palette as usize).copied().unwrap_or(0)
                });
            let at = TilePos {
                x: tile.x,
                y: tile.y,
                floor: sector.floor,
            };
            floors.add(at, mask);
            // NEWHAVEN-TELEPORT-1: the teleport attribute of a top-level entry; its floor byte
            // is the native floor (format document §5), which the reader checked is in the World.
            if let Some((ordinal, source)) = tile
                .items
                .iter()
                .filter(|item| item.depth == 0)
                .enumerate()
                .find(|(_, item)| item.attrs.teleport.is_some())
                && let Some((x, y, floor)) = source.attrs.teleport
            {
                floors.add_teleport(
                    at,
                    TilePos {
                        x,
                        y,
                        floor: i8::from_ne_bytes([floor]),
                    },
                );
                if let Some(appearance) = manifest
                    .palette
                    .get(source.palette as usize)
                    .and_then(|entry| super::palette_appearance(&entry.key))
                    && let Ok(ordinal) = u8::try_from(ordinal)
                {
                    floors.bind_teleport_source(at, ordinal, appearance);
                }
            }
        }
        facts.push(manifest, sector, &mut blocked);
        spell_tiles.push(manifest, sector, &blocked, item, &masks);
        Ok(())
    };
    let manifest = super::daily::visit(
        data,
        super::LOAD_LIMITS,
        selection,
        daily,
        |manifest, sector| scan_sector(manifest, &sector),
    )
    .map(|visited| visited.manifest)
    .map_err(LoadError::from);
    if let Some(refusal) = refused {
        return Err(refusal.into());
    }
    let manifest = manifest?;
    let mut facts = match facts {
        Some(facts) => facts,
        None => BundleFacts::palette(&manifest, item)?,
    };
    facts.finish();
    if let Some(p) = daily {
        facts.set_daily_variant_passages(p.recipes.passages());
    }
    Ok((facts, blocked, floors))
}

/// A tile a player can enter: its ground is walkable and no entry blocks it.
fn enterable(base: &WorldBase, blocked: &BTreeSet<TilePos>, pos: TilePos) -> bool {
    base.tile(pos.x, pos.y, pos.floor)
        .is_some_and(|tile| tile.walkable())
        && !blocked.contains(&pos)
}

pub(super) use crate::content::bundle_spell_tiles::tile_pos;

/// One bundle source: ordered placement points and the source's occupancy retry interval (ms).
pub type BundleSpawnFacts = (Vec<ActivationSpawnPoint>, u64);

pub type BundleBossSpawnFacts = (
    String,
    String,
    (i32, i32, i16),
    oteryn_gameplay_content::content::BossPolicy,
);

/// CREATURE-AI-0 §6.3: the occupancy retry interval of a bundle spawn (the D116 value).
pub const BUNDLE_OCCUPANCY_RETRY_MS: u64 = 5_000;

/// Each ordinary bundle source retains its authored points in order, including timed ones.
pub fn table_activation_spawns(
    table: &oteryn_world_bundle::spawn::Table,
    profile: impl Fn(&str) -> Option<(u64, bool)>,
) -> Option<Vec<BundleSpawnFacts>> {
    table_activation_spawns_with_eligibility(table, profile, |_| None)
}

pub fn table_activation_spawns_with_eligibility(
    table: &oteryn_world_bundle::spawn::Table,
    profile: impl Fn(&str) -> Option<(u64, bool)>,
    eligibility: impl Fn(&str) -> Option<ProjectV2SpawnEligibility>,
) -> Option<Vec<BundleSpawnFacts>> {
    use oteryn_world_bundle::spawn::Period;
    // Each creature's profile is resolved once, on its first active point.
    let mut profiles = vec![None; table.creatures.len()];
    let mut out = Vec::with_capacity(table.sources.len());
    for source in &table.sources {
        let z = i16::from(source.floor).checked_neg()?;
        let mut points = Vec::with_capacity(source.points.len());
        for point in &source.points {
            let index = usize::try_from(point.creature).ok()?;
            let creature = table.creatures.get(index)?;
            if point.boss_policy.is_some() {
                continue;
            }
            let resolved = profiles.get_mut(index)?;
            let (health, blockable, spawn_eligibility) = match *resolved {
                Some(known) => known,
                None => {
                    let (health, blockable) = profile(&creature.key)?;
                    let mut spawn_eligibility = eligibility(&creature.key);
                    // The current bundle format encodes All and Night. The qualified
                    // creature profile adds Day and the source's underground exception.
                    if creature.period == Period::Night {
                        spawn_eligibility = Some(ProjectV2SpawnEligibility {
                            period: ProjectV2SpawnPeriod::Night,
                            ignore_period_underground: spawn_eligibility
                                .is_some_and(|policy| policy.ignore_period_underground),
                            blocked_by_nearby_players: blockable,
                        });
                    }
                    *resolved.insert((health, blockable, spawn_eligibility))
                }
            };
            points.push(ActivationSpawnPoint {
                weight: point.weight,
                position: (i32::from(point.x), i32::from(point.y), z),
                respawn_ms: u64::from(point.respawn_ms),
                creature: creature.key.clone(),
                initial_health: health,
                blockable,
                eligibility: spawn_eligibility,
            });
        }
        if !points.is_empty() {
            out.push((points, BUNDLE_OCCUPANCY_RETRY_MS));
        }
    }
    Some(out)
}

impl BundleWorld {
    /// Give another test case its own Channel map state on the same qualified bundle.
    #[cfg(any(test, feature = "test-support"))]
    pub fn fresh_channel_for_test(&self) -> Result<Self, BootRefusal> {
        self.for_scope(self.map.overlay.runtime_scope())
    }

    /// The same World for another Channel: it shares what this boot read and checked and starts
    /// with its own overlay, doors, map phases and other changing facts. The caller must serve
    /// both Channels from the same item definitions and the same reset day.
    pub fn for_channel(
        &self,
        world_id: WorldId,
        channel_id: ChannelId,
    ) -> Result<Self, BootRefusal> {
        self.for_scope(RuntimeScopeRefV1::channel(world_id, channel_id))
    }

    fn for_scope(&self, scope: RuntimeScopeRefV1) -> Result<Self, BootRefusal> {
        let map = BundleMap {
            entry_start: self.map.entry_start,
            overlay: ChannelOverlay::for_scope(Arc::clone(&self.base), scope),
            facts: self.map.facts.for_channel(),
            floors: Arc::clone(&self.map.floors),
            spell_tiles: Arc::new(self.map.spell_tiles.fork_without_phases()),
            herald_rune_fields: Default::default(),
        }
        .bind_phase_owner()?;
        Ok(Self {
            source_bases: Arc::clone(&self.source_bases),
            daily: self.daily.clone(),
            recipes: self.recipes.clone(),
            base: Arc::clone(&self.base),
            map,
            map_revision: self.map_revision.clone(),
            start: self.start,
            blocked: Arc::clone(&self.blocked),
            spawns: Arc::clone(&self.spawns),
        })
    }

    /// SPAWN-1b (CREATURE-AI-0 §6.1): the bundle's spawn family as activation spawn sources; see
    /// [`table_activation_spawns`].
    pub fn activation_spawns(
        &self,
        profile: impl Fn(&str) -> Option<(u64, bool)>,
    ) -> Option<Vec<BundleSpawnFacts>> {
        self.activation_spawns_with_eligibility(profile, |_| None)
    }

    pub fn activation_spawns_with_eligibility(
        &self,
        profile: impl Fn(&str) -> Option<(u64, bool)>,
        eligibility: impl Fn(&str) -> Option<ProjectV2SpawnEligibility>,
    ) -> Option<Vec<BundleSpawnFacts>> {
        let mut sources =
            table_activation_spawns_with_eligibility(&self.spawns, &profile, eligibility)?;
        let gates = oteryn_gameplay_world_change::bindings::layer_spawn_gates().ok()?;
        for gate in gates {
            if self.base.active_layers().contains(&gate.layer) {
                if gate.additional_homes.is_empty() {
                    continue;
                }
                let template = sources
                    .iter()
                    .flat_map(|(points, _)| points)
                    .find(|point| {
                        point.creature == gate.creature && gate.homes.contains(&point.position)
                    })?
                    .clone();
                for &position in &gate.additional_homes {
                    if !sources
                        .iter()
                        .flat_map(|(points, _)| points)
                        .any(|point| point.creature == gate.creature && point.position == position)
                    {
                        sources.push((
                            vec![ActivationSpawnPoint {
                                position,
                                ..template.clone()
                            }],
                            BUNDLE_OCCUPANCY_RETRY_MS,
                        ));
                    }
                }
            } else {
                for (points, _) in &mut sources {
                    points.retain(|point| !gate.owns(&point.creature, &point.position));
                }
            }
        }
        sources.retain(|(points, _)| !points.is_empty());
        if !self.base.active_layers().is_empty()
            || self
                .daily
                .as_ref()
                .is_some_and(|day| day.recipes.installed())
        {
            // A layer may replace previously admitted ground. Recheck the composed map
            // before handing ordinary source points to the creature owner.
            for (points, _) in &mut sources {
                points.retain(|point| {
                    if self.recipes.owns_spawn(point.position) {
                        return false;
                    }
                    let (x, y, z) = point.position;
                    let (Ok(x), Ok(y), Ok(floor)) =
                        (u16::try_from(x), u16::try_from(y), i8::try_from(-z))
                    else {
                        return false;
                    };
                    let at = TilePos { x, y, floor };
                    enterable(&self.base, &self.blocked, at)
                        && !self.map.facts.doors().blocks(at)
                        && self
                            .base
                            .tile(x, y, floor)
                            .is_some_and(|tile| !tile.protection_zone())
                });
            }
            sources.retain(|(points, _)| !points.is_empty());
        }
        if let Some(daily) = &self.daily {
            sources.extend(super::daily::grimvale_spawns(self, daily, &profile)?);
            if let Some(variants) = &daily.variants {
                super::daily::variant_spawns(self, variants, &mut sources, &profile)?;
            }
            if let Some(spawns) = &daily.rotating_spawns {
                sources.extend(super::daily::rotating_spawns(self, spawns, &profile)?);
            }
        }
        Some(sources)
    }

    /// Boss placements are kept separate from ordinary activation/respawn sources.
    pub fn boss_spawns(&self) -> Vec<BundleBossSpawnFacts> {
        let mut out = Vec::new();
        for source in &self.spawns.sources {
            for (ordinal, point) in source.points.iter().enumerate() {
                if let Some(policy) = point.boss_policy {
                    out.push((
                        format!("{}:{ordinal}", source.key),
                        self.spawns.creatures[point.creature as usize].key.clone(),
                        (
                            i32::from(point.x),
                            i32::from(point.y),
                            -i16::from(source.floor),
                        ),
                        policy,
                    ));
                }
            }
        }
        out
    }

    /// Test only: this World with `table` as its spawn family (a booted bundle carries the
    /// table its `spawn` section decoded to).
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_spawns_for_test(mut self, table: oteryn_world_bundle::spawn::Table) -> Self {
        self.spawns = Arc::new(table);
        self
    }

    pub fn base(&self) -> &Arc<WorldBase> {
        &self.base
    }

    pub fn overlay(&self) -> &ChannelOverlay {
        &self.map.overlay
    }

    /// The production map facts of the bundle.
    pub fn facts(&self) -> &BundleFacts {
        &self.map.facts
    }

    /// The tiles of this bundle that change floors (MAP-FLOOR-1).
    pub fn floors(&self) -> &FloorTable {
        &self.map.floors
    }

    pub fn map_revision(&self) -> &str {
        &self.map_revision
    }

    /// The Channel pin's map-revision identity of this bundle: SHA-256 over its
    /// `sha256:<digest>` map revision, the form a qualified entry room's pin carries.
    pub fn map_revision_digest(&self) -> [u8; 32] {
        Sha256::digest(self.map_revision.as_bytes()).into()
    }

    /// The Channel pin's frame identity of this bundle in `world`: SHA-256 over the World, the
    /// bundle coordinate frame and the map revision, so no bundle position shares an entry
    /// room's frame binding.
    pub fn frame_binding_digest(&self, world: WorldId) -> [u8; 32] {
        bundle_frame_binding_digest(world, self.map_revision())
    }

    pub fn start(&self) -> TilePos {
        self.start
    }

    /// Whether a player can enter `pos`.
    pub fn enterable(&self, pos: TilePos) -> bool {
        !self
            .map
            .facts
            .quest_callback_blocked(&self.base, pos, self.blocked.contains(&pos))
            && !self.map.facts.doors().blocks(pos)
    }

    /// Static STEP collision from the same qualified bundle facts as the movement index.
    #[cfg(any(test, feature = "test-support"))]
    pub fn qualification_step_ground(&self, pos: TilePos) -> super::floor::Ground {
        use super::floor::Ground;

        if self.facts().blocks_player_entry(pos, |_| false) {
            return Ground::Blocked;
        }
        match self.map.collision_at(&self.blocked, pos) {
            None => Ground::Absent,
            Some(CollisionClass::Blocked) => Ground::Blocked,
            Some(CollisionClass::Walkable) => Ground::Walkable,
        }
    }

    /// The first statically enterable landing for a fixed ladder's USE.
    #[cfg(any(test, feature = "test-support"))]
    pub fn qualification_ladder_landing(&self, ladder: TilePos) -> Option<TilePos> {
        let floor = ladder.floor.checked_add(1).filter(|floor| *floor <= 0)?;
        super::floor::UPSTAIRS_OFFSETS.iter().find_map(|&(dx, dy)| {
            let next = TilePos {
                x: ladder.x.checked_add_signed(dx as i16)?,
                y: ladder.y.checked_add_signed(dy as i16)?,
                floor,
            };
            (self.qualification_step_ground(next) == super::floor::Ground::Walkable).then_some(next)
        })
    }

    /// An ordinary closed doorway the qualification client can open with USE.
    #[cfg(any(test, feature = "test-support"))]
    pub fn qualification_door_to_open(&self, pos: TilePos) -> Option<u64> {
        use super::door::AuthoredClosedDoor::{KeyUnlocked, Plain};

        let doors = self.facts().doors();
        if !doors.blocks(pos)
            || self
                .facts()
                .quest_callback_blocked(&self.base, pos, self.blocked.contains(&pos))
            || self.facts().blocks_player_entry(pos, |_| false)
        {
            return None;
        }
        let cell = self.base.tile(pos.x, pos.y, pos.floor)?;
        (0..cell.depths().iter().filter(|&&depth| depth == 0).count())
            .filter_map(|ordinal| super::view::placement_key(pos, u8::try_from(ordinal).ok()?))
            .find(|&key| {
                matches!(doors.authored_closed(key), Some(Plain | KeyUnlocked))
                    && !doors.open_at(key)
                    && !doors.blocks_except(pos, Some(key))
            })
    }

    /// The composed tile's pacing speed, with the default from
    /// [`crate::movement::speed::EngineeringGroundSpeed`] when no speed is stored.
    pub fn ground_speed(&self, pos: TilePos) -> u16 {
        self.map.ground_speed_at(pos)
    }

    /// The Channel's movement cells over this bundle: `entry`'s scope in the bundle's frame and
    /// `map_revision`, with the bundle collision index, which also carries the Channel's map
    /// view ([`BundleCollisionIndex::map`]).
    pub fn movement_cells(
        &self,
        entry: &NativeEntryMovementCells,
    ) -> Result<NativeEntryMovementCells, ContentError> {
        let mut scope = entry.scope().clone();
        scope.coordinate_frame = CoordinateFrameRef::new(BUNDLE_FRAME)?;
        scope.map_revision = MapRevisionRef::new(&self.map_revision)?;
        let index = BundleCollisionIndex(Arc::new(BundleCollisionData {
            source_bases: Arc::clone(&self.source_bases),
            scope: scope.clone(),
            base: Arc::clone(&self.base),
            blocked: Arc::clone(&self.blocked),
            map: Arc::clone(&self.map),
            activity_bounds: None,
            activity_exit: None,
        }));
        Ok(NativeEntryMovementCells::from_bundle(
            entry,
            scope,
            index,
            Arc::clone(&self.map.spell_tiles),
        ))
    }
}

/// What domain 17 of a bundle World's Channel is composed from: the Channel overlay, which stays
/// empty until MAP-CUTOVER-1c (§1.2), and the bundle's map facts.
#[derive(Debug)]
pub struct BundleMap {
    /// The bundle-authored entry anchor, also used by basic Cyclopedia content.
    pub entry_start: TilePos,
    pub overlay: ChannelOverlay,
    pub facts: BundleFacts,
    pub floors: Arc<FloorTable>,
    /// The spell tile facts of the bundle (BUNDLE-TILES-1).
    pub spell_tiles: Arc<BundleSpellTiles>,
    herald_rune_fields: std::sync::RwLock<BTreeSet<TilePos>>,
}

impl GroundSpeedSource for BundleMap {
    fn ground_speed(&self, cell: LogicalCell) -> u16 {
        tile_pos(cell).map_or(0, |pos| self.ground_speed_at(pos))
    }
}

impl BundleMap {
    fn ground_speed_at(&self, pos: TilePos) -> u16 {
        super::view::ground_speed(self.overlay.base(), &self.facts, pos).unwrap_or(0)
    }

    /// House snapshots read the authored ground under their own custody.
    pub fn house_ground_speed(&self, pos: TilePos) -> u16 {
        super::view::ground_speed(self.overlay.base(), &self.facts.base_only(), pos).unwrap_or(0)
    }

    /// The current Instance's spell lane replaces this with qualified durable Ground.
    pub fn replace_herald_rune_fields(
        &self,
        scope: crate::foundation::RuntimeScopeRefV1,
        fields: BTreeSet<TilePos>,
    ) -> bool {
        if self.overlay.runtime_scope() != scope
            || !matches!(scope, crate::foundation::RuntimeScopeRefV1::Instance { .. })
        {
            return false;
        }
        let Ok(mut current) = self.herald_rune_fields.write() else {
            return false;
        };
        *current = fields;
        true
    }

    fn bind_phase_owner(self) -> Result<Arc<Self>, BootRefusal> {
        let map = Arc::new(self);
        if !map
            .spell_tiles
            .install_phases(map.facts.phase_spell_owner(&map))
        {
            return Err(BootRefusal::Load(LoadError::Bundle(
                oteryn_world_bundle::Error::Format("map phase owner already bound".into()),
            )));
        }
        Ok(map)
    }

    /// Semantic publication only; caller retains the fenced current Channel turn.
    pub fn publish_feroxa_phase(
        &self,
        firing: [u8; 16],
        phase: u8,
        source: [u8; 32],
        tiles: Vec<super::facts::FeroxaPhaseTile>,
    ) -> bool {
        matches!(
            self.overlay.runtime_scope(),
            crate::foundation::RuntimeScopeRefV1::Channel { .. }
        ) && self
            .facts
            .publish_feroxa_phase(firing, phase, source, tiles)
    }

    fn collision_at(&self, blocked: &BTreeSet<TilePos>, pos: TilePos) -> Option<CollisionClass> {
        let base = self.overlay.base();
        if base.tile(pos.x, pos.y, pos.floor).is_none() && !self.facts.phase_contains(pos) {
            return None;
        }
        let cell = LogicalCell {
            x: i32::from(pos.x),
            y: i32::from(pos.y),
            z: -i32::from(pos.floor),
        };
        Some(
            if !self
                .facts
                .quest_callback_blocked(base, pos, blocked.contains(&pos))
                && !super::floor::CellBlocker::blocks(&self.facts, cell)
            {
                CollisionClass::Walkable
            } else {
                CollisionClass::Blocked
            },
        )
    }

    pub fn zone_flags(&self, pos: TilePos) -> Option<(bool, bool)> {
        if let Some(flags) = self.facts.phase_zones(pos).ok()? {
            return Some(flags);
        }
        let tile = self.overlay.base().tile(pos.x, pos.y, pos.floor)?;
        Some((tile.no_logout(), tile.protection_zone()))
    }
}

/// The collision of a Channel's movement cells over a world bundle: a tile is Walkable when it
/// is enterable, Blocked when it exists but is not, and Absent outside the map.
#[derive(Debug, Clone)]
struct BundleCollisionData {
    source_bases: Arc<crate::content::QualifiedBundleSourceBases>,
    scope: EngineeringStaticCellScope,
    base: Arc<WorldBase>,
    blocked: Arc<BTreeSet<TilePos>>,
    map: Arc<BundleMap>,
    activity_bounds: Option<[i32; 6]>,
    activity_exit: Option<LogicalCell>,
}

impl PartialEq for BundleCollisionData {
    fn eq(&self, other: &Self) -> bool {
        self.scope == other.scope
            && self.base.digest() == other.base.digest()
            && self.blocked == other.blocked
            && self.activity_bounds == other.activity_bounds
            && self.activity_exit == other.activity_exit
            && self.map.overlay.runtime_scope() == other.map.overlay.runtime_scope()
    }
}

impl Eq for BundleCollisionData {}

impl BundleCollisionData {
    pub fn lookup(
        &self,
        scope: &EngineeringStaticCellScope,
        cell: LogicalCell,
    ) -> Result<CollisionClass, StaticCellEngineError> {
        if scope != &self.scope {
            return Err(StaticCellEngineError::ScopeMismatch);
        }
        let pos = tile_pos(cell).ok_or(StaticCellEngineError::Absent)?;
        if self.activity_bounds.is_some_and(|bounds| {
            !super::activity_footprint_contains(bounds, self.activity_exit, pos)
        }) {
            return Err(StaticCellEngineError::Absent);
        }
        self.map
            .collision_at(&self.blocked, pos)
            .ok_or(StaticCellEngineError::Absent)
    }
}

impl crate::content::native_cell_lookup::BundleCollisionLookup for BundleCollisionData {
    fn activity_region(
        &self,
        bounds: [i32; 6],
        instance: Option<[u8; 16]>,
        start: [i32; 3],
    ) -> Option<BundleCollisionIndex> {
        self.activity_region_inner(bounds, instance, start, None)
    }
    fn activity_region_with_exit(
        &self,
        bounds: [i32; 6],
        instance: Option<[u8; 16]>,
        start: [i32; 3],
        exit: LogicalCell,
    ) -> Option<BundleCollisionIndex> {
        self.activity_region_inner(bounds, instance, start, Some(exit))
    }
    fn for_activity_instance(&self, instance: [u8; 16]) -> Option<BundleCollisionIndex> {
        let start = self.map.entry_start;
        self.activity_region_inner(
            self.activity_bounds?,
            Some(instance),
            [
                i32::from(start.x),
                i32::from(start.y),
                -i32::from(start.floor),
            ],
            self.activity_exit,
        )
    }
    fn lookup(
        &self,
        scope: &EngineeringStaticCellScope,
        cell: LogicalCell,
    ) -> Result<CollisionClass, StaticCellEngineError> {
        self.lookup(scope, cell)
    }
    fn herald_fire_field(&self, instance: [u8; 16], cell: LogicalCell) -> Option<bool> {
        if !matches!(self.map.overlay.runtime_scope(),
            crate::foundation::RuntimeScopeRefV1::Instance { instance_id, .. } if instance_id == instance)
        {
            return None;
        }
        let pos = crate::content::bundle_spell_tiles::tile_pos(cell)?;
        let tile = super::view::compose_tile(&self.map.overlay, &self.map.facts, pos).ok()??;
        Some(
            tile.entries
                .iter()
                .any(|entry| matches!(entry.facts.appearance_id, 2118..=2120))
                || self.map.herald_rune_fields.read().ok()?.contains(&pos),
        )
    }

    fn house_tiles_present(
        &self,
        scope: &EngineeringStaticCellScope,
    ) -> Result<bool, StaticCellEngineError> {
        if scope != &self.scope {
            return Err(StaticCellEngineError::ScopeMismatch);
        }
        Ok(self.map.facts.has_house_tiles())
    }

    fn source_capture_cell_count(&self) -> Option<usize> {
        Some(self.base.tile_count())
    }
    fn source_bases(&self) -> Option<&crate::content::QualifiedBundleSourceBases> {
        Some(&self.source_bases)
    }
    fn same_index(
        &self,
        other: &dyn crate::content::native_cell_lookup::BundleCollisionLookup,
    ) -> bool {
        (other as &dyn std::any::Any)
            .downcast_ref::<Self>()
            .is_some_and(|other| self == other)
    }
}
impl BundleCollisionData {
    fn activity_region_inner(
        &self,
        bounds: [i32; 6],
        instance: Option<[u8; 16]>,
        start: [i32; 3],
        exit: Option<LogicalCell>,
    ) -> Option<BundleCollisionIndex> {
        if let Some(exit) = exit
            && self.lookup(&self.scope, exit).ok() != Some(CollisionClass::Walkable)
        {
            return None;
        }
        if self.activity_bounds.is_some_and(|[a, b, c, d, e, f]| {
            let [x0, y0, x1, y1, z0, z1] = bounds;
            x0 < a || y0 < b || x1 > c || y1 > d || z0 < e || z1 > f
        }) {
            return None;
        }
        let runtime_scope = match instance {
            Some(id) => {
                crate::foundation::RuntimeScopeRefV1::instance(self.scope.world_id, id).ok()?
            }
            None => self.map.overlay.runtime_scope(),
        };
        let base = Arc::new(match exit {
            Some(_) => self.base.activity_region_with_exit(bounds, exit)?,
            None => self.base.activity_region(bounds)?,
        });
        let cell = LogicalCell {
            x: start[0],
            y: start[1],
            z: start[2],
        };
        let entry_start = tile_pos(cell)?;
        let mut tile_shapes = Vec::with_capacity(base.tile_count());
        for (floor, x, y, _) in base.tiles() {
            let old = self.map.spell_tiles.base.tile_index(x, y, floor)?;
            tile_shapes.push(*self.map.spell_tiles.tiles.get(old)?);
        }
        let spell_tiles = Arc::new(BundleSpellTiles {
            phases: Default::default(),
            base: Arc::clone(&base) as Arc<dyn crate::content::bundle_spell_tiles::BundleTileBase>,
            tiles: tile_shapes.into(),
            shapes: self.map.spell_tiles.shapes.clone(),
        });
        let map = BundleMap {
            entry_start,
            overlay: ChannelOverlay::for_scope(Arc::clone(&base), runtime_scope),
            facts: match exit {
                Some(_) => self.map.facts.activity_region_with_exit(bounds, exit),
                None => self.map.facts.activity_region(bounds),
            },
            floors: Arc::new(match exit {
                Some(_) => self.map.floors.activity_region_with_exit(bounds, exit),
                None => self.map.floors.activity_region(bounds),
            }),
            spell_tiles,
            herald_rune_fields: Default::default(),
        }
        .bind_phase_owner()
        .ok()?;
        let view = Self {
            // The region retains the same source bases qualified from the
            // complete compiled Bundle bytes; clipping never invents geometry.
            source_bases: Arc::clone(&self.source_bases),
            scope: self.scope.clone(),
            base,
            blocked: Arc::new(
                self.blocked
                    .iter()
                    .filter(|pos| super::activity_footprint_contains(bounds, exit, **pos))
                    .copied()
                    .collect(),
            ),
            map,
            activity_bounds: Some(bounds),
            activity_exit: exit,
        };
        if view.lookup(&self.scope, cell).ok() != Some(CollisionClass::Walkable) {
            return None;
        }
        Some(BundleCollisionIndex(Arc::new(view)))
    }
}

pub use crate::content::native_cell_lookup::BundleCollisionIndex;
pub trait BundleCollisionIndexExt {
    fn map(&self) -> &BundleMap;
    fn fork_activity(
        &self,
        scope: crate::foundation::RuntimeScopeRefV1,
        bounds: [i32; 6],
    ) -> Option<BundleCollisionIndex>;
}

impl BundleCollisionIndexExt for BundleCollisionIndex {
    fn fork_activity(
        &self,
        scope: crate::foundation::RuntimeScopeRefV1,
        bounds: [i32; 6],
    ) -> Option<BundleCollisionIndex> {
        if let Some(parent) = self.0.parent_index() {
            return parent.fork_activity(scope, bounds);
        }
        let source =
            (self.0.as_ref() as &dyn std::any::Any).downcast_ref::<BundleCollisionData>()?;
        if !matches!(scope, crate::foundation::RuntimeScopeRefV1::Instance { .. })
            || scope.world_id() != source.scope.world_id
            || bounds[0] > bounds[2]
            || bounds[1] > bounds[3]
            || bounds[4] > bounds[5]
            || bounds[2]
                .checked_sub(bounds[0])
                .is_none_or(|span| span > 255)
            || bounds[3]
                .checked_sub(bounds[1])
                .is_none_or(|span| span > 255)
            || bounds[4] < 0
            || bounds[5] > 15
            || source.activity_bounds.is_some_and(|[a, b, c, d, e, f]| {
                bounds[0] < a
                    || bounds[1] < b
                    || bounds[2] > c
                    || bounds[3] > d
                    || bounds[4] < e
                    || bounds[5] > f
            })
        {
            return None;
        }
        let map = BundleMap {
            entry_start: source.map.entry_start,
            overlay: ChannelOverlay::for_scope(Arc::clone(&source.base), scope),
            facts: source.map.facts.activity_copy(bounds),
            floors: Arc::clone(&source.map.floors),
            spell_tiles: Arc::new(source.map.spell_tiles.fork_without_phases()),
            herald_rune_fields: Default::default(),
        }
        .bind_phase_owner()
        .ok()?;
        Some(BundleCollisionIndex(Arc::new(BundleCollisionData {
            source_bases: Arc::clone(&source.source_bases),
            scope: source.scope.clone(),
            base: Arc::clone(&source.base),
            blocked: Arc::clone(&source.blocked),
            map,
            activity_bounds: Some(bounds),
            activity_exit: None,
        })))
    }

    /// The Channel's map view over the same bundle.
    #[expect(
        clippy::expect_used,
        reason = "the bundle port is constructed only here from BundleCollisionData"
    )]
    fn map(&self) -> &BundleMap {
        if let Some(parent) = self.0.parent_index() {
            return parent.map();
        }
        &(self.0.as_ref() as &dyn std::any::Any)
            .downcast_ref::<BundleCollisionData>()
            .expect("bundle map owner")
            .map
    }
}

#[cfg(any(test, feature = "test-support"))]
pub mod tests {
    #![cfg_attr(not(test), allow(dead_code, unused_imports))]
    #![allow(clippy::expect_used)]
    use super::*;
    use crate::movement::{
        CardinalStep, MovementEngineeringSelection, MovementError, MovementOwnerTurn,
        MovementTurnOutcome,
    };
    use std::error::Error;
    use std::num::NonZeroUsize;
    use {
        crate::foundation::{ChannelRuntimeV1, GameSessionId, MovementLocalPosition, NodeId},
        oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin,
    };

    #[test]
    fn nomads_projection_admits_only_selected_cache_and_spawn_points() -> Result<(), Box<dyn Error>>
    {
        use oteryn_gameplay_quests::quest::world_callbacks::{self, Trigger};
        use oteryn_gameplay_world_change::variants::{NomadCamp, nomads};
        use oteryn_world_bundle::{bundle, sector, writer};
        let callbacks: Vec<_> = world_callbacks::load()?
            .into_iter()
            .filter(|row| row.quest == "oteryn:quest.authored.nomads_mini_world_change")
            .collect();
        assert!(!callbacks.is_empty());
        let (bytes, mut load) = self::bundle();
        let mut base = bundle::read(&bytes)?;
        base.manifest.palette[0].key = "oteryn:terrain.tibia.i231".into();
        let source = nomads(None)?;
        let mut spawn_cells = BTreeSet::new();
        for spawn in source
            .group
            .variants
            .iter()
            .flat_map(|variant| &variant.spawns)
        {
            spawn_cells.insert(spawn.position);
        }
        let mut sectors = std::collections::BTreeMap::new();
        for (x, y, z) in spawn_cells.iter().copied() {
            base.manifest.world.max_x = base.manifest.world.max_x.max(x + 1);
            base.manifest.world.max_y = base.manifest.world.max_y.max(y + 1);
            sectors
                .entry((-z, x / 32, y / 32))
                .or_insert_with(Vec::new)
                .push(sector::Tile {
                    x,
                    y,
                    flags: 0,
                    house: 0,
                    zones: Vec::new(),
                    items: vec![sector::Item {
                        palette: 0,
                        depth: 0,
                        attrs: Default::default(),
                    }],
                });
        }
        for row in &callbacks {
            let at = row.selector.position.ok_or("camp position")?;
            base.manifest.world.max_x = base.manifest.world.max_x.max(at.x + 1);
            base.manifest.world.max_y = base.manifest.world.max_y.max(at.y + 1);
        }
        base.sectors
            .extend(sectors.into_iter().map(|((floor, sx, sy), mut tiles)| {
                tiles.sort_by_key(|tile| (tile.y, tile.x));
                bundle::Sector {
                    floor,
                    sx,
                    sy,
                    tiles,
                }
            }));
        base.sectors
            .sort_by_key(|sector| (sector.floor, sector.sy, sector.sx));
        let bytes = writer::write(&base.manifest, &base.sectors, &Default::default())?;
        load.digest = bundle::read(&bytes)?.digest;
        for camp in NomadCamp::ALL.map(Some).into_iter().chain([None]) {
            let selected = nomads(camp)?;
            let day = super::super::daily::DailyMap {
                recipes: Default::default(),
                unavailable_variants: Vec::new(),
                seed: [0; 32],
                fungus: false,
                lumberjack: false,
                thornfire_stage: 0,
                seasonal_items: Vec::new(),
                grimvale_full_moon: false,
                items: Vec::new(),
                trader: None,
                rotating_spawns: None,
                variants: Some(selected.clone()),
                lake_state: None,
            };
            let world = check(bytes.clone(), pins(load.clone(), 2))?
                .with_daily_map(day)
                .boot(
                    WorldId::decode(&id(1))?,
                    ChannelId::decode(&id(2))?,
                    |key| {
                        items(key).or_else(|| {
                            let appearance = super::super::palette_appearance(key)?;
                            Some(ItemDefinition {
                                reference: std::num::NonZeroU32::new(u32::from(appearance) + 1)?,
                                solid: Some(false),
                                blocks_projectile: false,
                                pickupable: false,
                                door: false,
                            })
                        })
                    },
                )?;
            for row in &callbacks {
                let at = row.selector.position.ok_or("cache selector position")?;
                let pos = TilePos {
                    x: at.x,
                    y: at.y,
                    floor: at.floor,
                };
                let placement =
                    crate::map::view::placement_key(pos, u8::from(row.trigger == Trigger::Use))
                        .ok_or("cache placement")?;
                let matching = camp.is_some_and(|camp| {
                    row.world_change
                        .as_deref()
                        .and_then(|key| key.strip_prefix("nomads/"))
                        == Some(camp.key())
                });
                assert_eq!(
                    world.facts().quest_callback_matches(
                        placement,
                        row.selector.unique,
                        row.selector.action,
                        row.selector.appearance
                    ),
                    matching,
                    "{}",
                    row.key
                );
                if matching && row.trigger == Trigger::StepIn {
                    assert!(world.enterable(pos));
                }
            }
            let spawns = world
                .activation_spawns(|_| Some((100, false)))
                .ok_or("spawn facts")?;
            let points: BTreeSet<_> = spawns
                .into_iter()
                .flat_map(|(points, _)| points.into_iter())
                .map(|point| (point.position, point.creature))
                .collect();
            let expected: BTreeSet<_> = selected
                .active()
                .into_iter()
                .flat_map(|variant| &variant.spawns)
                .map(|spawn| {
                    let (x, y, z) = spawn.position;
                    (
                        (i32::from(x), i32::from(y), i16::from(z)),
                        spawn.creature.clone(),
                    )
                })
                .collect();
            assert_eq!(points, expected);
        }
        Ok(())
    }

    /// SPAWN-1b (Codex P1 on #1981): a bundle source stays one runtime source whatever its
    /// points mix, including timed points and sources comprised entirely of them.
    #[test]
    fn spawn1b_keeps_each_bundle_source_whole_including_timed_points() {
        use oteryn_world_bundle::spawn::{Creature, Direction, Period, Point, Source, Table};
        let point = |creature, x, respawn_ms| Point {
            weight: None,
            creature,
            x,
            y: 5,
            direction: Direction::South,
            respawn_ms,
            boss_policy: None,
        };
        let creature = |key: &str, period| Creature {
            key: key.into(),
            period,
        };
        let source = |key: &str, floor, points| Source {
            key: key.into(),
            floor,
            x: 3,
            y: 5,
            points,
        };
        let table = Table {
            creatures: vec![
                creature("oteryn:creature.bat", Period::Night),
                creature("oteryn:creature.rat", Period::All),
                creature("oteryn:creature.wolf", Period::All),
            ],
            sources: vec![
                source(
                    "oteryn:spawn/a",
                    -7,
                    vec![
                        point(1, 1, 60_000),
                        point(0, 2, 60_000),
                        point(1, 3, 60_000),
                        point(2, 4, 30_000),
                        point(1, 5, 30_000),
                    ],
                ),
                source("oteryn:spawn/b", -7, vec![point(0, 6, 60_000)]),
                source("oteryn:spawn/c", -6, vec![point(2, 7, 45_000)]),
            ],
        };
        let calls = std::cell::Cell::new(0);
        let profile = |key: &str| {
            calls.set(calls.get() + 1);
            match key {
                "oteryn:creature.bat" => Some((30, false)),
                "oteryn:creature.rat" => Some((20, false)),
                "oteryn:creature.wolf" => Some((35, true)),
                _ => None,
            }
        };
        let facts = table_activation_spawns(&table, profile).expect("facts");
        let rat = |x, respawn_ms| {
            ActivationSpawnPoint::from((
                (x, 5, 7),
                respawn_ms,
                "oteryn:creature.rat".to_string(),
                20,
                false,
            ))
        };
        let wolf = |x, z, respawn_ms| {
            ActivationSpawnPoint::from((
                (x, 5, z),
                respawn_ms,
                "oteryn:creature.wolf".to_string(),
                35,
                true,
            ))
        };
        let bat = |x| ActivationSpawnPoint {
            weight: None,
            position: (x, 5, 7),
            respawn_ms: 60_000,
            creature: "oteryn:creature.bat".into(),
            initial_health: 30,
            blockable: false,
            eligibility: Some(ProjectV2SpawnEligibility {
                period: ProjectV2SpawnPeriod::Night,
                ignore_period_underground: false,
                blocked_by_nearby_players: false,
            }),
        };
        assert_eq!(
            facts,
            vec![
                (
                    vec![
                        rat(1, 60_000),
                        bat(2),
                        rat(3, 60_000),
                        wolf(4, 7, 30_000),
                        rat(5, 30_000)
                    ],
                    BUNDLE_OCCUPANCY_RETRY_MS,
                ),
                (vec![bat(6)], BUNDLE_OCCUPANCY_RETRY_MS),
                (vec![wolf(7, 6, 45_000)], BUNDLE_OCCUPANCY_RETRY_MS),
            ]
        );
        // Each served creature's profile is read once.
        assert_eq!(calls.get(), 3);
        // A creature the content does not serve refuses the family.
        assert!(table_activation_spawns(&table, |_| None).is_none());
        assert!(
            table_activation_spawns(&table, |key| (key == "oteryn:creature.rat")
                .then_some((20, false)))
            .is_none()
        );
        assert_eq!(
            table_activation_spawns(&Table::default(), profile),
            Some(vec![])
        );
    }

    /// SPAWN-1b: interleaved creatures keep their authored point order inside their source.
    #[test]
    fn spawn1b_keeps_point_order_for_interleaved_creatures() {
        use oteryn_world_bundle::spawn::{Creature, Direction, Period, Point, Source, Table};
        let point = |creature, x| Point {
            weight: None,
            creature,
            x,
            y: 5,
            direction: Direction::South,
            respawn_ms: 60_000,
            boss_policy: None,
        };
        let creature = |key: &str| Creature {
            key: key.into(),
            period: Period::All,
        };
        let table = Table {
            creatures: vec![
                creature("oteryn:creature.bat"),
                creature("oteryn:creature.rat"),
            ],
            sources: vec![Source {
                key: "oteryn:spawn/a".into(),
                floor: -7,
                x: 3,
                y: 5,
                points: vec![point(1, 1), point(0, 2), point(1, 3)],
            }],
        };
        let facts = table_activation_spawns(&table, |_| Some((20, false))).expect("facts");
        assert_eq!(facts.len(), 1);
        let order: Vec<(&str, i32)> = facts[0]
            .0
            .iter()
            .map(|point| (point.creature.as_str(), point.position.0))
            .collect();
        assert_eq!(
            order,
            vec![
                ("oteryn:creature.rat", 1),
                ("oteryn:creature.bat", 2),
                ("oteryn:creature.rat", 3),
            ]
        );
    }

    fn id(n: u8) -> [u8; 16] {
        [1, 0, 0, 0, 0, n, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, n]
    }

    /// One row at native floor -7 (legacy `z` 7): grass at x 1..=3, lava (not walkable) at x 4,
    /// grass under a wall at x 5, grass under a solid box at x 6 and under a loose coin at x 7.
    pub fn bundle() -> (Vec<u8>, BundlePins) {
        bundle_with_items("item:box", "item:coin")
    }

    /// [`bundle`] with `boxed` as palette Item id 0 (the solid box) and `coin` as Item id 1.
    pub fn bundle_with_items(boxed: &str, coin: &str) -> (Vec<u8>, BundlePins) {
        bundle_with_item_ids((boxed, 0), (coin, 1))
    }

    /// [`bundle_with_items`] with the compact Item ids the §1.6 index gives the two keys.
    pub fn bundle_with_item_ids(
        (boxed, boxed_id): (&str, u32),
        (coin, coin_id): (&str, u32),
    ) -> (Vec<u8>, BundlePins) {
        bundle_with_house(boxed, boxed_id, coin, coin_id, 0)
    }

    /// Existing bundle fixture with admitted, initially unplaced plant states.
    pub fn bundle_with_item_states(
        (boxed, boxed_id): (&str, u32),
        (coin, coin_id): (&str, u32),
        states: &[(&str, u32)],
    ) -> (Vec<u8>, BundlePins) {
        bundle_with_grass(boxed, boxed_id, coin, coin_id, 0, None, states)
    }

    /// [`bundle_with_item_ids`] with the house marker `door_house` on the tile at x 6.
    pub fn bundle_with_house(
        boxed: &str,
        boxed_id: u32,
        coin: &str,
        coin_id: u32,
        door_house: u32,
    ) -> (Vec<u8>, BundlePins) {
        bundle_with_grass(boxed, boxed_id, coin, coin_id, door_house, None, &[])
    }

    /// [`bundle`] whose grass is the Item key `item:grass` at Item id 2, routed to its walkable
    /// `ground` Terrain record, as the real World routes every ground (BOOT_WORLD_BUNDLE_REFUSED).
    pub fn bundle_with_item_grass() -> (Vec<u8>, BundlePins) {
        bundle_with_grass(
            "item:box",
            0,
            "item:coin",
            1,
            0,
            Some(("item:grass", 2)),
            &[],
        )
    }

    fn bundle_with_grass(
        boxed: &str,
        boxed_id: u32,
        coin: &str,
        coin_id: u32,
        door_house: u32,
        item_grass: Option<(&str, u32)>,
        states: &[(&str, u32)],
    ) -> (Vec<u8>, BundlePins) {
        use oteryn_world_bundle::sector::{Attrs, Item, Tile};
        use oteryn_world_bundle::writer::{
            self as bundle, BuildClass, Extent, Family, Identity, Manifest, PaletteEntry, Sector,
            Terrain, TerrainKind,
        };
        let terrain = |key: &str, id, kind, walkable: Option<bool>| PaletteEntry {
            key: key.into(),
            family: Family::Terrain,
            id,
            terrain: Some(Terrain {
                kind,
                walkable,
                ground_speed: walkable.map(|_| 150),
                blocks_projectile: None,
            }),
        };
        let item = |key: &str, id| PaletteEntry {
            key: key.into(),
            family: Family::Item,
            id,
            terrain: None,
        };
        let mut manifest = Manifest {
            subareas: Default::default(),
            format: bundle::FORMAT.into(),
            min_reader_version: bundle::VERSION,
            projection_class: "server".into(),
            compiler_version: "engineering".into(),
            build_class: BuildClass::Production,
            identity: Identity {
                project_format_version: "OTERYN_WORLD_PROJECT/v2".into(),
                world_schema_version: "world-schema-1".into(),
                content_revision: "rev-1".into(),
                ..Identity::default()
            },
            world: Extent {
                min_x: 0,
                min_y: 0,
                max_x: 32,
                max_y: 32,
                floors: vec![-7],
            },
            palette: vec![
                match item_grass {
                    Some((key, id)) => PaletteEntry {
                        family: Family::Item,
                        ..terrain(key, id, TerrainKind::Ground, Some(true))
                    },
                    None => terrain("terrain:grass", 0, TerrainKind::Ground, Some(true)),
                },
                terrain("terrain:lava", 1, TerrainKind::Ground, Some(false)),
                terrain("terrain:wall", 2, TerrainKind::Wall, None),
                item(boxed, boxed_id),
                item(coin, coin_id),
            ],
            draft_areas: Vec::new(),
            skipped_provisional_keys: Vec::new(),
            dropped_teleports: Vec::new(),
            spawns: Default::default(),
            npcs: Default::default(),
        };
        manifest
            .palette
            .extend(states.iter().map(|&(key, id)| item(key, id)));
        let entry = |palette| Item {
            palette,
            depth: 0,
            attrs: Attrs::default(),
        };
        let tile = |x, palettes: &[u32]| Tile {
            x,
            y: 0,
            flags: 0,
            house: if x == 6 { door_house } else { 0 },
            zones: Vec::new(),
            items: palettes.iter().map(|palette| entry(*palette)).collect(),
        };
        let sector = Sector {
            floor: -7,
            sx: 0,
            sy: 0,
            tiles: vec![
                tile(1, &[0]),
                tile(2, &[0]),
                tile(3, &[0]),
                tile(4, &[1]),
                tile(5, &[0, 2]),
                tile(6, &[0, 3]),
                tile(7, &[0, 4]),
            ],
        };
        let bytes =
            bundle::write(&manifest, &[sector], &Default::default()).expect("written bundle");
        let digest = bundle::read(&bytes).expect("read bundle").digest;
        let pins = BundlePins {
            digest,
            project_format_version: "OTERYN_WORLD_PROJECT/v2".into(),
            world_schema_version: "world-schema-1".into(),
            content_revision: "rev-1".into(),
            production: false,
        };
        (bytes, pins)
    }

    /// MAP-FLOOR-1: two floors of one row, whose palette keys are real appearance ids, so the
    /// content catalogue's `floor_change` facts apply. Legacy `z` 8 (native -8) has grass at
    /// x 0..=5 and an east stair (`i1950`) on x 1; `z` 7 (native -7) has grass at x 0..=2 (a solid
    /// box on x 1), a hole (Terrain `i293`, `down`) at x 3 and nothing beyond.
    pub fn floor_bundle() -> (Vec<u8>, BundlePins) {
        floor_bundle_with(false)
    }

    /// [`floor_bundle`], plus a stair up onto a hole whose floor below leads back to the stair
    /// (`cycle`): stair `i1947` (north) on `z` 8 at (3, 3) and (3, 2), the hole on `z` 7 at (3, 2).
    pub fn floor_bundle_with(cycle: bool) -> (Vec<u8>, BundlePins) {
        floor_bundle_of(cycle, false, false)
    }

    /// NEWHAVEN-TELEPORT-1: [`floor_bundle`], plus a row of teleports (palette Item `i37001`)
    /// on `z` 8 at `y` 1: (0, 1) to (5, 1), (3, 1) to the missing tile (9, 1) and (4, 1) to (6, 1)
    /// under a solid box; (5, 1) is plain grass in a protection zone (tile flag bit 0).
    pub fn teleport_bundle() -> (Vec<u8>, BundlePins) {
        floor_bundle_of(false, true, false)
    }

    /// Adds same-floor steps onto marble, grass and ground without waypoints.
    pub fn pacing_bundle() -> (Vec<u8>, BundlePins) {
        floor_bundle_of(false, false, true)
    }

    fn floor_bundle_of(cycle: bool, teleports: bool, pacing: bool) -> (Vec<u8>, BundlePins) {
        use oteryn_world_bundle::sector::{Attrs, Item, Tile};
        use oteryn_world_bundle::writer::{
            self as bundle, BuildClass, Extent, Family, Identity, Manifest, PaletteEntry, Sector,
            Terrain, TerrainKind,
        };
        let terrain = |key: &str, id| PaletteEntry {
            key: key.into(),
            family: Family::Terrain,
            id,
            terrain: Some(Terrain {
                kind: TerrainKind::Ground,
                walkable: Some(true),
                ground_speed: Some(150),
                blocks_projectile: None,
            }),
        };
        let item = |key: &str, id| PaletteEntry {
            key: key.into(),
            family: Family::Item,
            id,
            terrain: None,
        };
        let mut manifest = Manifest {
            subareas: Default::default(),
            format: bundle::FORMAT.into(),
            min_reader_version: bundle::VERSION,
            projection_class: "server".into(),
            compiler_version: "engineering".into(),
            build_class: BuildClass::Production,
            identity: Identity {
                project_format_version: "OTERYN_WORLD_PROJECT/v2".into(),
                world_schema_version: "world-schema-1".into(),
                content_revision: "rev-1".into(),
                ..Identity::default()
            },
            world: Extent {
                min_x: 0,
                min_y: 0,
                max_x: 32,
                max_y: 32,
                floors: vec![-8, -7],
            },
            palette: vec![
                terrain("oteryn:terrain.tibia.i100", 0),
                terrain("oteryn:terrain.tibia.i293", 1),
                item("oteryn:item.tibia.i1950", 0),
                item("oteryn:item.tibia.i100", 1),
                item("oteryn:item.tibia.i1947", 2),
            ],
            draft_areas: Vec::new(),
            skipped_provisional_keys: Vec::new(),
            dropped_teleports: Vec::new(),
            spawns: Default::default(),
            npcs: Default::default(),
        };
        let tile = |x, y, palettes: &[u32]| Tile {
            x,
            y,
            flags: 0,
            house: 0,
            zones: Vec::new(),
            items: palettes
                .iter()
                .map(|palette| Item {
                    palette: *palette,
                    depth: 0,
                    attrs: Attrs::default(),
                })
                .collect(),
        };
        // Palette indices: 0 grass, 1 hole, 2 east stair, 3 box, 4 north stair.
        let mut lower = vec![
            tile(0, 0, &[0]),
            tile(1, 0, &[0, 2]),
            tile(2, 0, &[0]),
            tile(3, 0, &[0]),
            tile(4, 0, &[0]),
            tile(5, 0, &[0]),
        ];
        let mut upper = vec![
            tile(0, 0, &[0]),
            tile(1, 0, &[0, 3]),
            tile(2, 0, &[0]),
            tile(3, 0, &[1]),
        ];
        if cycle {
            lower.push(tile(3, 2, &[0, 4]));
            lower.push(tile(3, 3, &[0, 4]));
            upper.push(tile(3, 2, &[1]));
        }
        if teleports {
            // Palette index 5: the New Haven forcefield Item.
            manifest.palette.push(item("oteryn:item.tibia.i37001", 3));
            let teleport = |x, to: (u16, u16)| {
                let mut tile = tile(x, 1, &[0, 5]);
                tile.items[1].attrs.teleport = Some((to.0, to.1, (-8i8).to_ne_bytes()[0]));
                tile
            };
            lower.extend([
                teleport(0, (5, 1)),
                teleport(3, (9, 1)),
                teleport(4, (6, 1)),
                Tile {
                    flags: 1,
                    ..tile(5, 1, &[0])
                },
                tile(6, 1, &[0, 3]),
            ]);
        }
        if pacing {
            let mut marble = terrain("oteryn:terrain.tibia.i409", 5);
            marble.terrain.as_mut().expect("terrain").ground_speed = Some(100);
            let mut no_waypoints = terrain("oteryn:terrain.tibia.i410", 6);
            let ground = no_waypoints.terrain.as_mut().expect("terrain");
            ground.walkable = Some(false);
            ground.ground_speed = Some(0);
            let mut slow_ground = terrain("terrain:slow", 7);
            slow_ground.terrain.as_mut().expect("terrain").ground_speed = Some(1);
            manifest.palette.extend([marble, no_waypoints, slow_ground]);
            lower.extend([
                tile(0, 1, &[5]),
                tile(1, 1, &[0]),
                tile(2, 1, &[6]),
                tile(3, 1, &[7]),
            ]);
        }
        for tiles in [&mut lower, &mut upper] {
            tiles.sort_by_key(|tile| (tile.y, tile.x));
        }
        let mut sectors = vec![
            Sector {
                floor: -8,
                sx: 0,
                sy: 0,
                tiles: lower,
            },
            Sector {
                floor: -7,
                sx: 0,
                sy: 0,
                tiles: upper,
            },
        ];
        if pacing {
            let vortex = "oteryn:terrain.tibia.i23049";
            let id = crate::content::static_surface_definition_id(vortex).expect("vortex id");
            let mut vortex = terrain(vortex, id);
            vortex.terrain.as_mut().expect("terrain").blocks_projectile = Some(false);
            let mut endcap = item("oteryn:item.tibia.i12113", 4);
            let mut marble = terrain("oteryn:terrain.tibia.i408", 8);
            marble.terrain.as_mut().expect("terrain").ground_speed = Some(100);
            endcap.terrain = marble.terrain;
            manifest.palette.extend([vortex, endcap, marble]);
            manifest.world.max_x = 33306;
            manifest.world.max_y = 32803;
            sectors.extend([
                Sector {
                    floor: -7,
                    sx: 33300 / 32,
                    sy: 32052 / 32,
                    tiles: vec![tile(33299, 32052, &[0]), tile(33300, 32052, &[6])],
                },
                Sector {
                    floor: -7,
                    sx: 32306 / 32,
                    sy: 32802 / 32,
                    tiles: (32306..=32307)
                        .map(|x| Tile {
                            house: 1,
                            ..tile(x, 32802, &[10])
                        })
                        .collect(),
                },
            ]);
            sectors.sort_by_key(|sector| (sector.floor, sector.sy, sector.sx));
        }
        let bytes =
            bundle::write(&manifest, &sectors, &Default::default()).expect("written bundle");
        let digest = bundle::read(&bytes).expect("read bundle").digest;
        let pins = BundlePins {
            digest,
            project_format_version: "OTERYN_WORLD_PROJECT/v2".into(),
            world_schema_version: "world-schema-1".into(),
            content_revision: "rev-1".into(),
            production: false,
        };
        (bytes, pins)
    }

    /// The served definitions of [`floor_bundle`]'s Items: the stairs and the forcefield are
    /// walkable, the box solid.
    pub fn floor_items(key: &str) -> Option<ItemDefinition> {
        let (reference, solid) = match key {
            "oteryn:item.tibia.i1950" => (1, Some(false)),
            "oteryn:item.tibia.i100" => (2, Some(true)),
            "oteryn:item.tibia.i1947" => (3, Some(false)),
            "oteryn:item.tibia.i37001" => (4, Some(false)),
            "oteryn:item.tibia.i12113" => (5, Some(false)),
            _ => return None,
        };
        Some(ItemDefinition {
            reference: std::num::NonZeroU32::new(reference)?,
            solid,
            blocks_projectile: solid == Some(true),
            pickupable: false,
            door: false,
        })
    }

    /// [`pins`] for [`floor_bundle`], starting on legacy `z` 8.
    pub fn floor_pins(bundle: BundlePins) -> BootPins {
        BootPins {
            start: TilePos {
                x: 0,
                y: 0,
                floor: -8,
            },
            ..pins(bundle, 0)
        }
    }

    /// The served definitions of the test bundle's Items: the §1.6 index places `item:box` at
    /// Item id 0 and `item:coin` at 1.
    pub fn items(key: &str) -> Option<ItemDefinition> {
        let (reference, solid, pickupable) = match key {
            "item:box" => (1, Some(true), false),
            "item:coin" => (2, Some(false), true),
            _ => return None,
        };
        Some(ItemDefinition {
            reference: std::num::NonZeroU32::new(reference)?,
            solid,
            blocks_projectile: solid == Some(true),
            pickupable,
            door: false,
        })
    }

    fn pins(bundle: BundlePins, x: u16) -> BootPins {
        let mut revision = String::from("sha256:");
        for byte in bundle.digest {
            revision.push_str(&format!("{byte:02x}"));
        }
        BootPins {
            bundle,
            map_revision: revision,
            start: TilePos { x, y: 0, floor: -7 },
        }
    }

    #[test]
    fn checked_bundle_boot_retains_the_exact_instance_scope() -> Result<(), Box<dyn Error>> {
        let (bytes, load) = bundle();
        let pins = pins(load, 2);
        let world = WorldId::decode(&id(1))?;
        let first_scope =
            RuntimeScopeRefV1::instance(world, id(2)).map_err(|error| format!("{error:?}"))?;
        let second_scope =
            RuntimeScopeRefV1::instance(world, id(3)).map_err(|error| format!("{error:?}"))?;
        let first = check(bytes.clone(), pins.clone())?.boot_for_scope(first_scope, items)?;
        let rebuilt = check(bytes.clone(), pins.clone())?.boot_for_scope(first_scope, items)?;
        let second = check(bytes, pins)?.boot_for_scope(second_scope, items)?;
        assert_eq!(first.map.overlay.runtime_scope(), first_scope);
        assert_eq!(second.map.overlay.runtime_scope(), second_scope);
        assert_eq!(first, rebuilt);
        assert_ne!(first, second);
        assert_eq!(first.map_revision_digest(), second.map_revision_digest());
        Ok(())
    }

    #[test]
    fn w05b_boot_refuses_a_layer_not_compiled_into_its_bundle() -> Result<(), Box<dyn Error>> {
        let (bytes, load) = bundle();
        let checked = check(bytes, pins(load, 2))?;
        assert!(checked.compose_layers(&["fury_gates/thais"]).is_err());
        let (bytes, load) = bundle();
        let checked = check(bytes, pins(load, 2))?;
        let world = checked
            .compose_admitted_layers(&["nightmare_isle/darashia-west"])?
            .boot(WorldId::decode(&id(1))?, ChannelId::decode(&id(2))?, items)?;
        assert!(
            world
                .base()
                .tile(2, 0, -7)
                .is_some_and(|tile| tile.walkable())
        );
        Ok(())
    }

    #[test]
    fn w05b_boot_composes_compiled_layer_before_collision_and_keeps_bundle_pin()
    -> Result<(), Box<dyn Error>> {
        let (bytes, mut load) = bundle();
        let mut decoded = bundle::read(&bytes)?;
        // Admit the main SP02 fungus ground and replacement states beside native gate geometry.
        let fungus_palette = decoded.manifest.palette.len() as u32;
        for appearance in [12065, 12059, 12060, 12061, 12062, 12063] {
            let mut entry = decoded.manifest.palette[0].clone();
            entry.key = format!("oteryn:item.tibia.i{appearance}");
            entry.family = bundle::Family::Item;
            entry.id = appearance;
            decoded.manifest.palette.push(entry);
        }
        decoded.manifest.world.max_x = decoded.manifest.world.max_x.max(33344);
        decoded.manifest.world.max_y = decoded.manifest.world.max_y.max(31851);
        decoded.manifest.world.floors = vec![-9, -7];
        decoded.sectors.insert(
            0,
            bundle::Sector {
                floor: -9,
                sx: 33312 / 32,
                sy: 31850 / 32,
                tiles: (33312..=33343)
                    .map(|x| oteryn_world_bundle::sector::Tile {
                        x,
                        y: 31850,
                        flags: 0,
                        house: 0,
                        zones: Vec::new(),
                        items: vec![oteryn_world_bundle::sector::Item {
                            palette: fungus_palette,
                            depth: 0,
                            attrs: Default::default(),
                        }],
                    })
                    .collect(),
            },
        );
        let served = |key: &str| {
            items(key).or_else(|| {
                let appearance: u32 = key.strip_prefix("oteryn:item.tibia.i")?.parse().ok()?;
                [12065, 12059, 12060, 12061, 12062, 12063]
                    .contains(&appearance)
                    .then_some(ItemDefinition {
                        reference: std::num::NonZeroU32::new(appearance + 1)?,
                        solid: Some(false),
                        blocks_projectile: false,
                        pickupable: false,
                        door: false,
                    })
            })
        };
        let mut replacement = decoded.sectors[1].tiles[1].clone();
        replacement.items[0].palette = 1; // source lava ground is not walkable
        replacement.flags = 1;
        decoded.layers.push(oteryn_world_bundle::layers::Layer {
            key: "fury_gates/thais".into(),
            palette: decoded.manifest.palette.clone(),
            sectors: vec![bundle::Sector {
                floor: -7,
                sx: 0,
                sy: 0,
                tiles: vec![replacement],
            }],
        });
        decoded.spawns = oteryn_world_bundle::spawn::Table {
            creatures: vec![oteryn_world_bundle::spawn::Creature {
                key: "oteryn:creature.silencer".into(),
                period: oteryn_world_bundle::spawn::Period::All,
            }],
            sources: vec![oteryn_world_bundle::spawn::Source {
                key: "oteryn:spawn.layer_test".into(),
                floor: -7,
                x: 3,
                y: 0,
                points: [2, 3]
                    .into_iter()
                    .map(|x| oteryn_world_bundle::spawn::Point {
                        weight: None,
                        creature: 0,
                        x,
                        y: 0,
                        direction: oteryn_world_bundle::spawn::Direction::North,
                        respawn_ms: 90000,
                        boss_policy: None,
                    })
                    .collect(),
            }],
        };
        decoded.manifest.spawns = bundle::SpawnCounts {
            sources: 1,
            points: 2,
        };
        let bytes = oteryn_world_bundle::writer::write_with_layers(
            &decoded.manifest,
            &decoded.sectors,
            &decoded.spawns,
            &decoded.npcs,
            &decoded.layers,
        )?;
        load.digest.copy_from_slice(&bytes[bytes.len() - 32..]);
        let dated = check(bytes.clone(), pins(load.clone(), 3))?.compose_epoch_layers(
            1,
            &["fury_gates/thais"],
            &["fury_gates/thais"],
        )?;
        assert!(
            dated.compose_epoch_layers(2, &[], &[]).is_err(),
            "an empty selection cannot relabel yesterday's geometry"
        );
        let offday = check(bytes.clone(), pins(load.clone(), 3))?
            .compose_layers_with_exits(&[], &["fury_gates/thais"])?
            .boot(WorldId::decode(&id(1))?, ChannelId::decode(&id(2))?, served)?;
        assert!(offday.base().active_layers().is_empty());
        assert_eq!(offday.base().exit_layers(), &["fury_gates/thais"]);
        assert!(
            offday
                .base()
                .tile(2, 0, -7)
                .is_some_and(|tile| tile.walkable())
        );
        let checked = check(bytes, pins(load.clone(), 3))?;
        let world = checked
            .compose_epoch_layers(1, &["fury_gates/thais"], &["fury_gates/thais"])?
            .with_daily_map(super::super::daily::DailyMap {
                recipes: Default::default(),
                unavailable_variants: Vec::new(),
                seed: [7; 32],
                lumberjack: false,
                fungus: true,
                thornfire_stage: 0,
                grimvale_full_moon: false,
                items: Vec::new(),
                seasonal_items: Vec::new(),
                trader: None,
                rotating_spawns: None,
                variants: None,
                lake_state: None,
            })
            .boot(WorldId::decode(&id(1))?, ChannelId::decode(&id(2))?, served)?;
        assert_eq!(world.base().digest(), load.digest);
        assert_eq!(world.base().active_layers(), &["fury_gates/thais"]);
        assert_eq!(world.base().exit_layers(), &["fury_gates/thais"]);
        assert_eq!(world.base().layer_epoch(), Some(1));
        let fungus_ids: Vec<_> = (33312..=33343)
            .map(|x| {
                world
                    .base()
                    .tile(x, 31850, -9)
                    .expect("admitted fungus tile")
                    .ids()[0]
            })
            .collect();
        assert!(
            fungus_ids.iter().any(|id| (12059..=12063).contains(id)),
            "active SP02 projection must transform fungus alongside the gate"
        );
        assert!(
            fungus_ids.contains(&12065),
            "the deterministic source chance also leaves ordinary fungus ground"
        );
        let changed = world.base().tile(2, 0, -7).ok_or("layer tile")?;
        assert!(changed.protection_zone());
        assert!(!changed.walkable());
        assert!(
            world
                .base()
                .tile(3, 0, -7)
                .is_some_and(|tile| tile.walkable())
        );
        assert!(world.activation_spawns(|_| None).is_none());
        let sources = world
            .activation_spawns(|key| (key == "oteryn:creature.silencer").then_some((5400, false)))
            .ok_or("source admission")?;
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0].0.len(), 1);
        assert_eq!(sources[0].0[0].position, (3, 0, 7));
        let world_id = WorldId::decode(&id(1))?;
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world_id,
            ChannelId::decode(&id(2))?,
            NodeId::decode(&id(3))?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            8,
            ChannelContentPin::test(world_id),
        )?;
        assert_eq!(runtime.begin_activation_spawn_sources(sources)?, 1);
        let progress = runtime.realize_activation_spawn_window(0)?;
        assert_eq!(progress.remaining, 0);
        assert_eq!(runtime.spawn_point_creatures().len(), 1);
        Ok(())
    }

    #[test]
    fn bundle_house_absence_comes_from_loaded_tiles_and_rejects_scope_substitution()
    -> Result<(), Box<dyn Error>> {
        let world_id = WorldId::decode(&id(1))?;
        let channel_id = ChannelId::decode(&id(2))?;
        let entry = crate::content::qualify_native_entry_room(world_id)?;
        assert!(!entry.movement_cells().house_tiles().is_known_empty());
        for house in [0, 42] {
            let (bytes, load) = bundle_with_house("item:box", 0, "item:coin", 1, house);
            let world = boot(&bytes, &pins(load, 2), world_id, channel_id, items)?;
            let cells = world.movement_cells(entry.movement_cells())?;
            assert_eq!(cells.house_tiles().is_known_empty(), house == 0);
            let at = LogicalCell { x: 2, y: 0, z: 7 };
            assert_eq!(
                cells
                    .house_tiles()
                    .house_at(cells.scope(), at)
                    .map(|house| house.is_none()),
                if house == 0 {
                    Ok(true)
                } else {
                    Err("House placement metadata unavailable")
                }
            );
            let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
                cells.index()
            else {
                return Err("bundle collision index".into());
            };
            let mut foreign = cells.scope().clone();
            foreign.map_revision = MapRevisionRef::new("different-native-map")?;
            let spoofed = NativeEntryMovementCells::from_bundle(
                entry.movement_cells(),
                foreign,
                index.clone(),
                Arc::clone(&world.map.spell_tiles),
            );
            assert!(
                !spoofed.house_tiles().is_known_empty(),
                "another map cannot borrow an absence proof"
            );
        }
        Ok(())
    }

    #[test]
    fn map_cutover_channel_walk_uses_the_bundle_index() -> Result<(), Box<dyn Error>> {
        let (bytes, load) = bundle();
        let world_id = WorldId::decode(&id(1))?;
        let channel_id = ChannelId::decode(&id(2))?;
        let world = boot(&bytes, &pins(load, 2), world_id, channel_id, items)?;
        assert_eq!(world.ground_speed(world.start()), 150);
        let room = crate::content::qualify_native_entry_room(world_id)?;
        let cells = world.movement_cells(room.movement_cells())?;
        assert_eq!(cells.scope().map_revision.as_str(), world.map_revision());
        assert!(matches!(
            cells.index(),
            crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(_)
        ));
        // The entry room's own scope does not open the bundle's cells.
        assert_eq!(
            cells.index().lookup(
                room.movement_cells().scope(),
                LogicalCell { x: 2, y: 0, z: 7 }
            ),
            Err(StaticCellEngineError::ScopeMismatch)
        );

        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world_id,
            channel_id,
            NodeId::decode(&id(3))?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            ChannelContentPin::test(world_id),
        )?;
        let reserved = runtime.reserve_fresh_session(GameSessionId::decode(&id(4))?)?;
        let actor = runtime.commit_fresh_session(reserved)?;
        let mut at = runtime.initialize_movement_test_position(
            actor,
            MovementLocalPosition {
                x: 2,
                y: 0,
                floor: 7,
            },
        )?;
        let selection = MovementEngineeringSelection {
            owner_context: at.context(),
            content_scope: cells.scope(),
        };
        let limit = NonZeroUsize::MIN;
        let step = |runtime: &mut ChannelRuntimeV1, at, direction| {
            MovementOwnerTurn::begin(runtime, limit).try_step(
                actor,
                at,
                &selection,
                cells.index(),
                direction,
            )
        };
        // Onto walkable ground.
        at = match step(&mut runtime, at, CardinalStep::East)? {
            MovementTurnOutcome::Applied(snapshot) => snapshot,
            MovementTurnOutcome::Deferred => return Err("deferred step".into()),
        };
        assert_eq!(runtime.borrow_movement_position().read(actor)?, at);
        // Onto non-walkable ground (x 4).
        assert!(matches!(
            step(&mut runtime, at, CardinalStep::East),
            Err(MovementError::Blocked)
        ));
        // Back west twice, then nothing at x 0.
        for _ in 0..2 {
            at = match step(&mut runtime, at, CardinalStep::West)? {
                MovementTurnOutcome::Applied(snapshot) => snapshot,
                MovementTurnOutcome::Deferred => return Err("deferred step".into()),
            };
        }
        assert!(step(&mut runtime, at, CardinalStep::West).is_err());
        assert_eq!(runtime.borrow_movement_position().read(actor)?, at);

        // A wall, a solid item and a loose item, through the same index.
        let class = |x| {
            cells
                .index()
                .lookup(cells.scope(), LogicalCell { x, y: 0, z: 7 })
        };
        assert_eq!(class(4), Ok(CollisionClass::Blocked));
        assert_eq!(class(5), Ok(CollisionClass::Blocked));
        assert_eq!(class(6), Ok(CollisionClass::Blocked));
        assert_eq!(class(7), Ok(CollisionClass::Walkable));
        assert_eq!(class(8), Err(StaticCellEngineError::Absent));
        assert_eq!(
            cells
                .index()
                .lookup(cells.scope(), LogicalCell { x: 1, y: 0, z: 16 }),
            Err(StaticCellEngineError::Absent)
        );
        Ok(())
    }

    #[test]
    fn faceless_bane_return_carpet_is_walkable_in_bundle() -> Result<(), Box<dyn Error>> {
        // The captured return tile stacks a floor decoration on walkable ground.
        let carpet = "oteryn:item.tibia.i17396";
        let (bytes, load) = bundle_with_items("item:box", carpet);
        let world_id = WorldId::decode(&id(1))?;
        let world = boot(
            &bytes,
            &pins(load, 2),
            world_id,
            ChannelId::decode(&id(2))?,
            |key| {
                if key == carpet {
                    return Some(ItemDefinition {
                        reference: std::num::NonZeroU32::new(2)?,
                        solid: None,
                        blocks_projectile: true,
                        pickupable: false,
                        door: false,
                    });
                }
                items(key)
            },
        )?;
        let room = crate::content::qualify_native_entry_room(world_id)?;
        let cells = world.movement_cells(room.movement_cells())?;
        assert_eq!(
            cells
                .index()
                .lookup(cells.scope(), LogicalCell { x: 7, y: 0, z: 7 }),
            Ok(CollisionClass::Walkable),
            "the walkable Ornate Carpet must not block the Faceless Bane return cell"
        );
        Ok(())
    }

    #[test]
    fn map_floor_boot_collects_the_catalogue_floor_changes() -> Result<(), Box<dyn Error>> {
        let (bytes, load) = floor_bundle();
        let world = boot(
            &bytes,
            &floor_pins(load),
            WorldId::decode(&id(1))?,
            ChannelId::decode(&id(2))?,
            floor_items,
        )?;
        let at = |x, floor| TilePos { x, y: 0, floor };
        // The east stair item on z 8 and the `down` hole Terrain on z 7; plain grass, the
        // solid box and an UNKNOWN catalogue fact are no floor change.
        assert_eq!(world.floors().count(), 2);
        assert!(world.floors().contains(at(1, -8)));
        assert!(world.floors().contains(at(3, -7)));
        assert!(!world.floors().contains(at(1, -7)));
        // A fixture bundle without a catalogue key has none.
        let (bytes, load) = bundle();
        let flat = boot(
            &bytes,
            &pins(load, 1),
            WorldId::decode(&id(1))?,
            ChannelId::decode(&id(2))?,
            items,
        )?;
        assert_eq!(flat.floors().count(), 0);
        Ok(())
    }

    #[test]
    fn newhaven_teleport_boot_collects_the_teleport_attributes() -> Result<(), Box<dyn Error>> {
        let (bytes, load) = teleport_bundle();
        let world = boot(
            &bytes,
            &floor_pins(load),
            WorldId::decode(&id(1))?,
            ChannelId::decode(&id(2))?,
            floor_items,
        )?;
        let at = |x, y| TilePos { x, y, floor: -8 };
        let floors = world.floors();
        assert_eq!(floors.teleport_count(), 3);
        // The attribute's floor byte is the native floor.
        assert_eq!(floors.teleport(at(0, 1)), Some(at(5, 1)));
        assert_eq!(floors.teleport(at(3, 1)), Some(at(9, 1)));
        assert_eq!(floors.teleport(at(4, 1)), Some(at(6, 1)));
        assert_eq!(floors.teleport(at(5, 1)), None);
        // A teleport is no floor change: the stair and the hole stay the only ones.
        assert_eq!(floors.count(), 2);
        assert!(!floors.contains(at(0, 1)));
        // The bundles without a teleport attribute have none.
        let (bytes, load) = floor_bundle();
        let plain = boot(
            &bytes,
            &floor_pins(load),
            WorldId::decode(&id(1))?,
            ChannelId::decode(&id(2))?,
            floor_items,
        )?;
        assert_eq!(plain.floors().teleport_count(), 0);
        Ok(())
    }

    #[test]
    fn map_floor_boot_refuses_a_floor_change_that_never_ends() -> Result<(), Box<dyn Error>> {
        let (bytes, load) = floor_bundle_with(true);
        let refused = boot(
            &bytes,
            &floor_pins(load),
            WorldId::decode(&id(1))?,
            ChannelId::decode(&id(2))?,
            floor_items,
        );
        assert_eq!(
            refused,
            Err(BootRefusal::FloorChain(TilePos {
                x: 3,
                y: 2,
                floor: -7
            }))
        );
        Ok(())
    }

    #[test]
    fn map_cutover_an_unknown_item_solidity_blocks() -> Result<(), Box<dyn Error>> {
        let (bytes, load) = bundle();
        let world = boot(
            &bytes,
            &pins(load, 1),
            WorldId::decode(&id(1))?,
            ChannelId::decode(&id(2))?,
            |key| {
                items(key).map(|definition| ItemDefinition {
                    solid: None,
                    ..definition
                })
            },
        )?;
        assert!(world.enterable(TilePos {
            x: 1,
            y: 0,
            floor: -7
        }));
        assert!(!world.enterable(TilePos {
            x: 7,
            y: 0,
            floor: -7
        }));
        Ok(())
    }

    /// The real World routes its grounds to Item keys whose served definitions carry no
    /// solidity fact: such a ground does not block the start, a plain Item without the fact on
    /// the same ground still blocks and a stated solid Item blocks.
    #[test]
    fn an_item_ground_without_a_solidity_fact_is_enterable() -> Result<(), Box<dyn Error>> {
        let (bytes, load) = bundle_with_item_grass();
        let world = boot(
            &bytes,
            &pins(load, 1),
            WorldId::decode(&id(1))?,
            ChannelId::decode(&id(2))?,
            |key| match key {
                "item:grass" => Some(ItemDefinition {
                    reference: std::num::NonZeroU32::new(3)?,
                    solid: None,
                    blocks_projectile: false,
                    pickupable: false,
                    door: false,
                }),
                "item:coin" => items(key).map(|definition| ItemDefinition {
                    solid: None,
                    ..definition
                }),
                _ => items(key),
            },
        )?;
        let at = |x| TilePos { x, y: 0, floor: -7 };
        assert!(world.enterable(at(1)), "start on an Item ground");
        assert!(!world.enterable(at(4)), "lava");
        assert!(!world.enterable(at(5)), "wall");
        assert!(!world.enterable(at(6)), "solid box");
        assert!(!world.enterable(at(7)), "coin without a solidity fact");
        Ok(())
    }

    #[test]
    fn map_cutover_a_palette_item_the_index_disagrees_with_refuses_boot()
    -> Result<(), Box<dyn Error>> {
        let (bytes, load) = bundle();
        let (world_id, channel_id) = (WorldId::decode(&id(1))?, ChannelId::decode(&id(2))?);
        let shifted = |key: &str| {
            items(key).map(|definition| ItemDefinition {
                reference: definition.reference.saturating_add(1),
                ..definition
            })
        };
        let missing = |key: &str| items(key).filter(|_| key != "item:coin");
        for refused in [
            boot(
                &bytes,
                &pins(load.clone(), 1),
                world_id,
                channel_id,
                shifted,
            ),
            boot(
                &bytes,
                &pins(load.clone(), 1),
                world_id,
                channel_id,
                missing,
            ),
        ] {
            assert_eq!(refused, Err(BootRefusal::ItemReference));
        }
        Ok(())
    }

    #[test]
    fn map_cutover_facts_send_palette_id_zero_as_one() -> Result<(), Box<dyn Error>> {
        use crate::map::view::{EntryFacts, MapFacts};
        use oteryn_protocol_oteryn::world_map::MapDefinition;
        let (bytes, load) = bundle();
        let world = boot(
            &bytes,
            &pins(load, 1),
            WorldId::decode(&id(1))?,
            ChannelId::decode(&id(2))?,
            items,
        )?;
        let facts = world.facts();
        let at = |x| TilePos { x, y: 0, floor: -7 };
        let one = std::num::NonZeroU32::MIN;
        // Grass (Terrain id 0) and the box (Item id 0) share compact id 0.
        let grass = facts.base_entry(at(6), 0, 0).ok_or("grass facts")?;
        assert_eq!(grass.definition, MapDefinition::Terrain(one));
        assert_eq!(
            grass.terrain_kind,
            Some(oteryn_world_bundle::bundle::TerrainKind::Ground)
        );
        let solid_box = facts.base_entry(at(6), 1, 0).ok_or("box facts")?;
        assert_eq!(
            solid_box,
            EntryFacts {
                definition: MapDefinition::Item(one),
                terrain_kind: None,
                appearance_id: 0,
                blocks_projectile: true,
                pickupable: false,
                bound: false,
                count: 1,
                sub_type: 0,
            }
        );
        let coin = facts.base_entry(at(7), 1, 1).ok_or("coin facts")?;
        assert_eq!(coin.definition, MapDefinition::Item(one.saturating_add(1)));
        assert!(coin.pickupable && !coin.bound);
        // A compact id that is not the placement's is no fact.
        assert_eq!(facts.base_entry(at(7), 1, 0), None);
        assert!(!facts.house_tile(at(7)));
        assert_eq!(facts.object_revision(0), 0);
        Ok(())
    }

    /// The served definitions of [`door_world`]: the plain closed door 1629 (solid), its open
    /// item 1630 (not solid) and a loose coin.
    pub fn door_items(key: &str) -> Option<ItemDefinition> {
        let (reference, solid, pickupable) = match key {
            "oteryn:item.tibia.i1629" => (1, Some(true), false),
            "oteryn:item.tibia.i1630" => (1631, Some(false), false),
            "oteryn:item.tibia.i1000" => (2, Some(false), true),
            _ => return None,
        };
        Some(ItemDefinition {
            reference: std::num::NonZeroU32::new(reference)?,
            solid,
            blocks_projectile: solid == Some(true),
            pickupable,
            door: key == "oteryn:item.tibia.i1629",
        })
    }

    /// The test bundle with the closed door 1629 at x 6 (top-level entry 1 of its tile) and a
    /// coin at x 7, booted with `item`.
    pub fn door_world_with(
        item: impl Fn(&str) -> Option<ItemDefinition>,
    ) -> Result<BundleWorld, Box<dyn Error>> {
        door_world_in(WorldId::decode(&id(1))?, ChannelId::decode(&id(2))?, item)
    }

    pub fn door_world_in(
        world: WorldId,
        channel: ChannelId,
        item: impl Fn(&str) -> Option<ItemDefinition>,
    ) -> Result<BundleWorld, Box<dyn Error>> {
        let (bytes, load) = bundle_with_items("oteryn:item.tibia.i1629", "oteryn:item.tibia.i1000");
        Ok(boot(&bytes, &pins(load, 2), world, channel, item)?)
    }

    pub fn door_world() -> Result<BundleWorld, Box<dyn Error>> {
        door_world_with(door_items)
    }

    /// [`door_world`] whose door tile belongs to `house`.
    pub fn door_world_of_house(house: u32) -> Result<BundleWorld, Box<dyn Error>> {
        let (bytes, load) = bundle_with_house(
            "oteryn:item.tibia.i1629",
            0,
            "oteryn:item.tibia.i1000",
            1,
            house,
        );
        Ok(boot(
            &bytes,
            &pins(load, 2),
            WorldId::decode(&id(1))?,
            ChannelId::decode(&id(2))?,
            door_items,
        )?)
    }

    #[test]
    fn a_further_channel_shares_the_settled_map_and_starts_as_its_own_boot_would()
    -> Result<(), Box<dyn Error>> {
        let world = WorldId::decode(&id(1))?;
        let (first, second) = (ChannelId::decode(&id(2))?, ChannelId::decode(&id(3))?);
        // Every kind of state that a running Channel changes.
        let change = |world: &BundleWorld| -> Result<(), Box<dyn Error>> {
            let key = crate::map::view::placement_key(DOOR_AT, 0).ok_or("ground key")?;
            let after = crate::map::view::EntryFacts {
                definition: oteryn_protocol_oteryn::world_map::MapDefinition::Item(
                    std::num::NonZeroU32::MIN,
                ),
                terrain_kind: None,
                appearance_id: 1,
                blocks_projectile: false,
                pickupable: false,
                bound: false,
                count: 1,
                sub_type: 0,
            };
            assert!(world.facts().install_terrain_state(key, 1, after));
            assert!(world.facts().emit_movement_effect(DOOR_AT, 1));
            let toggled = world
                .facts()
                .doors()
                .toggle(door_key(), 0, false, u32::MAX, true);
            assert!(toggled.is_some());
            world
                .map
                .herald_rune_fields
                .write()
                .map_err(|_| "rune fields")?
                .insert(DOOR_AT);
            Ok(())
        };
        let source = door_world_in(world, first, door_items)?;
        // The first Channel already changed when the second one is made.
        change(&source)?;
        let channel = source.for_channel(world, second)?;
        let booted = door_world_in(world, second, door_items)?;
        assert_eq!(channel, booted);
        assert_eq!(format!("{:?}", channel.map), format!("{:?}", booted.map));
        assert!(Arc::ptr_eq(&source.base, &channel.base));
        assert!(Arc::ptr_eq(&source.blocked, &channel.blocked));
        assert!(Arc::ptr_eq(&source.map.floors, &channel.map.floors));
        assert!(source.facts().shares_settled_facts(channel.facts()));
        assert_eq!(source.facts().doors().revision(door_key()), 1);
        assert_eq!(channel.facts().doors().revision(door_key()), 0);
        let before = format!("{:?}", source.map);
        change(&channel)?;
        assert_ne!(format!("{:?}", channel.map), format!("{:?}", booted.map));
        assert_eq!(format!("{:?}", source.map), before);

        // A second Channel can change first as well.
        let source = door_world_in(world, first, door_items)?;
        let before = format!("{:?}", source.map);
        change(&source.for_channel(world, second)?)?;
        assert_eq!(format!("{:?}", source.map), before);

        // An open level door that has no action keeps its entry requirement.
        let (bytes, load) = bundle_with_house("oteryn:item.tibia.i30039", 0, "item:coin", 1, 0);
        let boot = |channel| {
            boot(&bytes, &pins(load.clone(), 2), world, channel, |key| {
                (key == "oteryn:item.tibia.i30039")
                    .then_some(ItemDefinition {
                        reference: std::num::NonZeroU32::MIN,
                        solid: Some(false),
                        blocks_projectile: false,
                        pickupable: false,
                        door: true,
                    })
                    .or_else(|| items(key))
            })
        };
        let (source, booted) = (boot(first)?, boot(second)?);
        let channel = source.for_channel(world, second)?;
        assert!(channel.facts().blocks_player_entry(DOOR_AT, |_| false));
        assert_eq!(format!("{:?}", channel.map), format!("{:?}", booted.map));
        Ok(())
    }

    #[test]
    fn soulpit_private_bundle_forks_scope_overlay_and_door_facts() -> Result<(), Box<dyn Error>> {
        let source = door_world()?;
        let world = WorldId::decode(&id(1))?;
        let room = crate::content::qualify_native_entry_room(world)?;
        let cells = source.movement_cells(room.movement_cells())?;
        let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
            cells.index()
        else {
            return Err("bundle cells".into());
        };
        let scope = crate::foundation::RuntimeScopeRefV1::instance(world, id(9))
            .map_err(|error| format!("{error:?}"))?;
        let other_scope = crate::foundation::RuntimeScopeRefV1::instance(world, id(10))
            .map_err(|error| format!("{error:?}"))?;
        let activity = index
            .fork_activity(scope, [0, 0, 8, 0, 7, 7])
            .ok_or("private activity map")?;
        let other = index
            .fork_activity(other_scope, [0, 0, 8, 0, 7, 7])
            .ok_or("second private map")?;
        assert_eq!(activity.map().overlay.runtime_scope(), scope);
        assert_eq!(other.map().overlay.runtime_scope(), other_scope);
        assert!(!std::ptr::eq(activity.map(), index.map()));
        assert!(!std::ptr::eq(activity.map(), other.map()));
        assert!(
            activity
                .map()
                .facts
                .doors()
                .toggle(door_key(), 0, false, u32::MAX, true)
                .is_some()
        );
        assert_eq!(activity.map().facts.doors().revision(door_key()), 1);
        assert_eq!(other.map().facts.doors().revision(door_key()), 0);
        assert_eq!(source.facts().doors().revision(door_key()), 0);
        assert!(source.facts().doors().blocks(DOOR_AT));
        assert!(other.map().facts.doors().blocks(DOOR_AT));
        Ok(())
    }

    #[test]
    fn a_private_map_has_the_facts_of_every_tile_in_its_windows() -> Result<(), Box<dyn Error>> {
        let source = door_world()?;
        let world = WorldId::decode(&id(1))?;
        let room = crate::content::qualify_native_entry_room(world)?;
        let cells = source.movement_cells(room.movement_cells())?;
        let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
            cells.index()
        else {
            return Err("bundle cells".into());
        };
        let scope = crate::foundation::RuntimeScopeRefV1::instance(world, id(9))
            .map_err(|error| format!("{error:?}"))?;
        // The door past these bounds has a compact id that an item and a terrain share.
        let activity = index
            .fork_activity(scope, [0, 0, 4, 0, 7, 7])
            .ok_or("private activity map")?;
        let map = activity.map();
        let mut composed = 0;
        for pos in crate::map::view::window(TilePos {
            x: 4,
            y: 0,
            floor: -7,
        }) {
            let tile = crate::map::view::compose_tile(&map.overlay, &map.facts, pos)
                .map_err(|error| format!("{pos:?}: {error:?}"))?;
            composed += usize::from(tile.is_some_and(|tile| tile.pos == DOOR_AT));
        }
        assert_eq!(composed, 1, "the door past the bounds is in the window");
        Ok(())
    }

    #[test]
    fn soulpit_common_static_collision_controls_real_bundle_movement() -> Result<(), Box<dyn Error>>
    {
        for walkable in [Some(false), Some(true), None] {
            let (bytes, mut load) = bundle();
            let read = bundle::read(&bytes)?;
            let mut manifest = read.manifest;
            manifest.palette[2].terrain = Some(oteryn_world_bundle::bundle::Terrain {
                kind: oteryn_world_bundle::bundle::TerrainKind::Common,
                walkable,
                ground_speed: None,
                blocks_projectile: None,
            });
            let bytes = oteryn_world_bundle::writer::write(&manifest, &read.sectors, &read.spawns)?;
            load.digest = bundle::read(&bytes)?.digest;
            let world_id = WorldId::decode(&id(1))?;
            let source = boot(
                &bytes,
                &pins(load, 2),
                world_id,
                ChannelId::decode(&id(2))?,
                items,
            )?;
            let at = TilePos {
                x: 5,
                y: 0,
                floor: -7,
            };
            assert_eq!(source.enterable(at), walkable != Some(false));
            let room = crate::content::qualify_native_entry_room(world_id)?;
            let cells = source.movement_cells(room.movement_cells())?;
            assert_eq!(
                cells
                    .index()
                    .lookup(cells.scope(), LogicalCell { x: 5, y: 0, z: 7 }),
                Ok(if walkable == Some(false) {
                    CollisionClass::Blocked
                } else {
                    CollisionClass::Walkable
                })
            );
        }
        Ok(())
    }

    #[test]
    fn opening_door_collision_exception_keeps_other_solids_blocking() -> Result<(), Box<dyn Error>>
    {
        use crate::map::view::MapFacts;
        let world = door_world()?;
        let key = super::super::view::placement_key(DOOR_AT, 1).ok_or("door key")?;
        assert!(world.map.facts.opening_door_enterable(world.base(), key));
        assert!(
            !world
                .map
                .facts
                .opening_door_enterable(world.base(), key + 1)
        );
        let original = world
            .map
            .facts
            .base_entry(DOOR_AT, 1, 0)
            .ok_or("door facts")?;
        assert!(
            world
                .map
                .facts
                .apply_quest_callback(key, 0, original, &[], &[], false, None)
        );
        assert!(
            !world.map.facts.opening_door_enterable(world.base(), key),
            "a different callback must not be bypassed by the native door owner"
        );
        let (bytes, mut load) =
            bundle_with_items("oteryn:item.tibia.i1629", "oteryn:item.tibia.i1000");
        let mut data = oteryn_world_bundle::bundle::read(&bytes)?;
        let blocker = data
            .sectors
            .iter()
            .flat_map(|sector| &sector.tiles)
            .find(|tile| tile.x == 7)
            .and_then(|tile| tile.items.get(1))
            .ok_or("blocker")?
            .clone();
        data.sectors
            .iter_mut()
            .flat_map(|sector| &mut sector.tiles)
            .find(|tile| tile.x == 6)
            .ok_or("door tile")?
            .items
            .push(blocker);
        let bytes =
            oteryn_world_bundle::writer::write(&data.manifest, &data.sectors, &Default::default())?;
        load.digest = oteryn_world_bundle::bundle::read(&bytes)?.digest;
        let world = boot(
            &bytes,
            &pins(load, 2),
            WorldId::decode(&id(1))?,
            ChannelId::decode(&id(2))?,
            |key| {
                let mut facts = door_items(key)?;
                if key == "oteryn:item.tibia.i1000" {
                    facts.solid = Some(true);
                    facts.blocks_projectile = true;
                }
                Some(facts)
            },
        )?;
        assert!(!world.map.facts.opening_door_enterable(world.base(), key));
        Ok(())
    }

    /// The door's tile.
    pub const DOOR_AT: TilePos = TilePos {
        x: 6,
        y: 0,
        floor: -7,
    };

    pub fn door_key() -> u64 {
        crate::map::view::placement_key(DOOR_AT, 1).unwrap_or(0)
    }

    #[test]
    fn boss_activity_bundle_instances_bound_tiles_and_isolate_door_state()
    -> Result<(), Box<dyn Error>> {
        use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
        use crate::foundation::RuntimeScopeRefV1;
        use crate::map::door::DoorUse;
        use crate::map::view::MapFacts;
        let world = door_world()?;
        let world_id = WorldId::decode(&id(1))?;
        let entry = crate::content::qualify_native_entry_room(world_id)?;
        let cells = world.movement_cells(entry.movement_cells())?;
        let NativeMovementCollisionIndex::Bundle(source) = cells.index() else {
            return Err("bundle index".into());
        };
        let key = door_key();
        assert!(matches!(
            world.facts().doors().toggle(key, 0, false, u32::MAX, true),
            Some(DoorUse::Toggled { open: true, .. })
        ));
        let template = source
            .activity_region([2, 0, 6, 0, 7, 7], None, [2, 0, 7])
            .ok_or("activity template")?;
        let first = template
            .for_activity_instance(id(81))
            .ok_or("first Instance")?;
        let second = template
            .for_activity_instance(id(82))
            .ok_or("second Instance")?;
        assert_eq!(
            first.map().overlay.runtime_scope(),
            RuntimeScopeRefV1::instance(world_id, id(81)).map_err(|error| format!("{error:?}"))?
        );
        assert_eq!(
            second.map().overlay.runtime_scope(),
            RuntimeScopeRefV1::instance(world_id, id(82)).map_err(|error| format!("{error:?}"))?
        );
        assert_eq!(
            first.map().entry_start,
            TilePos {
                x: 2,
                y: 0,
                floor: -7
            }
        );
        assert_eq!(second.map().entry_start, first.map().entry_start);
        assert!(!std::ptr::eq(first.map(), second.map()));
        assert!(first.map().overlay.base().tile(1, 0, -7).is_none());
        assert!(first.map().overlay.base().tile(7, 0, -7).is_none());
        assert!(first.map().overlay.base().tile(2, 0, -7).is_some());
        assert_eq!(first.map().overlay.base().digest(), world.base().digest());
        let at = LogicalCell { x: 6, y: 0, z: 7 };
        assert_eq!(first.lookup(cells.scope(), at), Ok(CollisionClass::Blocked));
        assert_eq!(
            second.lookup(cells.scope(), at),
            Ok(CollisionClass::Blocked)
        );
        assert_eq!(first.map().facts.object_revision(key), 0);
        assert!(matches!(
            first
                .map()
                .facts
                .doors()
                .toggle(key, 0, false, u32::MAX, true),
            Some(DoorUse::Toggled { open: true, .. })
        ));
        assert_eq!(
            first.lookup(cells.scope(), at),
            Ok(CollisionClass::Walkable)
        );
        assert_eq!(
            second.lookup(cells.scope(), at),
            Ok(CollisionClass::Blocked)
        );
        assert_eq!(world.facts().object_revision(key), 1);
        assert_eq!(second.map().facts.object_revision(key), 0);
        assert_eq!(
            first.lookup(cells.scope(), LogicalCell { x: 7, y: 0, z: 7 }),
            Err(StaticCellEngineError::Absent)
        );
        let mut stale = cells.scope().clone();
        stale.generation_digest = [99; 32];
        assert_eq!(
            first.lookup(&stale, at),
            Err(StaticCellEngineError::ScopeMismatch)
        );
        assert!(
            template
                .activity_region([1, 0, 6, 0, 7, 7], Some(id(83)), [2, 0, 7])
                .is_none()
        );
        assert!(
            source
                .activity_region([0, 0, 65535, 65535, 0, 15], None, [2, 0, 7])
                .is_none()
        );
        assert!(template.for_activity_instance([0; 16]).is_none());
        assert!(
            source
                .activity_region([2, 0, 6, 0, 7, 7], None, [1, 0, 7])
                .is_none()
        );
        assert!(
            source
                .activity_region([2, 0, 6, 0, 7, 7], None, [6, 0, 7])
                .is_none()
        );
        Ok(())
    }

    #[test]
    fn boss_activity_exit_footprint_keeps_exact_source_cell_without_widening_rectangle()
    -> Result<(), Box<dyn Error>> {
        use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
        let world = door_world()?;
        let entry = crate::content::qualify_native_entry_room(WorldId::decode(&id(1))?)?;
        let cells = world.movement_cells(entry.movement_cells())?;
        let NativeMovementCollisionIndex::Bundle(source) = cells.index() else {
            return Err("actual bundle index".into());
        };
        let exit = LogicalCell { x: 7, y: 0, z: 7 };
        assert_eq!(
            source.lookup(cells.scope(), exit),
            Ok(CollisionClass::Walkable)
        );
        let template = source
            .activity_region_with_exit([2, 0, 3, 0, 7, 7], None, [2, 0, 7], exit)
            .ok_or("exact source exit footprint")?;
        let private = template
            .for_activity_instance(id(87))
            .ok_or("private source footprint")?;
        for index in [&template, &private] {
            assert_eq!(
                index.lookup(cells.scope(), exit),
                Ok(CollisionClass::Walkable)
            );
            assert!(index.map().overlay.base().tile_index(7, 0, -7).is_some());
            for x in [4, 5, 6] {
                assert_eq!(
                    index.lookup(cells.scope(), LogicalCell { x, y: 0, z: 7 }),
                    Err(StaticCellEngineError::Absent)
                );
                assert!(
                    index
                        .map()
                        .overlay
                        .base()
                        .tile_index(x as u16, 0, -7)
                        .is_none(),
                    "no intervening source row admitted"
                );
            }
        }
        assert!(
            source
                .activity_region_with_exit(
                    [2, 0, 3, 0, 7, 7],
                    None,
                    [2, 0, 7],
                    LogicalCell { x: 99, y: 0, z: 7 }
                )
                .is_none(),
            "absent exit never manufactures a tile"
        );
        assert!(
            source
                .activity_region_with_exit(
                    [2, 0, 3, 0, 7, 7],
                    None,
                    [2, 0, 7],
                    LogicalCell { x: 6, y: 0, z: 7 }
                )
                .is_none(),
            "closed source exit remains blocked"
        );
        assert!(
            template
                .activity_region_with_exit(
                    [2, 0, 3, 0, 7, 7],
                    None,
                    [2, 0, 7],
                    LogicalCell { x: 6, y: 0, z: 7 }
                )
                .is_none(),
            "child cannot widen its sealed footprint"
        );
        Ok(())
    }

    #[test]
    fn map_door_state_drives_walkability_facts_and_revision() -> Result<(), Box<dyn Error>> {
        use crate::map::door::DoorUse;
        use crate::map::view::MapFacts;
        use oteryn_protocol_oteryn::world_map::MapDefinition;
        let world = door_world()?;
        let doors = world.facts().doors();
        let key = door_key();
        assert_eq!((doors.len(), doors.sealed()), (1, 0));
        let room = crate::content::qualify_native_entry_room(WorldId::decode(&id(1))?)?;
        let cells = world.movement_cells(room.movement_cells())?;
        let class = || {
            cells
                .index()
                .lookup(cells.scope(), LogicalCell { x: 6, y: 0, z: 7 })
        };

        // Closed: solid, closed appearance, revision 0.
        assert!(!world.enterable(DOOR_AT) && class() == Ok(CollisionClass::Blocked));
        let closed = world.facts().base_entry(DOOR_AT, 1, 0).ok_or("closed")?;
        assert_eq!(closed.appearance_id, 1629);
        assert_eq!(world.facts().object_revision(key), 0);

        // Open: walkable (live in the collision index too), the open item's facts, revision 1.
        assert_eq!(
            doors.toggle(key, 0, false, u32::MAX, true),
            Some(DoorUse::Toggled {
                revision: 1,
                open: true
            })
        );
        assert!(world.enterable(DOOR_AT) && class() == Ok(CollisionClass::Walkable));
        let open = world.facts().base_entry(DOOR_AT, 1, 0).ok_or("open")?;
        assert_eq!(open.appearance_id, 1630);
        assert_eq!(
            open.definition,
            MapDefinition::Item(std::num::NonZeroU32::new(1631).ok_or("ref")?)
        );
        assert!(!open.blocks_projectile && !open.pickupable && !open.bound);
        assert_eq!(world.facts().object_revision(key), 1);

        // A stale revision changes nothing; an occupied open door does not close.
        assert_eq!(
            doors.toggle(key, 0, false, u32::MAX, true),
            Some(DoorUse::Stale)
        );
        assert_eq!(
            doors.toggle(key, 1, true, u32::MAX, true),
            Some(DoorUse::Occupied)
        );
        assert!(world.enterable(DOOR_AT));
        assert_eq!(
            doors.toggle(key, 1, false, u32::MAX, true),
            Some(DoorUse::Toggled {
                revision: 2,
                open: false
            })
        );
        assert!(!world.enterable(DOOR_AT) && class() == Ok(CollisionClass::Blocked));

        // The grass under the door and the coin beside it are no door.
        let grass = crate::map::view::placement_key(DOOR_AT, 0).ok_or("grass key")?;
        assert_eq!(doors.toggle(grass, 0, false, u32::MAX, true), None);
        assert_eq!(world.facts().object_revision(grass), 0);
        Ok(())
    }

    /// Codex 4239177726: a map composition reads pinned facts, so a door's appearance and its
    /// object revision come from one state even when a `USE` commits in between.
    #[test]
    fn map_door_pinned_facts_pair_appearance_with_revision() -> Result<(), Box<dyn Error>> {
        use crate::map::view::MapFacts;
        let world = door_world()?;
        let key = door_key();
        let pinned = world.facts().pinned();
        assert!(
            world
                .facts()
                .doors()
                .toggle(key, 0, false, u32::MAX, true)
                .is_some()
        );
        // The live facts moved on; the pinned ones still say closed at revision 0.
        assert_eq!(world.facts().object_revision(key), 1);
        let live = world.facts().base_entry(DOOR_AT, 1, 0).ok_or("live")?;
        assert_eq!(live.appearance_id, 1630);
        let closed = pinned.base_entry(DOOR_AT, 1, 0).ok_or("pinned")?;
        assert_eq!(
            (closed.appearance_id, pinned.object_revision(key)),
            (1629, 0)
        );
        // A pin taken after the USE reads the open state with its revision.
        let after = world.facts().pinned();
        let open = after.base_entry(DOOR_AT, 1, 0).ok_or("after")?;
        assert_eq!((open.appearance_id, after.object_revision(key)), (1630, 1));
        let grass = crate::map::view::placement_key(DOOR_AT, 0).ok_or("grass key")?;
        assert_eq!(after.object_revision(grass), 0);
        Ok(())
    }

    #[test]
    fn map_door_a_second_boot_starts_closed() -> Result<(), Box<dyn Error>> {
        let first = door_world()?;
        assert!(
            first
                .facts()
                .doors()
                .toggle(door_key(), 0, false, u32::MAX, true)
                .is_some()
        );
        assert!(first.enterable(DOOR_AT));
        let second = door_world()?;
        assert!(!second.enterable(DOOR_AT));
        assert_eq!(second.facts().doors().revision(door_key()), 0);
        assert_eq!(first, second);
        Ok(())
    }

    #[test]
    fn map_door_an_unserved_open_item_keeps_the_door_sealed() -> Result<(), Box<dyn Error>> {
        let world = door_world_with(|key| door_items(key).filter(|_| !key.ends_with("1630")))?;
        let doors = world.facts().doors();
        assert_eq!((doors.len(), doors.sealed()), (0, 1));
        assert_eq!(doors.toggle(door_key(), 0, false, u32::MAX, true), None);
        assert!(!world.enterable(DOOR_AT));
        Ok(())
    }

    #[test]
    fn map_door_an_unqualified_open_item_keeps_the_door_sealed() -> Result<(), Box<dyn Error>> {
        // The open item is described but not as walkable: solid unknown, or it blocks shots.
        for (solid, shoots) in [
            (None, true),
            (None, false),
            (Some(false), true),
            (Some(true), false),
        ] {
            let world = door_world_with(|key| {
                door_items(key).map(|mut item| {
                    if key.ends_with("1630") {
                        item.solid = solid;
                        item.blocks_projectile = shoots;
                    }
                    item
                })
            })?;
            let doors = world.facts().doors();
            assert_eq!((doors.len(), doors.sealed()), (0, 1), "{solid:?} {shoots}");
            assert!(!world.enterable(DOOR_AT));
        }
        Ok(())
    }

    #[test]
    fn crystal_authored_open_key_doors_load_the_donor_family() -> Result<(), Box<dyn Error>> {
        use crate::map::door::DoorUse;
        use crate::map::view::MapFacts;
        let mut mismatches = Vec::new();
        for &(locked, closed, open) in crate::map::door_registry::key_doors() {
            let open_key = format!("oteryn:item.tibia.i{open}");
            let (bytes, load) = bundle_with_items(&open_key, "item:coin");
            let world = boot(
                &bytes,
                &pins(load, 2),
                WorldId::decode(&id(1))?,
                ChannelId::decode(&id(2))?,
                |key| {
                    let Some(id) = key
                        .strip_prefix("oteryn:item.tibia.i")
                        .and_then(|id| id.parse::<u32>().ok())
                    else {
                        return items(key);
                    };
                    let (solid, projectile) = crate::map::door_registry::closed_collision(id);
                    Some(ItemDefinition {
                        reference: std::num::NonZeroU32::new(if id == open { 1 } else { id })?,
                        solid: Some(id != open && solid),
                        blocks_projectile: id != open && projectile,
                        pickupable: false,
                        door: true,
                    })
                },
            )?;
            let facts = world.facts();
            let key = door_key();
            let closed_pose = facts.doors().toggle(key, 0, false, 0, false);
            let shown = facts
                .base_entry(DOOR_AT, 1, 0)
                .map(|entry| u32::from(entry.appearance_id));
            if !matches!(closed_pose, Some(DoorUse::Toggled { open: false, .. }))
                || shown != Some(closed)
                || crate::map::door_registry::closed_of(open) != Some(closed)
            {
                mismatches.push((locked, closed, open, closed_pose, shown));
            }
        }
        assert!(
            mismatches.is_empty(),
            "authored open key door mismatches: {mismatches:?}"
        );
        Ok(())
    }

    #[test]
    fn crystal_open_predicate_doors_require_each_player_to_qualify() -> Result<(), Box<dyn Error>> {
        use crate::map::floor::{BundleDoors, prepare_bundle_step};
        use crate::map::view::placement_key;
        for (closed, open, action) in [(30037, 30039, 1035), (1642, 1643, 7001)] {
            let closed_key = format!("oteryn:item.tibia.i{closed}");
            let open_key = format!("oteryn:item.tibia.i{open}");
            let (bytes, mut load) = bundle_with_items(&closed_key, "item:coin");
            let mut authored = bundle::read(&bytes)?;
            let door = authored
                .sectors
                .iter_mut()
                .flat_map(|sector| &mut sector.tiles)
                .find(|tile| tile.x == 6)
                .and_then(|tile| tile.items.get_mut(1))
                .ok_or("fixture closed door")?;
            door.attrs.action = Some(action);
            let bytes = oteryn_world_bundle::writer::write(
                &authored.manifest,
                &authored.sectors,
                &authored.spawns,
            )?;
            load.digest = bundle::read(&bytes)?.digest;
            let world_id = WorldId::decode(&id(1))?;
            let channel = ChannelId::decode(&id(2))?;
            let world = boot(&bytes, &pins(load, 2), world_id, channel, |key| {
                if key != closed_key && key != open_key {
                    return items(key);
                }
                let solid = key == closed_key;
                Some(ItemDefinition {
                    reference: std::num::NonZeroU32::new(if solid { 1 } else { open })?,
                    solid: Some(solid),
                    blocks_projectile: solid,
                    pickupable: false,
                    door: true,
                })
            })?;
            let room = crate::content::qualify_native_entry_room(world_id)?;
            let cells = world.movement_cells(room.movement_cells())?;
            let pin = ChannelContentPin::from_activation(
                world_id,
                1,
                room.compiled().server_digest(),
                room.compiled().client_digest(),
                world.frame_binding_digest(world_id),
                world.map_revision_digest(),
                (7, 0, 7),
            );
            let mut runtime = ChannelRuntimeV1::from_committed_assignment(
                world_id,
                channel,
                NodeId::decode(&id(3))?,
                1,
                1,
                1,
                "runtime-scope-assignment:1",
                2,
                pin,
            )?;
            let session = GameSessionId::decode(&id(4))?;
            let reserved = runtime.reserve_fresh_session(session)?;
            let actor = runtime.commit_fresh_session(reserved)?;
            runtime.initialize_first_entry_position(actor)?;
            let expected = runtime.read_actor_position(actor)?;
            let key = placement_key(DOOR_AT, 1).ok_or("door placement")?;
            assert!(matches!(
                world.facts().doors().toggle(key, 0, false, 35, true),
                Some(crate::map::door::DoorUse::Toggled { open: true, .. })
            ));
            assert!(
                matches!(
                    prepare_bundle_step(
                        &runtime,
                        &cells,
                        actor,
                        session,
                        expected,
                        CardinalStep::West,
                        false,
                        &BundleDoors(world.facts()),
                    ),
                    Err(MovementError::Blocked)
                ),
                "open door {open} lets an unqualified player enter"
            );
        }
        Ok(())
    }

    #[test]
    fn crystal_open_level_doors_without_actions_are_walkable_for_monsters()
    -> Result<(), Box<dyn Error>> {
        for (appearance, house) in [(30039, 0), (12034, 1)] {
            let key = format!("oteryn:item.tibia.i{appearance}");
            let (bytes, load) = bundle_with_house(&key, 0, "item:coin", 1, house);
            let world_id = WorldId::decode(&id(1))?;
            let world = boot(
                &bytes,
                &pins(load, 2),
                world_id,
                ChannelId::decode(&id(2))?,
                |wanted| {
                    if wanted != key {
                        return items(wanted);
                    }
                    Some(ItemDefinition {
                        reference: std::num::NonZeroU32::MIN,
                        solid: Some(false),
                        blocks_projectile: false,
                        pickupable: false,
                        door: true,
                    })
                },
            )?;
            let room = crate::content::qualify_native_entry_room(world_id)?;
            let cells = world.movement_cells(room.movement_cells())?;
            assert_eq!(
                cells
                    .index()
                    .lookup(cells.scope(), LogicalCell { x: 6, y: 0, z: 7 }),
                Ok(CollisionClass::Walkable),
                "authored open appearance {appearance}"
            );
        }
        Ok(())
    }

    #[test]
    fn pkmisc_review_authored_open_key_door_closes_to_its_own_family() -> Result<(), Box<dyn Error>>
    {
        use crate::map::{door::DoorUse, view::MapFacts};
        let world_id = WorldId::decode(&id(1))?;
        let channel_id = ChannelId::decode(&id(2))?;
        let (controller, _) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(
                world_id, None,
            );
        let native = controller
            .active()
            .and_then(|g| g.native_gameplay())
            .ok_or("native")?;
        let definition = |key: &str| native_item_definition(Some(native), key);
        let coin = "oteryn:item.tibia.i1000";
        let coin_id = definition(coin).ok_or("coin definition")?.reference.get() - 1;
        for (open, closed) in [(44917, 44913), (20445, 20443), (20454, 20452)] {
            let key = format!("oteryn:item.tibia.i{open}");
            let id = definition(&key).ok_or("door definition")?.reference.get() - 1;
            let (bytes, load) = bundle_with_item_ids((&key, id), (coin, coin_id));
            let world = boot(&bytes, &pins(load, 2), world_id, channel_id, definition)?;
            assert!(world.enterable(DOOR_AT), "open pose {open}");
            assert_eq!(
                world.facts().doors().toggle(door_key(), 0, false, 1, false),
                Some(DoorUse::Toggled {
                    revision: 1,
                    open: false
                }),
                "open pose {open}",
            );
            let entry = world
                .facts()
                .base_entry(DOOR_AT, 1, id)
                .ok_or("closed key door")?;
            assert_eq!(entry.appearance_id, closed);
            assert!(!world.enterable(DOOR_AT));
        }
        Ok(())
    }

    #[test]
    fn map_door_plain_gate_preserves_authored_collision() -> Result<(), Box<dyn Error>> {
        use crate::map::door::{AuthoredClosedDoor, DoorUse};
        use crate::map::view::MapFacts;

        let (bytes, load) = bundle_with_items("oteryn:item.tibia.i2179", "oteryn:item.tibia.i1000");
        let world = boot(
            &bytes,
            &pins(load, 2),
            WorldId::decode(&id(1))?,
            ChannelId::decode(&id(2))?,
            |key| match key {
                "oteryn:item.tibia.i2179" | "oteryn:item.tibia.i2180" => {
                    let closed = key.ends_with("2179");
                    Some(ItemDefinition {
                        reference: std::num::NonZeroU32::new(if closed { 1 } else { 2180 })?,
                        solid: Some(closed),
                        blocks_projectile: false,
                        pickupable: false,
                        door: true,
                    })
                }
                _ => door_items(key),
            },
        )?;
        let doors = world.facts().doors();
        let key = door_key();
        assert_eq!(doors.authored_closed(key), Some(AuthoredClosedDoor::Plain));
        let closed = world
            .facts()
            .base_entry(DOOR_AT, 1, 0)
            .ok_or("closed gate")?;
        assert!(!closed.blocks_projectile && !world.enterable(DOOR_AT));

        assert_eq!(
            doors.toggle(key, 0, false, 1, false),
            Some(DoorUse::Toggled {
                revision: 1,
                open: true
            })
        );
        assert_eq!(
            doors.toggle(key, 1, true, 1, false),
            Some(DoorUse::Occupied)
        );
        assert!(world.enterable(DOOR_AT));
        assert_eq!(
            doors.toggle(key, 1, false, 1, false),
            Some(DoorUse::Toggled {
                revision: 2,
                open: false
            })
        );
        assert!(!world.enterable(DOOR_AT));
        Ok(())
    }

    #[test]
    fn map_door_an_unqualified_closed_item_keeps_the_door_sealed() -> Result<(), Box<dyn Error>> {
        // The closed item must block both movement and projectiles.
        for (solid, shoots) in [
            (Some(false), true),
            (Some(true), false),
            (Some(false), false),
        ] {
            let world = door_world_with(|key| {
                door_items(key).map(|mut item| {
                    if key.ends_with("1629") {
                        item.solid = solid;
                        item.blocks_projectile = shoots;
                    }
                    item
                })
            })?;
            let doors = world.facts().doors();
            assert_eq!((doors.len(), doors.sealed()), (0, 1), "{solid:?} {shoots}");
        }
        Ok(())
    }

    #[test]
    fn a_door_is_the_content_profiles_decision_not_the_appearance_id() -> Result<(), Box<dyn Error>>
    {
        // A registry appearance (1629) whose profile is no door is a plain solid item: not a
        // door, not sealed, and `USE` finds nothing.
        let world = door_world_with(|key| {
            door_items(key).map(|item| ItemDefinition {
                door: false,
                ..item
            })
        })?;
        let doors = world.facts().doors();
        assert_eq!((doors.len(), doors.sealed()), (0, 0));
        assert_eq!(doors.toggle(door_key(), 0, false, u32::MAX, true), None);
        assert!(!world.enterable(DOOR_AT));
        // The profile's door on an appearance the Game registry does not pair is a sealed door:
        // solid, and `USE` refuses it, whatever its id.
        let unpaired = "oteryn:item.tibia.i1631";
        let (bytes, load) = bundle_with_items(unpaired, "oteryn:item.tibia.i1000");
        let world = boot(
            &bytes,
            &pins(load, 2),
            WorldId::decode(&id(1))?,
            ChannelId::decode(&id(2))?,
            |key| {
                if key == unpaired {
                    Some(ItemDefinition {
                        reference: std::num::NonZeroU32::MIN,
                        solid: Some(true),
                        blocks_projectile: true,
                        pickupable: false,
                        door: true,
                    })
                } else {
                    door_items(key)
                }
            },
        )?;
        let doors = world.facts().doors();
        assert_eq!((doors.len(), doors.sealed()), (0, 1));
        assert!(!world.enterable(DOOR_AT));
        // The profile's door on a registry appearance is the usable pair.
        let world = door_world()?;
        assert_eq!(world.facts().doors().len(), 1);
        Ok(())
    }

    #[test]
    fn map_door_a_door_on_a_house_tile_stays_out_of_the_channel_door_book()
    -> Result<(), Box<dyn Error>> {
        use crate::map::view::MapFacts;
        let (bytes, load) = bundle_with_house(
            "oteryn:item.tibia.i1629",
            0,
            "oteryn:item.tibia.i1000",
            1,
            7,
        );
        let world = boot(
            &bytes,
            &pins(load, 2),
            WorldId::decode(&id(1))?,
            ChannelId::decode(&id(2))?,
            door_items,
        )?;
        let doors = world.facts().doors();
        assert_eq!((doors.len(), doors.sealed()), (0, 1));
        assert_eq!(doors.toggle(door_key(), 0, false, u32::MAX, true), None);
        assert!(!world.enterable(DOOR_AT));
        assert!(world.facts().house_tile(DOOR_AT));
        Ok(())
    }
}

impl BundleWorld {
    /// The first encounter of the epoch whose map does not match its selected layer, with that
    /// layer: an open passage leads to the home, a sealed one is closed, and both let out.
    pub fn broken_encounter(&self) -> Option<(&'static str, &'static str)> {
        let layers = self.base.active_layers();
        let enterable = |(x, y, z): (u16, u16, i8)| self.enterable(TilePos { x, y, floor: -z });
        oteryn_gameplay_world_change::owner::encounters::definitions()
            .iter()
            .find_map(|encounter| {
                let open = layers.contains(&encounter.open_layer);
                if !open && !layers.contains(&encounter.sealed_layer) {
                    return None;
                }
                let layer = if open {
                    &encounter.open_layer
                } else {
                    &encounter.sealed_layer
                };
                let matches = enterable(encounter.exit.0)
                    && enterable(encounter.exit.1)
                    && enterable(encounter.entry.0) == open
                    && (!open || enterable(encounter.home) && enterable(encounter.entry.1));
                (!matches).then_some((encounter.key.as_str(), layer.as_str()))
            })
    }

    pub fn daily_variant_spawns(
        &self,
    ) -> impl Iterator<Item = (&str, &[oteryn_gameplay_world_change::recipes::Spawn])> {
        self.recipes.spawns()
    }

    pub fn owns_daily_variant_npc(&self, key: &str) -> bool {
        self.recipes.owns_npc(key)
    }

    pub fn daily_variant_npcs(&self) -> impl Iterator<Item = (&'static str, (u16, u16, i8))> + '_ {
        self.recipes.npcs()
    }
}

#[cfg(test)]
mod boss_spawn_tests {
    #[test]
    fn boss_spawn1_policies_never_enter_ordinary_activation() {
        use oteryn_world_bundle::spawn::{
            BossPolicy, Creature, Direction, Period, Point, Source, Table,
        };
        let table = Table {
            creatures: vec![Creature {
                key: "oteryn:creature.boss".into(),
                period: Period::All,
            }],
            sources: vec![Source {
                key: "oteryn:spawn.boss".into(),
                floor: -7,
                x: 1,
                y: 1,
                points: vec![Point {
                    weight: None,
                    creature: 0,
                    x: 1,
                    y: 1,
                    direction: Direction::North,
                    respawn_ms: 0,
                    boss_policy: Some(BossPolicy::Respawn { min_s: 1, max_s: 2 }),
                }],
            }],
        };
        assert_eq!(
            super::table_activation_spawns(&table, |_| None),
            Some(Vec::new())
        );
    }
}
