use std::num::NonZeroU32;

/// Separator used by the server's legacy text projection, also embedded in the drop page.
pub const LOOT_HEADER: &str = "Loot (base content chances, before session modifiers):\r\n";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DropRow {
    pub label: String,
    pub definition: Option<NonZeroU32>,
}

/// What a loot line says: `Gold coin: 1-2, 10000 ppm`, two spaces deeper per container.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Loot<'a> {
    pub depth: usize,
    pub name: &'a str,
    pub counts: (u32, u32),
    /// Parts per million; `None` for one pick of a table.
    pub chance: Option<u32>,
}

impl DropRow {
    /// `None` for a line that names no item, such as "No loot entries".
    pub fn loot(&self) -> Option<Loot<'_>> {
        let line = self.label.trim_start_matches(' ');
        let depth = (self.label.len() - line.len()) / 2;
        let (name, amounts) = line.rsplit_once(": ")?;
        let (counts, chance) = amounts.split_once(", ")?;
        let (least, most) = counts.split_once('-')?;
        Some(Loot {
            depth,
            name,
            counts: (least.parse().ok()?, most.parse().ok()?),
            chance: chance
                .split_once(" ppm")
                .and_then(|(chance, _)| chance.parse().ok()),
        })
    }
}

/// The loot lines of a detail text without references, for a session that has none.
pub fn text_rows(detail: &str) -> Vec<DropRow> {
    detail
        .split_once(LOOT_HEADER)
        .map(|(_, lines)| lines)
        .unwrap_or_default()
        .lines()
        .map(|label| DropRow {
            label: label.to_owned(),
            definition: None,
        })
        .collect()
}

/// Join the protocol's positional references to the server's loot text.
pub fn drop_rows(detail: &str, references: Vec<Option<NonZeroU32>>) -> Option<Vec<DropRow>> {
    if references.is_empty() {
        return Some(Vec::new());
    }
    let (_, lines) = detail.split_once(LOOT_HEADER)?;
    if lines.lines().count() != references.len() {
        return None;
    }
    Some(
        lines
            .lines()
            .zip(references)
            .map(|(label, definition)| DropRow {
                label: label.to_owned(),
                definition,
            })
            .collect(),
    )
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
