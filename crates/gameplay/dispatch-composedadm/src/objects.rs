use oteryn_gameplay_content::content;

/// USE-WIRE-V1 reach (#162 5868482467): same floor, Chebyshev distance <=1 from any of the
/// target's own collision cells, no line-of-sight check. A pure function so it is directly
/// unit-testable independent of any Channel runtime: the qualified native entry room is too
/// small (#935/#937: every accepted walkable cell is already within one step of the door) to
/// exercise a genuine TOO_FAR case through real movement.
pub fn use_object_reachable(
    actor_x: i32,
    actor_y: i32,
    actor_floor: i32,
    target_cells: &std::collections::BTreeSet<content::LogicalCell>,
) -> bool {
    target_cells.iter().any(|cell| {
        oteryn_gameplay_items::reach::within_reach(
            (actor_x, actor_y, actor_floor),
            (cell.x, cell.y, cell.z),
        )
    })
}

/// C2 routing: the chest placement of `chest` that `placement` names, if any. The client
/// names only the placement; the chest, its claim and its reward come from Content.
pub fn chest_target<'c>(
    chest: &'c content::CanonicalReferencePlayableContent,
    placement: &[u8],
) -> Option<&'c content::PlacementRef> {
    chest
        .placements
        .iter()
        .find(|candidate| candidate.key.as_str().as_bytes() == placement)
}
