//! Physical consumers of fixed source cues; no parallel map or creature store.

use crate::content::QualifiedPublishedWorldContext;
use crate::foundation::MovementLocalPosition;
use oteryn_gameplay_encounter_rules::raid::source_claustrophobic::Position;

pub fn physical_position(
    context: &QualifiedPublishedWorldContext,
    at: Position,
) -> Option<MovementLocalPosition> {
    context
        .source_frame()
        .physical_position([at.x, at.y, i32::from(at.floor)])
        .map(|(x, y, floor)| MovementLocalPosition { x, y, floor })
}
