//! Item departure rules run as part of the map owner's scenery relocation.
use super::{Callback, CallbackEffectSet, CallbackEffects, Position, Trigger};

pub(super) fn admitted(callback: &Callback) -> bool {
    let selector = &callback.selector;
    let Some(from) = selector.appearance else {
        return false;
    };
    let Some(to) = callback.effects.transform else {
        return false;
    };
    // This trigger accepts only an appearance and a replacement. Compare the
    // serialized shape so new optional callback effects stay closed by default.
    let expected = serde_json::json!({
        "key": &callback.key,
        "quest": &callback.quest,
        "trigger": "remove_item",
        "selector": {"position": null, "unique": null, "action": null, "appearance": from},
        "effects": CallbackEffectSet::from_shared(CallbackEffects {
            transform: Some(to),
            ..Default::default()
        }),
        "lever": null, "reversible": false, "passages": [], "teleport": null,
        "storage": [], "offerings": [], "item_on_target": null,
        "return_on_failure": false, "failure_message": null, "sources": &callback.sources,
    });
    from != 0
        && to != 0
        && from != to
        && serde_json::to_value(callback).is_ok_and(|value| value == expected)
}

pub fn remove_item_transform(
    from: Position,
    to: Position,
    appearance: u16,
) -> Result<Option<u16>, String> {
    if from == to {
        return Ok(None);
    }
    Ok(super::embedded_callbacks()?
        .iter()
        .find(|callback| {
            callback.trigger == Trigger::RemoveItem
                && callback.selector.appearance == Some(appearance)
        })
        .and_then(|callback| callback.effects.transform))
}
