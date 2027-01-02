//! Part of `gameplay_transport::attack::perfect_shot`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::foundation::{ChannelRuntimeV1, ExactActorRef};
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ranged::RangedLoadout;

/// Resolve the equipped bonus for the direct target of a ranged auto-attack.
pub fn damage(
    runtime: &ChannelRuntimeV1,
    (attacker, target): (ExactActorRef, ExactActorRef),
    ranged: Option<&RangedLoadout>,
    extension: bool,
    at_range: impl FnOnce(u32, u32) -> i64,
) -> Option<i64> {
    if extension || ranged.is_none() {
        return Some(0);
    }
    let from = runtime.read_actor_position(attacker).ok()?.position();
    let to = runtime.read_actor_position(target).ok()?.position();
    Some(at_range(from.x.abs_diff(to.x), from.y.abs_diff(to.y)))
}
