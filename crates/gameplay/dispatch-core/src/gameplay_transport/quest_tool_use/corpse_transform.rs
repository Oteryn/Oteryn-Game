//! Core part of `gameplay_transport::quest_tool_use::corpse_transform`, moved unchanged from `oteryn-gameplay-dispatch`.

use oteryn_gameplay_foundation::foundation::condition::ConditionProvenance;
use oteryn_gameplay_foundation::foundation::condition::ConditionSourceKind;

pub const SOURCE: &str = "environment:quest-corpse";

pub const DEFINITION: &str = "environment.quest-corpse-energy";

pub fn is_corpse_damage(provenance: &ConditionProvenance<String>) -> bool {
    provenance.source_kind == ConditionSourceKind::Field
        && provenance.source.as_deref() == Some(SOURCE)
        && provenance.definition_key == DEFINITION
        && provenance.lineage.is_none()
}
