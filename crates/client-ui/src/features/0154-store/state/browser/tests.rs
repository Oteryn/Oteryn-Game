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

fn page_reply(offer_key: &str, next: &str) -> Result<ServerMechanicResponse, String> {
    let page = b::Page {
        categories: vec![b::Category {
            key: "featured".into(),
            parent: String::new(),
            title: "Home".into(),
        }],
        products: vec![b::Product {
            details: None,
            category: "featured".into(),
            revision: "r1".into(),
            offer: store::StoreOffer {
                offer_key: offer_key.into(),
                title: offer_key.into(),
                price: 10,
                currency: "coins".into(),
            },
            artwork: b::Artwork::default(),
        }],
        next: next.into(),
        total: 100,
        transferable: 0,
        transferable_known: false,
    };
    Ok(ServerMechanicResponse {
        command_id: 1,
        status: CommandStatus::Accepted,
        server_sequence: 1,
        payload: page.encode().map_err(|error| format!("{error:?}"))?,
    })
}

#[test]
fn paging_after_an_abandoned_search_shows_the_next_page() -> Result<(), Box<dyn std::error::Error>>
{
    let mut panel = StorePanel {
        selected: true,
        ..Default::default()
    };
    assert!(browse(&mut panel, "featured", "", 0, 0).is_some());
    super::super::apply_result(&mut panel, &page_reply("first", "next")?);
    assert!(browse(&mut panel, "featured", "sword", 0, 0).is_some());
    panel.abandon_browse();

    assert!(browse(&mut panel, "featured", "", 0, 1).is_some());
    super::super::apply_result(&mut panel, &page_reply("second", "")?);
    assert_eq!(panel.browser.search, "");
    assert_eq!(quoted_offer(&panel).as_deref(), Some("second"));
    assert!(!panel.balance_refresh);
    Ok(())
}

#[test]
fn a_background_reload_keeps_the_entered_name_of_the_same_offer()
-> Result<(), Box<dyn std::error::Error>> {
    let entered = Some(("Alice".to_owned(), super::super::NameInputStatus::Valid));
    let mut panel = StorePanel {
        selected: true,
        ..Default::default()
    };
    assert!(browse(&mut panel, "featured", "", 0, 0).is_some());
    super::super::apply_result(&mut panel, &page_reply("rename", "")?);
    panel.name_input.clone_from(&entered);
    assert!(reload_page(&mut panel).is_some());
    super::super::apply_result(&mut panel, &page_reply("rename", "")?);
    assert_eq!(panel.name_input, entered);

    // The player's own browsing still starts with an empty name.
    assert!(browse(&mut panel, "featured", "", 0, 0).is_some());
    super::super::apply_result(&mut panel, &page_reply("rename", "")?);
    assert_eq!(panel.name_input, None);
    Ok(())
}
