//! Part of `gameplay_transport::quest_callbacks::scene_actors`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::content::NativeEntryMovementCells;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementPositionSnapshot};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::boot::BundleMap;
use crate::map::floor::{
    CellBlocker, PreparedSceneRelocations, SceneEvacuation, SceneOccupants, prepare_source_scene,
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::underwater_drown::underwater;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::{local, tile};
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, SceneRelocationOccupants, Trigger};
use oteryn_protocol_oteryn::world_object::UseDisposition;

pub type SceneActorObservation = (
    ExactActorRef,
    Option<GameSessionId>,
    MovementPositionSnapshot,
);

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub fn publish_scene_positions(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        map: &BundleMap,
        optional_pvp: Option<bool>,
        positions: impl IntoIterator<Item = (SceneActorObservation, MovementPositionSnapshot)>,
    ) {
        let now = self.owner_now().get();
        for ((actor, session, before), after) in positions {
            if let Some(session) = session {
                states.stage_special_movement_step(
                    runtime,
                    map,
                    actor,
                    session,
                    now,
                    Some(before.position()),
                    after.position(),
                    optional_pvp,
                );
                states.stage_underwater_step(
                    runtime,
                    actor,
                    session,
                    now,
                    underwater(map, before.position()),
                    underwater(map, after.position()),
                );
            }
        }
    }
}

pub fn prepare_scene_move_proof<'a>(
    runtime: &ChannelRuntimeV1,
    cells: &'a NativeEntryMovementCells,
    doors: &'a dyn CellBlocker,
    house_tile: impl Fn(TilePos) -> bool,
    visible_placement: impl Fn(TilePos, u16) -> bool,
    callback: &Callback,
    close: bool,
) -> Result<Option<PreparedSceneRelocations<'a>>, UseDisposition> {
    let Some(scene) = callback.effects.scene.as_ref() else {
        return Ok(None);
    };
    let mut sources = scene
        .relocations
        .iter()
        .flat_map(|m| {
            m.from.iter().map(|from| SceneEvacuation {
                from: local(*from),
                players_to: local(m.to),
                creatures_to: local(m.to),
                occupants: match m.occupants {
                    SceneRelocationOccupants::All => SceneOccupants::All,
                    SceneRelocationOccupants::Top => SceneOccupants::Top,
                },
            })
        })
        .collect::<Vec<_>>();
    let evacuations = if close {
        &scene.evacuate_close
    } else {
        &scene.evacuate_open
    };
    sources.extend(
        evacuations
            .iter()
            // A step-out close whose placement is already visible does not evacuate again.
            .filter(|m| {
                callback.trigger != Trigger::StepOut
                    || !scene.close.iter().any(|edit| {
                        edit.position == m.from
                            && edit.create.is_some_and(|appearance| {
                                visible_placement(tile(m.from), appearance)
                            })
                    })
            })
            .map(|m| SceneEvacuation {
                from: local(m.from),
                players_to: local(m.players_to),
                creatures_to: local(m.creatures_to),
                occupants: if m.all {
                    SceneOccupants::All
                } else {
                    SceneOccupants::Single
                },
            }),
    );
    if sources.is_empty() {
        return Ok(None);
    }
    // The post-receipt recheck can reach this proof without redoing the scene projection.
    if scene.relocations.iter().any(|m| house_tile(tile(m.to)))
        || evacuations.iter().any(|m| {
            [m.from, m.players_to, m.creatures_to]
                .into_iter()
                .any(|position| house_tile(tile(position)))
        })
    {
        return Err(UseDisposition::Rejected);
    }
    prepare_source_scene(runtime, cells, sources, doors)
        .map(Some)
        .map_err(|_| UseDisposition::NotPossible)
}
