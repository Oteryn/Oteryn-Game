//! Creature path searches beside the Channel owner, over the immutable facts of one turn.
//!
//! The owner asks under its lock with everything that can change (who stands where) copied into
//! the question; the map, the content and the Ground copy are shared. The search is the one the
//! owner runs itself, over the same tiles at the same cost, so with unchanged facts it finds the
//! same route with the same work. A route found here grants nothing: the owner checks it again
//! before it takes it, and every step stays a Movement commit.
use super::*;
use crate::movement::path_search::{PathOccupancy, measured_route};
use std::collections::HashMap;
use std::sync::Arc;

/// The tile facts of one World Bundle Channel for searches on any thread.
#[derive(Clone)]
pub struct PathWorld {
    facts: Arc<MonsterTurnFacts>,
    room: Arc<QualifiedNativeEntryRoom>,
    content: Arc<NativeGameplayState>,
}

/// One search, with at least the actors within its reach as they stood when it was asked.
pub struct PathQuestion {
    pub start: MovementLocalPosition,
    pub target: MovementLocalPosition,
    /// The target cell itself, or a cell beside it.
    pub exact: bool,
    pub pass: MonsterPass,
    pub walks_on_fields: [bool; 3],
    pub occupancy: Arc<PathOccupancy>,
}

/// The tiles that one batch of searches has read, so neighbours share them.
#[derive(Default)]
pub struct PathTiles(HashMap<(i32, i32, i16), Option<Tile>>);

impl PathWorld {
    /// `None` unless all three describe the content of `runtime` and its cells are a World
    /// Bundle's, whose tiles are all known or absent.
    pub fn new(
        runtime: &ChannelRuntimeV1,
        objects: &LocalObjectRuntime,
        facts: Arc<MonsterTurnFacts>,
        room: Arc<QualifiedNativeEntryRoom>,
        content: Arc<NativeGameplayState>,
    ) -> Option<Self> {
        let bundle = matches!(
            crate::native_world_read::qualified_static_owner(&room, runtime, objects),
            Ok(crate::native_world_read::WorldStaticOwnerBorrow::Bundle)
        );
        (bundle
            && facts.matches(runtime)
            && content.source_digest() == runtime.content_pin().server_artifact_digest())
        .then_some(Self {
            facts,
            room,
            content,
        })
    }

    /// The route and its expansions, as the owner's own search reports them.
    pub fn route(
        &self,
        question: &PathQuestion,
        tiles: &mut PathTiles,
    ) -> (Option<Vec<CardinalStep>>, usize) {
        measured_route(question.start, question.target, question.exact, |at| {
            if !question.exact && at == question.target {
                return None;
            }
            let tile = (*tiles
                .0
                .entry((at.x, at.y, at.floor))
                .or_insert_with(|| self.tile(at)))?;
            if !tile.admits_monster(self.room.movement_cells(), at, question.pass) {
                return None;
            }
            question
                .occupancy
                .extra_cost(at, question.start)
                .checked_add(tile.field_path_cost(question.walks_on_fields))
        })
    }

    /// The tile the owner's map reads from the same facts; `None` where it refuses the tile. An
    /// absent cell admits nobody, so here it is refused too.
    fn tile(&self, at: MovementLocalPosition) -> Option<Tile> {
        let items = self.facts.tile_rows(at).ok()?;
        let tile =
            crate::native_world_read::tile::<std::convert::Infallible>(&self.room, at).ok()??;
        merge_current_tile(&self.room, &self.content, at, &tile, items)
    }
}
