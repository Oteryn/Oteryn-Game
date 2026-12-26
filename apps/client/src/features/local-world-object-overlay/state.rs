use crate::play::PlayView;
use oteryn_renderer::TileCoord;
use oteryn_session::WorldObjectOverlayEntry;

/// Byte length of a bundle placement key (`OTERYN_WORLD_BUNDLE_FORMAT_V1.md` §7), and of the key
/// prefixed by the 32-byte bundle digest.
const KEY_BYTES: usize = 8;
const DIGEST_AND_KEY_BYTES: usize = 32 + KEY_BYTES;

/// Client projection of the native entry room's semantic door cells.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SemanticPlacement {
    key: String,
    x: i32,
    y: i32,
    floor: i16,
}
static SEMANTIC_PLACEMENTS: std::sync::LazyLock<Vec<SemanticPlacement>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../content/presentations/bindings/semantic-placements.json"
        )))
        .unwrap_or_else(|error| unreachable!("Invalid semantic placements: {error}"))
    });

#[test]
fn semantic_placements_load() {
    assert!(!SEMANTIC_PLACEMENTS.is_empty());
    for cell in SEMANTIC_PLACEMENTS.iter() {
        assert_eq!(
            placement_tile(cell.key.as_bytes()),
            Some((TileCoord::new(cell.x, cell.y), cell.floor))
        );
    }
}

/// The tile and Global z a placement names: a known semantic cell key, or the last eight bytes as
/// the big-endian key `x << 32 | y << 16 | z << 8 | ordinal`. The key's floor byte is the negated
/// map-index floor, which is already Global z. Other shapes name no tile and draw no marker.
fn placement_tile(placement: &[u8]) -> Option<(TileCoord, i16)> {
    if let Some(cell) = SEMANTIC_PLACEMENTS
        .iter()
        .find(|cell| cell.key.as_bytes() == placement)
    {
        return Some((TileCoord::new(cell.x, cell.y), cell.floor));
    }
    if placement.len() != KEY_BYTES && placement.len() != DIGEST_AND_KEY_BYTES {
        return None;
    }
    let key = u64::from_be_bytes(placement[placement.len() - KEY_BYTES..].try_into().ok()?);
    let x = i32::try_from(key >> 32).ok()?;
    let y = i32::from(u16::try_from((key >> 16) & 0xffff).ok()?);
    let floor = i16::from(u8::try_from((key >> 8) & 0xff).ok()?);
    Some((TileCoord::new(x, y), floor))
}

impl PlayView {
    #[must_use]
    pub fn marker_count(&self) -> usize {
        self.drawn_markers().count()
    }

    pub(in crate::play) fn drawn_markers(&self) -> impl Iterator<Item = TileCoord> + '_ {
        self.markers
            .values()
            .filter(|(_, floor)| *floor == self.floor)
            .map(|(tile, _)| *tile)
    }

    pub(in crate::play) fn set_marker(&mut self, entry: &WorldObjectOverlayEntry) {
        match placement_tile(&entry.placement) {
            Some(placed) => {
                self.markers.insert(entry.placement.clone(), placed);
            }
            None => {
                self.markers.remove(&entry.placement);
            }
        }
    }
}
