//! What one Channel's monster turn reads, held in memory between turns.
//!
//! PostgreSQL stays the owner of Ground items, parties and quest progress. A
//! background read copies the current rows here without a write connection, a
//! lane or a Ground lock, and a turn then decides from memory. These DATA
//! never authorize a write: every writer reads its rows again under its fence.
//! A turn that needs a fact this copy lacks records it and stops; the next
//! background read supplies it.
use super::admission_journal::party_target_binding::{
    CurrentPartyPresence, CurrentVisibleActorObservation,
    observe_current_visible_actor_for_source_read,
};
use super::character_authority::{ReconciledCharacterAuthority, observe_recovery_fence};
use super::item_loop_move::MonsterGroundStep;
use super::native_world_items::TileReadPin;
use super::quest_state::soul_war::CurrentSoulWarTaintFacts;
use super::runtime_scope_assignment::NodeIncarnationProof;
use super::spell_item_transaction::{
    SpellItemError, decode_tile_rows, read_auto_attack_soul_war_taints, scoped_tile_rows,
};
use super::spell_items_abi::{DurableTileItem, DurableTileItems, SpellGroundTarget};
use super::{DurabilityError, DurabilityRoot};
use crate::content::QualifiedNativeEntryRoom;
use crate::content::native_gameplay::NativeGameplayState;
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition, PartySnapshot,
    RuntimeScopeRefV1, ScopeOwnershipGeneration,
};
use sqlx::{Postgres, Row, Transaction};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Ground rows one read may visit. A Channel with more keeps the database turn.
const GROUND_ROWS: i64 = 65_536;
/// Tiles one read may qualify. The nearest come first; later reads keep them
/// while their rows are unchanged, so a crowded area fills in over a few reads.
const TILE_READS: usize = 512;
/// How far from a player a tile's items are kept. Monsters see 10 tiles and
/// follow a path within twice that distance.
const TILE_RANGE: i64 = 32;
/// Without a known change, parties, taints and Ground are read again after this.
const REFRESH_AFTER: Duration = Duration::from_secs(1);
/// Steps whose pushed items are settled. The oldest is forgotten first; its
/// durable receipt then refuses a second push.
const RESOLVED_PUSHES: usize = 256;

/// Native Ground stores the floor, the item loop its negation, for one tile.
type Cell = (i32, i32, u16);
type PlayerKey = ([u8; 16], [u8; 16]);

fn cell(at: MovementLocalPosition) -> Cell {
    (at.x, at.y, at.floor.unsigned_abs())
}

fn cell_position(cell: Cell) -> Option<MovementLocalPosition> {
    Some(MovementLocalPosition {
        x: cell.0,
        y: cell.1,
        floor: i16::try_from(cell.2).ok()?,
    })
}

fn player_key(actor: ExactActorRef, session: GameSessionId) -> PlayerKey {
    (actor.placement_identity(), *session.as_bytes())
}

/// Both keys can enter the canonical item-policy lookup. A broad key match
/// leaves revision, provenance and top-of-stack choice with the tile reader.
pub fn creature_field_keys(content: &NativeGameplayState) -> Vec<&str> {
    content
        .item_profiles()
        .filter(|record| record.attributes.field_condition.is_some())
        .flat_map(|record| {
            [
                record.authoring.item.key.as_str(),
                record.production_definition.production_key.as_str(),
            ]
        })
        .collect()
}

#[derive(Debug)]
enum TileItems {
    Known(Vec<DurableTileItem>),
    /// The canonical decoder refused this tile's rows.
    Refused,
}

#[derive(Debug, Default)]
struct GroundCell {
    /// One entry for each encoded address: its rows and their versions.
    versions: Vec<(Vec<u8>, String)>,
    occupied: bool,
    items: Option<Arc<TileItems>>,
}

/// One box of tiles, both corners included.
#[derive(Debug, Clone, Copy)]
pub struct FactArea {
    from: Cell,
    to: Cell,
}

impl FactArea {
    pub fn new(one: MovementLocalPosition, other: MovementLocalPosition) -> Self {
        let (one, other) = (cell(one), cell(other));
        Self {
            from: (one.0.min(other.0), one.1.min(other.1), one.2.min(other.2)),
            to: (one.0.max(other.0), one.1.max(other.1), one.2.max(other.2)),
        }
    }

    /// The tile and its eight neighbours.
    pub fn around(at: MovementLocalPosition) -> Self {
        let moved = |by: i32| MovementLocalPosition {
            x: at.x.saturating_add(by),
            y: at.y.saturating_add(by),
            floor: at.floor,
        };
        Self::new(moved(-1), moved(1))
    }

    fn contains(&self, (x, y, floor): Cell) -> bool {
        (self.from.0..=self.to.0).contains(&x)
            && (self.from.1..=self.to.1).contains(&y)
            && (self.from.2..=self.to.2).contains(&floor)
    }
}

/// Facts a stopped turn asked for.
#[derive(Debug, Default)]
struct Wanted {
    tiles: BTreeSet<Cell>,
    characters: BTreeSet<[u8; 16]>,
    taints: BTreeSet<PlayerKey>,
}

/// Steps whose blockers were already handled by a committed or refused push.
#[derive(Debug, Default)]
pub struct ResolvedMonsterPushes(Mutex<VecDeque<(PushKey, Instant)>>);

type PushKey = ([u8; 16], u64, u64);

impl ResolvedMonsterPushes {
    fn key(step: MonsterGroundStep) -> PushKey {
        (
            step.actor.placement_identity(),
            step.position_revision,
            step.due_us,
        )
    }

    pub fn contains(&self, step: MonsterGroundStep) -> bool {
        self.answered_at(step).is_some()
    }

    /// When the push of this step was answered.
    fn answered_at(&self, step: MonsterGroundStep) -> Option<Instant> {
        let key = Self::key(step);
        let steps = self.0.lock().ok()?;
        steps
            .iter()
            .rev()
            .find_map(|(known, at)| (*known == key).then_some(*at))
    }

    pub fn record(&self, step: MonsterGroundStep) {
        if let Ok(mut steps) = self.0.lock() {
            if steps.len() == RESOLVED_PUSHES {
                steps.pop_front();
            }
            steps.push_back((Self::key(step), Instant::now()));
        }
    }
}

/// What the caller samples under its runtime guard, before the guard-free read.
pub struct MonsterTurnFactsRequest {
    scope: RuntimeScopeRefV1,
    generation: ScopeOwnershipGeneration,
    pin: TileReadPin,
    map: [u8; 32],
    ground_epoch: Option<u64>,
    players: Vec<MovementLocalPosition>,
    characters: BTreeSet<[u8; 16]>,
    taints: Vec<CurrentVisibleActorObservation>,
    /// Areas that the caller needs beside the tiles near a player.
    areas: Vec<FactArea>,
}

impl MonsterTurnFactsRequest {
    /// `ground_epoch` is sampled before the read, so a change during it makes
    /// the copy stale. `taint_actors` are the players whose Soul War taints the
    /// current source rules need.
    pub fn sample(
        runtime: &ChannelRuntimeV1,
        ground_epoch: Option<u64>,
        players: &[(ExactActorRef, GameSessionId)],
        taint_actors: &[(ExactActorRef, GameSessionId)],
        previous: Option<&MonsterTurnFacts>,
    ) -> Option<Self> {
        runtime.owner_fence().ok()?;
        let binding = runtime.binding();
        let mut positions = Vec::with_capacity(players.len());
        let mut characters = BTreeSet::new();
        let mut taints = Vec::new();
        for &(actor, session) in players {
            if let Ok(position) = runtime.read_actor_position(actor) {
                positions.push(position.position());
            }
            if let Ok(lease) = runtime.bound_attacker_lease(actor, session) {
                characters.insert(*lease.character_id().as_bytes());
            }
            let asked = previous.is_some_and(|facts| {
                facts
                    .wanted
                    .lock()
                    .is_ok_and(|wanted| wanted.taints.contains(&player_key(actor, session)))
            });
            if (asked || taint_actors.contains(&(actor, session)))
                && let Some(observation) =
                    observe_current_visible_actor_for_source_read(runtime, actor, session)
            {
                taints.push(observation);
            }
        }
        Some(Self {
            scope: binding.runtime_scope(),
            generation: binding.scope_generation(),
            pin: TileReadPin::from(runtime.content_pin()),
            map: runtime.content_pin().map_revision_digest(),
            ground_epoch,
            players: positions,
            characters,
            taints,
            areas: Vec::new(),
        })
    }

    /// Also read the items inside these areas, first of all.
    #[must_use]
    pub fn with_areas(mut self, areas: &[FactArea]) -> Self {
        self.areas.extend_from_slice(areas);
        self
    }
}

#[derive(Debug)]
pub struct MonsterTurnFacts {
    scope: RuntimeScopeRefV1,
    generation: ScopeOwnershipGeneration,
    server: [u8; 32],
    map: [u8; 32],
    ground_epoch: Option<u64>,
    loaded_at: Instant,
    database_seconds: u64,
    cells: BTreeMap<Cell, GroundCell>,
    /// Raw addresses that hold a field, or too many rows for one tile.
    fields: BTreeSet<Vec<u8>>,
    parties: BTreeMap<[u8; 16], PartySnapshot>,
    taint_players: BTreeSet<PlayerKey>,
    /// `None` when the canonical reader refused one of the players.
    taints: Option<Vec<CurrentSoulWarTaintFacts>>,
    wanted: Mutex<Wanted>,
    needs_database: AtomicBool,
    pushes: Arc<ResolvedMonsterPushes>,
}

impl MonsterTurnFacts {
    /// The exact owner, scope generation and content these rows were read for.
    pub fn matches(&self, runtime: &ChannelRuntimeV1) -> bool {
        runtime
            .owner_fence()
            .is_ok_and(|fence| fence.is_current_for_scope(self.scope, self.generation))
            && runtime.content_pin().server_artifact_digest() == self.server
            && runtime.content_pin().map_revision_digest() == self.map
    }

    /// A Ground change or the refresh interval makes the copy stale. So does
    /// a turn that stopped for a missing fact.
    pub fn stale(&self, ground_epoch: Option<u64>) -> bool {
        ground_epoch.is_none()
            || self.ground_epoch != ground_epoch
            || self.loaded_at.elapsed() >= REFRESH_AFTER
            || self.has_misses()
    }

    /// Whether this copy was read after `other`.
    pub fn read_after(&self, other: &Self) -> bool {
        self.loaded_at > other.loaded_at
    }

    /// How long ago this copy was read.
    pub fn age(&self) -> Duration {
        self.loaded_at.elapsed()
    }

    /// Whether a party command of this Channel changed the party of `view` after this copy was
    /// read. Nothing may be decided about the members then.
    pub fn party_is_old(&self, runtime: &ChannelRuntimeV1, view: &PartySnapshot) -> bool {
        runtime.party_changed_since(view, self.loaded_at)
    }

    /// Whether a turn stopped for a fact this copy lacks.
    pub fn has_misses(&self) -> bool {
        self.wanted.lock().map_or(true, |wanted| {
            !wanted.tiles.is_empty() || !wanted.characters.is_empty() || !wanted.taints.is_empty()
        })
    }

    /// A rule outside this copy: the next turn runs on the database.
    pub fn require_database(&self) {
        self.needs_database.store(true, Ordering::Release);
    }

    pub fn database_required(&self) -> bool {
        self.needs_database.load(Ordering::Acquire)
    }

    /// The database clock, advanced by this node's monotonic clock.
    pub fn observed_seconds(&self) -> u64 {
        self.database_seconds
            .saturating_add(self.loaded_at.elapsed().as_secs())
    }

    pub fn ground_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// Whether every item inside these areas is in memory.
    pub fn covers_areas(&self, areas: &[FactArea]) -> bool {
        covered(&self.cells, areas)
    }

    /// The exact encoded address, as the scope field query matches it.
    pub fn field_at(&self, address: &[u8]) -> bool {
        self.fields.contains(address)
    }

    /// Current items of one tile. A tile whose items were not read stops the
    /// turn and is read next.
    pub fn tile_items(
        &self,
        at: MovementLocalPosition,
        target: SpellGroundTarget,
    ) -> Result<DurableTileItems, SpellItemError> {
        Ok(DurableTileItems {
            items: self.tile_rows(at)?.to_vec(),
            ownership_generation: self.generation.get(),
            target,
        })
    }

    /// The rows of [`Self::tile_items`], borrowed.
    pub fn tile_rows(
        &self,
        at: MovementLocalPosition,
    ) -> Result<&[DurableTileItem], SpellItemError> {
        let key = cell(at);
        let Some(held) = self.cells.get(&key).filter(|cell| cell.occupied) else {
            return Ok(&[]);
        };
        match held.items.as_deref() {
            Some(TileItems::Known(items)) => Ok(items),
            Some(TileItems::Refused) => {
                Err(SpellItemError::Rejected("ground tile rows were refused"))
            }
            None => {
                if let Ok(mut wanted) = self.wanted.lock() {
                    wanted.tiles.insert(key);
                }
                Err(SpellItemError::Rejected("ground tile is not in memory"))
            }
        }
    }

    /// The party snapshot of each current player, by actor. `None` when a player
    /// has no current control or was not read, as in the database reader.
    pub fn party_views(
        &self,
        runtime: &ChannelRuntimeV1,
        players: &[(ExactActorRef, GameSessionId)],
    ) -> Option<Vec<(ExactActorRef, PartySnapshot)>> {
        let mut views = Vec::with_capacity(players.len());
        let mut missing = Vec::new();
        for &(actor, session) in players {
            CurrentPartyPresence::qualify(runtime, actor, session)?;
            let character = *runtime
                .bound_attacker_lease(actor, session)
                .ok()?
                .character_id()
                .as_bytes();
            match self.parties.get(&character) {
                Some(view) => views.push((actor, view.clone())),
                None => missing.push(character),
            }
        }
        if missing.is_empty() {
            return Some(views);
        }
        if let Ok(mut wanted) = self.wanted.lock() {
            wanted.characters.extend(missing);
        }
        None
    }

    /// Soul War taints of exactly these players. `None` is an unavailable read.
    pub fn soul_war_taints(
        &self,
        actors: &[(ExactActorRef, GameSessionId)],
    ) -> Option<Vec<CurrentSoulWarTaintFacts>> {
        let missing = actors
            .iter()
            .map(|&(actor, session)| player_key(actor, session))
            .filter(|key| !self.taint_players.contains(key))
            .collect::<Vec<_>>();
        if !missing.is_empty() {
            if let Ok(mut wanted) = self.wanted.lock() {
                wanted.taints.extend(missing);
            }
            return None;
        }
        if actors.is_empty() {
            return Some(Vec::new());
        }
        Some(
            self.taints
                .as_ref()?
                .iter()
                .filter(|facts| actors.contains(&(facts.actor, facts.session)))
                .copied()
                .collect(),
        )
    }

    pub fn resolved_pushes(&self) -> &Arc<ResolvedMonsterPushes> {
        &self.pushes
    }

    /// Whether the push of this step was answered. A copy read before that answer still
    /// shows the items where they were: it stops the turn, and `at` is read next.
    pub fn push_answered(
        &self,
        step: MonsterGroundStep,
        at: MovementLocalPosition,
    ) -> Result<bool, SpellItemError> {
        let Some(answered) = self.pushes.answered_at(step) else {
            return Ok(false);
        };
        if self.loaded_at > answered {
            return Ok(true);
        }
        if let Ok(mut wanted) = self.wanted.lock() {
            wanted.tiles.insert(cell(at));
        }
        Err(SpellItemError::Rejected(
            "ground tile was read before the push",
        ))
    }
}

impl DurabilityRoot {
    /// Copy the current facts on a read connection, without a row lock. No caller may
    /// hold a runtime, spell-state or attack guard across this read. `None` when the
    /// Channel's Ground is outside what a copy may hold; the database turn runs then.
    pub async fn load_monster_turn_facts(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        room: &QualifiedNativeEntryRoom,
        content: &NativeGameplayState,
        request: MonsterTurnFactsRequest,
        previous: Option<&MonsterTurnFacts>,
    ) -> Result<Option<MonsterTurnFacts>, DurabilityError> {
        use super::db::{DB_PASS_DEADLINE, begin_observation_transaction};
        let record = recovery
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let previous = previous.filter(|facts| {
            facts.scope == request.scope
                && facts.generation == request.generation
                && facts.server == request.pin.server
                && facts.map == request.map
        });
        let deadline = tokio::time::Instant::now() + DB_PASS_DEADLINE;
        let place = self.monster_facts_place(deadline).await?;
        let pool = self.monster_facts_pool()?;
        let mut holder = tokio::time::timeout_at(deadline, pool.acquire())
            .await
            .map_err(|_| DurabilityError::RootPassDeadlineExceeded)??;
        let result = tokio::time::timeout_at(deadline, async {
            let mut tx = begin_observation_transaction(&mut holder, deadline).await?;
            // The first statement fixes the snapshot, so the copy is never older than this.
            let loaded_at = Instant::now();
            let seconds: i64 =
                sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
                    .fetch_one(&mut *tx)
                    .await?;
            observe_recovery_fence(&mut tx, &record).await?;
            if !super::character_progression::observe_runtime_scope_fence(
                &mut tx,
                request.scope,
                request.generation,
                node,
            )
            .await?
            {
                return Err(DurabilityError::Unavailable);
            }
            let Some((mut cells, fields)) =
                read_ground_cells(&mut tx, request.scope, content).await?
            else {
                return Ok(None);
            };
            let mut wanted = previous
                .and_then(|facts| {
                    let wanted = facts.wanted.lock().ok()?;
                    Some((wanted.tiles.clone(), wanted.characters.clone()))
                })
                .unwrap_or_default();
            wanted.0.extend(
                cells
                    .keys()
                    .copied()
                    .filter(|&key| request.areas.iter().any(|area| area.contains(key))),
            );
            let order = tile_order(&cells, &wanted.0, &fields, &request.players);
            read_tiles(&mut tx, room, &request, previous, &order, &mut cells).await?;
            let characters = request.characters.union(&wanted.1).copied().collect();
            let parties = super::world_party::observe_world_party_batch(
                &mut tx,
                *request.scope.world_id().as_bytes(),
                characters,
            )
            .await
            .map_err(|_| DurabilityError::Unavailable)?;
            tx.rollback().await?;
            Ok(Some(MonsterTurnFacts {
                scope: request.scope,
                generation: request.generation,
                server: request.pin.server,
                map: request.map,
                ground_epoch: request.ground_epoch,
                loaded_at,
                database_seconds: u64::try_from(seconds)
                    .map_err(|_| DurabilityError::InvalidStoredState)?,
                cells,
                fields,
                parties: parties
                    .into_iter()
                    .map(|view| (view.character, view))
                    .collect(),
                taint_players: request
                    .taints
                    .iter()
                    .map(|observed| {
                        let (actor, session) = observed.actor_session();
                        player_key(actor, session)
                    })
                    .collect(),
                taints: None,
                wanted: Mutex::default(),
                needs_database: AtomicBool::new(false),
                pushes: previous.map_or_else(Arc::default, |facts| Arc::clone(&facts.pushes)),
            }))
        })
        .await;
        let Ok(result) = result else {
            holder.close_on_drop();
            return Err(DurabilityError::RootPassDeadlineExceeded);
        };
        // Without read connections both reads use the publisher's one connection.
        drop(holder);
        drop(place);
        let Some(mut facts) = result? else {
            return Ok(None);
        };
        facts.taints = if request.taints.is_empty() {
            Some(Vec::new())
        } else {
            self.read_turn_taints(recovery, node, &request, deadline)
                .await?
        };
        Ok(Some(facts))
    }

    /// The taint reader fences admission itself and takes its locks, which a read
    /// connection refuses, so it runs on the receipt publisher. `None` when it
    /// refused one of the players.
    async fn read_turn_taints(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        request: &MonsterTurnFactsRequest,
        deadline: tokio::time::Instant,
    ) -> Result<Option<Vec<CurrentSoulWarTaintFacts>>, DurabilityError> {
        let pool = self.retained_receipt_publisher_pool()?;
        let mut holder = tokio::time::timeout_at(deadline, pool.acquire())
            .await
            .map_err(|_| DurabilityError::RootPassDeadlineExceeded)??;
        let result = tokio::time::timeout_at(deadline, async {
            let mut tx = super::db::begin_semantic_transaction(&mut holder, deadline).await?;
            let taints = read_auto_attack_soul_war_taints(
                &mut tx,
                self,
                recovery,
                node,
                request.scope,
                request.generation.get(),
                &request.taints,
            )
            .await
            .ok();
            tx.rollback().await?;
            Ok(taints)
        })
        .await;
        result.unwrap_or_else(|_| {
            holder.close_on_drop();
            Err(DurabilityError::RootPassDeadlineExceeded)
        })
    }
}

fn covered(cells: &BTreeMap<Cell, GroundCell>, areas: &[FactArea]) -> bool {
    cells.iter().all(|(&key, cell)| {
        !cell.occupied || cell.items.is_some() || !areas.iter().any(|area| area.contains(key))
    })
}

type GroundCells = (BTreeMap<Cell, GroundCell>, BTreeSet<Vec<u8>>);

/// Every Ground address of one scope with the versions of its rows. The scope
/// column is a literal so each scope kind keeps its own index lookup.
macro_rules! ground_cells_sql {
    ($scope:literal) => {
        concat!(
            "SELECT g.spatial_position,
                    md5(string_agg(concat_ws('/',g.item_instance_id::text,g.ground_version,i.xmin::text),
                                   ',' ORDER BY g.item_instance_id)) AS versions,
                    count(*) AS visited,
                    COALESCE(bool_or(i.lifecycle=1),false) AS occupied,
                    count(*)>=501 OR COALESCE(bool_or(i.lifecycle=1
                        AND i.definition_production_key=ANY($3::text[])),false) AS field
             FROM (SELECT l.item_instance_id,l.spatial_position,l.xmin::text AS ground_version
                   FROM game_item_ground_locations l
                   WHERE l.world_id=encode($1,'hex')::uuid AND ",
            $scope,
            "=encode($2,'hex')::uuid
                   LIMIT $4+1) g
             LEFT JOIN game_item_instances i USING(item_instance_id)
             GROUP BY g.spatial_position"
        )
    };
}

/// An opaque address makes emptiness unknown everywhere, so the scope is refused then.
async fn read_ground_cells(
    tx: &mut Transaction<'_, Postgres>,
    scope: RuntimeScopeRefV1,
    content: &NativeGameplayState,
) -> Result<Option<GroundCells>, DurabilityError> {
    let (query, owner) = match scope {
        RuntimeScopeRefV1::Channel { channel_id, .. } => (
            ground_cells_sql!("l.scope_kind=1 AND l.channel_id"),
            *channel_id.as_bytes(),
        ),
        RuntimeScopeRefV1::Instance { instance_id, .. } => (
            ground_cells_sql!("l.scope_kind=2 AND l.instance_id"),
            instance_id,
        ),
    };
    let rows = sqlx::query(query)
        .bind(scope.world_id().as_bytes().as_slice())
        .bind(owner.as_slice())
        .bind(creature_field_keys(content))
        .bind(GROUND_ROWS)
        .fetch_all(&mut **tx)
        .await?;
    let mut cells = BTreeMap::<Cell, GroundCell>::new();
    let mut fields = BTreeSet::new();
    let mut visited = 0_i64;
    for row in rows {
        visited = visited.saturating_add(row.try_get("visited")?);
        let address: Vec<u8> = row.try_get("spatial_position")?;
        let Some(key) = decode_cell(&address) else {
            return Ok(None);
        };
        if row.try_get("field")? {
            fields.insert(address.clone());
        }
        let entry = cells.entry(key).or_default();
        entry.occupied |= row.try_get::<bool, _>("occupied")?;
        entry.versions.push((address, row.try_get("versions")?));
        entry.versions.sort_unstable();
    }
    Ok((visited <= GROUND_ROWS).then_some((cells, fields)))
}

fn decode_cell(address: &[u8]) -> Option<Cell> {
    let bytes: [u8; 10] = address.try_into().ok()?;
    let [x0, x1, x2, x3, y0, y1, y2, y3, f0, f1] = bytes;
    Some((
        i32::from_be_bytes([x0, x1, x2, x3]),
        i32::from_be_bytes([y0, y1, y2, y3]),
        i16::from_be_bytes([f0, f1]).unsigned_abs(),
    ))
}

/// Tiles to qualify, in order: what a stopped turn asked for, fields, then the
/// tiles nearest to a player. Everything else stays an address only.
fn tile_order(
    cells: &BTreeMap<Cell, GroundCell>,
    wanted: &BTreeSet<Cell>,
    fields: &BTreeSet<Vec<u8>>,
    players: &[MovementLocalPosition],
) -> Vec<Cell> {
    let fields = fields
        .iter()
        .filter_map(|address| decode_cell(address))
        .collect::<BTreeSet<_>>();
    let mut order = cells
        .iter()
        .filter(|(_, cell)| cell.occupied)
        .filter_map(|(key, _)| {
            if wanted.contains(key) {
                return Some((0, 0, *key));
            }
            if fields.contains(key) {
                return Some((1, 0, *key));
            }
            players
                .iter()
                .map(|player| {
                    let floors = i64::from(player.floor.unsigned_abs().abs_diff(key.2));
                    // Another floor is reached only over a stair near the player.
                    (i64::from(player.x) - i64::from(key.0))
                        .abs()
                        .max((i64::from(player.y) - i64::from(key.1)).abs())
                        + floors * 8
                })
                .min()
                .filter(|distance| *distance <= TILE_RANGE)
                .map(|distance| (2, distance, *key))
        })
        .collect::<Vec<_>>();
    order.sort_unstable();
    order.into_iter().map(|(_, _, key)| key).collect()
}

async fn read_tiles(
    tx: &mut Transaction<'_, Postgres>,
    room: &QualifiedNativeEntryRoom,
    request: &MonsterTurnFactsRequest,
    previous: Option<&MonsterTurnFacts>,
    order: &[Cell],
    cells: &mut BTreeMap<Cell, GroundCell>,
) -> Result<(), DurabilityError> {
    let generation = request.generation.get();
    let mut reads = 0;
    for key in order {
        let Some(entry) = cells.get_mut(key) else {
            continue;
        };
        if let Some(kept) = previous
            .and_then(|facts| facts.cells.get(key))
            .filter(|old| old.versions == entry.versions)
            .and_then(|old| old.items.as_ref())
        {
            entry.items = Some(Arc::clone(kept));
            continue;
        }
        if reads == TILE_READS {
            continue;
        }
        let target = cell_position(*key)
            .and_then(|at| SpellGroundTarget::for_captured_tile_read(room, request.pin, at).ok());
        let Some(target) = target else {
            // No creature or path can reach an address outside the qualified map.
            entry.items = Some(Arc::new(TileItems::Refused));
            continue;
        };
        reads += 1;
        let read = scoped_tile_rows(tx, request.scope, generation, &target, false)
            .await
            .and_then(|rows| decode_tile_rows(rows, generation, &target));
        entry.items = Some(Arc::new(match read {
            Ok(tile) => TileItems::Known(tile.items),
            Err(SpellItemError::Rejected(_) | SpellItemError::FieldCapabilityRefused) => {
                TileItems::Refused
            }
            Err(SpellItemError::Database(error)) => return Err(error.into()),
            Err(SpellItemError::Durability(error)) => return Err(error),
            Err(SpellItemError::Training(_)) => return Err(DurabilityError::Unavailable),
        }));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn address(x: i32, y: i32, floor: i16) -> Vec<u8> {
        let mut address = x.to_be_bytes().to_vec();
        address.extend_from_slice(&y.to_be_bytes());
        address.extend_from_slice(&floor.to_be_bytes());
        address
    }

    fn occupied() -> GroundCell {
        GroundCell {
            occupied: true,
            ..GroundCell::default()
        }
    }

    #[test]
    fn an_area_is_covered_once_its_occupied_tiles_are_read() {
        let at = MovementLocalPosition {
            x: 10,
            y: 20,
            floor: -7,
        };
        let far = MovementLocalPosition { x: 12, ..at };
        let mut cells = BTreeMap::from([(cell(at), occupied())]);
        assert!(covered(&cells, &[FactArea::around(far)]));
        // Either corner may come first, and both floor encodings name one floor.
        let area = FactArea::new(
            far,
            MovementLocalPosition {
                x: 9,
                y: 19,
                floor: 7,
            },
        );
        assert!(!covered(&cells, &[area]));
        assert!(!covered(&cells, &[FactArea::around(at)]));
        if let Some(entry) = cells.get_mut(&cell(at)) {
            entry.items = Some(Arc::new(TileItems::Refused));
        }
        assert!(covered(&cells, &[area]));
    }

    #[test]
    fn both_floor_encodings_name_one_tile() {
        assert_eq!(decode_cell(&address(100, 200, 7)), Some((100, 200, 7)));
        assert_eq!(decode_cell(&address(100, 200, -7)), Some((100, 200, 7)));
        assert_eq!(decode_cell(&[0; 9]), None);
        let at = MovementLocalPosition {
            x: 100,
            y: 200,
            floor: 7,
        };
        assert_eq!(cell(at), (100, 200, 7));
        assert_eq!(cell_position((100, 200, 7)), Some(at));
    }

    #[test]
    fn tiles_are_read_for_the_stopped_turn_then_fields_then_by_distance() {
        let cells = BTreeMap::from([
            ((100, 100, 7), occupied()),
            ((110, 100, 7), occupied()),
            ((400, 100, 7), occupied()),
            ((500, 100, 7), occupied()),
            ((101, 100, 7), GroundCell::default()),
            ((900, 100, 7), occupied()),
        ]);
        let players = [MovementLocalPosition {
            x: 101,
            y: 100,
            floor: 7,
        }];
        assert_eq!(
            tile_order(
                &cells,
                &BTreeSet::from([(500, 100, 7)]),
                &BTreeSet::from([address(400, 100, 7)]),
                &players,
            ),
            [(500, 100, 7), (400, 100, 7), (100, 100, 7), (110, 100, 7)],
            "an empty tile and one far from every player are not read"
        );
        assert!(tile_order(&cells, &BTreeSet::new(), &BTreeSet::new(), &[]).is_empty());
    }
}
