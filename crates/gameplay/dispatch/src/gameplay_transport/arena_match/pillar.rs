//! Crystal 201189f svargrond_arena/creaturescripts_arena_kill.lua:22-35,
//! lib/quests/svargrond_arena.lua:207-246. Called with the native runtime guard
//! after current durable pit custody has been checked (or for its exact release).
use super::*;
use crate::map::facts::ArenaPillarProjection;

pub(super) fn project(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    state: &MatchState,
    projection: ArenaPillarProjection,
) -> bool {
    oteryn_gameplay_dispatch_quests::gameplay_transport::arena_match::pillar::project(
        &owner.quests(),
        state,
        projection,
    )
}
