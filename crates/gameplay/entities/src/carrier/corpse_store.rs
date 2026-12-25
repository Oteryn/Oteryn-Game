//! The retained deaths of one carrier, with the corpse Item and the reward occurrences of each.
//!
//! A Channel of 500 players has tens of thousands of bodies on the screen, and a staged spell or
//! step keeps a copy of the whole carrier. So the maps here are cut into small shared chunks: a
//! copy shares all of them, and a write duplicates one chunk. Nothing but the comparison with the
//! whole stored Ground walks every body.
use super::corpse_views::CorpseItemBinding;
use super::{
    DeathRewardOccurrence, ExactActorRef, MovementLocalPosition, RuntimeCorpseItem,
    RuntimeCorpseProjection,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Deaths in the order in which they were projected.
type Turn = u64;
/// Local id and generation. The rest of an [`ExactActorRef`] is the same for one carrier.
type ActorKey = (u32, u64);
/// A square of 16 cells on every floor, and the body.
type AreaKey = (i32, i32, Turn);

const AREA_SHIFT: u32 = 4;

/// A key names its chunk. Keys of one chunk stay together.
trait Chunked: Ord + Copy {
    fn chunk(&self) -> u64;
}

impl Chunked for Turn {
    // Ordered, so the first key of the first chunk is the first key.
    fn chunk(&self) -> u64 {
        self >> 7
    }
}

impl Chunked for ActorKey {
    fn chunk(&self) -> u64 {
        u64::from(self.0 & 0x1ff)
    }
}

impl Chunked for [u8; 16] {
    fn chunk(&self) -> u64 {
        u64::from(self[15]) | (u64::from(self[13] & 1) << 8)
    }
}

impl Chunked for AreaKey {
    fn chunk(&self) -> u64 {
        let low = |axis: i32| u64::from(axis.unsigned_abs() & 0xf);
        (low(self.0) << 4) | low(self.1)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SharedMap<K: Ord, V> {
    chunks: Arc<BTreeMap<u64, Arc<BTreeMap<K, V>>>>,
    len: usize,
}

impl<K: Chunked, V: Clone> SharedMap<K, V> {
    fn new() -> Self {
        Self {
            chunks: Arc::default(),
            len: 0,
        }
    }

    fn get(&self, key: &K) -> Option<&V> {
        self.chunks.get(&key.chunk())?.get(key)
    }

    fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        // A missing key duplicates nothing.
        self.get(key)?;
        let chunk = Arc::make_mut(&mut self.chunks).get_mut(&key.chunk())?;
        Arc::make_mut(chunk).get_mut(key)
    }

    fn insert(&mut self, key: K, value: V) {
        let chunk = Arc::make_mut(&mut self.chunks)
            .entry(key.chunk())
            .or_default();
        if Arc::make_mut(chunk).insert(key, value).is_none() {
            self.len += 1;
        }
    }

    fn remove(&mut self, key: &K) -> Option<V> {
        self.get(key)?;
        let chunks = Arc::make_mut(&mut self.chunks);
        let chunk = chunks.get_mut(&key.chunk())?;
        let value = Arc::make_mut(chunk).remove(key)?;
        if chunk.is_empty() {
            chunks.remove(&key.chunk());
        }
        self.len -= 1;
        Some(value)
    }

    /// By chunk, and in the order of the keys within one.
    fn iter(&self) -> impl DoubleEndedIterator<Item = (&K, &V)> {
        self.chunks.values().flat_map(|chunk| chunk.iter())
    }
}

/// One committed death as long as it is retained.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RetainedDeath {
    turn: Turn,
    pub(super) projection: RuntimeCorpseProjection,
    pub(super) binding: Option<CorpseItemBinding>,
    /// Up to 50 principals of a party. They never outlive the projection, so a retained death
    /// cannot mint a second occurrence for one of them.
    pub(super) rewards: Vec<DeathRewardOccurrence>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CorpseProjections {
    /// The most deaths that nobody pinned.
    most: usize,
    next: Turn,
    deaths: SharedMap<ActorKey, Arc<RetainedDeath>>,
    turns: SharedMap<Turn, ActorKey>,
    /// The deaths without a body on the Ground, which go first.
    unshown: SharedMap<Turn, ()>,
    /// The bodies on the Ground by their place.
    areas: SharedMap<AreaKey, ()>,
    items: SharedMap<[u8; 16], ActorKey>,
    /// By [`ExactActorRef::corpse_identity`].
    corpses: SharedMap<[u8; 16], ActorKey>,
    /// By [`ExactActorRef::placement_identity`].
    placements: SharedMap<[u8; 16], ActorKey>,
}

fn key(actor: ExactActorRef) -> ActorKey {
    (actor.actor_local_id(), actor.actor_local_generation())
}

const fn area(at: MovementLocalPosition, turn: Turn) -> AreaKey {
    (at.x >> AREA_SHIFT, at.y >> AREA_SHIFT, turn)
}

impl CorpseProjections {
    pub(super) fn new(most: usize) -> Self {
        Self {
            most,
            next: 0,
            deaths: SharedMap::new(),
            turns: SharedMap::new(),
            unshown: SharedMap::new(),
            areas: SharedMap::new(),
            items: SharedMap::new(),
            corpses: SharedMap::new(),
            placements: SharedMap::new(),
        }
    }

    /// The same limit with a small number, for the tests that fill it.
    #[cfg(test)]
    pub(super) const fn limit_to(&mut self, most: usize) {
        self.most = most;
    }

    pub const fn len(&self) -> usize {
        self.deaths.len
    }

    pub const fn is_empty(&self) -> bool {
        self.deaths.len == 0
    }

    /// Oldest first.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &RuntimeCorpseProjection> {
        self.in_turn().map(|death| &death.projection)
    }

    pub fn first(&self) -> Option<&RuntimeCorpseProjection> {
        self.iter().next()
    }

    pub fn last(&self) -> Option<&RuntimeCorpseProjection> {
        self.iter().next_back()
    }

    pub(super) fn in_turn(&self) -> impl DoubleEndedIterator<Item = &RetainedDeath> {
        self.turns
            .iter()
            .filter_map(|(_, actor)| self.deaths.get(actor).map(|death| &**death))
    }

    pub(super) fn death(&self, actor: ExactActorRef) -> Option<&RetainedDeath> {
        self.deaths
            .get(&key(actor))
            .map(|death| &**death)
            .filter(|death| death.projection.occurrence.actor == actor)
    }

    pub(super) fn get(&self, actor: ExactActorRef) -> Option<&RuntimeCorpseProjection> {
        self.death(actor).map(|death| &death.projection)
    }

    pub(super) fn contains(&self, actor: ExactActorRef) -> bool {
        self.death(actor).is_some()
    }

    fn death_mut(&mut self, actor: ExactActorRef) -> Option<&mut RetainedDeath> {
        self.death(actor)?;
        self.deaths.get_mut(&key(actor)).map(Arc::make_mut)
    }

    /// The death of the actor that the opaque placement `identity` named.
    pub(super) fn placed_as(&self, identity: [u8; 16]) -> Option<&RetainedDeath> {
        let actor = self.placements.get(&identity)?;
        self.deaths.get(actor).map(|death| &**death)
    }

    /// The death whose corpse `identity` names.
    pub(super) fn corpse(&self, identity: [u8; 16]) -> Option<&RetainedDeath> {
        let actor = self.corpses.get(&identity)?;
        self.deaths.get(actor).map(|death| &**death)
    }

    /// The death whose corpse is `item`.
    pub(super) fn of_item(&self, item: [u8; 16]) -> Option<&RetainedDeath> {
        let actor = self.items.get(&item)?;
        self.deaths.get(actor).map(|death| &**death)
    }

    pub(super) fn item_ids(&self) -> Vec<[u8; 16]> {
        self.in_turn()
            .filter_map(|death| Some(death.binding.as_ref()?.item.item_instance_id))
            .collect()
    }

    /// Add a new death. When there is no place, the oldest one goes that nobody pinned, and one
    /// whose body lies on the Ground only when all others are gone.
    pub(super) fn retain(
        &mut self,
        projection: RuntimeCorpseProjection,
        pins: usize,
        pinned: impl Fn(ExactActorRef) -> bool,
    ) {
        while self.len().saturating_sub(pins) >= self.most {
            let free = |actor: &ActorKey| {
                self.deaths
                    .get(actor)
                    .is_some_and(|death| !pinned(death.projection.occurrence.actor))
            };
            let unshown = self
                .unshown
                .iter()
                .filter_map(|(turn, ())| self.turns.get(turn));
            let every = self.turns.iter().map(|(_, actor)| actor);
            let Some(oldest) = unshown.chain(every).find(|actor| free(*actor)).copied() else {
                break;
            };
            self.remove(oldest);
        }
        let actor = projection.occurrence.actor;
        self.remove(key(actor));
        let turn = self.next;
        self.next += 1;
        self.turns.insert(turn, key(actor));
        self.unshown.insert(turn, ());
        self.corpses.insert(actor.corpse_identity(), key(actor));
        self.placements
            .insert(actor.placement_identity(), key(actor));
        self.deaths.insert(
            key(actor),
            Arc::new(RetainedDeath {
                turn,
                projection,
                binding: None,
                rewards: Vec::new(),
            }),
        );
    }

    fn remove(&mut self, actor: ActorKey) {
        let Some(death) = self.deaths.remove(&actor) else {
            return;
        };
        let exact = death.projection.occurrence.actor;
        self.turns.remove(&death.turn);
        self.unshown.remove(&death.turn);
        self.corpses.remove(&exact.corpse_identity());
        self.placements.remove(&exact.placement_identity());
        if let Some(binding) = &death.binding {
            self.items.remove(&binding.item.item_instance_id);
            if let Some(at) = binding.ground_position {
                self.areas.remove(&area(at, death.turn));
            }
        }
    }

    pub(super) fn add_reward(&mut self, actor: ExactActorRef, reward: DeathRewardOccurrence) {
        if let Some(death) = self.death_mut(actor) {
            death.rewards.push(reward);
        }
    }

    /// The reward occurrences of all retained deaths.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn reward_count(&self) -> usize {
        self.in_turn().map(|death| death.rewards.len()).sum()
    }

    /// Give the death its corpse, which lies on the Ground. The caller checked that neither has
    /// another one.
    pub(super) fn bind(&mut self, binding: CorpseItemBinding) {
        let (actor, item) = (binding.actor, binding.item.item_instance_id);
        let at = binding.ground_position;
        let Some(death) = self.death_mut(actor) else {
            return;
        };
        let turn = death.turn;
        death.binding = Some(binding);
        self.items.insert(item, key(actor));
        self.place(turn, None, at);
    }

    /// The corpse became an ordinary Item of the Ground.
    pub(super) fn unbind(&mut self, actor: ExactActorRef) {
        let Some(death) = self.death_mut(actor) else {
            return;
        };
        let turn = death.turn;
        if let Some(binding) = death.binding.take() {
            self.items.remove(&binding.item.item_instance_id);
            self.place(turn, binding.ground_position, None);
        }
    }

    /// How the corpse `item` is shown from now on.
    pub(super) fn show_as(&mut self, item: [u8; 16], shown: RuntimeCorpseItem) {
        let Some(actor) = self
            .of_item(item)
            .filter(|death| {
                death
                    .binding
                    .as_ref()
                    .is_some_and(|binding| binding.item != shown)
            })
            .map(|death| death.projection.occurrence.actor)
        else {
            return;
        };
        if let Some(binding) = self
            .death_mut(actor)
            .and_then(|death| death.binding.as_mut())
        {
            binding.item = shown;
        }
    }

    /// Where the corpse `item` lies from now on. `None`: not on the Ground.
    pub(super) fn move_item(&mut self, item: [u8; 16], to: Option<MovementLocalPosition>) {
        let Some((actor, turn, from)) = self.of_item(item).and_then(|death| {
            let from = death.binding.as_ref()?.ground_position;
            Some((death.projection.occurrence.actor, death.turn, from))
        }) else {
            return;
        };
        if from == to {
            return;
        }
        if let Some(binding) = self
            .death_mut(actor)
            .and_then(|death| death.binding.as_mut())
        {
            binding.ground_position = to;
            binding.revision = binding.revision.saturating_add(1);
        }
        self.place(turn, from, to);
    }

    fn place(
        &mut self,
        turn: Turn,
        from: Option<MovementLocalPosition>,
        to: Option<MovementLocalPosition>,
    ) {
        if let Some(from) = from {
            self.areas.remove(&area(from, turn));
        }
        if let Some(to) = to {
            self.areas.insert(area(to, turn), ());
            self.unshown.remove(&turn);
        } else {
            self.unshown.insert(turn, ());
        }
    }

    /// The deaths whose bodies lie on the Ground, oldest first.
    pub(super) fn on_ground(&self) -> impl Iterator<Item = &RetainedDeath> {
        self.at_turns(self.areas.iter().map(|((_, _, turn), ())| *turn).collect())
    }

    /// Those of [`Self::on_ground`] in the areas within `reach` columns and rows of `centre`. The
    /// caller checks the exact place.
    pub(super) fn on_ground_near(
        &self,
        centre: MovementLocalPosition,
        reach: u16,
    ) -> impl Iterator<Item = &RetainedDeath> {
        let reach = i32::from(reach);
        let span = |axis: i32| {
            axis.saturating_sub(reach) >> AREA_SHIFT..=axis.saturating_add(reach) >> AREA_SHIFT
        };
        let (columns, rows) = (span(centre.x), span(centre.y));
        let width = usize::from(u16::try_from(reach >> AREA_SHIFT).unwrap_or(u16::MAX)) * 2 + 2;
        let turns = if width.saturating_mul(width) > self.areas.len {
            // Fewer bodies than areas.
            let there = |((x, y, turn), ()): (&AreaKey, &())| {
                (columns.contains(x) && rows.contains(y)).then_some(*turn)
            };
            self.areas.iter().filter_map(there).collect()
        } else {
            columns
                .flat_map(|x| rows.clone().map(move |y| (x, y)))
                .filter_map(|(x, y)| {
                    let first = (x, y, Turn::MIN);
                    let chunk = self.areas.chunks.get(&first.chunk())?;
                    Some(chunk.range(first..=(x, y, Turn::MAX)))
                })
                .flatten()
                .map(|((_, _, turn), ())| *turn)
                .collect()
        };
        self.at_turns(turns)
    }

    fn at_turns(&self, turns: BTreeSet<Turn>) -> impl Iterator<Item = &RetainedDeath> {
        turns.into_iter().filter_map(|turn| {
            let actor = self.turns.get(&turn)?;
            self.deaths.get(actor).map(|death| &**death)
        })
    }
}

/// The deaths themselves, oldest first.
impl PartialEq<Vec<RuntimeCorpseProjection>> for CorpseProjections {
    fn eq(&self, other: &Vec<RuntimeCorpseProjection>) -> bool {
        self.iter().eq(other)
    }
}
