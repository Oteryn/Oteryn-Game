//! CLOCK-1 (§11.4): the light of a worn item, by its appearance: the `light` flag of every
//! wearable object in the client appearances. Only the worn item shines, never one in a backpack
//! (Crystal src/creatures/players/player.cpp `updateItemsLight`).

/// `(appearance, level, color)`, sorted by appearance and read when the program is compiled.
static ITEM_LIGHTS: [(u32, u8, u8); 482] = {
    let mut reader = oteryn_gameplay_world_change::ContentReader::new(DOCUMENT);
    reader.token(b'{');
    reader.field("item_lights");
    let rows = oteryn_gameplay_world_change::content_profile!(@read reader, [(u32,u8,u8); 482]);
    reader.finish_object();
    rows
};
const DOCUMENT: &str = include_str!("../../../../content/cosmetics/item-light.json");

/// The light level and color of one worn item; `None` for an item without light.
pub fn worn_item_light(appearance: u16) -> Option<(u8, u8)> {
    let row = ITEM_LIGHTS
        .binary_search_by_key(&u32::from(appearance), |(item, _, _)| *item)
        .ok()?;
    let (_, level, color) = ITEM_LIGHTS[row];
    Some((level, color))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_compiled_table_is_the_document() -> Result<(), serde_json::Error> {
        let read: std::collections::BTreeMap<String, Vec<(u32, u8, u8)>> =
            serde_json::from_str(DOCUMENT)?;
        assert_eq!(read["item_lights"], ITEM_LIGHTS);
        Ok(())
    }

    #[test]
    fn a_lit_lamp_shines_and_the_table_is_sorted() {
        assert_eq!(worn_item_light(2_915), Some((6, 199)));
        // The same lamp before it is lit, and used up.
        assert_eq!(worn_item_light(2_914), None);
        assert_eq!(worn_item_light(2_916), None);
        assert!(ITEM_LIGHTS.is_sorted_by(|a, b| a.0 < b.0));
        assert!(ITEM_LIGHTS.iter().all(|(_, level, _)| *level != 0));
    }
}
