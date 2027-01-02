//! Core part of `gameplay_transport::weapon_proficiency::shaping`, moved unchanged from `oteryn-gameplay-dispatch`.

use oteryn_gameplay_content::content::ImportedProficiencyShaping;
use oteryn_gameplay_content::content::ImportedShapingEntry;
use oteryn_gameplay_content::content::ImportedShapingUnit;
use oteryn_gameplay_content::content::ProjectV2ExactRatio;
use oteryn_gameplay_content::content::import_committed_proficiency_shaping;
use oteryn_gameplay_content::content::import_retired_proficiency_shaping_r1;
use oteryn_gameplay_domain::domain::weapon_proficiency::ProficiencyModifiedPerk;
use std::sync::Arc;
use std::sync::OnceLock;

/// The committed shaping values, imported once per process.
pub fn committed() -> Option<&'static Arc<ImportedProficiencyShaping>> {
    static SHAPING: OnceLock<Option<Arc<ImportedProficiencyShaping>>> = OnceLock::new();
    SHAPING
        .get_or_init(|| import_committed_proficiency_shaping().ok().map(Arc::new))
        .as_ref()
}

pub fn retired_r1() -> Option<&'static Arc<ImportedProficiencyShaping>> {
    static SHAPING: OnceLock<Option<Arc<ImportedProficiencyShaping>>> = OnceLock::new();
    SHAPING
        .get_or_init(|| import_retired_proficiency_shaping_r1().ok().map(Arc::new))
        .as_ref()
}

/// Resolve the retained pool pinned by a stored modification.
pub fn stored_pool(
    row: &ProficiencyModifiedPerk,
    definition_key: &str,
) -> Option<&'static [ImportedShapingEntry]> {
    let shaping = match row.shaping_revision.as_str() {
        "shaping-r1" => retired_r1()?,
        _ => committed()?,
    };
    let rest = definition_key.strip_prefix("oteryn:proficiency.")?;
    if row.shaping_key != format!("oteryn:proficiency-shaping.{rest}")
        || row.shaping_revision != shaping.revision
    {
        return None;
    }
    shaping
        .pools
        .get(shaping.definition_vocations.get(definition_key)?)
        .map(Vec::as_slice)
}

/// PROF-EFFECT-0 value of a stored modification row.
pub fn modified_value(
    row: &ProficiencyModifiedPerk,
    definition_key: &str,
) -> Option<(&'static str, ImportedShapingUnit, ProjectV2ExactRatio)> {
    let entry = stored_pool(row, definition_key)?.get(usize::from(row.entry_index))?;
    let value = *entry.rank_values.get(usize::from(row.rank))?;
    Some((entry.identity.as_str(), entry.unit, value))
}
