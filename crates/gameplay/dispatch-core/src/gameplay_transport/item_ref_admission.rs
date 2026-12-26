//! Core part of `gameplay_transport::item_ref_admission`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::content::ActiveGeneration;
use crate::content::item_ref::ItemDefinitionIndex;
use crate::foundation::ChannelRuntimeV1;

/// The non-empty Item definition index of the active generation, if it pins one.
pub fn item_index(generation: Option<&ActiveGeneration>) -> Option<&ItemDefinitionIndex> {
    generation?
        .native_gameplay()?
        .item_index()
        .map(|index| &**index)
        .filter(|index| !index.is_empty())
}

/// The Item definition index of `admission`'s generation while the Channel content pin is that
/// same generation; `None` otherwise, and then no item is named at all.
pub fn pinned_index<'g>(
    runtime: &ChannelRuntimeV1,
    generation: Option<&'g ActiveGeneration>,
) -> Option<&'g ItemDefinitionIndex> {
    let generation = generation?;
    let index = item_index(Some(generation))?;
    (runtime.content_pin().server_artifact_digest()
        == generation.identity().server_artifact_digest())
    .then_some(index)
}

pub fn native_item_appearance(
    native: &crate::content::native_gameplay::NativeGameplayState,
    key: &str,
    revision: &str,
) -> Option<std::num::NonZeroU16> {
    let policy = native.item_policy(key, revision)?;
    if policy.source_digest() != native.source_digest() {
        return None;
    }
    // Native policy qualification proves the source binding, including aliases.
    // A generation-local ordinal is never interpreted as an appearance number.
    let id = policy
        .record()
        .production_binding
        .external_id
        .parse::<u16>()
        .ok()?;
    std::num::NonZeroU16::new(id)
}
