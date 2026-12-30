use super::*;

/// Opposite levers flank a vertical barrier. Both edit the same closed set of
/// solid objects and neither can claim another scene's portal or paid item.
pub(super) fn valid(callback: &Callback, scene: &SceneEdits, other: Position) -> bool {
    let Some(at) = callback.selector.position else {
        return false;
    };
    let Some(first) = scene.open.first() else {
        return false;
    };
    callback.reversible
        && callback.lever.is_some()
        && callback
            .selector
            .ordinal
            .is_some_and(|n| u8::try_from(n).is_ok())
        && other.floor == at.floor
        && other.y == at.y
        && at.x.abs_diff(other.x) == 2
        && first.position.x == at.x.midpoint(other.x)
        && scene.toggle_by_presence
        && !callback.has_state()
        && !scene.remove_self
        && scene.open.len() == scene.close.len()
        && scene.open.iter().zip(&scene.close).all(|(open, close)| {
            open.position == close.position
                && open.position.floor == at.floor
                && open.position.x == first.position.x
                && open.remove.is_some()
                && open.remove == close.create
                && open.create.is_none()
                && close.remove.is_none()
                && !open.allow_missing
                && close.passable == Some(false)
        })
}
