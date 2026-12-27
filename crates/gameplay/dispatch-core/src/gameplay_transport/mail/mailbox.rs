//! The mailboxes of the map: which tile holds one, and which of them belong to the Royal Mail.
use crate::content::item_ref::ItemDefinitionIndex;
use crate::gameplay_transport::item_look::typed_definition;
use crate::map::overlay::TilePos;
use oteryn_gameplay_durability::durability::mail::MailPostTarget;
use oteryn_protocol_oteryn::world_map::MapDefinition;

/// Canary 52550d5e `data/items/items.xml` `type="mailbox"`: 3501 (L10952), 3508 (L10991),
/// 23399 (L45964), 23400 (L45971), 23401 (L45978) and 23402 (L45985).
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Mailboxes {
    keys: [String; 6],
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
static MAILBOXES: std::sync::LazyLock<Mailboxes> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/items/mailboxes.json"
    ))
    .expect("invalid embedded items/mailboxes.json")
});

#[cfg(test)]
#[test]
fn loads_mailboxes() {
    assert!(MAILBOXES.keys.iter().all(|key| !key.is_empty()));
}

// Tibia Fandom /wiki/Mailbox, Royal Mailboxes (locked). The World placement
// regions identify the mailbox tiles at the listed pins and landmarks.
// Ordinary boxes share the same appearances, so access is a placement property.
pub const ROYAL_MAILBOX_JSON: &str =
    include_str!("../../../../../../content/quests/royal-mailboxes.json");

#[derive(serde::Deserialize)]
#[cfg_attr(any(test, feature = "test-support"), derive(serde::Serialize))]
#[serde(deny_unknown_fields)]
pub struct RoyalMailboxes {
    schema: u8,
    pub tiles: Vec<RoyalMailbox>,
}

#[derive(serde::Deserialize)]
#[cfg_attr(any(test, feature = "test-support"), derive(serde::Serialize))]
#[serde(deny_unknown_fields)]
pub struct RoyalMailbox {
    x: u16,
    y: u16,
    floor: i8,
    landmark: String,
}

pub fn parse_royal_mailboxes(text: &str) -> Result<RoyalMailboxes, String> {
    let doc: RoyalMailboxes = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if doc.schema != 1 || doc.tiles.is_empty() {
        return Err("invalid royal mailbox catalogue".into());
    }
    let mut seen = std::collections::BTreeSet::new();
    for tile in &doc.tiles {
        if !(-15..=0).contains(&tile.floor)
            || tile.landmark.trim().is_empty()
            || !seen.insert((tile.x, tile.y, tile.floor))
        {
            return Err(format!(
                "invalid or duplicate royal mailbox at {}",
                tile.landmark
            ));
        }
    }
    Ok(doc)
}

pub fn royal_mailboxes() -> Result<&'static RoyalMailboxes, &'static String> {
    static BOXES: std::sync::OnceLock<Result<RoyalMailboxes, String>> = std::sync::OnceLock::new();
    BOXES
        .get_or_init(|| parse_royal_mailboxes(ROYAL_MAILBOX_JSON))
        .as_ref()
}

pub fn reachable_mailbox(pos: TilePos, key: u64) -> Option<MailPostTarget> {
    // Never treat a locked mailbox as ordinary if its catalogue is invalid.
    let boxes = royal_mailboxes().ok()?;
    if boxes
        .tiles
        .iter()
        .any(|tile| (tile.x, tile.y, tile.floor) == (pos.x, pos.y, pos.floor))
    {
        Some(MailPostTarget::Royal(key))
    } else {
        Some(MailPostTarget::Reachable(key))
    }
}

/// The mailbox a move onto `pos` posts into: the topmost unhidden one,
/// as Canary `Tile::getMailbox` (`tile.cpp:298`) takes the last mailbox of the tile.
pub fn mailbox_at(
    map: &crate::map::boot::BundleMap,
    index: &ItemDefinitionIndex,
    pos: TilePos,
) -> Option<MailPostTarget> {
    let ordinal = mailbox_ordinals(map, index, pos).pop()?;
    let key = crate::map::view::placement_key(pos, ordinal)?;
    reachable_mailbox(pos, key)
}

/// The ordinals of `pos`'s unhidden top-level base entries whose admitted definition is a
/// mailbox, ascending.
pub fn mailbox_ordinals(
    map: &crate::map::boot::BundleMap,
    index: &ItemDefinitionIndex,
    pos: TilePos,
) -> Vec<u8> {
    use crate::map::view::MapFacts;
    let Some(tile) = map.overlay.base().tile(pos.x, pos.y, pos.floor) else {
        return Vec::new();
    };
    let overlay = map.overlay.tile(pos);
    tile.ids()
        .iter()
        .zip(tile.depths())
        .filter(|(_, depth)| **depth == 0)
        .enumerate()
        .filter_map(|(ordinal, (id, _))| {
            let ordinal = u8::try_from(ordinal).ok()?;
            if overlay
                .as_ref()
                .is_some_and(|overlay| overlay.is_hidden(ordinal))
            {
                return None;
            }
            let MapDefinition::Item(reference) =
                map.facts.base_entry(pos, ordinal, *id)?.definition
            else {
                return None;
            };
            let definition = typed_definition(index, reference)?;
            MAILBOXES
                .keys
                .contains(&definition.production_key)
                .then_some(ordinal)
        })
        .collect()
}
