//! A native door opening retained with its quest transition.
use crate::durability::quest_state::native_doors::NativeQuestDoorOpening;
use crate::map::door::KeyDoorOpening;

pub struct Receipt {
    pub durable: NativeQuestDoorOpening,
    pub opening: KeyDoorOpening,
}
