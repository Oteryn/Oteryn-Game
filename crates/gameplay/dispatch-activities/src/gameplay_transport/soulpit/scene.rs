//! Read the current shared Map/Item owners before borrowing the physical kernel.

use crate::domain::soulpit as arena;
use crate::foundation::GameSessionId;
#[cfg(any(test, feature = "test-support"))]
use crate::foundation::{ExactActorRef, MovementLocalPosition};
use crate::gameplay_transport::host::{ActivitiesHost, ActivitiesOwner};
#[cfg(any(test, feature = "test-support"))]
use crate::gameplay_transport::soulpit::runtime::ActivityHandoffScene;
#[cfg(any(test, feature = "test-support"))]
use std::collections::BTreeMap;

#[cfg(any(test, feature = "test-support"))]
pub struct NativeScene {
    pub room: Option<std::sync::Arc<crate::content::QualifiedNativeEntryRoom>>,
    pub tiles: BTreeMap<(i32, i32, i16), (bool, bool)>,
    pub targets: Vec<(ExactActorRef, ExactActorRef)>,
    pub attributes: Vec<((ExactActorRef, GameSessionId), i32)>,
}

#[cfg(any(test, feature = "test-support"))]
impl ActivityHandoffScene for NativeScene {
    fn emit_spawn_effect(&self, at: MovementLocalPosition, effect: u16) -> bool {
        self.room.as_ref().is_some_and(|room| {
            oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_scene::emit_effect(
                room, at, effect,
            )
        })
    }
    fn permits_spawn(&self, at: MovementLocalPosition) -> bool {
        self.tiles
            .get(&(at.x, at.y, at.floor))
            .is_some_and(|(walk, projectile)| *walk && !projectile)
    }
    fn attack_target(&self, actor: ExactActorRef) -> Option<ExactActorRef> {
        self.targets
            .iter()
            .find(|(source, _)| *source == actor)
            .map(|(_, target)| *target)
    }
    fn permits_condition(
        &self,
        source: ExactActorRef,
        target: ExactActorRef,
        from: MovementLocalPosition,
        to: MovementLocalPosition,
    ) -> bool {
        self.targets.iter().any(|(actor, _)| *actor == source)
            && self
                .attributes
                .iter()
                .any(|((actor, _), _)| *actor == target)
            && crate::durability::native_world_read::source_sight_steps(from, to).is_ok_and(
                |steps| {
                    steps.iter().all(|(at, exempt)| {
                        *exempt
                            || self
                                .tiles
                                .get(&(at.x, at.y, at.floor))
                                .is_some_and(|(_, projectile)| !projectile)
                    })
                },
            )
    }
    fn player_attribute_damage_delta(
        &self,
        target: ExactActorRef,
        session: GameSessionId,
        _: u64,
    ) -> Option<i32> {
        self.attributes
            .iter()
            .find(|((actor, id), _)| *actor == target && *id == session)
            .map(|(_, delta)| *delta)
    }
}

impl<'a, H: ActivitiesHost<'a>> ActivitiesOwner<'_, 'a, '_, '_, H> {
    /// One causal entry cue per genuine installed participant. The caller retains
    /// this pre-emission cursor across retries and carries it only over its barrier.
    #[allow(clippy::result_unit_err)]
    pub async fn emit_soulpit_entry_effects(
        &self,
        connections: &[(
            oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession,
            oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession,
        )],
    ) -> Result<Vec<(GameSessionId, u64)>, ()> {
        use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
        use crate::map::boot::BundleCollisionIndexExt as _;
        let room = self.rooms().gate_wire_position().ok_or(())?;
        if room.pinned_activity_source_room()
            != Some(crate::content::bosses::activity_template::PinnedActivitySourceRoom::Soulpit)
        {
            return Err(());
        }
        let runtime = self.runtime.lock().await;
        runtime.owner_fence().map_err(|_| ())?;
        let active = self.active_generation.ok_or(())?;
        if !oteryn_gameplay_dispatch_core::gameplay_transport::native_cue_offer::source_available(
            active,
            room,
            runtime.content_pin(),
        ) {
            return Err(());
        }
        let NativeMovementCollisionIndex::Bundle(index) = room.movement_cells().index() else {
            return Err(());
        };
        let map = index.map();
        let cursor = map
            .facts
            .movement_effects_since(0)
            .last()
            .map_or(0, |row| row.0);
        let mut positions = Vec::with_capacity(connections.len());
        for (_, next) in connections {
            let actor = next.runtime_actor.ok_or(())?;
            if !runtime
                .player_control_facts(actor, next.game_session_id)
                .is_ok_and(|facts| facts.control_loss.is_none())
            {
                return Err(());
            }
            let at = runtime
                .read_actor_position(actor)
                .map_err(|_| ())?
                .position();
            let first = arena::entry_destination(0).map_err(|_| ())?;
            if at.floor != -i16::from(first.floor)
                || at.y != i32::from(first.y)
                || !matches!(usize::try_from(at.x.saturating_sub(i32::from(first.x))), Ok(slot) if slot < arena::MAX_PARTICIPANTS)
            {
                return Err(());
            }
            positions.push((
                next.game_session_id,
                crate::map::overlay::TilePos {
                    x: u16::try_from(at.x).map_err(|_| ())?,
                    y: u16::try_from(at.y).map_err(|_| ())?,
                    floor: first.floor,
                },
            ));
        }
        for (_, at) in &positions {
            if !map.facts.emit_movement_effect(*at, 11) {
                return Err(());
            }
        }
        Ok(positions
            .into_iter()
            .map(|(session, _)| (session, cursor))
            .collect())
    }

    /// Descendant of committed entry and completed physical installation. The
    /// independently owned Instance map receives the source scripted state.
    #[allow(clippy::result_unit_err)]
    pub async fn activate_soulpit_obelisk(&self) -> Result<(), ()> {
        self.set_soulpit_obelisk(true).await
    }

    #[allow(clippy::result_unit_err)]
    pub async fn reset_soulpit_obelisk(&self) -> Result<(), ()> {
        // Only pinned Soulpit source rooms activate an obelisk on entry.
        if self
            .rooms()
            .gate_wire_position()
            .is_some_and(|room| room.pinned_activity_source_room().is_none())
        {
            return Ok(());
        }
        self.set_soulpit_obelisk(false).await
    }

    #[allow(clippy::result_unit_err)]
    pub async fn set_soulpit_obelisk(&self, active: bool) -> Result<(), ()> {
        use crate::content::bosses::activity_template::PinnedActivitySourceRoom;
        use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
        let room = self.rooms().gate_wire_position().ok_or(())?;
        if room.pinned_activity_source_room() != Some(PinnedActivitySourceRoom::Soulpit) {
            return Err(());
        }
        let generation = self.active_generation.ok_or(())?;
        let runtime = self.runtime.lock().await;
        if runtime.owner_fence().is_err()
            || !matches!(
                runtime.binding().runtime_scope(),
                crate::foundation::RuntimeScopeRefV1::Instance { .. }
            )
            || !oteryn_gameplay_dispatch_core::gameplay_transport::native_cue_offer::source_available(
                generation,
                room,
                runtime.content_pin(),
            )
        {
            return Err(());
        }
        let NativeMovementCollisionIndex::Bundle(index) = room.movement_cells().index() else {
            return Err(());
        };
        use crate::map::boot::BundleCollisionIndexExt as _;
        let map = index.map();
        let tile =
            crate::map::view::compose_tile(&map.overlay, &map.facts, arena::OBELISK_POSITION)
                .map_err(|_| ())?
                .ok_or(())?;
        let inactive = u16::try_from(arena::OBELISK_INACTIVE_SOURCE_ID).map_err(|_| ())?;
        let active_id = u16::try_from(arena::OBELISK_ACTIVE_SOURCE_ID).map_err(|_| ())?;
        let mut glyphs = tile
            .entries
            .iter()
            .filter(|entry| [inactive, active_id].contains(&entry.facts.appearance_id));
        let glyph = glyphs.next().ok_or(())?;
        if glyphs.next().is_some() {
            return Err(());
        }
        let crate::map::view::EntrySource::Base { placement_key, .. } = glyph.source else {
            return Err(());
        };
        let target = if active { active_id } else { inactive };
        if glyph.facts.appearance_id == target {
            return Ok(());
        }
        map.facts
            .transform_movement_item(placement_key, target)
            .then_some(())
            .ok_or(())
    }
}
