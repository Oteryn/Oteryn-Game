use oteryn_client_runtime::character_info_panel::{
    CharacterInfoOperation, CharacterTitle, PageRequest,
};
use oteryn_client_ui::character_info::{Panel, TitleFilter, apply_title_reply, title_rows};

#[test]
fn reconnect_title_reply_replaces_revoked_ownership_and_clears_selection()
-> Result<(), Box<dyn std::error::Error>> {
    // Command 113 QuerySelf reply bodies captured from dispatch with PostgreSQL
    // before and after a same-session reconnect that revokes Globetrotter (3).
    let before = [
        0, 50, 0, 0, 0, 0, 0, 0, 0, 232, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4, 1, 3, 6, 42, 3,
    ];
    let after = [
        0, 50, 0, 0, 0, 0, 0, 0, 0, 232, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 3, 1, 6, 42, 0,
    ];
    let query = CharacterInfoOperation::QuerySelf(PageRequest::new(0, 1).ok_or("page")?);
    let mut panel = Panel {
        title_filter: TitleFilter::Earned,
        ..Panel::default()
    };

    assert!(apply_title_reply(&mut panel, query, &before));
    let rows = title_rows(&panel);
    assert_eq!(rows.len(), 4);
    assert!(
        rows.iter()
            .any(|row| row.title == CharacterTitle::Globetrotter && row.selected)
    );

    assert!(apply_title_reply(&mut panel, query, &after));
    let rows = title_rows(&panel);
    assert_eq!(rows.len(), 3);
    assert!(
        rows.iter()
            .all(|row| row.earned && !row.selected && row.title != CharacterTitle::Globetrotter)
    );
    let ownership = panel.own_titles.ok_or("self title state")?;
    assert_eq!(
        ownership
            .earned
            .iter()
            .map(|title| title.id())
            .collect::<Vec<_>>(),
        [1, 6, 42]
    );
    assert_eq!(ownership.selected, None);
    Ok(())
}
