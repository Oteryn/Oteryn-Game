//! Public acquisition sources from the admitted generation's already-qualified loot tables.
use super::*;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::inspection::sources::{
    contains, project_sources,
};

pub(super) async fn query(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    reference: u32,
    after: u32,
) -> Option<Reply> {
    oteryn_gameplay_dispatch_items::gameplay_transport::inspection::sources::query(
        &owner.items(),
        reference,
        after,
    )
    .await
}
