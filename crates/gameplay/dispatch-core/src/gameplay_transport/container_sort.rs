//! Core part of `gameplay_transport::container_sort`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::item_ref_admission::NativeItemWeights;
use crate::durability::item_loop_move::container_sort::ContainerSortContent;
use crate::durability::item_mint::TypedDefinitionRef;

impl ContainerSortContent for NativeItemWeights<'_> {
    fn default_charges(&self, definition: &TypedDefinitionRef) -> Option<i64> {
        use crate::content::ReferenceItemField::Known;
        let policy = self
            .0
            .item_policy(&definition.production_key, &definition.revision_ref)?;
        let Known(charges) = &policy.record().semantics.charges else {
            return None;
        };
        let Known(count) = &charges.count else {
            return None;
        };
        Some(i64::from(*count))
    }

    fn sort_name(&self, definition: &TypedDefinitionRef) -> Option<String> {
        use crate::content::ReferenceItemField::Known;
        let policy = self
            .0
            .item_policy(&definition.production_key, &definition.revision_ref)?;
        let Known(presentation) = &policy.record().semantics.presentation else {
            return None;
        };
        let Known(name) = &presentation.name else {
            return None;
        };
        Some(name.clone())
    }
}
