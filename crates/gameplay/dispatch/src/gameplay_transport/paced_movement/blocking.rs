use std::time::Instant;

use crate::content::{LogicalCell, SpellTileLookupError};
use crate::foundation::MovementPositionSnapshot;
use crate::movement::{CardinalStep, MovementError};

use super::super::{operator_event, pvp_live::PvpBlocker};

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::blocking::LOG_INTERVAL;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::blocking::BlockedStepLog;

pub(super) fn report(
    log: &BlockedStepLog,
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
    if let Some(suppressed) = log.admit(cause, Instant::now()) {
        operator_event(&format!(
            "event=step_blocked cause={cause} suppressed={suppressed}"
        ));
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;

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
