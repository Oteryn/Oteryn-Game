//! Exact owner-authored Asura callbacks; no donor implementation is claimed.
use super::Callback;

pub(super) fn admitted(callback: &Callback) -> bool {
    if !callback
        .key
        .starts_with("oteryn:quest-callback/engenc/asura/")
        || !callback
            .sources
            .iter()
            .any(|s| s == "authored per owner rule")
    {
        return false;
    }
    let Ok(document) = serde_json::from_str::<serde_json::Value>(include_str!(
        "../../../../../../content/quests/authored-bindings/engenc-asura-palace.json"
    )) else {
        return false;
    };
    let quest = &document["quests"][0];
    quest["quest"] == callback.quest
        && quest["stages"].as_array().is_some_and(|stages| {
            stages.iter().any(|stage| {
                serde_json::from_value::<Callback>(stage["trigger"]["callback"].clone())
                    .is_ok_and(|bound| bound == *callback)
            })
        })
}

#[cfg(test)]
#[path = "asura_authored_tests.rs"]
mod tests;
