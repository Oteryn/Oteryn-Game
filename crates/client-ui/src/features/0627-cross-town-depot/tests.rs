use super::super::DepotAction;
use super::{DepotIntent, DepotPanel, Intent, uses_cross_town};

#[test]
fn routes_only_an_explicit_negotiated_town() {
    let mut panel = DepotPanel::default();
    let town = Intent::BrowseTown(Some(7));
    let remote = DepotIntent {
        town: Some(7),
        box_number: 1,
        page: 0,
        action: DepotAction::Browse,
    };
    assert!(!uses_cross_town(&panel, town, remote));
    panel.cross_town_selected = true;
    assert!(uses_cross_town(&panel, town, remote));

    let next = Intent::Browse {
        box_number: 1,
        page: 1,
    };
    let next_page = DepotIntent { page: 1, ..remote };
    assert!(!uses_cross_town(&panel, next, next_page));
    panel.cross_town_active = true;
    assert!(uses_cross_town(&panel, next, next_page));
    assert!(!uses_cross_town(
        &panel,
        Intent::BrowseLocal,
        DepotIntent {
            town: None,
            ..remote
        },
    ));
    panel.cross_town_selected = false;
    assert!(!uses_cross_town(&panel, next, next_page));
}
