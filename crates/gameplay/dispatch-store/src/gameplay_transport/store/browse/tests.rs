use super::*;
#[test]
fn store_browser_filters_sorts_before_paging_and_binds_cursor_to_query()
-> Result<(), Box<dyn std::error::Error>> {
    let products: Vec<_> = (0u32..70)
        .map(|n| Product {
            details: None,
            category: "consumables.exercise-weapons".into(),
            revision: "catalogue-1".into(),
            offer: wire::StoreOffer {
                offer_key: format!("store:item-{n:03}"),
                title: format!("Sword {n:03}"),
                price: 100 - u64::from(n),
                currency: "COINS".into(),
            },
            artwork: Artwork {
                kind: 1,
                looks: [3031; 2],
            },
        })
        .collect();
    let q = Query {
        category: "consumables".into(),
        search: "Sword".into(),
        sort: 3,
        cursor: String::new(),
    };
    let first = project(products.clone(), &q, &BTreeMap::new()).ok_or("first")?;
    assert_eq!(first.products.len(), 32);
    assert_eq!(first.products[0].offer.price, 31);
    assert!(
        first
            .categories
            .iter()
            .any(|c| c.key == "consumables.exercise-weapons" && c.parent == "consumables")
    );
    let next = Query {
        cursor: first.next.clone(),
        ..q.clone()
    };
    let second = project(products.clone(), &next, &BTreeMap::new()).ok_or("second")?;
    assert_eq!(second.products[0].offer.price, 63);
    assert!(
        project(
            products.clone(),
            &Query {
                search: "Axe".into(),
                ..next
            },
            &BTreeMap::new()
        )
        .is_none()
    );
    let ranks = BTreeMap::from([("store:item-000".into(), 2)]);
    let popular = project(products, &Query { sort: 0, ..q }, &ranks).ok_or("popular")?;
    assert_eq!(popular.products[0].offer.offer_key, "store:item-000");
    assert_eq!(popular.products[0].revision, "catalogue-1");
    Ok(())
}
#[test]
fn store_browser_resolves_every_admitted_item_from_active_content()
-> Result<(), Box<dyn std::error::Error>> {
    let mut world_id = [0x42; 16];
    world_id[6] = 0x70;
    world_id[8] = 0x80;
    let world = crate::foundation::WorldId::decode(&world_id).map_err(|e| format!("{e:?}"))?;
    let (controller, ..) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
    let active = controller.active().ok_or("active")?;
    let native = active.native_gameplay().ok_or("native")?;
    let catalogue = CATALOGUE.as_ref().ok_or("catalogue")?;
    for offer in catalogue.entries() {
        let info = details(catalogue, offer, 0);
        assert_eq!(info.coin_shortfall, offer.price_coins);
        assert!(!info.description.is_empty());
        assert_eq!(
            details(catalogue, offer, offer.price_coins).coin_shortfall,
            0
        );
        if offer.eligibility.reject_if_unlock_owned.is_some() {
            assert!(
                info.restrictions
                    .iter()
                    .any(|tag| tag.contains("already unlocked"))
            );
        }
        let art = artwork(native, catalogue, offer)
            .ok_or_else(|| format!("unresolved artwork {}", offer.key))?;
        if matches!(offer.delivery, rules::DeliveryKind::Item { .. }) {
            assert_eq!(art.kind, 1, "{}", offer.key);
        }
    }
    Ok(())
}

#[test]
fn store_recent_only_matches_donor_marked_mount_bindings() {
    for key in [
        "oteryn:content.mount.corpsefire_skull",
        "oteryn:content.mount.doom_skull",
    ] {
        assert!(recently_added(Some(&(3, key.into()))));
        assert!(!recently_added(Some(&(2, key.into()))));
    }
    assert!(!recently_added(Some(&(
        3,
        "oteryn:content.mount.magma_skull".into()
    ))));
    assert!(!recently_added(None));
}

#[test]
fn browse_distinguishes_committed_unlocks_from_conditional_restrictions() {
    use crate::durability::store::StoreBrowseUnlocks;
    let owned = StoreBrowseUnlocks {
        charm_expansion: true,
        permanent_prey_slot: true,
        cosmetics: vec!["outfit-a".into()],
        ..Default::default()
    };
    let reason = |unlock, key| disabled_reason(StorePurchaseMode::Enabled, unlock, key, &owned);
    assert_eq!(reason(None, "item"), None);
    assert_eq!(reason(Some(catalogue::PREY_EXPANSION_UNLOCK), "prey"), None);
    assert_eq!(reason(Some("mount"), "mount-b"), None);
    for (unlock, key) in [
        (catalogue::CHARM_EXPANSION_UNLOCK, "charm"),
        (catalogue::PERMANENT_PREY_SLOT_UNLOCK, "slot"),
        ("outfit", "outfit-a"),
    ] {
        assert_eq!(
            reason(Some(unlock), key),
            Some("Unavailable: already unlocked.")
        );
    }
    assert_eq!(
        disabled_reason(
            StorePurchaseMode::DisabledRestoredBackup,
            None,
            "item",
            &owned
        ),
        Some("Purchases disabled after a backup restore.")
    );
}
