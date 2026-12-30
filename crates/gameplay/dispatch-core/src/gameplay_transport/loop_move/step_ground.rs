//! The cells of the stored Ground that a step has to ask the store about.
//!
//! Almost every tile has nothing on it that a step could meet: no field, no obstacle, no item with
//! a step callback. The background keeps the list of the cells that do ([`StepGround`]), so a step
//! onto any other cell needs no connection. A step onto a listed cell still reads that tile in its
//! own transaction: the list decides only whether to ask, never what is there.
//!
//! A write that may put such an item on the Ground advances the hazard epoch, and the list is not
//! used until it was read again. A write that only adds or removes harmless items
//! ([`LoopGroundCache::invalidate_items`]) leaves it valid.

use super::{GroundPin, LoopGroundCache};
use crate::content::native_gameplay::NativeGameplayState;
use crate::content::{ReferenceItemField, ReferenceItemType};
use crate::foundation::RuntimeScopeRefV1;
use std::collections::HashSet;
use std::sync::Arc;

/// Whether a step can only walk over an item of this definition. False when that is unknown.
pub fn lies_flat(source: &NativeGameplayState, key: &str, revision: &str) -> bool {
    source.item_policy(key, revision).is_some_and(|policy| {
        let record = policy.record();
        record.attributes.blocks_movement == Some(false)
            && matches!(
                &record.semantics.classification,
                ReferenceItemField::Known(class) if match &class.item_type {
                    ReferenceItemField::Known(kind) => *kind != ReferenceItemType::MagicField,
                    ReferenceItemField::NotApplicable => true,
                    ReferenceItemField::Unknown | ReferenceItemField::Conflict => false,
                }
            )
    })
}

#[derive(Debug)]
pub struct StepGround {
    pub scope: RuntimeScopeRefV1,
    pub pin: GroundPin,
    /// The digest of the bundle whose Ground it is.
    pub base: [u8; 32],
    /// The hazard epoch from before the read began.
    pub epoch: u64,
    /// `(x, y, floor)` of every cell that a step reads from the store.
    pub cells: HashSet<(i32, i32, i16)>,
}

impl StepGround {
    fn holds(&self, scope: RuntimeScopeRefV1, pin: GroundPin, base: [u8; 32], epoch: u64) -> bool {
        self.scope == scope && self.pin == pin && self.base == base && self.epoch == epoch
    }

    /// Whether a step onto this cell reads it from the store.
    pub fn asks_store(&self, x: i32, y: i32, floor: i16) -> bool {
        self.cells.contains(&(x, y, floor.saturating_abs()))
    }
}

/// The cell of [`super::ground_cell`] as `(x, y, floor)`. The sign of the floor is not kept: the
/// store and the runtime write it differently.
pub fn cell_of(stored: &[u8]) -> Option<(i32, i32, i16)> {
    let stored: &[u8; 10] = stored.try_into().ok()?;
    let [x0, x1, x2, x3, y0, y1, y2, y3, f0, f1] = *stored;
    Some((
        i32::from_be_bytes([x0, x1, x2, x3]),
        i32::from_be_bytes([y0, y1, y2, y3]),
        i16::from_be_bytes([f0, f1]).saturating_abs(),
    ))
}

impl LoopGroundCache {
    /// The list of this scope and pin. `None` when it is out of date: the step asks the store.
    pub fn step_ground(
        &self,
        scope: RuntimeScopeRefV1,
        pin: GroundPin,
        base: [u8; 32],
    ) -> Option<Arc<StepGround>> {
        let state = self.state.lock().ok()?;
        state
            .step_ground
            .as_ref()
            .filter(|ground| ground.holds(scope, pin, base, state.hazard_epoch))
            .map(Arc::clone)
    }

    pub fn hazard_epoch(&self) -> Option<u64> {
        self.state.lock().ok().map(|state| state.hazard_epoch)
    }

    /// Takes a list that was read, unless something hazardous was written since its read began.
    pub fn keep_step_ground(&self, ground: StepGround) {
        if let Ok(mut state) = self.state.lock()
            && state.hazard_epoch == ground.epoch
        {
            state.step_ground = Some(Arc::new(ground));
        }
    }

    /// Resolves when a hazardous write came after the last wait.
    pub async fn hazard_changed(&self) {
        self.hazard.notified().await;
    }

    /// For a corpse that was laid on the Ground. A few of them stand in the way.
    pub fn corpse_laid(&self, source: Option<&NativeGameplayState>, corpse: Option<(&str, &str)>) {
        if source
            .zip(corpse)
            .is_some_and(|(source, (key, revision))| lies_flat(source, key, revision))
        {
            self.invalidate_items();
        } else {
            self.invalidate();
        }
    }

    /// A drop or pickup of items that no step meets: the next read rebuilds the picture, and the
    /// list of the cells that a step reads stays as it is.
    pub fn invalidate_items(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.epoch = state.epoch.wrapping_add(1);
            state.current = None;
        }
    }

    /// A map cask may have been used up: its collision is read again as well.
    pub fn invalidate_casks(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.cask_epoch = state.cask_epoch.wrapping_add(1);
        }
        self.invalidate();
    }
}

/// [`super::GroundChange`] for a write that puts nothing on the Ground that a step could meet.
pub struct GroundItemsChange<'a>(pub Option<&'a LoopGroundCache>);

impl Drop for GroundItemsChange<'_> {
    fn drop(&mut self) {
        if let Some(cache) = self.0 {
            cache.invalidate_items();
        }
    }
}

/// [`super::GroundChange`] for a write that may use up a map cask.
pub struct CaskChange<'a>(pub &'a LoopGroundCache);

impl Drop for CaskChange<'_> {
    fn drop(&mut self) {
        self.0.invalidate_casks();
    }
}

#[cfg(test)]
mod tests {
    use super::super::{GroundChange, ground_cell};
    use super::*;
    use crate::foundation::{ChannelId, WorldId};

    const PIN: GroundPin = ([1; 32], [2; 32], 3);
    const BASE: [u8; 32] = [4; 32];

    fn scope() -> Result<RuntimeScopeRefV1, Box<dyn std::error::Error>> {
        let id = [0x01, 0x8f, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1];
        Ok(RuntimeScopeRefV1::Channel {
            world_id: WorldId::decode(&id).map_err(|error| format!("{error:?}"))?,
            channel_id: ChannelId::decode(&id).map_err(|error| format!("{error:?}"))?,
        })
    }

    fn ground(scope: RuntimeScopeRefV1, epoch: u64) -> StepGround {
        StepGround {
            scope,
            pin: PIN,
            base: BASE,
            epoch,
            cells: HashSet::from([(5, 6, 7)]),
        }
    }

    #[test]
    fn a_cell_is_the_same_with_either_sign_of_its_floor() {
        assert_eq!(cell_of(&ground_cell(-5, 6, 7)), Some((-5, 6, 7)));
        assert_eq!(cell_of(&ground_cell(-5, 6, -7)), Some((-5, 6, 7)));
        assert_eq!(cell_of(&[0; 9]), None);
    }

    #[test]
    fn harmless_items_leave_the_list_and_a_hazard_ends_it() -> Result<(), Box<dyn std::error::Error>>
    {
        let (cache, scope) = (LoopGroundCache::default(), scope()?);
        assert!(cache.step_ground(scope, PIN, BASE).is_none());
        cache.keep_step_ground(ground(scope, 0));
        let list = cache.step_ground(scope, PIN, BASE).ok_or("no list")?;
        assert!(list.asks_store(5, 6, -7) && !list.asks_store(5, 6, 8));

        let epoch = cache.epoch();
        cache.invalidate_items();
        drop(GroundItemsChange(Some(&cache)));
        assert_ne!(cache.epoch(), epoch);
        assert!(cache.step_ground(scope, PIN, BASE).is_some());

        drop(GroundChange(Some(&cache)));
        assert!(cache.step_ground(scope, PIN, BASE).is_none());
        Ok(())
    }

    #[test]
    fn a_list_read_before_a_hazard_is_not_taken() -> Result<(), Box<dyn std::error::Error>> {
        let (cache, scope) = (LoopGroundCache::default(), scope()?);
        let before = cache.hazard_epoch().ok_or("no epoch")?;
        cache.invalidate();
        cache.keep_step_ground(ground(scope, before));
        assert!(cache.step_ground(scope, PIN, BASE).is_none());
        let after = cache.hazard_epoch().ok_or("no epoch")?;
        cache.keep_step_ground(ground(scope, after));
        assert!(cache.step_ground(scope, PIN, BASE).is_some());
        assert!(cache.step_ground(scope, PIN, [9; 32]).is_none());
        assert!(
            cache
                .step_ground(scope, ([1; 32], [2; 32], 4), BASE)
                .is_none()
        );
        Ok(())
    }
}
