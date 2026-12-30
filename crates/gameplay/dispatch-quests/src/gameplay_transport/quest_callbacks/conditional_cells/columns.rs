//! Take one complete column-major snapshot for the decision and revision fence.
use super::{BOARD, BundleMap, Cell, UseDisposition, read_cells};

pub(super) struct Move {
    pub cells: Vec<Cell>,
    pub after: Vec<u16>,
    pub solved: bool,
}

pub(super) fn plan(map: &BundleMap, index: usize) -> Result<Move, UseDisposition> {
    let width = BOARD.width();
    let positions = (0..width).flat_map(|x| {
        (1..=width).map(move |y| BOARD.cell(x, y).map(|p| (p, [BOARD.plain, BOARD.marked])))
    });
    let cells = read_cells(map, positions).ok_or(UseDisposition::Rejected)?;
    let mut rows = Vec::with_capacity(width);
    for column in cells.chunks_exact(width) {
        let mut marks = column
            .iter()
            .enumerate()
            .filter(|(_, cell)| cell.2.appearance_id == BOARD.marked);
        rows.push(marks.next().ok_or(UseDisposition::Rejected)?.0);
        if marks.next().is_some() {
            return Err(UseDisposition::Rejected);
        }
    }
    let solved = BOARD
        .pull(index, &mut rows)
        .ok_or(UseDisposition::Rejected)?;
    let after = rows
        .into_iter()
        .flat_map(|mark| {
            (0..width).map(move |y| if y == mark { BOARD.marked } else { BOARD.plain })
        })
        .collect();
    Ok(Move {
        cells,
        after,
        solved,
    })
}
