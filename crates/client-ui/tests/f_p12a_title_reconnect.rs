use oteryn_client_runtime::character_info_panel::{
    CharacterInfoOperation, CharacterTitle, PageRequest,
};
use oteryn_client_ui::character_info::{Panel, TitleFilter, apply_title_reply, title_rows};

#[test]
fn reconnect_title_reply_replaces_revoked_ownership_and_clears_selection()
-> Result<(), Box<dyn std::error::Error>> {
    // Command 113 self-query reply body: summary, empty death and PvP history, then
    // [earned count, earned IDs..., selected ID]. Globetrotter (3) was revoked
    // between the two replies. Adept Armorer (1) remains owned.
    let mut before = [0; 73];
    before[69..].copy_from_slice(&[2, 1, 3, 3]);
    let mut after = [0; 72];
    after[69..].copy_from_slice(&[1, 1, 0]);
    let query = CharacterInfoOperation::QuerySelf(PageRequest::new(0, 50).ok_or("page")?);
    let mut panel = Panel {
        title_filter: TitleFilter::Earned,
        ..Panel::default()
    };

    assert!(apply_title_reply(&mut panel, query, &before));
    let rows = title_rows(&panel);
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter()
            .any(|row| row.title == CharacterTitle::Globetrotter && row.selected)
    );

    assert!(apply_title_reply(&mut panel, query, &after));
    let rows = title_rows(&panel);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].title, CharacterTitle::AdeptArmorer);
    assert!(rows[0].earned);
    assert!(!rows[0].selected);
    assert_eq!(panel.own_titles.ok_or("self title state")?.selected, None);
    Ok(())
}
