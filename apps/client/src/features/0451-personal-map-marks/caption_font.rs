//! Fixed-cell Unicode fallback for the native minimap caption.

const BITMAPS: &[u8] = include_bytes!("caption-glyphs.bin");

// Each sorted record has a three-byte little-endian scalar followed by eight
// rows, with bit zero at the left edge of the six-pixel cell.
pub(super) fn glyph(character: char) -> [u8; 8] {
    fn find(character: char) -> Option<[u8; 8]> {
        let (records, _) = BITMAPS.as_chunks::<11>();
        let index = records
            .binary_search_by_key(&u32::from(character), |record| {
                u32::from_le_bytes([record[0], record[1], record[2], 0])
            })
            .ok()?;
        let [_, _, _, rows @ ..] = records[index];
        Some(rows)
    }

    // U+FFFD is itself part of the embedded font.
    find(character)
        .or_else(|| find(char::REPLACEMENT_CHARACTER))
        .unwrap_or_default()
}
