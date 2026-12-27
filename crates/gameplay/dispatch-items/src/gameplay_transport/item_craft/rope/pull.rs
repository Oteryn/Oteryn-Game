//! Part of `gameplay_transport::item_craft::rope::pull`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::foundation::{ExactActorRef, GameSessionId, MovementLocalPosition};
use crate::map::overlay::TilePos;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;

pub enum Pull {
    Item {
        item: ItemKey,
        from: TilePos,
        landings: Vec<TilePos>,
    },
    Player {
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementLocalPosition,
        revision: u64,
    },
    Creature,
}

pub fn position(tile: TilePos) -> MovementLocalPosition {
    MovementLocalPosition {
        x: i32::from(tile.x),
        y: i32::from(tile.y),
        floor: -i16::from(tile.floor),
    }
}
