use crate::content::{LogicalCell, SpellTileLookupError};
use crate::foundation::MovementPositionSnapshot;
use crate::movement::{CardinalStep, MovementError};

use super::super::{operator_event, pvp_live::PvpBlocker};

pub(super) fn report(
    error: &MovementError,
    pvp: &PvpBlocker<'_>,
    origin: Option<MovementPositionSnapshot>,
    direction: CardinalStep,
) {
    use crate::content::static_cell_engine::StaticCellEngineError;
    let cause = match error {
        MovementError::Cell(StaticCellEngineError::Absent) => "missing_tile",
        MovementError::Blocked => {
            let tile = origin.and_then(|origin| {
                let at = origin.position();
                let (dx, dy) = direction.delta();
                let cell = LogicalCell {
                    x: at.x.checked_add(dx)?,
                    y: at.y.checked_add(dy)?,
                    z: i32::from(at.floor),
                };
                Some(pvp.cells.spell_tiles().lookup(pvp.cells.scope(), cell))
            });
            match tile {
                Some(Ok(tile)) if tile.flags().block_solid => "solid_tile",
                Some(Ok(tile)) if pvp.blocked && tile.flags().protection_zone => "protection_zone",
                Some(Err(SpellTileLookupError::Absent)) => "missing_tile",
                _ => "unclassified_collision",
            }
        }
        _ => return,
    };
    operator_event(&format!("event=step_blocked cause={cause}"));
}
