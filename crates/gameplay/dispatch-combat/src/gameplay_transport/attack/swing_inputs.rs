//! The stored values a swing is decided from: the channel's proven copies, or one read.
//!
//! These values choose and shape a swing. Each durable write that follows, such as the shot
//! payment or a kill, keeps its own fence and reads its own rows again.

use crate::durability::character_equipment::{EquippedItem, MovementEquipmentSnapshot};
use crate::durability::task_board::BountyTalismanSnapshot;
use oteryn_gameplay_dispatch_core::gameplay_transport::owner_copy::Note;
use std::sync::Arc;

pub struct SwingInputs {
    /// The state of the copies these values belong to.
    pub note: Note,
    pub worn: Arc<MovementEquipmentSnapshot>,
    pub quiver: Arc<Vec<EquippedItem>>,
    pub talisman: Option<Arc<BountyTalismanSnapshot>>,
    /// The live tracks of the session hold every stored track.
    pub tracked: bool,
    /// The worn equipment was read for this swing, not taken from the copies.
    pub equipment_read: bool,
}
