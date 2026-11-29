use std::num::NonZeroU32;

/// Separator used by the server's legacy text projection, also embedded in the drop page.
pub const LOOT_HEADER: &str = "Loot (base content chances, before session modifiers):\r\n";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DropRow {
    pub label: String,
    pub definition: Option<NonZeroU32>,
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
