//! The operator evidence of a step that the map refused.
use crate::content::{LogicalCell, NativeEntryMovementCells, SpellTileLookupError};
use crate::foundation::MovementPositionSnapshot;
use crate::gameplay_transport::host::{BlockedStepLog, operator_event};
use crate::movement::{CardinalStep, MovementError};
use std::time::Instant;

pub(super) fn report(
    log: &BlockedStepLog,
    error: &MovementError,
    cells: &NativeEntryMovementCells,
    pvp_blocked: bool,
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
                Some(cells.spell_tiles().lookup(cells.scope(), cell))
            });
            match tile {
                Some(Ok(tile)) if tile.flags().block_solid => "solid_tile",
                Some(Ok(tile)) if pvp_blocked && tile.flags().protection_zone => "protection_zone",
                Some(Err(SpellTileLookupError::Absent)) => "missing_tile",
                _ => "unclassified_collision",
            }
        }
        _ => return,
    };
    if let Some(suppressed) = log.admit(cause, Instant::now()) {
        operator_event(&format!(
            "event=step_blocked cause={cause} suppressed={suppressed}"
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::blocking::LOG_INTERVAL;

    #[test]
    fn a_blocked_cause_logs_once_per_interval_and_counts_the_rest() {
        let log = BlockedStepLog::default();
        let start = Instant::now();
        assert_eq!(log.admit("solid_tile", start), Some(0));
        for step in 1..=9 {
            let now = start + LOG_INTERVAL / 10 * step;
            assert_eq!(log.admit("solid_tile", now), None);
        }
        // Another cause keeps its own interval.
        assert_eq!(log.admit("missing_tile", start), Some(0));
        assert_eq!(log.admit("solid_tile", start + LOG_INTERVAL), Some(9));
        assert_eq!(log.admit("solid_tile", start + LOG_INTERVAL * 2), Some(0));
    }
}
