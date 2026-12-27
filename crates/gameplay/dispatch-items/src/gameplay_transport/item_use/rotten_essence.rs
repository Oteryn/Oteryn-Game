//! Crystal rottenEssences.lua:1-28, composed through the existing Quest cursor.

use crate::gameplay_transport::item_use::UseSource;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
use sha2::{Digest, Sha256};

pub fn binding(source: &UseSource) -> Option<[u8; 32]> {
    let mut hash = Sha256::new();
    hash.update(b"oteryn:rotten-essence-use:v1\0");
    match source {
        UseSource::Handle(ItemKey::Instance(item)) => {
            hash.update([1]);
            hash.update(item);
        }
        UseSource::Definition(definition) => {
            hash.update([2]);
            hash.update(definition.get().to_be_bytes());
        }
        _ => return None,
    }
    Some(hash.finalize().into())
}
