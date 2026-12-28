//! Core part of `gameplay_transport::item_view::corpse_open`, moved unchanged from `oteryn-gameplay-dispatch`.

pub use oteryn_gameplay_items::corpse_open::OpenDecision;
use oteryn_protocol_oteryn::world_spatial::ActorPosition;

pub type UseItemTarget<C> = oteryn_gameplay_items::corpse_open::UseItemTarget<C, ActorPosition>;

pub type CloseTrigger<K> = oteryn_gameplay_items::corpse_open::CloseTrigger<K, ActorPosition>;

/// Reach (§4.3): same floor, Chebyshev distance at most 1.
pub fn within_reach(actor: ActorPosition, corpse: ActorPosition) -> bool {
    oteryn_gameplay_items::reach::within_reach(
        (actor.x, actor.y, i32::from(actor.floor)),
        (corpse.x, corpse.y, i32::from(corpse.floor)),
    )
}

pub fn decide_open<C>(actor: ActorPosition, target: &UseItemTarget<C>) -> OpenDecision {
    oteryn_gameplay_items::corpse_open::decide_open(actor, target, within_reach)
}

/// Whether `trigger` closes the corpse `open` at `position`.
pub fn closes<K: PartialEq>(open: &K, position: ActorPosition, trigger: &CloseTrigger<K>) -> bool {
    oteryn_gameplay_items::corpse_open::closes(open, position, trigger, within_reach)
}
