//! Explicit source-map candidate. This does not widen FirstProduction/OTSCENG1,
//! activate an artifact, grant mutable item ownership, or manufacture adjacent floors.
#![allow(
    dead_code,
    reason = "spell import candidate; awaits its production owner caller"
)]
use super::native_spell_tiles::{NativeSpellTileFlags, QualifiedSpellTile, SourceFloorChange};
use super::{
    ProjectError, ProjectV2Family, ProjectV2SourceIdentityBinding,
    ProjectV2SourceIdentityDisposition,
};
use crate::content::static_cell_engine::{EngineeringStaticCellScope, StaticCellEngineError};
use crate::content::{CollisionClass, LogicalCell};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
pub const SOURCE_WORLD_PROFILE: &str = "native-source-spell-world-qualification-3";
pub const SOURCE_WORLD_FRAME: &str = "oteryn:frame/canary-thalom-spell-r3";
pub const SOURCE_WORLD_MAP: &str = "oteryn:map/canary-thalom-spell-r3";
const PIN: &str = "99902524e052f37574194466c2949c576e4ab269";
const DOCUMENT_SHA: &str = "44f860d20712a32e6bc22aa269d3e220d39d164b7738d3c150a406579849b5f5";
const MAX_BYTES: usize = 8 * 1024 * 1024;
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceClosure {
    path: String,
    git_blob: String,
    sha256: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceTown {
    town_id: u32,
    name: String,
    temple: [i32; 3],
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct NativeFrame {
    key: String,
    map_revision: String,
    origin_x: i32,
    origin_y: i32,
    floor_transform: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceItemPolicy {
    server_item_id: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_top_order: Option<u8>,
    ground: bool,
    ground_speed: u16,
    block_solid: bool,
    block_projectile: bool,
    block_pathfind: bool,
    movable: bool,
    pickupable: bool,
    container: bool,
    floor_change: bool,
    floor_change_kind: Option<SourceFloorChange>,
    has_height: bool,
    dynamic_kind: Option<String>,
    xml_attributes: Vec<BTreeMap<String, String>>,
    magic_field: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceItem {
    server_item_id: u32,
    depth: u16,
    attributes: BTreeMap<String, serde_json::Value>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceSemantics {
    ground: Option<u32>,
    ground_speed: Option<u16>,
    top_ids: Vec<u32>,
    unmaterialized_dynamic_items: Vec<u32>,
    height_count: u16,
    floor_changes: Vec<SourceFloorChange>,
    flags: NativeSpellTileFlags,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceTile {
    source_position: [i32; 3],
    native_position: [i32; 3],
    otbm_flags: u32,
    house_id: Option<u32>,
    zones: Vec<u16>,
    items: Vec<SourceItem>,
    semantics: SourceSemantics,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceWorldDocument {
    schema: String,
    candidate_profile: String,
    source_repository: String,
    source_revision: String,
    source_closure: Vec<SourceClosure>,
    imports: Vec<super::ImportBatch>,
    sources: Vec<super::ProjectV2Source>,
    source_bounds: [i32; 6],
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    source_regions: Vec<[i32; 6]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    registered_global_events: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ambient_xml_spawns: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_town: Option<SourceTown>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_entry: Option<[i32; 3]>,
    native_frame: NativeFrame,
    source_identity_bindings: Vec<ProjectV2SourceIdentityBinding>,
    native_item_bindings: Vec<ProjectV2SourceIdentityBinding>,
    item_policies: Vec<SourceItemPolicy>,
    tiles: Vec<SourceTile>,
}
/// Private construction binds the actual provenance-qualified source cells to one
/// caller's independently active World/frame/map/generation scope. Matching this
/// stored scope alone grants no activation or actor/session authority.
/// Exact pending source placement, constructed only by the pinned map qualifier.
/// It is initialization data, not current Item ownership or empty-tile evidence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QualifiedMutableSourcePlacement {
    cell: LogicalCell,
    ordinal: u16,
    source_position: [i32; 3],
    binding: ProjectV2SourceIdentityBinding,
    attributes: BTreeMap<String, serde_json::Value>,
    source_kind: Option<String>,
    movable: bool,
    pickupable: bool,
    block_solid: bool,
    block_projectile: bool,
    block_pathfind: bool,
    has_height: bool,
}
impl QualifiedMutableSourcePlacement {
    pub fn cell(&self) -> LogicalCell {
        self.cell
    }
    pub fn ordinal(&self) -> u16 {
        self.ordinal
    }
    pub fn source_position(&self) -> [i32; 3] {
        self.source_position
    }
    pub fn binding(&self) -> &ProjectV2SourceIdentityBinding {
        &self.binding
    }
    pub fn attributes(&self) -> &BTreeMap<String, serde_json::Value> {
        &self.attributes
    }
    pub fn source_kind(&self) -> Option<&str> {
        self.source_kind.as_deref()
    }
    pub fn movable(&self) -> bool {
        self.movable
    }
    pub fn pickupable(&self) -> bool {
        self.pickupable
    }
    pub fn block_solid(&self) -> bool {
        self.block_solid
    }
    pub fn block_projectile(&self) -> bool {
        self.block_projectile
    }
    pub fn block_pathfind(&self) -> bool {
        self.block_pathfind
    }
    pub fn has_height(&self) -> bool {
        self.has_height
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QualifiedNativeSpellWorld {
    scope: EngineeringStaticCellScope,
    temple: LogicalCell,
    cells: BTreeMap<LogicalCell, Option<QualifiedSpellTile>>,
    immutable_tiles: BTreeMap<LogicalCell, QualifiedSpellTile>,
    pending_placements: Vec<QualifiedMutableSourcePlacement>,
    native_item_bindings: BTreeMap<u32, ProjectV2SourceIdentityBinding>,
    registered_global_events: Option<serde_json::Value>,
    ambient_xml_spawns: Option<serde_json::Value>,
    captured_regions: Vec<[i32; 6]>,
    bindings: Vec<ProjectV2SourceIdentityBinding>,
}
impl QualifiedNativeSpellWorld {
    pub(in crate::content) fn ambient_xml_spawn_data(&self) -> Option<&serde_json::Value> {
        self.ambient_xml_spawns.as_ref()
    }
    pub(in crate::content) fn registered_global_event_data(&self) -> Option<&serde_json::Value> {
        self.registered_global_events.as_ref()
    }
    /// A bounded view of this already qualified source. It cannot add a tile,
    /// alter the source frame or expose another encounter's mutable placement.
    pub(in crate::content) fn activity_region(&self, bounds: [i32; 6]) -> Option<Self> {
        let [x0, y0, x1, y1, z0, z1] = bounds;
        let low = LogicalCell {
            x: x0,
            y: y0,
            z: z0,
        };
        let high = LogicalCell {
            x: x1,
            y: y1,
            z: z1,
        };
        if x0 > x1
            || y0 > y1
            || z0 > z1
            || !self.contains_capture_cell(low)
            || !self.contains_capture_cell(high)
        {
            return None;
        }
        let inside = |cell: LogicalCell| {
            x0 <= cell.x
                && cell.x <= x1
                && y0 <= cell.y
                && cell.y <= y1
                && z0 <= cell.z
                && cell.z <= z1
        };
        let mut view = self.clone();
        view.captured_regions = self
            .captured_regions
            .iter()
            .filter_map(|r| {
                let clipped = [
                    r[0].max(x0),
                    r[1].max(y0),
                    r[2].min(x1),
                    r[3].min(y1),
                    r[4].max(z0),
                    r[5].min(z1),
                ];
                (clipped[0] <= clipped[2] && clipped[1] <= clipped[3] && clipped[4] <= clipped[5])
                    .then_some(clipped)
            })
            .collect();
        view.cells.retain(|cell, _| inside(*cell));
        view.immutable_tiles.retain(|cell, _| inside(*cell));
        view.pending_placements
            .retain(|placement| inside(placement.cell()));
        Some(view)
    }

    /// Crystal player_wheel.cpp:2148-2153 uses the two-dimensional range overload
    /// (position.hpp:41-44): the temple's floor does not restrict a qualified PZ tile.
    /// Unknown tiles never supply the protection-zone fact required for removal.
    pub fn permits_wheel_removal(
        &self,
        cell: LogicalCell,
        horizontal_range: u32,
        vertical_range: u32,
    ) -> bool {
        cell.x.abs_diff(self.temple.x) <= horizontal_range
            && cell.y.abs_diff(self.temple.y) <= vertical_range
            && self
                .immutable_tiles
                .get(&cell)
                .is_some_and(|tile| tile.flags().protection_zone)
    }
    pub fn native_item_binding(&self, id: u32) -> Option<&ProjectV2SourceIdentityBinding> {
        self.native_item_bindings.get(&id)
    }
    pub fn pending_mutable_placements(&self) -> &[QualifiedMutableSourcePlacement] {
        &self.pending_placements
    }
    /// Ground and immutable source stack facts only. This cannot authorize entry
    /// through pending/current mutable owners and leaves ordinary lookup Unknown.
    pub fn immutable_tile(
        &self,
        active_scope: &EngineeringStaticCellScope,
        cell: LogicalCell,
    ) -> Result<&QualifiedSpellTile, StaticCellEngineError> {
        if active_scope != &self.scope {
            return Err(StaticCellEngineError::ScopeMismatch);
        }
        self.immutable_tiles
            .get(&cell)
            .ok_or(StaticCellEngineError::Absent)
    }
    pub fn contains_capture_cell(&self, cell: LogicalCell) -> bool {
        self.cells.contains_key(&cell)
            || self
                .captured_regions
                .iter()
                .any(|&[min_x, min_y, max_x, max_y, min_z, max_z]| {
                    (min_x..=max_x).contains(&cell.x)
                        && (min_y..=max_y).contains(&cell.y)
                        && (min_z..=max_z).contains(&cell.z)
                })
    }
    pub fn spell_tiles(&self) -> super::QualifiedSpellTiles {
        super::QualifiedSpellTiles::from_source_world(self)
    }
    pub fn scope(&self) -> &EngineeringStaticCellScope {
        &self.scope
    }
    pub const fn entry_start(&self) -> super::NativeEntryStart {
        super::NativeEntryStart {
            x: self.temple.x,
            y: self.temple.y,
            floor: self.temple.z as i16,
        }
    }
    pub fn cell_count(&self) -> usize {
        self.cells.len()
    }
    pub fn source_identity_bindings(&self) -> &[ProjectV2SourceIdentityBinding] {
        &self.bindings
    }
    pub fn lookup(
        &self,
        active_scope: &EngineeringStaticCellScope,
        cell: LogicalCell,
    ) -> Result<CollisionClass, StaticCellEngineError> {
        if active_scope != &self.scope {
            return Err(StaticCellEngineError::ScopeMismatch);
        }
        let tile = self
            .cells
            .get(&cell)
            .ok_or(StaticCellEngineError::Absent)?
            .as_ref()
            .ok_or(StaticCellEngineError::Unqualified)?;
        Ok(if tile.ground_present() && !tile.flags().block_solid {
            CollisionClass::Walkable
        } else {
            CollisionClass::Blocked
        })
    }
    pub(super) fn qualified_cells(&self) -> &BTreeMap<LogicalCell, Option<QualifiedSpellTile>> {
        &self.cells
    }
    pub(super) fn captured_regions(&self) -> &[[i32; 6]] {
        &self.captured_regions
    }
    #[cfg(feature = "test-support")]
    pub(super) fn set_no_logout_for_test(&mut self, cell: LogicalCell) -> Option<()> {
        self.immutable_tiles
            .get_mut(&cell)?
            .set_no_logout_for_test()?;
        if let Some(Some(tile)) = self.cells.get_mut(&cell) {
            tile.set_no_logout_for_test()?;
        }
        Some(())
    }
}
#[cfg_attr(test, track_caller)]
fn invalid() -> ProjectError {
    #[cfg(test)]
    eprintln!(
        "native source world refusal at {}",
        std::panic::Location::caller()
    );
    ProjectError::InvalidProject("native source world qualification")
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Only these task-owned captures can instantiate an independent activity map.
/// The caller supplies current activation authority; this selector grants none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinnedActivitySourceRoom {
    CallbackAnomaly,
    CallbackLadyTenebris,
    CallbackMazoran,
    CallbackOutburst,
    CallbackPlagirath,
    CallbackProfessorMaxxen,
    CallbackRagiaz,
    CallbackRazzagorn,
    CallbackShulgrax,
    CallbackTimeGuardian,
    CallbackZamulosh,
    Bakragore,
    BrainHead,
    Chagorz,
    GoshnarsCruelty,
    GoshnarsGreed,
    GoshnarsHatred,
    GoshnarsMalice,
    GoshnarsMegalomania,
    GoshnarsSpite,
    Ichgahal,
    Murcion,
    Primal,
    Soulpit,
    Vemiath,
}
impl PinnedActivitySourceRoom {
    /// Proves capture coverage, including genuinely absent donor tiles. The
    /// enclosing bounds alone do not cover gaps between captured rectangles.
    pub fn source_capture_covers(self, position: [i32; 3]) -> bool {
        #[derive(Deserialize)]
        struct Coverage {
            source_regions: Vec<[i32; 6]>,
        }
        type Regions = Vec<(PinnedActivitySourceRoom, Vec<[i32; 6]>)>;
        static REGIONS: std::sync::OnceLock<Option<Regions>> = std::sync::OnceLock::new();
        let Some(regions) = REGIONS.get_or_init(|| {
            Self::ALL
                .into_iter()
                .map(|source| {
                    serde_json::from_slice::<Coverage>(source.bytes())
                        .ok()
                        .map(|coverage| (source, coverage.source_regions))
                })
                .collect()
        }) else {
            return false;
        };
        let [x, y, z] = position;
        regions
            .iter()
            .find(|(source, _)| *source == self)
            .is_some_and(|(_, regions)| {
                regions.iter().any(|&[x0, y0, x1, y1, z0, z1]| {
                    (x0..=x1).contains(&x) && (y0..=y1).contains(&y) && (z0..=z1).contains(&z)
                })
            })
    }
    pub const ALL: [Self; 25] = [
        Self::CallbackAnomaly,
        Self::CallbackLadyTenebris,
        Self::CallbackMazoran,
        Self::CallbackOutburst,
        Self::CallbackPlagirath,
        Self::CallbackProfessorMaxxen,
        Self::CallbackRagiaz,
        Self::CallbackRazzagorn,
        Self::CallbackShulgrax,
        Self::CallbackTimeGuardian,
        Self::CallbackZamulosh,
        Self::Bakragore,
        Self::BrainHead,
        Self::Chagorz,
        Self::GoshnarsCruelty,
        Self::GoshnarsGreed,
        Self::GoshnarsHatred,
        Self::GoshnarsMalice,
        Self::GoshnarsMegalomania,
        Self::GoshnarsSpite,
        Self::Ichgahal,
        Self::Murcion,
        Self::Primal,
        Self::Soulpit,
        Self::Vemiath,
    ];
    pub fn bytes(self) -> &'static [u8] {
        match self {
            Self::CallbackAnomaly => include_bytes!(
                "../../../../../../content/encounters/callback-anomaly/source-room.json"
            ),
            Self::CallbackLadyTenebris => include_bytes!(
                "../../../../../../content/encounters/callback-lady-tenebris/source-room.json"
            ),
            Self::CallbackMazoran => include_bytes!(
                "../../../../../../content/encounters/callback-mazoran/source-room.json"
            ),
            Self::CallbackOutburst => include_bytes!(
                "../../../../../../content/encounters/callback-outburst/source-room.json"
            ),
            Self::CallbackPlagirath => include_bytes!(
                "../../../../../../content/encounters/callback-plagirath/source-room.json"
            ),
            Self::CallbackProfessorMaxxen => include_bytes!(
                "../../../../../../content/encounters/callback-professor-maxxen/source-room.json"
            ),
            Self::CallbackRagiaz => include_bytes!(
                "../../../../../../content/encounters/callback-ragiaz/source-room.json"
            ),
            Self::CallbackRazzagorn => include_bytes!(
                "../../../../../../content/encounters/callback-razzagorn/source-room.json"
            ),
            Self::CallbackShulgrax => include_bytes!(
                "../../../../../../content/encounters/callback-shulgrax/source-room.json"
            ),
            Self::CallbackTimeGuardian => include_bytes!(
                "../../../../../../content/encounters/callback-time-guardian/source-room.json"
            ),
            Self::CallbackZamulosh => include_bytes!(
                "../../../../../../content/encounters/callback-zamulosh/source-room.json"
            ),
            Self::Bakragore => include_bytes!(
                "../../../../../../content/encounters/rotten-blood-bakragore/source-room.json"
            ),
            Self::BrainHead => {
                include_bytes!("../../../../../../content/encounters/brain-head/source-room.json")
            }
            Self::Chagorz => include_bytes!(
                "../../../../../../content/encounters/rotten-blood-chagorz/source-room.json"
            ),
            Self::GoshnarsCruelty => include_bytes!(
                "../../../../../../content/encounters/soul-war-cruelty/source-room.json"
            ),
            Self::GoshnarsGreed => include_bytes!(
                "../../../../../../content/encounters/soul-war-greed/source-room.json"
            ),
            Self::GoshnarsHatred => include_bytes!(
                "../../../../../../content/encounters/soul-war-hatred/source-room.json"
            ),
            Self::GoshnarsMalice => include_bytes!(
                "../../../../../../content/encounters/soul-war-malice/source-room.json"
            ),
            Self::GoshnarsMegalomania => include_bytes!(
                "../../../../../../content/encounters/soul-war-megalomania/source-room.json"
            ),
            Self::GoshnarsSpite => include_bytes!(
                "../../../../../../content/encounters/soul-war-spite/source-room.json"
            ),
            Self::Ichgahal => include_bytes!(
                "../../../../../../content/encounters/rotten-blood-ichgahal/source-room.json"
            ),
            Self::Murcion => include_bytes!(
                "../../../../../../content/encounters/rotten-blood-murcion/source-room.json"
            ),
            Self::Primal => {
                include_bytes!("../../../../../../content/encounters/primal/source-room.json")
            }
            Self::Soulpit => {
                include_bytes!("../../../../../../content/encounters/soulpit/source-room.json")
            }
            Self::Vemiath => include_bytes!(
                "../../../../../../content/encounters/rotten-blood-vemiath/source-room.json"
            ),
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::CallbackAnomaly => "callback-anomaly",
            Self::CallbackLadyTenebris => "callback-lady-tenebris",
            Self::CallbackMazoran => "callback-mazoran",
            Self::CallbackOutburst => "callback-outburst",
            Self::CallbackPlagirath => "callback-plagirath",
            Self::CallbackProfessorMaxxen => "callback-professor-maxxen",
            Self::CallbackRagiaz => "callback-ragiaz",
            Self::CallbackRazzagorn => "callback-razzagorn",
            Self::CallbackShulgrax => "callback-shulgrax",
            Self::CallbackTimeGuardian => "callback-time-guardian",
            Self::CallbackZamulosh => "callback-zamulosh",
            Self::Bakragore => "rotten-blood-bakragore",
            Self::BrainHead => "brain-head",
            Self::Chagorz => "rotten-blood-chagorz",
            Self::GoshnarsCruelty => "soul-war-cruelty",
            Self::GoshnarsGreed => "soul-war-greed",
            Self::GoshnarsHatred => "soul-war-hatred",
            Self::GoshnarsMalice => "soul-war-malice",
            Self::GoshnarsMegalomania => "soul-war-megalomania",
            Self::GoshnarsSpite => "soul-war-spite",
            Self::Ichgahal => "rotten-blood-ichgahal",
            Self::Murcion => "rotten-blood-murcion",
            Self::Primal => "primal",
            Self::Soulpit => "soulpit",
            Self::Vemiath => "rotten-blood-vemiath",
        }
    }
}
fn activity_source(bytes: &[u8]) -> Option<PinnedActivitySourceRoom> {
    PinnedActivitySourceRoom::ALL
        .into_iter()
        .find(|room| room.bytes() == bytes)
}
pub(in crate::content) fn source_frame(bytes: &[u8]) -> Result<(String, String), ProjectError> {
    if let Some(room) = activity_source(bytes) {
        return Ok((
            format!("oteryn:frame/crystal-{}-activity-201189f", room.name()),
            format!("oteryn:map/crystal-{}-activity-201189f", room.name()),
        ));
    }
    if hex(&crate::content::digest::sha256(bytes)) != DOCUMENT_SHA {
        return Err(invalid());
    }
    Ok((SOURCE_WORLD_FRAME.into(), SOURCE_WORLD_MAP.into()))
}
pub fn qualify(
    bytes: &[u8],
    scope: EngineeringStaticCellScope,
) -> Result<QualifiedNativeSpellWorld, ProjectError> {
    if let Some(bundle) = source_region_bundle(bytes)? {
        let mut world = qualify(bundle.channel.as_bytes(), scope.clone())?;
        let mut regions = vec![qualify_primal_region(
            bundle.primal.as_bytes(),
            scope.clone(),
        )?];
        if let Some(endgame) = bundle.endgame {
            regions.push(qualify_endgame_region(endgame.as_bytes(), scope)?);
        }
        for region in regions {
            for (cell, tile) in region.cells {
                if world.cells.contains_key(&cell) {
                    return Err(invalid());
                }
                if let Some(known) = &tile {
                    world.immutable_tiles.insert(cell, known.clone());
                }
                world.cells.insert(cell, tile);
            }
        }
        return Ok(world);
    }
    let activity = activity_source(bytes);
    let (frame, map) = source_frame(bytes)?;
    if bytes.len() > MAX_BYTES
        || scope.generation_digest == [0; 32]
        || scope.coordinate_frame.as_str() != frame
        || scope.map_revision.as_str() != map
    {
        return Err(invalid());
    }
    let doc: SourceWorldDocument = serde_json::from_slice(bytes).map_err(|_| invalid())?;
    if let Some(value) = &doc.ambient_xml_spawns
        && activity
            .and_then(crate::content::native_soul_war_spawns::expected)
            .as_ref()
            != Some(value)
    {
        return Err(invalid());
    }
    if let Some(value) = &doc.registered_global_events
        && (activity != Some(PinnedActivitySourceRoom::GoshnarsSpite)
            || !crate::content::native_soul_war_global_events::matches_capture(value))
    {
        return Err(invalid());
    }
    let regions = SOURCE_REGIONS.as_ref().map_err(|_| invalid())?;
    if activity.is_none()
        && (doc.schema != "OTERYN_NATIVE_SPELL_SOURCE_WORLD/v1"
            || doc.candidate_profile != SOURCE_WORLD_PROFILE
            || doc.source_repository != "https://github.com/opentibiabr/canary"
            || doc.source_revision != PIN
            || doc.source_bounds != regions.bounds
            || doc.source_town.as_ref() != Some(&regions.town)
            || doc.source_entry.is_some()
            || doc.native_frame
                != (NativeFrame {
                    key: SOURCE_WORLD_FRAME.into(),
                    map_revision: SOURCE_WORLD_MAP.into(),
                    origin_x: regions.town.temple[0],
                    origin_y: regions.town.temple[1],
                    floor_transform: "native_floor=-source_z".into(),
                })
            || doc.tiles.len() != regions.tiles
            || doc.tiles.len() > 4096
            || doc.source_closure.len() != 14)
    {
        return Err(invalid());
    }
    if let Some(room) = activity
        && (doc.schema != "OTERYN_NATIVE_ACTIVITY_SOURCE_WORLD/v1"
            || doc.source_revision != "201189f871d23597b82caf88fd611454a2ddefb8"
            || doc.source_repository != "https://github.com/zimbadev/crystalserver"
            || doc.candidate_profile != format!("native-crystal-{}-activity-201189f", room.name())
            || doc.native_frame.key != frame
            || doc.native_frame.map_revision != map
            || doc.native_frame.origin_x != 0
            || doc.native_frame.origin_y != 0
            || doc.native_frame.floor_transform != "native_floor=source_z"
            || !(0..=15).contains(&doc.source_bounds[4])
            || !(0..=15).contains(&doc.source_bounds[5])
            || doc.source_entry.is_none()
            || doc.source_regions.is_empty()
            || doc.source_regions.len() > 64
            || doc.source_regions.iter().any(|&[x0, y0, x1, y1, z0, z1]| {
                x0 > x1
                    || y0 > y1
                    || z0 > z1
                    || x0 < doc.source_bounds[0]
                    || y0 < doc.source_bounds[1]
                    || x1 > doc.source_bounds[2]
                    || y1 > doc.source_bounds[3]
                    || z0 < doc.source_bounds[4]
                    || z1 > doc.source_bounds[5]
            })
            || doc.source_town.is_some()
            || doc.tiles.is_empty()
            || doc.tiles.len() > 4096
            || doc.source_closure.len() != 3)
    {
        return Err(invalid());
    }
    let mut policies = BTreeMap::new();
    for p in &doc.item_policies {
        if (activity.is_some() && !matches!(p.source_top_order, Some(0..=3)))
            || (activity.is_none() && p.source_top_order.is_some())
            || p.server_item_id == 0
            || p.server_item_id > 65535
            || policies.insert(p.server_item_id, p).is_some()
        {
            return Err(invalid());
        }
    }
    let source_pin = if activity.is_some() {
        "201189f871d23597b82caf88fd611454a2ddefb8"
    } else {
        PIN
    };
    let source_key = activity
        .map(|room| format!("oteryn:source/crystal-{}-activity-201189f", room.name()))
        .unwrap_or_else(|| "oteryn:source/canary-spell-world-r3".into());
    let native_item_bindings: BTreeMap<u32, ProjectV2SourceIdentityBinding> = doc
        .native_item_bindings
        .iter()
        .map(|binding| {
            let id = binding.external_id.parse::<u32>().map_err(|_| invalid())?;
            if binding.external_id != id.to_string()
                || binding.target.family != ProjectV2Family::Item
                || binding.identity_namespace != "ots/item_server_id"
                || binding.source_revision
                    != if activity.is_some() {
                        source_pin
                    } else {
                        "ff7ede593c69d4c658b382c97443e8155926924a"
                    }
                || binding.source_key
                    != if activity.is_some() {
                        source_key.as_str()
                    } else {
                        "oteryn:source.crystalserver"
                    }
            {
                return Err(invalid());
            }
            Ok((id, binding.clone()))
        })
        .collect::<Result<_, ProjectError>>()?;
    if (activity.is_none() && native_item_bindings.len() != 37)
        || native_item_bindings.len() != doc.native_item_bindings.len()
    {
        return Err(invalid());
    }
    let mut ids = BTreeSet::new();
    for binding in &doc.source_identity_bindings {
        let id = binding.external_id.parse::<u32>().map_err(|_| invalid())?;
        let policy = policies.get(&id).ok_or_else(invalid)?;
        let static_surface = activity
            .and_then(|_| crate::content::qualified_static_surface(&binding.target.key))
            .filter(|facts| {
                u32::from(facts.source_id) == id
                    && facts.block_solid == policy.block_solid
                    && facts.blocks_projectile == policy.block_projectile
                    && !policy.movable
                    && !policy.pickupable
                    && policy.dynamic_kind.is_none()
                    && facts.ground
                        == policy
                            .ground
                            .then_some((!policy.block_solid, policy.ground_speed))
            });
        let family = if static_surface.is_some() {
            if policy.ground {
                ProjectV2Family::Terrain
            } else {
                ProjectV2Family::WorldObject
            }
        } else if policy.ground && activity.is_none() {
            ProjectV2Family::Terrain
        } else {
            ProjectV2Family::Item
        };
        let prefix = if policy.ground { "terrain" } else { "item" };
        if binding.external_id != id.to_string()
            || binding.source_revision != source_pin
            || binding.source_key != source_key
            || binding.identity_namespace != "ots/item_server_id"
            || binding.disposition != ProjectV2SourceIdentityDisposition::AcceptedAlias
            || binding.target.family != family
            || if activity.is_some() {
                (static_surface.is_none()
                    && binding.target.key != format!("oteryn:item.tibia.i{id}"))
                    || binding.target.revision != "definition-r1"
            } else if let Some(native) = native_item_bindings.get(&id) {
                binding.target != native.target
            } else {
                binding.target.key != format!("oteryn:{prefix}.source.canary.id{id}")
                    || binding.target.revision != "source-map-r3"
            }
            || !ids.insert(id)
        {
            return Err(invalid());
        }
    }
    if ids.len() != policies.len() {
        return Err(invalid());
    }
    let project_floor = |z: i32| if activity.is_some() { z } else { -z };
    let mut cells = BTreeMap::new();
    let mut immutable_tiles = BTreeMap::new();
    let mut pending_placements = Vec::new();
    for row in &doc.tiles {
        let [x, y, z] = row.source_position;
        let native = [
            x - doc.native_frame.origin_x,
            y - doc.native_frame.origin_y,
            project_floor(z),
        ];
        let [x0, y0, x1, y1, z0, z1] = doc.source_bounds;
        if !(x0..=x1).contains(&x)
            || !(y0..=y1).contains(&y)
            || !(z0..=z1).contains(&z)
            || (activity.is_some()
                && !doc.source_regions.iter().any(|&[a, b, c, d, e, f]| {
                    (a..=c).contains(&x) && (b..=d).contains(&y) && (e..=f).contains(&z)
                }))
            || row.native_position != native
            || row.house_id.is_some()
        {
            return Err(invalid());
        }
        let mut flags = NativeSpellTileFlags {
            block_solid: false,
            block_projectile: false,
            immovable_block_solid: false,
            immovable_block_item: false,
            immovable_nonfield_block_item: false,
            floor_change: false,
            protection_zone: row.otbm_flags & 1 != 0,
        };
        let mut ground = None;
        let mut top = Vec::new();
        let mut dynamic = Vec::new();
        let mut height_count = 0_u16;
        let mut floor_changes = BTreeSet::new();
        let mut immutable_flags = flags;
        let mut immutable_top = Vec::new();
        let mut immutable_height = 0_u16;
        let mut immutable_floor_changes = BTreeSet::new();
        for (ordinal, item) in row.items.iter().enumerate() {
            let p = policies.get(&item.server_item_id).ok_or_else(invalid)?;
            if item.depth != 0 {
                continue;
            }
            let movable = p.movable
                && !item.attributes.contains_key("5")
                && item.attributes.get("4").and_then(serde_json::Value::as_u64) != Some(100);
            if p.ground {
                ground = Some(p.server_item_id)
            } else {
                top.push(p.server_item_id);
                if movable
                    || p.pickupable
                    || p.container
                    || p.dynamic_kind.is_some()
                    || item.attributes.contains_key("dest")
                {
                    dynamic.push(p.server_item_id);
                    let binding = doc
                        .source_identity_bindings
                        .iter()
                        .find(|b| b.external_id == p.server_item_id.to_string())
                        .ok_or_else(invalid)?;
                    pending_placements.push(QualifiedMutableSourcePlacement {
                        cell: LogicalCell {
                            x: native[0],
                            y: native[1],
                            z: native[2],
                        },
                        ordinal: u16::try_from(ordinal).map_err(|_| invalid())?,
                        source_position: row.source_position,
                        binding: binding.clone(),
                        attributes: item.attributes.clone(),
                        source_kind: p.dynamic_kind.clone(),
                        movable,
                        pickupable: p.pickupable,
                        block_solid: p.block_solid,
                        block_projectile: p.block_projectile,
                        block_pathfind: p.block_pathfind,
                        has_height: p.has_height,
                    });
                }
            }
            let mutable = !p.ground
                && (movable
                    || p.pickupable
                    || p.container
                    || p.dynamic_kind.is_some()
                    || item.attributes.contains_key("dest"));
            if !mutable {
                if !p.ground {
                    immutable_top.push(p.server_item_id)
                }
                immutable_flags.block_solid |= p.block_solid;
                immutable_flags.block_projectile |= p.block_projectile;
                immutable_flags.immovable_block_solid |= p.block_solid && !movable;
                immutable_flags.immovable_block_item |= p.block_pathfind && !movable;
                immutable_flags.immovable_nonfield_block_item |=
                    p.block_pathfind && !p.magic_field && !movable;
                immutable_flags.floor_change |= p.floor_change;
                if p.has_height {
                    immutable_height = immutable_height.checked_add(1).ok_or_else(invalid)?;
                }
                if let Some(kind) = p.floor_change_kind {
                    immutable_floor_changes.insert(kind);
                }
            }
            flags.block_solid |= p.block_solid;
            flags.block_projectile |= p.block_projectile;
            flags.immovable_block_solid |= p.block_solid && !movable;
            flags.immovable_block_item |= p.block_pathfind && !movable;
            flags.immovable_nonfield_block_item |= p.block_pathfind && !p.magic_field && !movable;
            flags.floor_change |= p.floor_change;
            if p.floor_change != p.floor_change_kind.is_some() {
                return Err(invalid());
            }
            if p.has_height {
                height_count = height_count.checked_add(1).ok_or_else(invalid)?;
            }
            if let Some(kind) = p.floor_change_kind {
                floor_changes.insert(kind);
            }
        }
        let speed = ground.map(|id| policies[&id].ground_speed);
        if row.semantics
            != (SourceSemantics {
                ground,
                ground_speed: speed,
                top_ids: top.clone(),
                unmaterialized_dynamic_items: dynamic.clone(),
                height_count,
                floor_changes: floor_changes.iter().copied().collect(),
                flags,
            })
        {
            return Err(invalid());
        }
        immutable_tiles.insert(
            LogicalCell {
                x: native[0],
                y: native[1],
                z: native[2],
            },
            QualifiedSpellTile::from_source_world(
                ground,
                speed,
                immutable_top,
                immutable_flags,
                immutable_height,
                immutable_floor_changes.into_iter().collect(),
                row.otbm_flags & 1 == 0 && row.otbm_flags & 4 != 0,
                row.otbm_flags & 1 == 0 && row.otbm_flags & 4 == 0 && row.otbm_flags & 16 != 0,
                row.otbm_flags & 8 != 0,
            ),
        );
        let tile = if dynamic.is_empty() {
            Some(QualifiedSpellTile::from_source_world(
                ground,
                speed,
                top,
                flags,
                height_count,
                floor_changes.into_iter().collect(),
                row.otbm_flags & 1 == 0 && row.otbm_flags & 4 != 0,
                row.otbm_flags & 1 == 0 && row.otbm_flags & 4 == 0 && row.otbm_flags & 16 != 0,
                row.otbm_flags & 8 != 0,
            ))
        } else {
            None
        };
        if cells
            .insert(
                LogicalCell {
                    x: native[0],
                    y: native[1],
                    z: native[2],
                },
                tile,
            )
            .is_some()
        {
            return Err(invalid());
        }
    }
    let entry = doc
        .source_entry
        .or_else(|| doc.source_town.as_ref().map(|town| town.temple))
        .ok_or_else(invalid)?;
    let temple = LogicalCell {
        x: entry[0] - doc.native_frame.origin_x,
        y: entry[1] - doc.native_frame.origin_y,
        z: project_floor(entry[2]),
    };
    let start = cells
        .get(&temple)
        .and_then(Option::as_ref)
        .ok_or_else(invalid)?;
    if !start.ground_present() || start.flags().block_solid {
        return Err(invalid());
    }
    Ok(QualifiedNativeSpellWorld {
        registered_global_events: doc.registered_global_events,
        ambient_xml_spawns: doc.ambient_xml_spawns,
        scope,
        temple,
        cells,
        captured_regions: if activity.is_some() {
            doc.source_regions
        } else {
            vec![doc.source_bounds]
        }
        .into_iter()
        .map(|[x0, y0, x1, y1, z0, z1]| {
            let z0 = project_floor(z0);
            let z1 = project_floor(z1);
            [
                x0 - doc.native_frame.origin_x,
                y0 - doc.native_frame.origin_y,
                x1 - doc.native_frame.origin_x,
                y1 - doc.native_frame.origin_y,
                z0.min(z1),
                z0.max(z1),
            ]
        })
        .collect(),
        bindings: doc.source_identity_bindings,
        immutable_tiles,
        pending_placements,
        native_item_bindings,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceWorldClientCell {
    pub position: [i32; 3],
    pub ground: Option<String>,
    pub immutable_items: Vec<String>,
    pub owner_pending: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceWorldClientDocument {
    pub schema: String,
    pub coordinate_frame: String,
    pub map_revision: String,
    pub start: [i32; 3],
    pub cells: Vec<SourceWorldClientCell>,
}
pub fn client_projection(bytes: &[u8]) -> Result<Vec<u8>, ProjectError> {
    let [origin_x, origin_y, _] = SOURCE_REGIONS.as_ref().map_err(|_| invalid())?.town.temple;
    if let Some(bundle) = source_region_bundle(bytes)? {
        let mut client: SourceWorldClientDocument =
            serde_json::from_slice(&client_projection(bundle.channel.as_bytes())?)
                .map_err(|_| invalid())?;
        let mut regions = vec![bundle.primal];
        regions.extend(bundle.endgame);
        for bytes in regions {
            let region: PrimalRegionDocument =
                serde_json::from_str(&bytes).map_err(|_| invalid())?;
            for tile in region.tiles {
                let [x, y, z] = tile.source_position;
                let pending = !tile.semantics.unmaterialized_dynamic_items.is_empty();
                client.cells.push(SourceWorldClientCell {
                    position: [x - origin_x, y - origin_y, -z],
                    ground: tile
                        .semantics
                        .ground
                        .map(|id| format!("oteryn:terrain.source.crystal.id{id}")),
                    immutable_items: if pending {
                        Vec::new()
                    } else {
                        tile.semantics
                            .top_ids
                            .iter()
                            .map(|id| format!("oteryn:item.source.crystal.id{id}"))
                            .collect()
                    },
                    owner_pending: pending,
                });
            }
        }
        return serde_json::to_vec(&client).map_err(|_| invalid());
    }
    if bytes.len() > MAX_BYTES {
        return Err(invalid());
    }
    let (frame, map) = source_frame(bytes)?;
    let doc: SourceWorldDocument = serde_json::from_slice(bytes).map_err(|_| invalid())?;
    let keys: BTreeMap<u32, String> = doc
        .source_identity_bindings
        .iter()
        .map(|binding| {
            Ok((
                binding.external_id.parse::<u32>().map_err(|_| invalid())?,
                binding.target.key.clone(),
            ))
        })
        .collect::<Result<_, ProjectError>>()?;
    let cells = doc
        .tiles
        .iter()
        .map(|tile| {
            let pending = !tile.semantics.unmaterialized_dynamic_items.is_empty();
            let immutable_items = if pending {
                Vec::new()
            } else {
                tile.semantics
                    .top_ids
                    .iter()
                    .map(|id| keys.get(id).cloned().ok_or_else(invalid))
                    .collect::<Result<_, _>>()?
            };
            Ok(SourceWorldClientCell {
                position: tile.native_position,
                ground: tile
                    .semantics
                    .ground
                    .map(|id| keys.get(&id).cloned().ok_or_else(invalid))
                    .transpose()?,
                immutable_items,
                owner_pending: pending,
            })
        })
        .collect::<Result<_, ProjectError>>()?;
    let entry = doc
        .source_entry
        .or_else(|| doc.source_town.as_ref().map(|town| town.temple))
        .ok_or_else(invalid)?;
    serde_json::to_vec(&SourceWorldClientDocument {
        schema: "OTERYN_NATIVE_SPELL_SOURCE_WORLD_CLIENT/v1".into(),
        coordinate_frame: frame,
        map_revision: map,
        start: [
            entry[0] - doc.native_frame.origin_x,
            entry[1] - doc.native_frame.origin_y,
            if doc.source_entry.is_some() {
                entry[2]
            } else {
                -entry[2]
            },
        ],
        cells,
    })
    .map_err(|_| invalid())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceRegionBundle {
    schema: String,
    channel: String,
    primal: String,
    #[serde(default)]
    endgame: Option<String>,
}

/// Resolve the unchanged channel document inside a provenance-checked carrier.
pub(in crate::content) fn channel_source_document(bytes: &[u8]) -> Result<Vec<u8>, ProjectError> {
    if let Some(bundle) = source_region_bundle(bytes)? {
        return Ok(bundle.channel.into_bytes());
    }
    if hex(&crate::content::digest::sha256(bytes)) != DOCUMENT_SHA {
        return Err(invalid());
    }
    Ok(bytes.to_vec())
}

fn source_region_bundle(bytes: &[u8]) -> Result<Option<SourceRegionBundle>, ProjectError> {
    if bytes.len() > MAX_BYTES {
        return Err(invalid());
    }
    let Ok(bundle) = serde_json::from_slice::<SourceRegionBundle>(bytes) else {
        return Ok(None);
    };
    // Each document retains its own exact source proof. The carrier hashes both
    // sections and the independent client projection before activation.
    if bundle.schema != "OTERYN_NATIVE_SOURCE_REGION_BUNDLE/v1"
        || hex(&crate::content::digest::sha256(bundle.channel.as_bytes())) != DOCUMENT_SHA
        || bundle.primal.as_bytes() != PRIMAL_SOURCE
        || bundle
            .endgame
            .as_ref()
            .is_some_and(|region| region.as_bytes() != ENDGAME_SOURCE)
    {
        return Err(invalid());
    }
    Ok(Some(bundle))
}

const ENDGAME_SOURCE: &[u8] = include_bytes!(
    "../../../../../../tools/content-schema/native-gameplay/crystal-endgame-regions.json"
);

const PRIMAL_SOURCE: &[u8] = include_bytes!(
    "../../../../../../tools/content-schema/native-gameplay/crystal-primal-region.json"
);

/// Source-qualified region facts. This type does not issue an activated room,
/// artifact pin, mutable placement or encounter instance.
pub(in crate::content) struct QualifiedSourceRegion {
    scope: EngineeringStaticCellScope,
    cells: BTreeMap<LogicalCell, Option<QualifiedSpellTile>>,
}

impl QualifiedSourceRegion {
    pub(in crate::content) fn scope(&self) -> &EngineeringStaticCellScope {
        &self.scope
    }

    pub(in crate::content) fn lookup(
        &self,
        scope: &EngineeringStaticCellScope,
        cell: LogicalCell,
    ) -> Result<CollisionClass, StaticCellEngineError> {
        if scope != &self.scope {
            return Err(StaticCellEngineError::ScopeMismatch);
        }
        let tile = self
            .cells
            .get(&cell)
            .ok_or(StaticCellEngineError::Absent)?
            .as_ref()
            .ok_or(StaticCellEngineError::Unqualified)?;
        Ok(if tile.ground_present() && !tile.flags().block_solid {
            CollisionClass::Walkable
        } else {
            CollisionClass::Blocked
        })
    }
}

#[derive(Deserialize)]
struct PrimalRegionDocument {
    tiles: Vec<PrimalRegionTile>,
}

#[derive(Deserialize)]
struct PrimalRegionTile {
    source_position: [i32; 3],
    otbm_flags: u32,
    semantics: SourceSemantics,
}

pub(in crate::content) fn qualify_primal_region(
    bytes: &[u8],
    scope: EngineeringStaticCellScope,
) -> Result<QualifiedSourceRegion, ProjectError> {
    qualify_captured_region(
        bytes,
        scope,
        PRIMAL_SOURCE,
        SOURCE_REGIONS.as_ref().map_err(|_| invalid())?.primal_tiles,
    )
}

pub(in crate::content) fn qualify_endgame_region(
    bytes: &[u8],
    scope: EngineeringStaticCellScope,
) -> Result<QualifiedSourceRegion, ProjectError> {
    qualify_captured_region(
        bytes,
        scope,
        ENDGAME_SOURCE,
        SOURCE_REGIONS
            .as_ref()
            .map_err(|_| invalid())?
            .endgame_tiles,
    )
}

fn qualify_captured_region(
    bytes: &[u8],
    scope: EngineeringStaticCellScope,
    expected: &[u8],
    count: usize,
) -> Result<QualifiedSourceRegion, ProjectError> {
    let [origin_x, origin_y, _] = SOURCE_REGIONS.as_ref().map_err(|_| invalid())?.town.temple;
    // Crystal 201189f source lever tables define these exact placements.
    // The generator verifies map, appearances and item XML Git blobs before
    // emitting this exact document. Substituted or expanded input is rejected.
    if bytes != expected
        || scope.coordinate_frame.as_str() != SOURCE_WORLD_FRAME
        || scope.map_revision.as_str() != SOURCE_WORLD_MAP
    {
        return Err(invalid());
    }
    let document: PrimalRegionDocument = serde_json::from_slice(bytes).map_err(|_| invalid())?;
    if document.tiles.len() != count {
        return Err(invalid());
    }
    let mut cells = BTreeMap::new();
    for row in document.tiles {
        let [x, y, z] = row.source_position;
        let cell = LogicalCell {
            x: x - origin_x,
            y: y - origin_y,
            z: -z,
        };
        let facts = row.semantics;
        let tile = facts.unmaterialized_dynamic_items.is_empty().then(|| {
            QualifiedSpellTile::from_source_world(
                facts.ground,
                facts.ground_speed,
                facts.top_ids,
                facts.flags,
                facts.height_count,
                facts.floor_changes,
                row.otbm_flags & 1 == 0 && row.otbm_flags & 4 != 0,
                row.otbm_flags & 1 == 0 && row.otbm_flags & 4 == 0 && row.otbm_flags & 16 != 0,
                row.otbm_flags & 8 != 0,
            )
        });
        if cells.insert(cell, tile).is_some() {
            return Err(invalid());
        }
    }
    Ok(QualifiedSourceRegion { scope, cells })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
    use super::*;
    #[test]
    fn srx3_ambient_xml_source_metadata_is_exact_and_room_bound_without_native_factory()
    -> Result<(), ProjectError> {
        for (room, count) in [
            (PinnedActivitySourceRoom::GoshnarsSpite, 3),
            (PinnedActivitySourceRoom::GoshnarsHatred, 2),
            (PinnedActivitySourceRoom::GoshnarsCruelty, 1),
            (PinnedActivitySourceRoom::GoshnarsMegalomania, 3),
            (PinnedActivitySourceRoom::CallbackRagiaz, 1),
        ] {
            let (frame, map) = source_frame(room.bytes())?;
            let mut current = scope();
            current.coordinate_frame =
                crate::content::CoordinateFrameRef::new(&frame).map_err(|_| invalid())?;
            current.map_revision =
                crate::content::MapRevisionRef::new(&map).map_err(|_| invalid())?;
            let qualified = qualify(room.bytes(), current.clone())?;
            assert_eq!(
                qualified
                    .ambient_xml_spawn_data()
                    .and_then(serde_json::Value::as_array)
                    .map(Vec::len),
                Some(count)
            );
            let mut changed: serde_json::Value =
                serde_json::from_slice(room.bytes()).map_err(|_| invalid())?;
            changed["ambient_xml_spawns"][0]["respawn_seconds"] = serde_json::json!(11);
            assert!(
                qualify(
                    &serde_json::to_vec(&changed).map_err(|_| invalid())?,
                    current.clone()
                )
                .is_err()
            );
            changed["ambient_xml_spawns"] = serde_json::json!([]);
            assert!(
                qualify(
                    &serde_json::to_vec(&changed).map_err(|_| invalid())?,
                    current
                )
                .is_err()
            );
        }
        Ok(())
    }
    #[test]
    fn srx3_spite_source_world_strict_parser_without_native_factory() -> Result<(), ProjectError> {
        let room = PinnedActivitySourceRoom::GoshnarsSpite;
        let (frame, map) = source_frame(room.bytes())?;
        let mut current = scope();
        current.coordinate_frame =
            crate::content::CoordinateFrameRef::new(&frame).map_err(|_| invalid())?;
        current.map_revision = crate::content::MapRevisionRef::new(&map).map_err(|_| invalid())?;
        let qualified = qualify(room.bytes(), current)?;
        assert_eq!(qualified.cell_count(), 336);
        assert!(qualified.registered_global_event_data().is_some());
        Ok(())
    }
    #[test]
    fn primal_source_room_admits_only_pinned_real_map_cells() -> Result<(), ProjectError> {
        let bytes = include_bytes!("../../../../../../content/encounters/primal/source-room.json");
        let mut current = scope();
        current.coordinate_frame =
            crate::content::CoordinateFrameRef::new("oteryn:frame/crystal-primal-activity-201189f")
                .map_err(|_| invalid())?;
        current.map_revision =
            crate::content::MapRevisionRef::new("oteryn:map/crystal-primal-activity-201189f")
                .map_err(|_| invalid())?;
        let map = qualify(bytes, current.clone())?;
        assert_eq!(
            map.entry_start(),
            super::super::NativeEntryStart {
                x: 33565,
                y: 32758,
                floor: 15
            }
        );
        assert_eq!(map.cell_count(), 537);
        assert_eq!(
            map.lookup(
                &current,
                LogicalCell {
                    x: 33558,
                    y: 32759,
                    z: 15
                }
            ),
            Ok(CollisionClass::Walkable)
        );
        assert_eq!(
            map.lookup(
                &current,
                LogicalCell {
                    x: 33565,
                    y: 32758,
                    z: 15
                }
            ),
            Ok(CollisionClass::Walkable)
        );
        assert!(
            map.lookup(
                &current,
                LogicalCell {
                    x: 33565,
                    y: 32758,
                    z: 14
                }
            )
            .is_err()
        );
        let mut forged = bytes.to_vec();
        forged.push(b' ');
        assert!(
            qualify(&forged, current).is_err(),
            "exact captured bytes remain pinned"
        );
        Ok(())
    }
    fn scope() -> EngineeringStaticCellScope {
        let world = oteryn_protocol_oteryn::WorldId::decode(&[
            0, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1,
        ])
        .unwrap();
        let room = crate::content::qualify_native_entry_room(world).unwrap();
        let mut scope = room.movement_cells().scope().clone();
        scope.coordinate_frame =
            crate::content::CoordinateFrameRef::new(SOURCE_WORLD_FRAME).unwrap();
        scope.map_revision = crate::content::MapRevisionRef::new(SOURCE_WORLD_MAP).unwrap();
        // Pure source qualification tests; this digest grants no activation/session authority.
        scope.generation_digest = [2; 32];
        scope
    }
    const SOURCE: &[u8] = include_bytes!(
        "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
    );
    #[test]
    fn m26_endgame_map_provenance_and_pending_teleport_owners_remain_explicit() {
        let bundle = serde_json::to_vec(&serde_json::json!({
            "schema": "OTERYN_NATIVE_SOURCE_REGION_BUNDLE/v1",
            "channel": std::str::from_utf8(SOURCE).unwrap(),
            "primal": std::str::from_utf8(PRIMAL_SOURCE).unwrap(),
            "endgame": std::str::from_utf8(ENDGAME_SOURCE).unwrap(),
        }))
        .unwrap();
        let map = qualify(&bundle, scope()).expect("exact source regions");
        let spite_entry = LogicalCell {
            x: 33742 - 5854,
            y: 31639 - 5298,
            z: -14,
        };
        assert_eq!(
            map.lookup(map.scope(), spite_entry),
            Ok(CollisionClass::Walkable)
        );
        // The two boss placements contain real teleport Items. Source bytes
        // cannot manufacture their mutable Item/interaction owner.
        for (x, y) in [(33004, 32343), (33043, 32344)] {
            let cell = LogicalCell {
                x: x - 5854,
                y: y - 5298,
                z: -15,
            };
            assert_eq!(
                map.lookup(map.scope(), cell),
                Err(StaticCellEngineError::Unqualified)
            );
        }
        let client: SourceWorldClientDocument =
            serde_json::from_slice(&client_projection(&bundle).unwrap()).unwrap();
        assert_eq!(client.cells.len(), 2833 + 510 + 3683);
        assert!(
            client
                .cells
                .iter()
                .any(|cell| cell.position == [33742 - 5854, 31639 - 5298, -14]
                    && !cell.owner_pending)
        );
        let region = qualify_endgame_region(ENDGAME_SOURCE, scope()).unwrap();
        assert_eq!(region.cells.len(), 3683);
        let mut foreign = scope();
        foreign.generation_digest = [91; 32];
        assert_eq!(
            region.lookup(&foreign, spite_entry),
            Err(StaticCellEngineError::ScopeMismatch)
        );
        let mut substituted = ENDGAME_SOURCE.to_vec();
        substituted.push(b' ');
        assert!(qualify_endgame_region(&substituted, scope()).is_err());
    }

    #[test]
    fn vemiath_spell_tiles_leave_capture_gaps_unknown() -> Result<(), ProjectError> {
        let room = PinnedActivitySourceRoom::Vemiath;
        let (frame, map) = source_frame(room.bytes())?;
        let mut current = scope();
        current.coordinate_frame =
            crate::content::CoordinateFrameRef::new(&frame).map_err(|_| invalid())?;
        current.map_revision = crate::content::MapRevisionRef::new(&map).map_err(|_| invalid())?;
        let world = qualify(room.bytes(), current)?;
        let gap = LogicalCell {
            x: 33053,
            y: 32330,
            z: -15,
        };
        assert_eq!(
            world.spell_tiles().lookup(world.scope(), gap),
            Err(super::super::native_spell_tiles::SpellTileLookupError::Unknown)
        );
        assert!(!world.contains_capture_cell(gap));
        Ok(())
    }

    #[test]
    fn combined_spell_lookup_indexes_discrete_cells_without_singleton_rectangles() {
        let bundle = serde_json::to_vec(&serde_json::json!({
            "schema": "OTERYN_NATIVE_SOURCE_REGION_BUNDLE/v1",
            "channel": std::str::from_utf8(SOURCE).unwrap(),
            "primal": std::str::from_utf8(PRIMAL_SOURCE).unwrap(),
            "endgame": std::str::from_utf8(ENDGAME_SOURCE).unwrap(),
        }))
        .unwrap();
        let world = qualify(&bundle, scope()).unwrap();
        let tiles = world.spell_tiles();
        let (&cell, _) = world
            .cells
            .iter()
            .rev()
            .find(|(_, tile)| tile.is_some())
            .unwrap();
        assert!(tiles.lookup(world.scope(), cell).is_ok());
        assert_eq!(world.captured_regions().len(), 1);
    }

    #[test]
    fn disconnected_capture_gap_is_unknown() {
        let bundle = serde_json::to_vec(&serde_json::json!({
            "schema": "OTERYN_NATIVE_SOURCE_REGION_BUNDLE/v1",
            "channel": std::str::from_utf8(SOURCE).unwrap(),
            "primal": std::str::from_utf8(PRIMAL_SOURCE).unwrap(),
        }))
        .unwrap();
        let map = qualify(&bundle, scope()).unwrap();
        let gap = LogicalCell {
            x: 1000,
            y: 1000,
            z: -7,
        };
        assert!(!map.contains_capture_cell(gap));
        assert_eq!(
            map.spell_tiles().lookup(map.scope(), gap),
            Err(super::super::native_spell_tiles::SpellTileLookupError::Unknown)
        );
        assert!(map.activity_region([0, 0, 1000, 1000, -7, -7]).is_none());
    }
    #[test]
    fn source_region_bundle_admits_primal_and_projects_both_regions() {
        let bundle = serde_json::to_vec(&serde_json::json!({
            "schema": "OTERYN_NATIVE_SOURCE_REGION_BUNDLE/v1",
            "channel": std::str::from_utf8(SOURCE).unwrap(),
            "primal": std::str::from_utf8(PRIMAL_SOURCE).unwrap(),
        }))
        .unwrap();
        let map = qualify(&bundle, scope()).expect("source region bundle");
        let boss = LogicalCell {
            x: 33558 - 5854,
            y: 32759 - 5298,
            z: -15,
        };
        assert_eq!(map.lookup(map.scope(), boss), Ok(CollisionClass::Walkable));
        let projection: serde_json::Value =
            serde_json::from_slice(&client_projection(&bundle).unwrap()).unwrap();
        assert_eq!(projection["cells"].as_array().unwrap().len(), 2833 + 510);
    }
    #[test]
    fn primal_region_admits_source_placements_and_refuses_pending_teleport() {
        let region = qualify_primal_region(PRIMAL_SOURCE, scope()).expect("Primal source region");
        let boss = LogicalCell {
            x: 33558 - 5854,
            y: 32759 - 5298,
            z: -15,
        };
        assert_eq!(
            region.lookup(region.scope(), boss),
            Ok(CollisionClass::Walkable)
        );
        let exit = LogicalCell {
            x: 33520 - 5854,
            y: 32871 - 5298,
            z: -15,
        };
        assert_eq!(
            region.lookup(region.scope(), exit),
            Ok(CollisionClass::Walkable)
        );
        let pending = LogicalCell {
            x: 33567 - 5854,
            y: 32758 - 5298,
            z: -15,
        };
        assert_eq!(
            region.lookup(region.scope(), pending),
            Err(StaticCellEngineError::Unqualified)
        );
        let mut changed = PRIMAL_SOURCE.to_vec();
        changed.push(b' ');
        assert!(qualify_primal_region(&changed, scope()).is_err());
    }
    #[test]
    fn wheel_removal_uses_the_source_rectangle_and_a_current_qualified_pz_tile() {
        let mut map = qualify(SOURCE, scope()).expect("source map");
        let cell = LogicalCell { x: 0, y: 0, z: -5 };
        assert!(
            map.immutable_tiles
                .get(&cell)
                .expect("entry tile")
                .flags()
                .protection_zone
        );
        // Keep a genuine qualified PZ tile and vary only its relation to the temple.
        // This covers both rectangle edges, both signs and the source's omitted Z bound.
        for (x, y, z, permitted) in [
            (0, 0, 0, true),
            (1, 10, 0, true),
            (-1, -10, 0, true),
            (2, 0, 0, false),
            (-2, 0, 0, false),
            (1, 11, 0, false),
            (0, -11, 0, false),
            (0, 0, 1, true),
            (0, 0, -1, true),
        ] {
            map.temple = LogicalCell {
                x: cell.x + x,
                y: cell.y + y,
                z: cell.z + z,
            };
            assert_eq!(
                map.permits_wheel_removal(cell, 1, 10),
                permitted,
                "offset ({x}, {y}, {z})"
            );
        }
        let non_pz = *map
            .immutable_tiles
            .iter()
            .find(|(_, tile)| !tile.flags().protection_zone)
            .expect("ordinary tile")
            .0;
        map.temple = non_pz;
        assert!(!map.permits_wheel_removal(non_pz, 1, 10));
        let unknown = LogicalCell {
            x: i32::MAX,
            y: i32::MAX,
            z: -5,
        };
        map.temple = unknown;
        assert!(!map.permits_wheel_removal(unknown, 1, 10));
    }
    #[test]
    fn nologout_source_flags_survive_immutable_tile_qualification() {
        let scope = scope();
        let map = qualify(SOURCE, scope.clone()).unwrap();
        let source: SourceWorldDocument = serde_json::from_slice(SOURCE).unwrap();
        for row in source.tiles {
            let [x, y, z] = row.native_position;
            let tile = map.immutable_tile(&scope, LogicalCell { x, y, z }).unwrap();
            assert_eq!(
                tile.source_step().unwrap().no_logout,
                row.otbm_flags & 8 != 0
            );
        }
    }
    #[test]
    fn mutable_source_capture_stays_unknown_until_actual_item_owner() {
        let scope = scope();
        let map = qualify(SOURCE, scope.clone()).unwrap();
        assert_eq!(map.pending_mutable_placements().len(), 57);
        let cells: BTreeSet<_> = map
            .pending_mutable_placements()
            .iter()
            .map(|p| p.cell())
            .collect();
        assert_eq!(cells.len(), 49);
        for cell in cells {
            assert_eq!(
                map.lookup(&scope, cell),
                Err(StaticCellEngineError::Unqualified)
            );
            let immutable = map.immutable_tile(&scope, cell).unwrap();
            assert_eq!(
                immutable.ground_present(),
                immutable.ground_source_id().is_some()
            );
            assert!(immutable.no_pvp_zone().is_some());
            assert!(immutable.pvp_zone().is_some());
        }
        for p in map.pending_mutable_placements() {
            let native = map
                .native_item_binding(p.binding().external_id.parse().unwrap())
                .unwrap();
            assert_eq!(native.target, p.binding().target);
            assert_eq!(
                native.source_revision,
                "ff7ede593c69d4c658b382c97443e8155926924a"
            );
            assert_eq!(p.binding().source_revision, PIN);
        }
        let mut stale = scope.clone();
        stale.generation_digest = [7; 32];
        let first = map.pending_mutable_placements()[0].cell();
        assert!(map.immutable_tile(&stale, first).is_err());
    }
    #[test]
    fn genuine_source_multifloor_rope_and_origin_are_qualified() {
        let scope = scope();
        let map = qualify(SOURCE, scope.clone()).unwrap();
        assert_eq!(map.cell_count(), 2833);
        assert_eq!(map.entry_start().floor, -5);
        let tiles = map.spell_tiles();
        let rope = LogicalCell { x: 7, y: 14, z: -8 };
        let dest = LogicalCell { x: 7, y: 13, z: -7 };
        assert_eq!(map.lookup(&scope, rope), Ok(CollisionClass::Walkable));
        assert_eq!(map.lookup(&scope, dest), Ok(CollisionClass::Walkable));
        assert_eq!(
            tiles.lookup(&scope, rope).unwrap().ground_source_id(),
            Some(386)
        );
        assert_eq!(
            tiles.lookup(&scope, dest).unwrap().ground_speed(),
            Some(140)
        );
        assert!(
            tiles
                .lookup(&scope, LogicalCell { x: 0, y: 0, z: -5 })
                .unwrap()
                .flags()
                .protection_zone
        );
        let mut stale = scope.clone();
        stale.generation_digest = [3; 32];
        assert_eq!(
            map.lookup(&stale, rope),
            Err(StaticCellEngineError::ScopeMismatch)
        );
    }
    #[test]
    fn source_mutable_tiles_and_outside_capture_remain_unknown() {
        let scope = scope();
        let map = qualify(SOURCE, scope.clone()).unwrap();
        let tiles = map.spell_tiles();
        let unknown = map
            .qualified_cells()
            .iter()
            .find(|(_, v)| v.is_none())
            .unwrap()
            .0;
        assert_eq!(
            map.lookup(&scope, *unknown),
            Err(StaticCellEngineError::Unqualified)
        );
        assert!(matches!(
            tiles.lookup(&scope, *unknown),
            Err(super::super::SpellTileLookupError::Unknown)
        ));
        let outside = LogicalCell { x: 18, y: 0, z: -5 };
        assert!(!map.contains_capture_cell(outside));
        assert!(matches!(
            tiles.lookup(&scope, outside),
            Err(super::super::SpellTileLookupError::Unknown)
        ));
    }
    #[test]
    fn source_flags_offsets_and_bindings_cannot_be_substituted() {
        let mut doc: serde_json::Value = serde_json::from_slice(SOURCE).unwrap();
        doc["tiles"][0]["semantics"]["flags"]["block_solid"] = serde_json::json!(false);
        assert!(qualify(&serde_json::to_vec(&doc).unwrap(), scope()).is_err());
        let mut wrong = scope();
        wrong.coordinate_frame =
            crate::content::CoordinateFrameRef::new("oteryn:entry.frame").unwrap();
        assert!(qualify(SOURCE, wrong).is_err());
        let client = client_projection(SOURCE).unwrap();
        let text = String::from_utf8(client).unwrap();
        for private in [
            "source_revision",
            "source_closure",
            "server_item_id",
            "block_solid",
            "ots/item_server_id",
            "git_blob",
        ] {
            assert!(!text.contains(private));
        }
    }
}

/// Compare the real loaded bundle census and every source-qualified tile to a
/// sealed capture. Matching coordinates or a caller's rectangle are insufficient.
pub(in crate::content) fn qualifies_activity_bundle_cells(
    room: &super::QualifiedNativeEntryRoom,
    source: PinnedActivitySourceRoom,
    cells: &super::NativeEntryMovementCells,
) -> bool {
    use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
    let NativeMovementCollisionIndex::Bundle(bundle) = cells.index() else {
        return false;
    };
    let Ok(doc) = serde_json::from_slice::<SourceWorldDocument>(source.bytes()) else {
        return false;
    };
    if room.source_world().is_none()
        || bundle.0.source_capture_cell_count() != Some(doc.tiles.len())
    {
        return false;
    }
    doc.tiles.iter().all(|tile| {
        let [x, y, z] = tile.source_position;
        let source_cell = LogicalCell { x, y, z };
        let target = LogicalCell { x, y, z };
        let expected = room
            .movement_cells()
            .spell_tiles()
            .lookup(room.movement_cells().scope(), source_cell);
        let actual = cells.spell_tiles().lookup(cells.scope(), target);
        match expected {
            Ok(expected) => actual.is_ok_and(|actual| {
                actual.flags() == expected.flags()
                    && actual.ground_source_id() == expected.ground_source_id()
                    && actual.ground_speed() == expected.ground_speed()
                    && actual.top_source_ids() == expected.top_source_ids()
            }),
            Err(_) => {
                bundle.lookup(cells.scope(), target) == Ok(CollisionClass::Blocked)
                    && match actual {
                        Ok(actual) => actual.flags().block_projectile,
                        // A real pickupable/mutable placement retains UNKNOWN
                        // spell facts. Closed collision is still mandatory;
                        // absent geometry never qualifies this source cell.
                        Err(crate::content::SpellTileLookupError::Unknown) => true,
                        Err(_) => false,
                    }
            }
        }
    })
}

/// The source Channel may contain the full Tibia map. Only the fixed Primal
/// staging slice and return anchor are required there; this grants no private
/// scene role and accepts no caller-supplied coordinates or terrain.
pub(in crate::content) fn qualifies_primal_lobby_cells(
    room: &super::QualifiedNativeEntryRoom,
) -> bool {
    if !matches!(
        room.movement_cells().index(),
        crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(_)
    ) || room.movement_cells().scope().coordinate_frame.as_str()
        != "oteryn:frame/world-bundle-v3"
    {
        return false;
    }
    let Ok(doc) =
        serde_json::from_slice::<SourceWorldDocument>(PinnedActivitySourceRoom::Primal.bytes())
    else {
        return false;
    };
    let Ok(regions) = SOURCE_REGIONS.as_ref() else {
        return false;
    };
    let selected = doc
        .tiles
        .iter()
        .filter(|tile| {
            let [x, y, z] = tile.source_position;
            regions.lobby.iter().any(|&[floor, x1, x2, y1, y2]| {
                z == floor && (x1..=x2).contains(&x) && (y1..=y2).contains(&y)
            })
        })
        .collect::<Vec<_>>();
    selected.len() == regions.lobby_tiles
        && selected.into_iter().all(|tile| {
            let [x, y, z] = tile.source_position;
            room.movement_cells()
                .spell_tiles()
                .lookup(room.movement_cells().scope(), LogicalCell { x, y, z })
                .is_ok_and(|actual| {
                    actual.flags() == tile.semantics.flags
                        && actual.ground_source_id() == tile.semantics.ground
                        && actual.ground_speed() == tile.semantics.ground_speed
                        && actual.top_source_ids() == tile.semantics.top_ids
                })
        })
}

mod callback_context;
pub use callback_context::{
    CallbackBundleBasis, PublishedWorldBundleBasis, PublishedWorldSourceFrame,
    QualifiedBundleSourceBases, QualifiedCallbackSourceContext, QualifiedPublishedWorldContext,
    qualify_bundle_source_bases, qualify_callback_bundle_basis,
};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceRegions {
    bounds: [i32; 6],
    town: SourceTown,
    tiles: usize,
    primal_tiles: usize,
    endgame_tiles: usize,
    lobby: [[i32; 5]; 2],
    lobby_tiles: usize,
}

pub(crate) fn endgame_tile_count() -> Option<usize> {
    Some(SOURCE_REGIONS.as_ref().ok()?.endgame_tiles)
}

static SOURCE_REGIONS: std::sync::LazyLock<Result<SourceRegions, serde_json::Error>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../content/encounters/source-regions.json"
        ))
    });

#[test]
fn source_regions_loads() -> Result<(), &'static serde_json::Error> {
    let data = SOURCE_REGIONS.as_ref()?;
    assert_eq!(
        data.lobby
            .iter()
            .map(|[_, x1, x2, y1, y2]| ((x2 - x1 + 1) * (y2 - y1 + 1)) as usize)
            .sum::<usize>(),
        data.lobby_tiles
    );
    Ok(())
}
