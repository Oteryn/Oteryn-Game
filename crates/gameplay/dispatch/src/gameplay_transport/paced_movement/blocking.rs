use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::sync::PoisonError;
use std::time::{Duration, Instant};

use crate::content::{LogicalCell, SpellTileLookupError};
use crate::foundation::MovementPositionSnapshot;
use crate::movement::{CardinalStep, MovementError};

use super::super::{operator_event, pvp_live::PvpBlocker};

/// The shortest time between two `step_blocked` lines of one cause in one Channel.
const LOG_INTERVAL: Duration = Duration::from_secs(1);

/// A client that keeps walking into a wall blocks a step per input. Each cause logs at most
/// once per `LOG_INTERVAL`; its next line counts the ones left out. A leaf lock, never held
/// across an await.
#[derive(Default)]
pub(in crate::gameplay_transport) struct BlockedStepLog(
    std::sync::Mutex<BTreeMap<&'static str, (Instant, u64)>>,
);

impl BlockedStepLog {
    /// The blocks of `cause` left out since its last line, or `None` when this one is left out.
    fn admit(&self, cause: &'static str, now: Instant) -> Option<u64> {
        let mut causes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match causes.entry(cause) {
            Entry::Vacant(entry) => {
                entry.insert((now, 0));
                Some(0)
            }
            Entry::Occupied(mut entry) => {
                let (logged, suppressed) = entry.get_mut();
                if now.saturating_duration_since(*logged) < LOG_INTERVAL {
                    *suppressed = suppressed.saturating_add(1);
                    return None;
                }
                *logged = now;
                Some(std::mem::take(suppressed))
            }
        }
    }
}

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
