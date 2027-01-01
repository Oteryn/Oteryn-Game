//! Current Map/Item/LocalObject facts, borrowed for one physical Item-owner transaction.
mod monster_push;
#[cfg(test)]
mod movement_script_tests;
pub mod planned_path;
pub use monster_push::{
    MonsterPushPreparation, MonsterPushStep, PlannedMonsterPush, apply_planned_monster_push,
};
mod prepared;
mod source_close_spawn;
mod source_ground_step;
pub use source_ground_step::{
    PendingSourceCreatureStep, SourceCreatureStepParent, SourceCreatureStepQueue,
};
#[cfg(test)]
mod source_solid_tests;
#[cfg(test)]
mod source_spawn_surface_tests;
#[cfg(test)]
mod source_teleport_tests;
#[cfg(test)]
mod source_walkable_tests;
mod special_movement;
pub use prepared::{PreparedMonsterMapRead, ReadPreparedMonsterMap};
pub use special_movement::{JAW_TRAP, step_in as apply_committed_step_in};
#[cfg(any(test, feature = "test-support"))]
mod transaction_test_support;

use super::source_placement::{SourcePlacementCell, SourcePlacementTerrain};
use super::*;
use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
use crate::content::native_gameplay::NativeGameplayState;
use crate::content::{NativeEntryMovementCells, QualifiedNativeEntryRoom};
use crate::durability::monster_turn_facts::{MonsterTurnFacts, creature_field_keys};
use crate::durability::spell_item_transaction::{
    SpellItemError, SpellItemScopeAuthority, creature_ground_scope_empty_in_transaction,
    read_creature_empty_tiles_in_transaction, read_creature_field_positions_in_transaction,
    read_creature_field_scope_positions_in_transaction, read_creature_scope_tile_in_transaction,
};
use crate::map::boot::BundleCollisionIndexExt;
use crate::world_runtime::LocalObjectRuntime;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy)]
struct Tile {
    admits: bool,
    admits_after_item_push: bool,
    block_path: bool,
    solid: bool,
    source_spawn_admits: bool,
    ground_clear: bool,
    projectile: bool,
    speed: u16,
    field: Option<oteryn_gameplay_domain::domain::condition::DotElement>,
    source_placement: SourcePlacementTerrain,
    source_placement_proven: bool,
}

pub struct MonsterMap {
    cells: NativeEntryMovementCells,
    valid: bool,
    scope: crate::foundation::RuntimeScopeRefV1,
    generation: crate::foundation::ScopeOwnershipGeneration,
    context: crate::foundation::MovementPositionContext,
    activation: u64,
    server: [u8; 32],
    client: [u8; 32],
    frame: [u8; 32],
    map: [u8; 32],
    tiles: BTreeMap<(i32, i32, i16), Option<Tile>>,
    source_steps: source_ground_step::SourceStepTiles,
}
/// What one creature may enter beyond the ground that is open to every creature.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MonsterPass {
    /// It pushes movable items out of its way.
    pub push_items: bool,
    /// It may enter protection zones: Crystal tile.cpp:618-628 admits a familiar whose master
    /// attacks nothing.
    pub protection: Option<ZonePass>,
}

/// The one House a creature with the right to enter protection zones may enter as well: the one
/// its master stands in. Crystal housetile.cpp:81-91 refuses the summon of a player who is not
/// invited, and only an invited player stands in a House.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ZonePass {
    pub house: Option<u32>,
}

impl ZonePass {
    fn admits(self, cells: &NativeEntryMovementCells, at: MovementLocalPosition) -> bool {
        match tile_house(cells, at) {
            TileHouse::None => true,
            TileHouse::Known(house) => self.house == Some(house),
            TileHouse::Ambiguous => false,
        }
    }
}

enum TileHouse {
    None,
    Known(u32),
    Ambiguous,
}

fn tile_house(cells: &NativeEntryMovementCells, at: MovementLocalPosition) -> TileHouse {
    use crate::map::view::MapFacts as _;
    let NativeMovementCollisionIndex::Bundle(collision) = cells.index() else {
        return TileHouse::None;
    };
    let facts = &collision.map().facts;
    let Some(at) = bundle_position(at) else {
        return TileHouse::Ambiguous;
    };
    match facts.house_id(at) {
        Some(house) => TileHouse::Known(house),
        None if facts.house_tile(at) => TileHouse::Ambiguous,
        None => TileHouse::None,
    }
}

/// The House `at` belongs to.
#[must_use]
pub fn house_at(cells: &NativeEntryMovementCells, at: MovementLocalPosition) -> Option<u32> {
    match tile_house(cells, at) {
        TileHouse::Known(house) => Some(house),
        TileHouse::None | TileHouse::Ambiguous => None,
    }
}

fn bundle_position(at: MovementLocalPosition) -> Option<crate::map::overlay::TilePos> {
    Some(crate::map::overlay::TilePos {
        x: u16::try_from(at.x).ok()?,
        y: u16::try_from(at.y).ok()?,
        floor: i8::try_from(at.floor.checked_neg()?).ok()?,
    })
}
impl Tile {
    fn admits_monster(
        &self,
        cells: &NativeEntryMovementCells,
        at: MovementLocalPosition,
        pass: MonsterPass,
    ) -> bool {
        self.admits
            || (pass.push_items && self.admits_after_item_push)
            || pass
                .protection
                .is_some_and(|zone| self.open_protection_zone() && zone.admits(cells, at))
    }

    /// Ground that is closed to creatures only because it is a protection zone.
    fn open_protection_zone(&self) -> bool {
        let terrain = &self.source_placement;
        terrain.protection_zone
            && terrain.ground
            && !terrain.floor_change
            && !terrain.teleport
            && !self.solid
    }

    fn field_path_cost(&self, walks_on: [bool; 3]) -> u32 {
        use oteryn_gameplay_domain::domain::condition::DotElement;
        let avoided = match self.field {
            Some(DotElement::Fire) => !walks_on[0],
            Some(DotElement::Energy) => !walks_on[1],
            Some(DotElement::Poison) => !walks_on[2],
            _ => false,
        };
        if avoided { 180 } else { 0 }
    }
}
impl MonsterMap {
    pub fn matches(&self, runtime: &ChannelRuntimeV1) -> bool {
        self.valid
            && runtime
                .owner_fence()
                .is_ok_and(|f| f.is_current_for_scope(self.scope, self.generation))
            && runtime.pinned_movement_context() == self.context
            && runtime.content_pin().activation_sequence() == self.activation
            && runtime.content_pin().server_artifact_digest() == self.server
            && runtime.content_pin().client_artifact_digest() == self.client
            && runtime.content_pin().frame_binding_digest() == self.frame
            && runtime.content_pin().map_revision_digest() == self.map
    }
    /// Current child queryAdd DATA from a fully qualified cached tile. Detached
    /// readers retain their SQL row locks; occupancy is always read anew here.
    pub fn source_placement_cell(
        &self,
        runtime: &ChannelRuntimeV1,
        content: &NativeGameplayState,
        child: &str,
        at: MovementLocalPosition,
        removed: Option<ExactActorRef>,
    ) -> Option<SourcePlacementCell> {
        if !self.matches(runtime)
            || content.source_digest() != runtime.content_pin().server_artifact_digest()
            || removed.is_some_and(|actor| !runtime.contains_live_creature(actor))
        {
            return None;
        }
        let tile = self.tile(at)?;
        if !tile.source_placement_proven {
            return None;
        }
        let occupancy = runtime
            .current_native_source_occupancy(content, child, at, removed)
            .ok()?;
        let mut cell = tile
            .source_placement
            .for_masterless_monster(occupancy.familiar, false, &[]);
        cell.query_add &= occupancy.admits_occupants;
        Some(cell)
    }
    pub fn admits(&self, at: MovementLocalPosition) -> bool {
        self.tile(at).is_some_and(|tile| tile.admits)
    }
    /// Raw current SOLID, independently of movement's PZ, floor-change,
    /// teleport and occupancy restrictions. Absent/unknown tiles have no flags.
    pub fn blocks_solid(&self, at: MovementLocalPosition) -> Option<bool> {
        self.tile(at)
            .filter(|tile| tile.source_placement.exists)
            .map(|tile| tile.solid)
    }
    /// data/libs/functions/tile.lua:39-54 with all optional arguments omitted.
    /// This is map DATA, not ordinary movement or source placement authority.
    /// An absent sentinel alone does not prove the source capture covers a cell.
    pub fn source_is_walkable(&self, at: MovementLocalPosition) -> Option<bool> {
        let tile = self.tile(at)?;
        if !tile.source_placement.exists || !tile.source_placement_proven {
            return None;
        }
        Some(
            tile.source_placement.ground
                && !tile.solid
                && !tile.projectile
                && !tile.source_placement.immovable_solid,
        )
    }
    /// Literal source spawn-surface DATA, preserving Unknown separately from
    /// a known absent tile or an actual IMMOVABLEBLOCKSOLID barrier. This does
    /// not impose ground/PZ/projectile/occupancy restrictions or grant a spawn.
    pub fn source_spawn_surface_admits(
        &self,
        runtime: &ChannelRuntimeV1,
        at: MovementLocalPosition,
    ) -> Option<bool> {
        if !self.matches(runtime) {
            return None;
        }
        let tile = self.tile(at)?;
        if !tile.source_placement_proven {
            return None;
        }
        Some(tile.source_placement.exists && !tile.source_placement.immovable_solid)
    }
    /// A tile that exists with a ground. The donor's forced placement
    /// (`Map::placeCreature` with `forceLogin`) asks nothing else of it.
    pub fn source_ground(&self, at: MovementLocalPosition) -> Option<bool> {
        self.tile(at)
            .map(|tile| tile.source_placement.exists && tile.source_placement.ground)
    }
    /// Existing conservative source predicate, unchanged for its current consumers.
    pub fn source_spawn_admits(&self, at: MovementLocalPosition) -> bool {
        self.tile(at).is_some_and(|tile| tile.source_spawn_admits)
    }
    pub fn known(&self, at: MovementLocalPosition) -> bool {
        self.tile(at).is_some()
    }
    /// Source Combat permits a clear groundless target tile. Movement
    /// admissibility alone cannot distinguish that tile from a solid wall.
    pub fn blocks_projectile(&self, at: MovementLocalPosition) -> Option<bool> {
        self.tile(at).map(|tile| tile.projectile)
    }
    /// Crystal Combat::canDoCombat and getCombatArea: these CURRENT cached
    /// tile facts are independent of walking, occupancy, solid and ground.
    pub fn source_combat_tile_admits(&self, at: MovementLocalPosition) -> Option<bool> {
        let tile = self.tile(at)?;
        Some(
            tile.source_placement.exists
                && !tile.projectile
                && !tile.source_placement.protection_zone
                && !tile.source_placement.floor_change
                && !tile.source_placement.teleport,
        )
    }
    /// CREATURE-AI-0 §5.2: a harmful field costs 180 for a profile that
    /// avoids its element. It remains traversable when no cheaper route exists.
    pub fn field_path_cost(&self, at: MovementLocalPosition, walks_on: [bool; 3]) -> Option<u32> {
        Some(self.tile(at)?.field_path_cost(walks_on))
    }
    fn tile(&self, at: MovementLocalPosition) -> Option<Tile> {
        self.tiles.get(&(at.x, at.y, at.floor)).copied().flatten()
    }
    pub fn sight(&self, from: MovementLocalPosition, to: MovementLocalPosition) -> bool {
        crate::native_world_read::source_sight_steps(from, to).is_ok_and(|steps| {
            steps
                .into_iter()
                .all(|(at, exempt)| exempt || self.tile(at).is_some_and(|tile| !tile.projectile))
        })
    }
    /// [`Self::sight`] when every tile between the two is known.
    fn known_sight(&self, from: MovementLocalPosition, to: MovementLocalPosition) -> Option<bool> {
        let Ok(steps) = crate::native_world_read::source_sight_steps(from, to) else {
            return Some(false);
        };
        steps
            .iter()
            .all(|(at, exempt)| *exempt || self.known(*at))
            .then(|| self.sight(from, to))
    }
    pub fn step(
        &self,
        runtime: &mut ChannelRuntimeV1,
        cells: &NativeEntryMovementCells,
        actor: ExactActorRef,
        before: MovementPositionSnapshot,
        direction: CardinalStep,
    ) -> Result<MovementPositionSnapshot, MovementError> {
        self.step_with(
            runtime,
            cells,
            actor,
            before,
            direction,
            MonsterPass::default(),
        )
    }
    /// [`Self::step`] of a creature that may enter more than open ground.
    pub fn step_with(
        &self,
        runtime: &mut ChannelRuntimeV1,
        cells: &NativeEntryMovementCells,
        actor: ExactActorRef,
        before: MovementPositionSnapshot,
        direction: CardinalStep,
        pass: MonsterPass,
    ) -> Result<MovementPositionSnapshot, MovementError> {
        // Check the independently pinned context before any Map lookup.
        if !self.matches(runtime) || before.context() != runtime.pinned_movement_context() {
            return Err(MovementError::ContextMismatch);
        }
        if self.source_ground_step_pending() {
            return Err(MovementError::Actor(CarrierError::PlanConflict));
        }
        if runtime
            .native_callback_movement_locked(actor)
            .map_err(|_| MovementError::NotQualified)?
        {
            return Err(MovementError::NotQualified);
        }
        let selection = MovementEngineeringSelection {
            owner_context: self.context,
            content_scope: cells.scope(),
        };
        let mut decision = MovementDecision::begin(
            &runtime.borrow_movement_position(),
            actor,
            before,
            &selection,
            direction,
        )?;
        // The items in the way are gone by now, or they block the step.
        let pass = MonsterPass {
            push_items: false,
            ..pass
        };
        if !self.admits_monster(decision.destination, pass) {
            return Err(MovementError::NotQualified);
        }
        decision.attempted = 1;
        decision.real_content_lookups = 1;
        decision.qualified = true;
        let source_step =
            self.prepare_source_ground_step(runtime, cells, actor, before, decision.destination)?;
        let moved = decision.commit(&mut runtime.borrow_movement_position())?;
        if let Some(source_step) = source_step {
            source_step.publish(runtime);
        } else {
            special_movement::step_in(runtime, cells, actor, moved.position());
        }
        if let NativeMovementCollisionIndex::Bundle(collision) = cells.index() {
            collision
                .map()
                .facts
                .record_monster_step(crate::map::facts::MonsterStep {
                    actor,
                    from: before.position(),
                    to: moved.position(),
                });
        }
        Ok(moved)
    }
    /// Crystal game.cpp:3167-3195 and tile.cpp:601-608: an explicit
    /// source teleport uses FLAG_NOLIMIT, after proving the destination Tile
    /// exists. Callback/source/occurrence authority remains with the caller.
    pub fn relocate_source_creature(
        &self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        destination: MovementLocalPosition,
    ) -> Result<MovementPositionSnapshot, CarrierError> {
        if !self.matches(runtime)
            || !self
                .tile(destination)
                .is_some_and(|tile| tile.source_placement.exists)
            || !runtime.contains_live_creature(actor)
        {
            return Err(CarrierError::WrongScope);
        }
        let before = runtime.read_actor_position(actor)?;
        if before.position() == destination {
            return runtime
                .borrow_movement_position()
                .commit_turn(before, crate::foundation::MovementFacing::North);
        }
        let moved = runtime
            .borrow_movement_position()
            .commit_creature_relocation(actor, before, destination)?;
        runtime.borrow_movement_position().commit_turn(
            moved,
            source_teleport_facing(before.position(), destination),
        )
    }
    /// A source-side teleport uses the same exact-snapshot position owner.
    /// It preserves committed input loss; this is no client movement grant.
    pub fn relocate_source_player(
        &self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        session: crate::foundation::GameSessionId,
        destination: MovementLocalPosition,
    ) -> Result<MovementPositionSnapshot, CarrierError> {
        if !self.matches(runtime)
            || !self
                .tile(destination)
                .is_some_and(|tile| tile.source_placement.exists)
        {
            return Err(CarrierError::WrongScope);
        }
        runtime.player_control_facts(actor, session)?;
        let before = runtime.read_actor_position(actor)?;
        if before.position() == destination {
            return runtime
                .borrow_movement_position()
                .commit_turn(before, crate::foundation::MovementFacing::North);
        }
        let moved =
            runtime
                .borrow_movement_position()
                .commit_spell_relocation(SourcePlayerRelocation {
                    actor,
                    before,
                    destination,
                })?;
        runtime.borrow_movement_position().commit_turn(
            moved,
            source_teleport_facing(before.position(), destination),
        )
    }
    pub fn relocate(
        &self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        destination: MovementLocalPosition,
    ) -> Result<MovementPositionSnapshot, CarrierError> {
        if !self.matches(runtime)
            || !self.admits(destination)
            || runtime.native_callback_movement_locked(actor)?
            || !runtime.contains_live_creature(actor)
            || runtime.native_summon_role(actor)?.is_some()
            || runtime.position_occupied_by_other(actor, destination)?
        {
            return Err(CarrierError::WrongScope);
        }
        let before = runtime.read_actor_position(actor)?;
        let moved = runtime
            .borrow_movement_position()
            .commit_creature_relocation(actor, before, destination)?;
        special_movement::step_in(runtime, &self.cells, actor, moved.position());
        if let NativeMovementCollisionIndex::Bundle(collision) = self.cells.index() {
            collision
                .map()
                .facts
                .record_monster_step(crate::map::facts::MonsterStep {
                    actor,
                    from: before.position(),
                    to: moved.position(),
                });
        }
        Ok(moved)
    }
}
impl speed::GroundSpeedSource for MonsterMap {
    fn ground_speed(&self, cell: LogicalCell) -> u16 {
        i16::try_from(cell.z)
            .ok()
            .and_then(|floor| {
                self.tile(MovementLocalPosition {
                    x: cell.x,
                    y: cell.y,
                    floor,
                })
            })
            .map_or(0, |tile| tile.speed)
    }
}

/// Ground rows the field pass may visit in its one read of the whole scope.
const FIELD_SCOPE_ROWS: i64 = 4096;

/// Where the current rows come from: a fenced transaction of this pass, or the
/// Channel's copy in memory. The copy never awaits the database.
enum MapSource<'a, 'db> {
    Transaction {
        tx: &'a mut sqlx::Transaction<'db, sqlx::Postgres>,
        authority: &'a SpellItemScopeAuthority,
    },
    Memory(&'a MonsterTurnFacts),
}

impl MapSource<'_, '_> {
    fn covers(&self, runtime: &ChannelRuntimeV1) -> bool {
        match self {
            Self::Transaction { authority, .. } => {
                authority.runtime_scope() == runtime.binding().runtime_scope()
                    && authority.generation() == runtime.binding().scope_generation().get()
            }
            Self::Memory(facts) => facts.matches(runtime),
        }
    }
}

pub struct CurrentMonsterMap<'a, 'db> {
    source: MapSource<'a, 'db>,
    room: &'a QualifiedNativeEntryRoom,
    objects: &'a LocalObjectRuntime,
    content: &'a NativeGameplayState,
    view: MonsterMap,
    ground_scope_empty: Option<bool>,
    empty_tiles: BTreeSet<Vec<u8>>,
    read_chunks: BTreeSet<(i32, i32, i16)>,
    source_observed_seconds: Option<u64>,
    #[cfg(any(test, feature = "test-support"))]
    field_read_counts: [std::sync::atomic::AtomicUsize; 3],
    ground_push_written: bool,
    planned_push: Option<Box<PlannedMonsterPush>>,
    monster_push_holder:
        Option<&'a crate::durability::runtime_scope_assignment::NodeIncarnationProof>,
}
impl<'a, 'db> CurrentMonsterMap<'a, 'db> {
    pub fn ground_push_written(&self) -> bool {
        self.ground_push_written
    }
    pub fn bind_monster_push_holder(
        &mut self,
        node: &'a crate::durability::runtime_scope_assignment::NodeIncarnationProof,
    ) {
        self.monster_push_holder = Some(node);
    }
    pub fn push_content(&self) -> &NativeGameplayState {
        self.content
    }

    /// The qualified room already bound to this map and transaction.
    pub fn room(&self) -> &'a QualifiedNativeEntryRoom {
        self.room
    }

    pub fn new(
        tx: &'a mut sqlx::Transaction<'db, sqlx::Postgres>,
        authority: &'a SpellItemScopeAuthority,
        runtime: &ChannelRuntimeV1,
        room: &'a QualifiedNativeEntryRoom,
        objects: &'a LocalObjectRuntime,
        content: &'a NativeGameplayState,
    ) -> Self {
        Self::with_source(
            MapSource::Transaction { tx, authority },
            runtime,
            room,
            objects,
            content,
        )
    }

    /// The same map over the Channel's facts in memory: no connection, no
    /// transaction. A fact outside the copy is refused and read before the next turn.
    pub fn from_facts(
        facts: &'a MonsterTurnFacts,
        runtime: &ChannelRuntimeV1,
        room: &'a QualifiedNativeEntryRoom,
        objects: &'a LocalObjectRuntime,
        content: &'a NativeGameplayState,
    ) -> Self {
        Self::with_source(MapSource::Memory(facts), runtime, room, objects, content)
    }

    fn with_source(
        source: MapSource<'a, 'db>,
        runtime: &ChannelRuntimeV1,
        room: &'a QualifiedNativeEntryRoom,
        objects: &'a LocalObjectRuntime,
        content: &'a NativeGameplayState,
    ) -> Self {
        let binding = runtime.binding();
        Self {
            source,
            room,
            objects,
            content,
            ground_scope_empty: None,
            empty_tiles: BTreeSet::new(),
            read_chunks: BTreeSet::new(),
            source_observed_seconds: None,
            #[cfg(any(test, feature = "test-support"))]
            field_read_counts: Default::default(),
            ground_push_written: false,
            planned_push: None,
            monster_push_holder: None,
            view: MonsterMap {
                cells: room.movement_cells().clone(),
                valid: true,
                scope: binding.runtime_scope(),
                generation: binding.scope_generation(),
                context: runtime.pinned_movement_context(),
                activation: runtime.content_pin().activation_sequence(),
                server: runtime.content_pin().server_artifact_digest(),
                client: runtime.content_pin().client_artifact_digest(),
                frame: runtime.content_pin().frame_binding_digest(),
                map: runtime.content_pin().map_revision_digest(),
                tiles: BTreeMap::new(),
                source_steps: Default::default(),
            },
        }
    }
    /// Lua `os.time()` DATA sampled once in this actual fenced owner pass.
    /// No player presence, inferred monotonic epoch or callback catch-up supplies
    /// this clock. Even a cached sample requires the same current transaction.
    pub async fn source_observed_seconds(&mut self, runtime: &ChannelRuntimeV1) -> Option<u64> {
        if !self.validate_transaction(runtime).await {
            return None;
        }
        let observed = if let Some(observed) = self.source_observed_seconds {
            observed
        } else {
            match &mut self.source {
                MapSource::Memory(facts) => facts.observed_seconds(),
                MapSource::Transaction { tx, .. } => {
                    let observed: i64 = sqlx::query_scalar(
                        "SELECT floor(extract(epoch FROM clock_timestamp()))::bigint",
                    )
                    .fetch_one(&mut ***tx)
                    .await
                    .ok()?;
                    u64::try_from(observed).ok()?
                }
            }
        };
        if !self.validate_transaction(runtime).await {
            return None;
        }
        self.source_observed_seconds = Some(observed);
        Some(observed)
    }
    /// Recheck the actual transaction after awaited reads, before a synchronous consumer.
    /// An aborted/lost transaction invalidates even its formerly known empty tiles.
    pub async fn validate_transaction(&mut self, runtime: &ChannelRuntimeV1) -> bool {
        let valid = self.view.matches(runtime)
            && self.source.covers(runtime)
            && match &mut self.source {
                MapSource::Memory(_) => true,
                MapSource::Transaction { tx, authority } => {
                    crate::durability::spell_item_transaction::check_scope_transaction(
                        tx, authority,
                    )
                    .await
                    .is_ok()
                }
            };
        if !valid {
            self.view.valid = false;
            self.view.tiles.clear();
            self.ground_scope_empty = None;
            self.empty_tiles.clear();
            self.read_chunks.clear();
        }
        valid
    }
    /// Borrow this same scope transaction for a sibling current DATA reader.
    /// Revalidate the map after awaited reads, before synchronous consumers.
    /// `None` for a map over the facts in memory; see [`Self::facts`].
    pub fn scope_transaction(
        &mut self,
    ) -> Option<(
        &mut sqlx::Transaction<'db, sqlx::Postgres>,
        &SpellItemScopeAuthority,
    )> {
        match &mut self.source {
            MapSource::Transaction { tx, authority } => {
                self.ground_scope_empty = None;
                Some((&mut **tx, &**authority))
            }
            MapSource::Memory(_) => None,
        }
    }
    /// The Channel's facts in memory, when this map reads them.
    pub fn facts(&self) -> Option<&'a MonsterTurnFacts> {
        match &self.source {
            MapSource::Memory(facts) => Some(facts),
            MapSource::Transaction { .. } => None,
        }
    }
    /// The transaction, for a rule the facts in memory do not cover. Without one
    /// the next turn of this Channel runs on the database.
    fn database(
        &mut self,
    ) -> Option<(
        &mut sqlx::Transaction<'db, sqlx::Postgres>,
        &SpellItemScopeAuthority,
    )> {
        match &mut self.source {
            MapSource::Transaction { tx, authority } => Some((&mut **tx, &**authority)),
            MapSource::Memory(facts) => {
                facts.require_database();
                None
            }
        }
    }
    /// Read current Quest DATA once for a bounded callback batch, retaining this
    /// exact Map/Item transaction and the canonical admission-journal actor proof.
    pub async fn current_soul_war_taints(
        &mut self,
        root: &crate::durability::DurabilityRoot,
        runtime: &ChannelRuntimeV1,
        actors: &[(
            crate::foundation::ExactActorRef,
            crate::foundation::GameSessionId,
        )],
    ) -> Option<Vec<crate::durability::quest_state::soul_war::CurrentSoulWarTaintFacts>> {
        if !self.validate_transaction(runtime).await {
            return None;
        }
        if let Some(facts) = self.facts() {
            return facts.soul_war_taints(actors);
        }
        let (tx, authority) = self.database()?;
        let facts =
            crate::durability::quest_state::soul_war::read_current_soul_war_taints_in_transaction(
                tx, root, authority, runtime, actors,
            )
            .await
            .ok()?;
        self.validate_transaction(runtime).await.then_some(facts)
    }
    pub async fn current_rotten_blood_taints(
        &mut self,
        root: &crate::durability::DurabilityRoot,
        runtime: &ChannelRuntimeV1,
        actors: &[(
            crate::foundation::ExactActorRef,
            crate::foundation::GameSessionId,
        )],
    ) -> Option<Vec<crate::durability::quest_state::rotten_blood::CurrentRottenBloodTaintFacts>>
    {
        if !self.validate_transaction(runtime).await {
            return None;
        }
        let (tx, authority) = self.database()?;
        let facts =
            crate::durability::quest_state::rotten_blood::read_current_rotten_blood_taints_in_transaction(
                tx,
                root,
                authority,
                runtime,
                actors,
            )
            .await
            .ok()?;
        self.validate_transaction(runtime).await.then_some(facts)
    }
    /// Actual visible player/lease and three persistent KV predecessors from
    /// this same current Map transaction. These facts grant no mutation alone.
    pub async fn current_rotten_area_players(
        &mut self,
        root: &crate::durability::DurabilityRoot,
        runtime: &ChannelRuntimeV1,
        actors: &[(
            crate::foundation::ExactActorRef,
            crate::foundation::GameSessionId,
        )],
    ) -> Option<Vec<crate::durability::quest_state::rotten_area::CurrentRottenAreaPlayerFacts>>
    {
        if !self.validate_transaction(runtime).await {
            return None;
        }
        let (tx, authority) = self.database()?;
        let facts=crate::durability::quest_state::rotten_area::read_current_rotten_area_players_in_transaction(
            tx,root,authority,runtime,actors).await.ok()?;
        self.validate_transaction(runtime).await.then_some(facts)
    }
    /// The same existing scope read supplies the immutable Bakragore handoff
    /// preparation. Outer None is unavailable; inner None is a different room.
    pub async fn current_bak_preparation(
        &mut self,
        runtime: &ChannelRuntimeV1,
    ) -> Option<Option<crate::durability::quest_state::rotten_flame::PreparedBakEssences>> {
        if !self.validate_transaction(runtime).await {
            return None;
        }
        if self.room.pinned_activity_source_room()
            != Some(crate::content::bosses::activity_template::PinnedActivitySourceRoom::Bakragore)
        {
            return Some(None);
        }
        let (tx, authority) = self.database()?;
        let facts = crate::durability::quest_state::rotten_flame::read_prepared_bak_in_transaction(
            tx, authority, runtime,
        )
        .await
        .ok()?;
        self.validate_transaction(runtime).await.then_some(facts)
    }
    pub fn view(&self) -> &MonsterMap {
        &self.view
    }
    /// Retained map zone flags do not depend on a mutable Item stack's spell facts.
    /// This proves only the zone; it never makes an Unknown movement/spell tile known.
    pub fn protection_zone(
        &self,
        runtime: &ChannelRuntimeV1,
        at: MovementLocalPosition,
    ) -> Option<bool> {
        #[cfg(any(test, feature = "test-support"))]
        self.field_read_counts[2].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if !self.view.matches(runtime)
            || !self.source.covers(runtime)
            || self.content.source_digest() != runtime.content_pin().server_artifact_digest()
        {
            return None;
        }
        crate::native_world_read::qualified_static_owner(self.room, runtime, self.objects).ok()?;
        let cells = self.room.movement_cells();
        let cell = LogicalCell {
            x: at.x,
            y: at.y,
            z: i32::from(at.floor),
        };
        if let NativeMovementCollisionIndex::Bundle(index) = cells.index() {
            // Check the child index before reading its map: activity views may share a
            // parent's immutable base while admitting only their own clipped cells.
            index.lookup(cells.scope(), cell).ok()?;
            let pos = crate::content::bundle_spell_tiles::tile_pos(cell)?;
            return Some(
                index
                    .map()
                    .overlay
                    .base()
                    .tile(pos.x, pos.y, pos.floor)?
                    .protection_zone(),
            );
        }
        if let NativeMovementCollisionIndex::Source(world) = cells.index() {
            return Some(
                world
                    .immutable_tile(cells.scope(), cell)
                    .ok()?
                    .flags()
                    .protection_zone,
            );
        }
        Some(
            cells
                .spell_tiles()
                .lookup(cells.scope(), cell)
                .ok()?
                .flags()
                .protection_zone,
        )
    }
    async fn ground_scope_empty(&mut self) -> Result<bool, SpellItemError> {
        if let Some(empty) = self.ground_scope_empty {
            return Ok(empty);
        }
        let empty = match &mut self.source {
            MapSource::Memory(facts) => facts.ground_empty(),
            MapSource::Transaction { tx, authority } => {
                creature_ground_scope_empty_in_transaction(tx, authority).await?
            }
        };
        self.ground_scope_empty = Some(empty);
        Ok(empty)
    }

    /// Mark candidates in census order. Residual conditions and retained entries
    /// still need a tile read after movement, replacement, or field removal.
    pub async fn creature_field_candidates(
        &mut self,
        runtime: &ChannelRuntimeV1,
        creatures: &[oteryn_gameplay_entities::carrier::runtime_actor_periodic::CreaturePeriodicCensus],
    ) -> Result<Vec<bool>, SpellItemError> {
        if creatures.is_empty() {
            return Ok(Vec::new());
        }
        if !self.view.matches(runtime)
            || !self.source.covers(runtime)
            || self.content.source_digest() != runtime.content_pin().server_artifact_digest()
        {
            return Err(SpellItemError::Rejected("current Monster Map authority"));
        }
        crate::native_world_read::qualified_static_owner(self.room, runtime, self.objects)
            .map_err(|_| SpellItemError::Rejected("current Monster Map field scope"))?;
        // An empty scope has no field cell to look up.
        let scope_empty = self.ground_scope_empty().await?;
        let address = |at: MovementLocalPosition| {
            let mut address = [0; 10];
            address[..4].copy_from_slice(&at.x.to_be_bytes());
            address[4..8].copy_from_slice(&at.y.to_be_bytes());
            address[8..].copy_from_slice(&at.floor.to_be_bytes());
            address
        };
        let (tx, authority) = match &mut self.source {
            MapSource::Transaction { tx, authority } => (tx, authority),
            MapSource::Memory(facts) => {
                return Ok(creatures
                    .iter()
                    .map(|creature| {
                        creature.periodic || facts.field_at(&address(creature.position))
                    })
                    .collect());
            }
        };
        let field_keys = creature_field_keys(self.content);
        // A World's ground holds far fewer items than the World has creatures, so ask
        // once where its fields are. Asking for every creature's cell takes over a
        // hundred reads while this pass keeps the holder from every player.
        let positions = if scope_empty {
            BTreeSet::new()
        } else {
            match read_creature_field_scope_positions_in_transaction(
                tx,
                authority,
                &field_keys,
                FIELD_SCOPE_ROWS,
            )
            .await?
            {
                Some(positions) => positions.into_iter().collect::<BTreeSet<_>>(),
                None => {
                    let requested = creatures
                        .iter()
                        .filter(|creature| !creature.periodic)
                        .map(|creature| address(creature.position).to_vec())
                        .collect::<BTreeSet<_>>()
                        .into_iter()
                        .collect::<Vec<_>>();
                    let mut positions = BTreeSet::new();
                    for batch in requested.chunks(256) {
                        positions.extend(
                            read_creature_field_positions_in_transaction(
                                tx,
                                authority,
                                batch,
                                &field_keys,
                            )
                            .await?,
                        );
                    }
                    positions
                }
            }
        };
        Ok(creatures
            .iter()
            .map(|creature| {
                creature.periodic
                    || (!positions.is_empty()
                        && positions.contains(address(creature.position).as_slice()))
            })
            .collect())
    }

    /// Prefetch the current census's exact addresses in bounded SQL batches. A sparse
    /// World must not read 256 neighbouring cells for every occupied 16x16 chunk.
    /// These observations remain scoped to this borrowed physical transaction;
    /// read_items still qualifies each requested address against the pinned Map.
    pub async fn prefetch_empty_tiles(
        &mut self,
        runtime: &ChannelRuntimeV1,
        positions: &[MovementLocalPosition],
    ) -> Result<(), SpellItemError> {
        #[cfg(any(test, feature = "test-support"))]
        self.field_read_counts[0].fetch_add(positions.len(), std::sync::atomic::Ordering::Relaxed);
        if !self.view.matches(runtime)
            || !self.source.covers(runtime)
            || self.content.source_digest() != runtime.content_pin().server_artifact_digest()
        {
            return Err(SpellItemError::Rejected("current Monster Map authority"));
        }
        if positions.is_empty() || self.ground_scope_empty().await? {
            return Ok(());
        }
        let MapSource::Transaction { tx, authority } = &mut self.source else {
            // Memory already names every occupied tile.
            return Ok(());
        };
        let pending = positions
            .iter()
            .filter_map(|at| {
                let mut position = Vec::with_capacity(10);
                position.extend_from_slice(&at.x.to_be_bytes());
                position.extend_from_slice(&at.y.to_be_bytes());
                position.extend_from_slice(&at.floor.to_be_bytes());
                (!self.empty_tiles.contains(&position)
                    && !self.read_chunks.contains(&(
                        at.x.div_euclid(16),
                        at.y.div_euclid(16),
                        at.floor,
                    )))
                .then_some(position)
            })
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        for batch in pending.chunks(256) {
            self.empty_tiles
                .extend(read_creature_empty_tiles_in_transaction(tx, authority, batch).await?);
        }
        Ok(())
    }
    /// Reuse proven empty Ground cells only inside this borrowed physical transaction.
    /// The scope Item lock excludes concurrent writes; consumers still validate the
    /// transaction before publishing runtime decisions. No cache survives a pass.
    pub async fn read_items(
        &mut self,
        runtime: &ChannelRuntimeV1,
        at: MovementLocalPosition,
    ) -> Result<crate::durability::spell_items_abi::DurableTileItems, SpellItemError> {
        #[cfg(any(test, feature = "test-support"))]
        self.field_read_counts[1].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if !self.view.matches(runtime)
            || !self.source.covers(runtime)
            || self.content.source_digest() != runtime.content_pin().server_artifact_digest()
        {
            return Err(SpellItemError::Rejected("current Monster Map authority"));
        }
        let target = crate::native_world_items::SpellGroundTarget::for_native_tile_read(
            self.room, runtime, at,
        )
        .map_err(SpellItemError::Rejected)?;
        let scope_empty = self.ground_scope_empty().await?;
        let (tx, authority) = match &mut self.source {
            MapSource::Transaction { tx, authority } => (tx, authority),
            MapSource::Memory(facts) => return facts.tile_items(at, target),
        };
        let chunk = (at.x.div_euclid(16), at.y.div_euclid(16), at.floor);
        if !scope_empty
            && !self.empty_tiles.contains(&target.spatial_position)
            && !self.read_chunks.contains(&chunk)
        {
            let mut positions = Vec::with_capacity(256);
            for x in chunk.0 * 16..=chunk.0 * 16 + 15 {
                for y in chunk.1 * 16..=chunk.1 * 16 + 15 {
                    let mut position = Vec::with_capacity(10);
                    position.extend_from_slice(&x.to_be_bytes());
                    position.extend_from_slice(&y.to_be_bytes());
                    position.extend_from_slice(&at.floor.to_be_bytes());
                    positions.push(position);
                }
            }
            self.empty_tiles
                .extend(read_creature_empty_tiles_in_transaction(tx, authority, &positions).await?);
            self.read_chunks.insert(chunk);
        }
        if scope_empty || self.empty_tiles.contains(&target.spatial_position) {
            return Ok(crate::durability::spell_items_abi::DurableTileItems {
                items: Vec::new(),
                ownership_generation: authority.generation(),
                target,
            });
        }
        read_creature_scope_tile_in_transaction(tx, authority, &target).await
    }
    /// Tile existence is independent of queryAdd and current creature/item
    /// blockers. An absent tile is proved only inside the sealed capture.
    pub fn source_tile_exists(
        &self,
        runtime: &ChannelRuntimeV1,
        at: MovementLocalPosition,
    ) -> Option<bool> {
        if !self.view.matches(runtime)
            || self.content.source_digest() != runtime.content_pin().server_artifact_digest()
        {
            return None;
        }
        crate::native_world_read::qualified_static_owner(self.room, runtime, self.objects).ok()?;
        if matches!(
            self.room.movement_cells().index(),
            NativeMovementCollisionIndex::Bundle(_)
        ) {
            match self.room.movement_cells().spell_tiles().lookup(
                self.room.movement_cells().scope(),
                LogicalCell {
                    x: at.x,
                    y: at.y,
                    z: i32::from(at.floor),
                },
            ) {
                Ok(_) | Err(crate::content::SpellTileLookupError::Unknown) => return Some(true),
                Err(crate::content::SpellTileLookupError::ScopeMismatch) => return None,
                Err(crate::content::SpellTileLookupError::Absent) => {}
            }
        } else if self.view.tile(at)?.source_placement.exists {
            return Some(true);
        }
        self.room
            .pinned_activity_source_room()
            .filter(|source| source.source_capture_covers([at.x, at.y, i32::from(at.floor)]))
            .map(|_| false)
    }
    /// Default Lua Tile:isWalkable, with independently current map identity and
    /// exact capture coverage for a genuinely missing source tile.
    pub fn source_is_walkable(
        &self,
        runtime: &ChannelRuntimeV1,
        at: MovementLocalPosition,
    ) -> Option<bool> {
        match self.source_tile_exists(runtime, at)? {
            false => Some(false),
            true => self.view.source_is_walkable(at),
        }
    }
    /// The active child's source queryAdd policy, with occupancy read anew for
    /// each creation. A missing captured tile differs from unavailable coverage.
    pub fn source_placement_cell(
        &self,
        runtime: &ChannelRuntimeV1,
        child: &str,
        at: MovementLocalPosition,
    ) -> Option<SourcePlacementCell> {
        self.source_placement_cell_bound(runtime, child, at, None, self.private_capture_covers(at))
    }
    fn private_capture_covers(&self, at: MovementLocalPosition) -> bool {
        self.room
            .pinned_activity_source_room()
            .is_some_and(|source| source.source_capture_covers([at.x, at.y, i32::from(at.floor)]))
    }
    pub fn source_placement_cell_in_callback(
        &self,
        runtime: &ChannelRuntimeV1,
        child: &str,
        at: MovementLocalPosition,
        context: &crate::content::QualifiedCallbackSourceContext,
    ) -> Option<SourcePlacementCell> {
        if !context.matches(self.room, runtime.content_pin()) {
            return None;
        }
        let source = context
            .source_frame()
            .source_position((at.x, at.y, at.floor))?;
        let covered =
            self.private_capture_covers(at) || context.source().source_capture_covers(source);
        self.source_placement_cell_bound(runtime, child, at, None, covered)
    }
    pub fn source_placement_cell_in_world(
        &self,
        runtime: &ChannelRuntimeV1,
        child: &str,
        at: MovementLocalPosition,
        context: &crate::content::QualifiedPublishedWorldContext,
    ) -> Option<SourcePlacementCell> {
        if !context.matches(self.room, runtime.content_pin()) {
            return None;
        }
        self.source_placement_cell_bound(runtime, child, at, None, true)
    }
    pub fn source_tile_exists_in_callback(
        &self,
        runtime: &ChannelRuntimeV1,
        at: MovementLocalPosition,
        context: &crate::content::QualifiedCallbackSourceContext,
    ) -> Option<bool> {
        if !context.matches(self.room, runtime.content_pin()) {
            return None;
        }
        if let Some(exists) = self.source_tile_exists(runtime, at) {
            return Some(exists);
        }
        let source = context
            .source_frame()
            .source_position((at.x, at.y, at.floor))?;
        (context.source().source_capture_covers(source)
            && self.current_map_proves_absent(runtime, at))
        .then_some(false)
    }
    pub fn source_tile_exists_in_world(
        &self,
        runtime: &ChannelRuntimeV1,
        at: MovementLocalPosition,
        context: &crate::content::QualifiedPublishedWorldContext,
    ) -> Option<bool> {
        if !context.matches(self.room, runtime.content_pin()) {
            return None;
        }
        self.source_tile_exists(runtime, at)
            .or_else(|| self.current_map_proves_absent(runtime, at).then_some(false))
    }
    fn current_map_proves_absent(
        &self,
        runtime: &ChannelRuntimeV1,
        at: MovementLocalPosition,
    ) -> bool {
        self.view.matches(runtime)
            && self.content.source_digest() == runtime.content_pin().server_artifact_digest()
            && crate::native_world_read::qualified_static_owner(self.room, runtime, self.objects)
                .is_ok()
            && self.room.movement_cells().spell_tiles().lookup(
                self.room.movement_cells().scope(),
                LogicalCell {
                    x: at.x,
                    y: at.y,
                    z: i32::from(at.floor),
                },
            ) == Err(crate::content::SpellTileLookupError::Absent)
    }
    /// Read-only preflight for the source's remove-old/create-new sequence.
    /// Physical admission still rechecks the actual census after removal.
    pub fn source_placement_cell_after_removal(
        &self,
        runtime: &ChannelRuntimeV1,
        child: &str,
        at: MovementLocalPosition,
        removed: ExactActorRef,
    ) -> Option<SourcePlacementCell> {
        if !runtime.contains_live_creature(removed) {
            return None;
        }
        self.source_placement_cell_bound(
            runtime,
            child,
            at,
            Some(removed),
            self.private_capture_covers(at),
        )
    }
    fn source_placement_cell_bound(
        &self,
        runtime: &ChannelRuntimeV1,
        child: &str,
        at: MovementLocalPosition,
        removed: Option<ExactActorRef>,
        absence_proven: bool,
    ) -> Option<SourcePlacementCell> {
        if !self.view.matches(runtime)
            || self.content.source_digest() != runtime.content_pin().server_artifact_digest()
        {
            return None;
        }
        let tile = match self.view.tile(at) {
            Some(tile) => tile,
            None if absence_proven && self.current_map_proves_absent(runtime, at) => {
                return Some(SourcePlacementCell {
                    exists: false,
                    query_add: false,
                    protection_zone: false,
                    teleport: false,
                });
            }
            None => return None,
        };
        if !tile.source_placement_proven {
            return None;
        }
        if !tile.source_placement.exists && !absence_proven {
            return None;
        }
        self.view
            .source_placement_cell(runtime, self.content, child, at, removed)
    }

    pub async fn read(
        &mut self,
        runtime: &ChannelRuntimeV1,
        at: MovementLocalPosition,
    ) -> Option<bool> {
        let key = (at.x, at.y, at.floor);
        if !self.view.matches(runtime)
            || self.content.source_digest() != runtime.content_pin().server_artifact_digest()
        {
            return None;
        }
        if let Some(tile) = self.view.tiles.get(&key) {
            return tile.map(|tile| tile.admits);
        }
        let tile = self.read_tile(runtime, at).await;
        self.view.tiles.insert(key, tile);
        tile.map(|tile| tile.admits)
    }
    /// Bounded source `Tile:getItemById` predicate. Read the current static
    /// source stack and canonical scoped Item rows under this same transaction;
    /// this grants no portable Item, placement or collision authority.
    pub async fn source_has_any_item(
        &mut self,
        runtime: &ChannelRuntimeV1,
        at: MovementLocalPosition,
        ids: &[u16],
    ) -> Option<bool> {
        if ids.len() > 16
            || !self.view.matches(runtime)
            || self.content.source_digest() != runtime.content_pin().server_artifact_digest()
        {
            return None;
        }
        crate::native_world_read::qualified_static_owner(self.room, runtime, self.objects).ok()?;
        let target = crate::native_world_items::SpellGroundTarget::for_native_tile_read(
            self.room, runtime, at,
        )
        .ok()?;
        let items;
        let fact;
        let tile = match &mut self.source {
            MapSource::Memory(facts) => {
                items = facts.tile_items(at, target).ok()?;
                // A bundle tile carries its complete source stack; no receipt is needed.
                crate::native_world_read::tile::<std::convert::Infallible>(self.room, at).ok()??
            }
            MapSource::Transaction { tx, authority } => {
                items = read_creature_scope_tile_in_transaction(tx, authority, &target)
                    .await
                    .ok()?;
                fact = crate::native_world_read::qualified_creature_source_tile_in_transaction(
                    tx,
                    authority,
                    self.room,
                    runtime,
                    self.objects,
                    at,
                )
                .await
                .ok()?;
                std::borrow::Cow::Borrowed(fact.qualified_tile())
            }
        };
        let static_present = tile
            .ground_source_id()
            .iter()
            .chain(tile.top_source_ids())
            .any(|id| ids.iter().any(|wanted| u32::from(*wanted) == *id));
        let mut present = static_present;
        if !present {
            for item in &items.items {
                let policy = self.content.item_policy(
                    &item.definition.production_key,
                    &item.definition.revision_ref,
                )?;
                // Same qualified numeric source binding used by
                // NativeGameplayState::item_policy_for_source_id, never a key guess.
                if ids
                    .iter()
                    .any(|id| policy.record().production_binding.external_id == id.to_string())
                {
                    present = true;
                    break;
                }
            }
        }
        self.validate_transaction(runtime).await.then_some(present)
    }

    async fn read_tile(
        &mut self,
        runtime: &ChannelRuntimeV1,
        at: MovementLocalPosition,
    ) -> Option<Tile> {
        let items = self.read_items(runtime, at).await.ok()?;
        self.read_tile_with_items(runtime, at, &items)
            .await
            .ok()
            .flatten()
    }

    async fn read_tile_with_items(
        &mut self,
        runtime: &ChannelRuntimeV1,
        at: MovementLocalPosition,
        items: &crate::durability::spell_items_abi::DurableTileItems,
    ) -> Result<Option<Tile>, SpellItemError> {
        self.capture_source_ground_tile(runtime, at, items)
            .await
            .ok_or(SpellItemError::Rejected("current source ground tile"))?;
        self.qualify_tile_with_items(runtime, at, items).await
    }

    async fn qualify_tile_with_items(
        &mut self,
        runtime: &ChannelRuntimeV1,
        at: MovementLocalPosition,
        items: &crate::durability::spell_items_abi::DurableTileItems,
    ) -> Result<Option<Tile>, SpellItemError> {
        let static_owner =
            crate::native_world_read::qualified_static_owner(self.room, runtime, self.objects)
                .map_err(|_| SpellItemError::Rejected("current static tile owner"))?;
        // A qualified empty source cell is distinct from unavailable metadata.
        if self.room.movement_cells().spell_tiles().lookup(
            self.room.movement_cells().scope(),
            LogicalCell {
                x: at.x,
                y: at.y,
                z: i32::from(at.floor),
            },
        ) == Err(crate::content::SpellTileLookupError::Absent)
            && items.items.is_empty()
        {
            return Ok(Some(Tile {
                admits: false,
                admits_after_item_push: false,
                block_path: true,
                solid: true,
                source_spawn_admits: false,
                ground_clear: false,
                projectile: true,
                speed: 0,
                field: None,
                source_placement: SourcePlacementTerrain {
                    exists: false,
                    ground: false,
                    immovable_solid: false,
                    protection_zone: false,
                    floor_change: false,
                    teleport: false,
                },
                source_placement_proven: true,
            }));
        }
        // Immutable tiles are already bound to this map/runtime owner. Item reads above
        // belong to the held transaction, validated before each synchronous consumer.
        // Only Unknown source tiles need the additional SQL bootstrap receipt proof.
        let fact;
        let tile = match crate::native_world_read::tile::<std::convert::Infallible>(self.room, at) {
            Ok(Some(tile)) => {
                if matches!(
                    static_owner,
                    crate::native_world_read::WorldStaticOwnerBorrow::Entry(_)
                ) && static_owner.blocks_movement(at)
                {
                    return Ok(None);
                }
                tile
            }
            _ => {
                // Memory serves bundle maps only, whose tiles are all known or absent.
                let MapSource::Transaction { tx, authority } = &mut self.source else {
                    return Err(SpellItemError::Rejected("current source tile unavailable"));
                };
                fact = crate::native_world_read::qualified_creature_source_tile_in_transaction(
                    tx,
                    authority,
                    self.room,
                    runtime,
                    self.objects,
                    at,
                )
                .await
                .map_err(|_| SpellItemError::Rejected("current source tile unavailable"))?;
                std::borrow::Cow::Borrowed(fact.qualified_tile())
            }
        };
        merge_current_tile(self.room, self.content, at, &tile, &items.items)
            .map(Some)
            .ok_or(SpellItemError::Rejected("current tile collision evidence"))
    }
    pub async fn read_sight(
        &mut self,
        runtime: &ChannelRuntimeV1,
        from: MovementLocalPosition,
        to: MovementLocalPosition,
    ) {
        if let Ok(steps) = crate::native_world_read::source_sight_steps(from, to) {
            for (at, exempt) in steps {
                if !exempt {
                    self.read(runtime, at).await;
                }
            }
        }
    }
    /// Whether a shot between two tiles is clear, by the tiles this map knows without asking the
    /// database; `None` when one of them is not known.
    pub async fn loaded_sight(
        &mut self,
        runtime: &ChannelRuntimeV1,
        from: MovementLocalPosition,
        to: MovementLocalPosition,
    ) -> Option<bool> {
        let steps = crate::native_world_read::source_sight_steps(from, to).unwrap_or_default();
        for (at, exempt) in steps {
            if !exempt && !self.view.known(at) && self.reads_without_database(at) {
                self.read(runtime, at).await;
            }
        }
        if !self.view.matches(runtime) {
            return None;
        }
        self.view.known_sight(from, to)
    }
    /// Whether [`Self::read`] answers this tile from memory: the copy of the Channel always does,
    /// a transaction for a tile of the sealed map that it already found without items.
    fn reads_without_database(&self, at: MovementLocalPosition) -> bool {
        if matches!(self.source, MapSource::Memory(_)) {
            return true;
        }
        let mut position = Vec::with_capacity(10);
        position.extend_from_slice(&at.x.to_be_bytes());
        position.extend_from_slice(&at.y.to_be_bytes());
        position.extend_from_slice(&at.floor.to_be_bytes());
        (self.ground_scope_empty == Some(true) || self.empty_tiles.contains(&position))
            && matches!(
                crate::native_world_read::tile::<std::convert::Infallible>(self.room, at),
                Ok(Some(_))
            )
    }
}

struct SourcePlayerRelocation {
    actor: ExactActorRef,
    before: MovementPositionSnapshot,
    destination: MovementLocalPosition,
}
impl oteryn_gameplay_entities::relocation_seal::Sealed for SourcePlayerRelocation {}
impl oteryn_gameplay_entities::SpellRelocationProof for SourcePlayerRelocation {
    fn parts(
        &self,
    ) -> (
        ExactActorRef,
        MovementPositionSnapshot,
        MovementLocalPosition,
    ) {
        (self.actor, self.before, self.destination)
    }
}

// Crystal creature_functions.cpp:897-909: default teleport uses x priority,
// then y, and otherwise north. These are actual committed pose facts.
pub(crate) fn source_teleport_facing(
    from: MovementLocalPosition,
    to: MovementLocalPosition,
) -> crate::foundation::MovementFacing {
    use crate::foundation::MovementFacing;
    if from.x < to.x {
        MovementFacing::East
    } else if from.x > to.x {
        MovementFacing::West
    } else if from.y < to.y {
        MovementFacing::South
    } else {
        MovementFacing::North
    }
}

/// One compositor for borrowed and detached reads of the same current Item rows.
fn merge_current_tile(
    room: &QualifiedNativeEntryRoom,
    content: &NativeGameplayState,
    at: MovementLocalPosition,
    tile: &crate::content::QualifiedSpellTile,
    items: &[crate::durability::spell_items_abi::DurableTileItem],
) -> Option<Tile> {
    let mut solid = tile.flags().block_solid;
    let mut solid_after_push = solid;
    let mut block_path = tile.flags().immovable_block_item;
    let mut immovable_solid = tile.flags().immovable_block_solid;
    let mut source_placement_proven = true;
    let mut projectile = tile.flags().block_projectile;
    let mut field = None;
    let mut teleport = crate::map::floor::is_teleport(
        room.movement_cells(),
        LogicalCell {
            x: at.x,
            y: at.y,
            z: i32::from(at.floor),
        },
    );
    for item in items {
        let policy = content.item_policy(
            &item.definition.production_key,
            &item.definition.revision_ref,
        )?;
        // Dynamically created source portals have no static floor-table
        // record. Their actual admitted native Item type still participates
        // in normal C++ monster queryAdd/movement (not Lua:isWalkable).
        teleport |= matches!(&policy.record().semantics.classification,
                crate::content::ReferenceItemField::Known(classification)
                if classification.item_type==crate::content::ReferenceItemField::Known(crate::content::ReferenceItemType::Teleport));
        let attributes = &policy.record().attributes;
        if field.is_none()
            && let Some(recipe) = &attributes.field_condition
            && recipe.condition_values().ok()?.is_some()
        {
            field = recipe.element().ok()?;
        }
        let (blocks_movement, blocks_projectile) =
            match oteryn_gameplay_items::native_world_items::source_barrier_collision(policy) {
                Some(flags) => flags,
                None => (attributes.blocks_movement?, attributes.blocks_projectile?),
            };
        if item.blocks_movement != blocks_movement || item.blocks_projectile != blocks_projectile {
            return None;
        }
        // Missing or mismatched immutable-solid evidence blocks only the
        // source spawn predicate; it does not change normal movement rules.
        source_placement_proven &=
            attributes.immovable_block_solid == Some(item.immovable_block_solid);
        immovable_solid |= attributes.immovable_block_solid != Some(item.immovable_block_solid)
            || item.immovable_block_solid;
        solid |= item.blocks_movement;
        solid_after_push |=
            item.blocks_movement && !monster_push::movable_blocker(room, policy, item);
        block_path |= monster_push::item_blocks_path(room, item);
        projectile |= item.blocks_projectile;
    }
    if field.is_none() {
        for id in tile.top_source_ids() {
            // Static terrain/decorations are qualified by the Map owner and
            // need not have a portable Item profile. Only an admitted field
            // recipe adds a path cost; collision facts above still apply.
            let Some(policy) = content.item_policy_for_source_id(*id) else {
                continue;
            };
            if let Some(recipe) = &policy.record().attributes.field_condition {
                if recipe.condition_values().ok()?.is_some() {
                    field = recipe.element().ok()?;
                }
                break;
            }
        }
    }
    let terrain_admits = tile.ground_present()
        && !tile.flags().protection_zone
        && !tile.flags().floor_change
        && !teleport;
    Some(Tile {
        admits_after_item_push: terrain_admits && !solid_after_push,
        block_path,
        ground_clear: tile.ground_present() && !solid,
        solid,
        source_placement_proven,
        source_placement: SourcePlacementTerrain {
            exists: true,
            ground: tile.ground_present(),
            immovable_solid,
            protection_zone: tile.flags().protection_zone,
            floor_change: tile.flags().floor_change,
            teleport,
        },
        source_spawn_admits: !immovable_solid,
        admits: terrain_admits && !solid,
        projectile,
        speed: speed::qualified_ground_speed(tile.ground_present(), tile.ground_speed()),
        field,
    })
}

#[cfg(test)]
pub(super) fn source_query_adapter_cases() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../content/spells.manifest.json");
    let (old_runtime, mut map, _, _) = source_teleport_tests::fixture()?;
    let world = old_runtime.binding().world_id();
    let content =
        crate::content::native_gameplay::retained_callback_native_fixture_at(world, &manifest);
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        old_runtime.binding().channel_id().ok_or("channel")?,
        crate::foundation::NodeId::decode(&[
            1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 16,
        ])
        .map_err(|e| format!("{e:?}"))?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        8,
        crate::foundation::ChannelContentPin::from_activation(
            world,
            1,
            content.source_digest(),
            [2; 32],
            [3; 32],
            [4; 32],
            (100, 100, 13),
        ),
    )
    .map_err(|e| format!("{e:?}"))?;
    runtime
        .install_companion_policies(content.policies().clone())
        .map_err(|e| format!("{e:?}"))?;
    map.server = content.source_digest();
    map.client = [2; 32];
    map.frame = [3; 32];
    map.map = [4; 32];
    map.context = runtime.pinned_movement_context();
    let at = MovementLocalPosition {
        x: 101,
        y: 100,
        floor: 13,
    };
    let mut tile = map.tile(at).ok_or("tile")?;
    tile.source_placement.ground = true;
    tile.source_placement.immovable_solid = false;
    map.tiles.insert((at.x, at.y, at.floor), Some(tile));
    let query = |runtime: &ChannelRuntimeV1, child, at| {
        map.source_placement_cell(runtime, &content, child, at, None)
    };
    assert!(
        query(&runtime, "oteryn:creature.rat", at)
            .is_some_and(|cell| cell.exists && cell.query_add)
    );
    assert!(query(&runtime, "unknown:child", at).is_none());
    assert!(
        query(
            &runtime,
            "oteryn:creature.rat",
            MovementLocalPosition { x: 999, ..at }
        )
        .is_none()
    );
    let occupant = runtime
        .admit_pinned_monster_lab_creature(at, "oteryn:creature.rat", 20)
        .map_err(|e| format!("{e:?}"))?;
    runtime
        .install_creature_policy(occupant, "oteryn:creature.rat")
        .map_err(|e| format!("{e:?}"))?;
    assert!(query(&runtime, "oteryn:creature.rat", at).is_some_and(|cell| !cell.query_add));
    runtime.retire_owner_cycle();
    assert!(query(&runtime, "oteryn:creature.rat", at).is_none());
    Ok(())
}
