//! A discovery can share a control with ordinary travel only when every other
//! route needs a different form of one of the discovery's fixed placements.
use super::{ActorKind, Callback, Position, Trigger, WorldRequirement};

pub(super) fn discovery(c: &Callback) -> bool {
    c.trigger == Trigger::Use
        && c.actor_kind == ActorKind::Player
        && c.requires_world_admission
        && c.teleport.is_some()
        && c.remote_teleport.is_none()
        && c.item_on_target.is_none()
        && c.offerings.is_empty()
        && c.lever.is_none()
        && !c.achievements.is_empty()
        && !c.world_requirements.is_empty()
        && c.world_requirements.iter().all(WorldRequirement::is_map)
        && c.storage.iter().all(|s| s.preserve || s.at_least)
}

pub fn pair<'a>(left: &'a Callback, right: &'a Callback) -> Option<(&'a Callback, &'a Callback)> {
    let (route, ordinary) = if discovery(left) {
        (left, right)
    } else {
        (right, left)
    };
    let remote = ordinary.remote_teleport.as_ref()?;
    if !discovery(route)
        || ordinary.trigger != Trigger::Use
        || !ordinary.is_read_only()
        || route.quest != ordinary.quest
        || route.selector != ordinary.selector
        || ordinary.teleport.is_some()
        || !ordinary.storage.iter().all(|gate| {
            route.storage.iter().any(|s| {
                s.preserve
                    && s.track == gate.track
                    && s.minimum == gate.minimum
                    && s.maximum == gate.maximum
            })
        })
    {
        return None;
    }
    let different = |p: Position, form: u16| {
        route
            .world_requirements
            .iter()
            .any(|r| r.position == p && r.appearance != form)
    };
    let disjoint = |pos, form, all: &[WorldRequirement]| {
        different(pos, form) || all.iter().any(|r| different(r.position, r.appearance))
    };
    (disjoint(remote.position, remote.appearance, &remote.all)
        && remote
            .alternatives
            .iter()
            .all(|r| disjoint(r.position, r.appearance, &r.all)))
    .then_some((route, ordinary))
}
