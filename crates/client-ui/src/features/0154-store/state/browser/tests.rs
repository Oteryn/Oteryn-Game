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
fn blessings_store_keeps_transferable_balance_unknown() -> Result<(), Box<dyn std::error::Error>> {
    let mut panel = StorePanel {
        selected: true,
        ..Default::default()
    };
    let request = open_blessings(&mut panel).ok_or("blessings request")?;
    // Replay the balance reply for the protocol selected by the shortcut.
    let payload = match request.command_type {
        store::COMMAND_TYPE_STORE_CATALOGUE_PAGE => {
            store::encode_catalogue_page(&store::StoreCataloguePage {
                catalog_revision: "blessings-revision".into(),
                offers: vec![],
                next_page_cursor: String::new(),
                total_coins: 100,
                transferable_coins: 100,
            })
        }
        b::COMMAND_TYPE => b::Page {
            categories: vec![],
            products: vec![],
            next: String::new(),
            total: 100,
            transferable: 0,
            transferable_known: false,
        }
        .encode(),
        _ => return Err("unexpected blessings command".into()),
    }
    .map_err(|error| format!("{error:?}"))?;
    super::super::protocol::apply_result(
        &mut panel,
        &ServerMechanicResponse {
            command_id: 1,
            status: CommandStatus::Accepted,
            server_sequence: 1,
            payload,
        },
    );
    let page = panel.browser.page.ok_or("blessings balance missing")?;
    assert_eq!(page.total, 100);
    assert!(
        !page.transferable_known,
        "Platform supplied no transferable split"
    );
    assert_eq!(page.transferable, 0);
    Ok(())
}
