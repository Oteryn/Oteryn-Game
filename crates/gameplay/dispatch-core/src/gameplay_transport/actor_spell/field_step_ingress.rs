//! Core part of `gameplay_transport::actor_spell::field_step_ingress`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::ChannelSpellStates;
use crate::durability::DurabilityError;
use crate::durability::spell_items_abi::DurableFieldOrigin;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::foundation::MovementLocalPosition;
use crate::foundation::MovementPositionSnapshot;
use crate::movement::CardinalStep;
use crate::movement::MovementError;
use oteryn_gameplay_foundation::foundation::condition::ConditionDefinition;

#[derive(Debug)]
pub struct PlayerFieldContact {
    pub origin: DurableFieldOrigin,
    pub item: [u8; 16],
    pub definition: ConditionDefinition,
    pub element: Option<oteryn_gameplay_domain::domain::condition::DotElement>,
    pub attributed: bool,
}

/// The prepared entry of a player into the field of another player, as the combat holds it.
pub trait StepFieldEntry: Send + Sync + 'static {
    fn matches_current(&self, runtime: &ChannelRuntimeV1, states: &ChannelSpellStates) -> bool;
}

/// The recorded effect of a player field until the step installs it.
pub trait StepFieldReceipt: Send + Sync + 'static {
    fn retain_snow_events(&mut self, events: Vec<[u8; 16]>);
    fn retain_step_cooldowns(&mut self, runtime: &ChannelRuntimeV1, states: &ChannelSpellStates);
    fn reserve_install(&self, states: &mut ChannelSpellStates) -> Result<(), DurabilityError>;
    fn matches_current(&self, runtime: &ChannelRuntimeV1, states: &ChannelSpellStates) -> bool;
    fn install(self, runtime: &mut ChannelRuntimeV1, states: &mut ChannelSpellStates);
}

#[allow(clippy::too_many_arguments)]
pub fn destination(
    runtime: &ChannelRuntimeV1,
    cells: &crate::content::NativeEntryMovementCells,
    actor: ExactActorRef,
    session: GameSessionId,
    origin: MovementPositionSnapshot,
    direction: CardinalStep,
    blocking: &dyn crate::map::floor::CellBlocker,
) -> Result<MovementLocalPosition, MovementError> {
    if crate::map::floor::table_of(cells).is_some() {
        return Ok(crate::map::floor::prepare_bundle_step(
            runtime, cells, actor, session, origin, direction, false, blocking,
        )?
        .destination());
    }
    if crate::movement::source_floor_change::is_source_profile(cells) {
        return Ok(crate::movement::source_floor_change::prepare_source_step(
            runtime, cells, actor, session, origin, direction,
        )?
        .destination());
    }
    let p = origin.position();
    let (dx, dy) = direction.delta();
    Ok(MovementLocalPosition {
        x: p.x
            .checked_add(dx)
            .ok_or(MovementError::CoordinateOverflow)?,
        y: p.y
            .checked_add(dy)
            .ok_or(MovementError::CoordinateOverflow)?,
        floor: p.floor,
    })
}
