//! The live Workshop catalogue is independent of the character's revealed gems.
//! Only Query308 uses these rows; stored grades and mutation receipts stay sparse.

use oteryn_gameplay_progression::atelier::{AtelierState, FragmentKind};
use oteryn_gameplay_progression::wheel::base_vocation;
use oteryn_gameplay_progression::wheel_gem_data::WheelGemData;
use oteryn_protocol_oteryn::atelier::{GradeView, MAX_GRADE_ENTRIES};
use std::collections::BTreeSet;

pub fn grades_for_query(state: &AtelierState) -> Option<Vec<GradeView>> {
    let data = WheelGemData::embedded().ok()?;
    let family = &data.gems()["vocations"][base_vocation(&state.vocation)?];
    let mut compatible = BTreeSet::new();
    for (kind, field) in [
        (FragmentKind::Basic, "basic_mods_position_1"),
        (FragmentKind::Basic, "basic_mods_position_2"),
        (FragmentKind::Supreme, "supreme_mods"),
    ] {
        let choices = family[field].as_array()?;
        if choices.is_empty() || choices.len() > MAX_GRADE_ENTRIES {
            return None;
        }
        for choice in choices {
            compatible.insert((kind, u16::try_from(choice.as_u64()?).ok()?));
            if compatible.len() > MAX_GRADE_ENTRIES {
                return None;
            }
        }
    }
    compatible
        .into_iter()
        .map(|(kind, mod_id)| {
            let grade = state.grades.get(&(kind, mod_id)).copied().unwrap_or(0);
            (grade <= 3).then_some(GradeView {
                kind: u8::from(kind == FragmentKind::Supreme),
                mod_id,
                grade,
            })
        })
        .collect()
}
