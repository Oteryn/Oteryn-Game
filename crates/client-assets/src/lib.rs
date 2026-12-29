//! Hash-pinned 15.30 appearance and sprite sheet pipeline for the Oteryn client (MAP-SPRITE-1).
//!
//! Every file is read through an [`AssetStore`], which checks it against the `sha256` of its
//! manifest entry, found by file name. A missing file, a missing manifest entry or a hash
//! mismatch is an error for that file; nothing panics and the caller draws the placeholder cell.
//! Decoding happens in memory, on demand; no derived cache is written to disk.

mod appearance;
pub mod metrics;
pub use appearance::missile_direction;
mod catalog;
mod effects;
mod error;
pub use effects::EffectCatalog;
mod sheets;
pub mod sound;
mod store;
/// Tibia's game font and creature HUD flags from the official graphics bundle.
pub mod tibia_graphics;
/// Bounded map-window appearance loading.
pub mod window;
/// Immutable world placement formats.
pub mod world;

pub use appearance::{
    Appearance, AppearanceIndex, DrawCell, Hook, MAX_APPEARANCE_ID, MAX_ENTRY_CELLS, Placement,
    ResolvedEntry,
};
pub use catalog::{Catalog, SpriteLayout, SpriteSheetDescriptor};
pub use error::AssetError;
pub use sheets::{CELL_PX, CELL_RGBA_BYTES, MAX_RESIDENT_SHEETS, SpriteSheets};
pub use store::{
    AssetStore, MAX_APPEARANCES_BYTES, MAX_CATALOG_BYTES, MAX_COMPRESSED_SHEET_BYTES,
    MAX_DECOMPRESSED_SHEET_BYTES, MAX_MANIFEST_BYTES, text_sha256,
};
pub mod wheel_planner;
