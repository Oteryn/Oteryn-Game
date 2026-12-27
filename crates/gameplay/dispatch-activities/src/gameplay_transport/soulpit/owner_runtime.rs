//! Production adapter of the shared Instance owner to Crystal's process-local encounter.
//! Crystal 201189f data-global/lib/others/soulpit.lua:31-140 and
//! data-global/scripts/quests/soulpit/soulpit_fight.lua:100-106.

use crate::content::{LogicalCell, NativeEntryMovementCells};
use crate::durability::admission_journal::party_target_binding::CurrentVisibleActorObservation;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition};
use crate::gameplay_transport::soulpit::runtime::{ActivityHandoffScene, SoulpitRuntimeError};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;

pub struct Blockers<'a> {
    pub local: &'a std::collections::BTreeSet<LogicalCell>,
    pub bundle: Option<crate::map::floor::BundleDoors<'a>>,
}

impl crate::map::floor::CellBlocker for Blockers<'_> {
    fn blocks(&self, cell: LogicalCell) -> bool {
        self.local.contains(&cell) || self.bundle.as_ref().is_some_and(|doors| doors.blocks(cell))
    }
}

pub struct Scene<'a> {
    pub room: &'a crate::content::QualifiedNativeEntryRoom,
    pub cells: &'a NativeEntryMovementCells,
    pub doors: &'a dyn crate::map::floor::CellBlocker,
    pub targets: Vec<(ExactActorRef, Option<ExactActorRef>)>,
    pub attributes: Vec<(ExactActorRef, GameSessionId, i32)>,
}

impl ActivityHandoffScene for Scene<'_> {
    fn emit_spawn_effect(&self, at: MovementLocalPosition, effect: u16) -> bool {
        oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_scene::emit_effect(
            self.room, at, effect,
        )
    }
    fn permits_spawn(&self, at: MovementLocalPosition) -> bool {
        crate::movement::relocate::creature_cell_admissible(self.cells, self.doors, at)
            && crate::durability::native_world_read::tile::<std::convert::Infallible>(self.room, at)
                .ok()
                .flatten()
                .is_some_and(|tile| !tile.flags().block_projectile)
    }
    fn attack_target(&self, source: ExactActorRef) -> Option<ExactActorRef> {
        self.targets
            .iter()
            .find(|(actor, _)| *actor == source)
            .and_then(|(_, target)| *target)
    }
    fn permits_condition(
        &self,
        _: ExactActorRef,
        _: ExactActorRef,
        from: MovementLocalPosition,
        to: MovementLocalPosition,
    ) -> bool {
        let cell = LogicalCell {
            x: to.x,
            y: to.y,
            z: i32::from(to.floor),
        };
        from.floor == to.floor
            && self
                .cells
                .spell_tiles()
                .lookup(self.cells.scope(), cell)
                .is_ok_and(|tile| !tile.flags().protection_zone)
            && crate::movement::relocate::creature_sight_clear(self.cells, self.doors, from, to)
    }
    fn player_attribute_damage_delta(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        _: u64,
    ) -> Option<i32> {
        self.attributes
            .iter()
            .find(|(a, s, _)| *a == actor && *s == session)
            .map(|(_, _, delta)| *delta)
    }
}

pub struct VisibleSurvivor {
    pub actor: ExactActorRef,
    pub fence: CurrentCharacterGameplayFence,
    pub observed: CurrentVisibleActorObservation,
}

pub fn durable(error: crate::durability::soulpit::SoulpitWriteError) -> SoulpitRuntimeError {
    match error {
        crate::durability::soulpit::SoulpitWriteError::StaleState => {
            SoulpitRuntimeError::AdapterUnavailable
        }
        error => SoulpitRuntimeError::Durable(error),
    }
}

pub fn alive_in_arena(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
) -> bool {
    let in_arena = runtime.read_actor_position(actor).is_ok_and(|snapshot| {
        let at = snapshot.position();
        let position = u16::try_from(at.x).ok().zip(u16::try_from(at.y).ok()).zip(
            at.floor
                .checked_neg()
                .and_then(|floor| i8::try_from(floor).ok()),
        );
        position.is_some_and(|((x, y), floor)| {
            crate::domain::soulpit::is_arena_position(crate::domain::map_position::TilePos {
                x,
                y,
                floor,
            })
        })
    });
    in_arena
        && !states.is_dead(actor)
        && states
            .get(runtime, actor, session)
            .is_some_and(|state| state.vitals().health > 0)
}
