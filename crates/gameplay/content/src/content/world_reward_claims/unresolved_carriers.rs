//! Omit an unassigned source text only on an exact reviewed container.
//! No sibling hold, known carrier, or change to either projection is covered.
use super::{KeyPosition, REWARD_KEYS, Value};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Rule {
    claim: String,
    difference: String,
    items: Vec<(u16, u16)>,
    appearance: u16,
    position: KeyPosition,
    unique_id: u64,
    container: u16,
    text_length: usize,
    text_digest: String,
    line: u32,
    capacity: u16,
    storage: String,
}

pub(super) fn omit_text(definition: &serde_json::Map<String, Value>) -> bool {
    let key = definition
        .get("identity")
        .and_then(|value| value.get("key"))
        .and_then(Value::as_str);
    let mut matches = REWARD_KEYS
        .unresolved_carriers
        .iter()
        .filter(|rule| Some(rule.claim.as_str()) == key);
    let Some(chest) = matches.next() else {
        return false;
    };
    if matches.next().is_some()
        || chest.items.is_empty()
        || chest.items.iter().any(|&(_, count)| count == 0)
    {
        return false;
    }
    let item = |number: u16| {
        serde_json::json!({"family":"Item",
        "key":format!("oteryn:item.tibia.i{number}"),"revision":"definition-r1"})
    };
    let contents: Vec<_> = chest
        .items
        .iter()
        .map(|&(number, count)| serde_json::json!({"item":item(number),"count":count}))
        .collect();
    let Some(projection) = definition.get("native_contents") else {
        return false;
    };
    projection.get("source_difference").and_then(Value::as_str) == Some(chest.difference.as_str())
        && definition.get("readiness").and_then(Value::as_str) == Some("waiting_data")
        && definition.get("data_holds")
            == Some(&serde_json::json!([
            {"category":"source","code":"SOURCE_WRITTEN_TEXT_CARRIER_UNRESOLVED","placement_index":0}]))
        && definition
            .get("source_variant")
            .and_then(|value| value.get("source_data"))
            == Some(&serde_json::json!({"status":"WAITING_SOURCE","missing":[
                {"code":"SOURCE_WRITTEN_TEXT_CARRIER_UNRESOLVED","placement_index":0}]}))
        && definition.get("placements")
            == Some(&serde_json::json!([{
            "appearance_tibia_id":chest.appearance,"source_binding":{
                "project_position":chest.position,
                "legacy_unique_ids":[{"server":"canary","unique_id":chest.unique_id},
                                     {"server":"crystalserver","unique_id":chest.unique_id}]},
            "reward":{"container":item(chest.container),"items":contents,"written_text":{
                "item":null,"text_ref":{"length":chest.text_length,"placeholders":[],
                    "sha256":chest.text_digest}}}}]))
        && projection.get("placements")
            == Some(&serde_json::json!([{
            "unique_id":chest.unique_id,"line":chest.line,"root":item(chest.container),"capacity":chest.capacity,"contents":contents,
            "completion":{"kind":"storage","key":chest.storage}}]))
}
