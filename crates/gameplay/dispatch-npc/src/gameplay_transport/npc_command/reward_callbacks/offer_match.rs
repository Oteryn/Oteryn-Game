//! Read-only offer admission, shared by NPC prepare and its boundary qualification.
use super::Offers;

pub(super) fn rafzan_offers() -> Option<Offers> {
    let rows: Offers = serde_json::from_str(include_str!(
        "../../../../../../../content/quests/npc-offers/m13-guardcatcher.json"
    ))
    .ok()?;
    (rows.schema == 1).then_some(rows)
}
