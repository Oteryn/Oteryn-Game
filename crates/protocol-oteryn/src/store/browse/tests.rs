use super::*;
#[test]
fn store_browse_round_trip_rejects_bad_sort_and_truncated_pages()
-> Result<(), Box<dyn std::error::Error>> {
    let q = Query {
        category: "featured".into(),
        search: "sword".into(),
        sort: 3,
        cursor: String::new(),
    };
    assert_eq!(
        Query::decode(&q.encode().map_err(|e| format!("{e:?}"))?).map_err(|e| format!("{e:?}"))?,
        q
    );
    assert_eq!(
        Query::decode(&q.encode_legacy().map_err(|e| format!("{e:?}"))?)
            .map_err(|e| format!("{e:?}"))?,
        q
    );
    assert!(Query { sort: 9, ..q }.encode().is_err());
    let p = Page {
        categories: vec![Category {
            key: "featured".into(),
            parent: String::new(),
            title: "Home".into(),
        }],
        products: vec![],
        next: String::new(),
        total: 0,
        transferable: 0,
        transferable_known: false,
    };
    let b = p.encode().map_err(|e| format!("{e:?}"))?;
    assert_eq!(Page::decode(&b).map_err(|e| format!("{e:?}"))?, p);
    assert!(Page::decode(&b[..b.len() - 1]).is_err());
    Ok(())
}

#[test]
fn product_details_preserve_the_quote_and_validate_the_coin_gap() -> Result<(), StoreWireError> {
    let mut page = Page {
        categories: vec![Category {
            key: "items".into(),
            parent: String::new(),
            title: "Items".into(),
        }],
        products: vec![Product {
            category: "items".into(),
            revision: "rev".into(),
            artwork: Artwork::default(),
            offer: StoreOffer {
                offer_key: "store:example".into(),
                title: "Example".into(),
                price: 70,
                currency: "TIBIA_COIN".into(),
            },
            details: Some(ProductDetails {
                description: "Delivers one item.".into(),
                restrictions: vec!["Limit per character: 1".into()],
                coin_shortfall: 20,
            }),
        }],
        next: String::new(),
        total: 50,
        transferable: 0,
        transferable_known: false,
    };
    let bytes = page.encode()?;
    assert!(bytes.starts_with(b"SBR2"));
    assert_eq!(Page::decode(&bytes)?, page);
    assert!(Page::decode(&bytes[..bytes.len() - 1]).is_err());
    page.total = 70;
    assert!(page.encode().is_err());
    page.products[0].details = None;
    let legacy = page.encode()?;
    assert!(legacy.starts_with(b"SBR1"));
    assert_eq!(Page::decode(&legacy)?, page);
    Ok(())
}

#[test]
fn store_banner_codec_preserves_cycle_and_rejects_untrusted_asset_paths()
-> Result<(), StoreWireError> {
    let banners = Banners {
        delay_seconds: 10,
        images: vec![
            "home/banner_armouredarcher.png".into(),
            "home/banner_podiumoftenacity.png".into(),
        ],
    };
    let mut encoded = banners.encode()?;
    assert_eq!(Banners::decode(&encoded)?, banners);
    for end in 0..encoded.len() {
        assert!(Banners::decode(&encoded[..end]).is_err());
    }
    encoded.push(0);
    assert!(Banners::decode(&encoded).is_err());
    for invalid in [
        "home/../start.png",
        "https://example.org/image.png",
        "home/banner.webp",
    ] {
        assert!(
            Banners {
                delay_seconds: 10,
                images: vec![invalid.into()]
            }
            .encode()
            .is_err()
        );
    }
    Ok(())
}
