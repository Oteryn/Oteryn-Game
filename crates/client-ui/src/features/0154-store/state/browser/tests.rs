use super::*;
#[test]
fn empty_server_store_page_clears_the_previously_selected_purchase_quote()
-> Result<(), Box<dyn std::error::Error>> {
    let mut panel = StorePanel {
        selected: true,
        catalogue: Some(store::StoreCataloguePage {
            catalog_revision: "old".into(),
            offers: vec![],
            next_page_cursor: String::new(),
            total_coins: 1,
            transferable_coins: 0,
        }),
        ..Default::default()
    };
    assert!(browse(&mut panel, "featured", "no matches", 0, 0).is_some());
    let page = b::Page {
        categories: vec![b::Category {
            key: "featured".into(),
            parent: String::new(),
            title: "Home".into(),
        }],
        products: vec![],
        next: String::new(),
        total: 1,
        transferable: 0,
        transferable_known: false,
    };
    apply_browse(
        &mut panel,
        &ServerMechanicResponse {
            command_id: 1,
            status: CommandStatus::Accepted,
            server_sequence: 1,
            payload: page.encode().map_err(|e| format!("{e:?}"))?,
        },
    );
    assert!(panel.catalogue.is_none());
    assert!(!panel.pending);
    assert!(!select_product(&mut panel, 0));
    Ok(())
}

#[test]
fn store_home_shows_banner_failure_alongside_recent_offers_failure() {
    for (status, expected) in [
        (
            CommandStatus::Rejected,
            "The server refused the Store banners request",
        ),
        (CommandStatus::Accepted, "Invalid Store banners reply"),
    ] {
        let mut panel = StorePanel {
            selected: true,
            home_supported: true,
            ..Default::default()
        };
        assert!(super::super::home(&mut panel).is_some());

        super::super::apply_result(
            &mut panel,
            &ServerMechanicResponse {
                command_id: 1,
                status: CommandStatus::Rejected,
                server_sequence: 1,
                payload: Vec::new(),
            },
        );
        assert!(panel.pending && panel.home_banners_pending);
        let recent_feedback = panel.feedback.clone().unwrap_or_default();
        assert!(!recent_feedback.is_empty());

        super::super::apply_result(
            &mut panel,
            &ServerMechanicResponse {
                command_id: 2,
                status,
                server_sequence: 2,
                payload: Vec::new(),
            },
        );

        let text = super::super::panel_text(&panel);
        assert!(text.contains(&recent_feedback), "{text}");
        assert!(text.contains(expected), "{text}");
        assert!(!panel.pending && !panel.home_banners_pending);
        assert!(panel.home_banners.is_none());
    }
}

#[test]
fn cyclo5_store_refused_home_entry_uses_recent() -> Result<(), Box<dyn std::error::Error>> {
    let mut panel = StorePanel {
        selected: true,
        home_supported: true,
        ..Default::default()
    };
    let page = b::Page {
        categories: vec![],
        products: vec![],
        next: String::new(),
        total: 0,
        transferable: 0,
        transferable_known: false,
    };
    assert!(browse(&mut panel, "cosmetics", "outfit", 1, 0).is_some());
    apply_browse(
        &mut panel,
        &ServerMechanicResponse {
            command_id: 1,
            status: CommandStatus::Accepted,
            server_sequence: 1,
            payload: page.encode().map_err(|error| format!("{error:?}"))?,
        },
    );
    let home = super::super::home(&mut panel).ok_or("Home request")?;
    assert_eq!(home[0].command_type, b::COMMAND_TYPE_RECENT);
    for command_id in 2..=3 {
        super::super::apply_result(
            &mut panel,
            &ServerMechanicResponse {
                command_id,
                status: CommandStatus::Rejected,
                server_sequence: command_id,
                payload: Vec::new(),
            },
        );
    }
    assert!(panel.browser.recent);
    assert!(panel.browser.page.is_none());
    assert_eq!(
        (
            panel.browser.category.as_str(),
            panel.browse_search_draft(),
            panel.browser.sort
        ),
        ("featured", "", 0)
    );
    Ok(())
}
