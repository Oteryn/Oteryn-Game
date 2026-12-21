use super::{DepotIntent, DepotPanel, Intent};

/// An explicit negotiated town selection also applies to subsequent requests in that town.
pub fn uses_cross_town(panel: &DepotPanel, input: Intent, command: DepotIntent) -> bool {
    panel.cross_town_selected
        && command.town.is_some()
        && (matches!(input, Intent::BrowseTown(_)) || panel.cross_town_active)
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
