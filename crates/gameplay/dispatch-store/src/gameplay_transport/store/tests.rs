#![allow(clippy::expect_used)]

use super::*;

#[test]
fn store_purchase_history_cursor_round_trips_and_rejects_malformed() {
    let id = [
        0x01, 0x8f, 0x2a, 0x10, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 0x09,
    ];
    let text = format_history_cursor(1_790_000_000_123, &id);
    assert_eq!(text, "1790000000123.018f2a10000070008000000000000009");
    assert_eq!(parse_history_cursor(&text), Some((1_790_000_000_123, id)));
    for bad in [
        "",
        "1.",
        ".018f2a10000070008000000000000009",
        "1.018f2a1000007000800000000000009",
        "1.018F2A10000070008000000000000009",
        "+1.018f2a10000070008000000000000009",
        "18446744073709551616.018f2a10000070008000000000000009",
        "1.018f2a10000070008000000000000009x",
    ] {
        assert_eq!(parse_history_cursor(bad), None, "{bad}");
    }
}

#[test]
fn store_purchase_history_capability_is_offered_only_with_store() {
    const BASE:
        &[oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::OfferedCapability] = &[];
    assert!(
        !with_store_offer(BASE, false)
            .iter()
            .any(|capability| capability.id == wire::CAPABILITY_STORE_PURCHASE_HISTORY_V1)
    );
    let row = with_store_offer(BASE, true)
        .iter()
        .find(|capability| capability.id == wire::CAPABILITY_STORE_PURCHASE_HISTORY_V1)
        .expect("285 offered");
    assert_eq!(row.requires, &[wire::CAPABILITY_STORE_V1]);
}

#[test]
fn store_catalogue_revision_is_canonical_sha256_and_changes_with_an_offer() {
    let bytes = include_bytes!("../../../../../../rulesets/economy/store/catalogue.json");
    let mut document: serde_json::Value = serde_json::from_slice(bytes).expect("catalogue JSON");
    document.sort_all_objects();
    let canonical = serde_json::to_vec(&document).expect("canonical catalogue");
    let catalogue = RuntimeCatalogue::from_json(bytes).expect("catalogue");
    let revision = catalogue.rules.revision();
    assert_eq!(revision.len(), 64);
    assert!(
        revision
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    );
    let expected: String = Sha256::digest(&canonical)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(revision, expected);
    assert_eq!(
        RuntimeCatalogue::from_json(&canonical)
            .expect("compact catalogue")
            .rules
            .revision(),
        revision
    );
    document["offers"][0]["price"] = serde_json::json!(26);
    let changed =
        RuntimeCatalogue::from_json(&serde_json::to_vec(&document).expect("changed JSON"))
            .expect("changed catalogue");
    assert_ne!(changed.rules.revision(), revision);
}

#[test]
fn hireling_store_catalogue_has_every_pinned_crystal_offer_and_keeps_item_revision() {
    let catalogue = HIRELING_CATALOGUE.as_ref().expect("hireling catalogue");
    assert_eq!(catalogue.rules.revision(), active_catalogue_revision());
    // Crystal201189f gamestore.lua:6303-6472, generated together from the donor.
    for (id, price) in [
        (25440, 150),
        (25438, 250),
        (25437, 120),
        (1001, 250),
        (1002, 900),
        (1003, 250),
        (1004, 250),
        (2001, 500),
        (2002, 500),
        (2003, 500),
        (2004, 500),
        (2005, 300),
        (2006, 900),
        (2007, 900),
        (2008, 900),
        (2009, 900),
    ] {
        let key = format!("store:hireling:{id}");
        assert_eq!(
            catalogue.rules.offer(&key).expect("offer").price_coins,
            price
        );
        assert_eq!(catalogue.hireling(&key).expect("metadata").source_id, id);
    }
    assert_eq!(
        catalogue
            .rules
            .offers_in_category("houses.hirelings", None, 32)
            .expect("page")
            .len(),
        7
    );
    assert_eq!(
        catalogue
            .rules
            .offers_in_category("houses.hireling-dresses", None, 32)
            .expect("page")
            .len(),
        9
    );
    assert_eq!(
        catalogue.item_revision("store:hireling:25440"),
        Some("definition-r1")
    );
    assert_eq!(
        CATALOGUE
            .as_ref()
            .expect("existing catalogue")
            .rules
            .revision(),
        active_catalogue_revision()
    );
}

#[test]
fn store_catalogue_admits_the_exercise_weapon_offers() {
    let catalogue = CATALOGUE.as_ref().expect("embedded catalogue");
    assert_eq!(catalogue.rules.revision(), active_catalogue_revision());
    let offer = catalogue
        .rules
        .offer("store:exercise-sword")
        .expect("offer");
    // Canary 52550d5e consumables_exercise_weapons.lua:118-121: 25 coins, item 28552.
    assert_eq!(offer.price_coins, 25);
    assert_eq!(
        offer.delivery,
        rules::DeliveryKind::Item {
            item_key: "oteryn:item.tibia.i28552".into(),
            count: 1
        }
    );
    assert_eq!(catalogue.title("store:exercise-sword"), "Exercise Sword");
    assert_eq!(
        catalogue.item_revision("store:exercise-sword"),
        Some("definition-r1")
    );
    let page = catalogue
        .rules
        .offers_in_category("consumables.exercise-weapons", None, 100)
        .expect("page");
    assert_eq!(page.len(), 24);
}

#[test]
fn entry_room_twist_of_fate_uses_character_service_delivery()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::content::{
        ContentActivationController, NativeEntryActivationIssuance, NodeBootQuiescence,
        activate_native_entry_room, qualify_native_entry_room,
    };
    use oteryn_protocol_oteryn::{GameSessionId, WorldId};

    let id = |tag| [1, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, tag];
    let world = WorldId::decode(&id(1))?;
    let room = qualify_native_entry_room(world)?;
    let mut activation = ContentActivationController::new();
    activate_native_entry_room(
        &mut activation,
        &NodeBootQuiescence::before_channel_runtime(),
        world,
        &NativeEntryActivationIssuance {
            world_id: world,
            activation_sequence: 1,
            server_artifact_digest: room.compiled().server_digest(),
            client_artifact_digest: room.compiled().client_digest(),
            frame_binding_digest: room.frame_binding().digest(),
        },
    )?;
    let generation = activation.active().expect("activated entry room");
    assert!(generation.native_gameplay().is_none());

    let game_session_id = GameSessionId::decode(&id(2))?;
    let offer_key = "store:blessing:twist_of_fate";
    let catalogue = BLESSING_CATALOGUE.as_ref().expect("blessing catalogue");
    let offer = catalogue
        .rules
        .offers_in_category(
            catalogue::BLESSING_CATEGORY,
            None,
            wire::MAX_STORE_PAGE_ENTRIES,
        )
        .expect("first blessing catalogue page")
        .into_iter()
        .find(|offer| offer.key == offer_key)
        .expect("Twist of Fate on the first page");
    let payload = wire::encode_purchase_request(&wire::StorePurchaseRequest {
        purchase_request_id: *game_session_id.as_bytes(),
        offer_key: offer.key.clone(),
        catalog_revision: catalogue.rules.revision().into(),
        price: offer.price_coins,
        currency: currency_text(offer.currency).into(),
        requested_name: None,
    })
    .expect("qualification request encodes");
    let (request, customization) =
        wire::decode_purchase_request_with_hireling(&payload).expect("dispatch decodes request");
    assert!(customization.is_none());
    let catalogue = catalogue_for_key(&request.offer_key).expect("dispatch selects catalogue");
    assert!(crate::content::store_cosmetics::offer(&request.offer_key).is_none());
    assert!(catalogue.hireling(&request.offer_key).is_none());
    let fresh_character = rules::CharacterStoreView::default();
    let quote = rules::build_quote(&catalogue.rules, &request.offer_key, &fresh_character)
        .expect("fresh character can quote Twist of Fate");
    assert_eq!(request.catalog_revision, quote.catalog_revision);
    assert_eq!(request.price, quote.price);
    assert_eq!(request.currency, currency_text(quote.currency));
    assert_eq!(
        platform_unit_kind(&request.catalog_revision, &request.offer_key),
        Some("SERVICE"),
        "Platform carries the character service as a SERVICE unit"
    );
    assert!(matches!(offer.delivery, rules::DeliveryKind::Unlock { .. }));

    let effects = rules::plan_delivery(
        &catalogue.rules,
        &rules::DeliveryIntent {
            operation_id: rules::OperationId(id(3)),
            account_id: crate::domain::AccountId::from_bytes(id(4))?,
            character_id: crate::domain::CharacterId::from_bytes(id(5))?,
            world_id: crate::domain::WorldId::from_bytes(*world.as_bytes())?,
            fulfilment_unit_id: uuid_text(&id(6)),
            offer_key: request.offer_key,
            catalog_revision: request.catalog_revision,
            quantity: 1,
        },
        &fresh_character,
    )
    .expect("delivery plan without native gameplay");
    let [rules::DeliveryEffect::GrantUnlock { unlock_key }] = effects.as_slice() else {
        return Err(format!("expected a character unlock, got {effects:?}").into());
    };
    assert_eq!(
        catalogue::blessing_storage_key(unlock_key),
        Some("oteryn:blessing.twist_of_fate")
    );
    Ok(())
}

#[test]
fn charm_expansion_store_offer_matches_crystal_and_is_one_per_character() {
    let catalogue = CATALOGUE.as_ref().expect("embedded catalogue");
    let offer = catalogue
        .rules
        .offer("store:charm-expansion")
        .expect("offer");
    // Crystal data/modules/scripts/gamestore/gamestore.lua:6554-6558.
    assert_eq!(
        (offer.price_coins, catalogue.title(&offer.key)),
        (450, "Charm Expansion")
    );
    assert_eq!(
        offer.delivery,
        rules::DeliveryKind::Unlock {
            unlock_key: "charm-expansion".into()
        }
    );
    assert_eq!(offer.eligibility.per_character_limit, Some(1));
    let mut character = rules::CharacterStoreView::default();
    character.owned_unlocks.insert("charm-expansion".into());
    assert_eq!(
        rules::build_quote(&catalogue.rules, &offer.key, &character),
        Err(rules::QuoteRefusal::UnlockAlreadyOwned)
    );
}

#[test]
fn store_catalogue_refuses_open_or_unpriced_documents() {
    let base = r#"{"schema":"OTERYN_STORE_RUNTIME_CATALOGUE/v1","source":{},
        "offers":[{"key":"k","category":"c","title":"t","price":PRICE,"currency":"CUR",
        "item":{"key":"i","revision":"r","charges":1},"source_line":1}]}"#;
    let document =
        |price: &str, currency: &str| base.replace("PRICE", price).replace("CUR", currency);
    assert!(RuntimeCatalogue::from_json(document("5", "TIBIA_COIN").as_bytes()).is_some());
    assert!(RuntimeCatalogue::from_json(document("0", "TIBIA_COIN").as_bytes()).is_none());
    assert!(RuntimeCatalogue::from_json(document("5", "GOLD").as_bytes()).is_none());
    let extra = document("5", "TIBIA_COIN").replace("\"source\":{}", "\"source\":{},\"x\":1");
    assert!(RuntimeCatalogue::from_json(extra.as_bytes()).is_none());
}

#[test]
fn store_uuid_text_round_trips_and_item_ids_are_v7() {
    let id = [
        0x01, 0x8f, 0x3a, 0x00, 0x00, 0x00, 0x70, 0x00, 0x80, 0, 0, 0, 0, 0, 0, 7,
    ];
    let text = uuid_text(&id);
    assert_eq!(text, "018f3a00-0000-7000-8000-000000000007");
    assert_eq!(uuid_bytes(&text), Some(id));
    assert_eq!(uuid_bytes("018f3a00000070008000000000000007"), None);
    let item = item_instance_id(&id);
    assert_eq!((item[6] >> 4, item[8] >> 6), (7, 0b10));
    assert_eq!(item, item_instance_id(&id));
    assert_ne!(item, item_instance_id(&[1; 16]));
}

#[test]
fn store_retained_answer_keeps_every_platform_result() {
    for (result, code) in [
        (
            PurchaseResult::StaleQuote,
            wire::StorePurchaseCode::StaleQuote,
        ),
        (
            PurchaseResult::OfferUnavailable,
            wire::StorePurchaseCode::OfferUnavailable,
        ),
        (
            PurchaseResult::PurchaseDisabled,
            wire::StorePurchaseCode::PurchaseDisabled,
        ),
        (
            PurchaseResult::InsufficientBalance,
            wire::StorePurchaseCode::InsufficientBalance,
        ),
        (
            PurchaseResult::AccountRestricted,
            wire::StorePurchaseCode::AccountRestricted,
        ),
        (
            PurchaseResult::Accepted {
                order_id: "o".into(),
                operation_ids: vec!["p".into()],
            },
            wire::StorePurchaseCode::Accepted,
        ),
    ] {
        let bytes = serde_json::to_vec(&RetainedAnswer::of(&result)).expect("encode");
        let answer: RetainedAnswer = serde_json::from_slice(&bytes).expect("decode");
        assert_eq!(answer.code(), Some(code));
    }
}

#[test]
fn prey_expansion_catalogue_hides_disabled_offers_and_rejects_missing_prices() {
    let embedded = include_bytes!("../../../../../../rulesets/economy/store/catalogue.json");
    let mut document: serde_json::Value = serde_json::from_slice(embedded).expect("catalogue");
    let index = document["offers"]
        .as_array()
        .expect("offers")
        .iter()
        .position(|offer| offer["key"] == "store:prey-list-expansion")
        .expect("offer");
    document["offers"][index]["price"] = serde_json::Value::Null;
    document["offers"][index]["enabled"] = serde_json::json!(false);
    let disabled = RuntimeCatalogue::from_json(&serde_json::to_vec(&document).expect("encode"))
        .expect("disabled offer is valid");
    assert!(disabled.rules.offer("store:prey-list-expansion").is_none());
    document["offers"][index]["enabled"] = serde_json::json!(true);
    assert!(RuntimeCatalogue::from_json(&serde_json::to_vec(&document).expect("encode")).is_none());
}

#[test]
fn prey_expansion_store_offer_has_one_per_character_unlock_and_no_item_delivery() {
    let active = CATALOGUE.as_ref().expect("production catalogue");
    assert!(active.rules.offer("store:prey-list-expansion").is_none());
    let catalogue = PREDECESSOR_CATALOGUES
        .iter()
        .flatten()
        .find(|catalogue| catalogue.rules.offer("store:prey-list-expansion").is_some())
        .expect("retained catalogue with the previously active expansion");
    assert_eq!(
        platform_unit_kind(catalogue.rules.revision(), "store:prey-list-expansion"),
        Some("COSMETIC")
    );
    let offer = catalogue
        .rules
        .offer("store:prey-list-expansion")
        .expect("offer");
    assert_eq!(
        offer.delivery,
        rules::DeliveryKind::Unlock {
            unlock_key: "prey-list-expansion".into()
        }
    );
    assert_eq!(offer.eligibility.per_character_limit, Some(1));
    assert_eq!(catalogue.item_revision(&offer.key), None);
    let mut character = rules::CharacterStoreView::default();
    assert_eq!(
        rules::build_quote(&catalogue.rules, &offer.key, &character)
            .expect("new")
            .price,
        900
    );
    character.owned_unlocks.insert("prey-list-expansion".into());
    assert_eq!(
        rules::build_quote(&catalogue.rules, &offer.key, &character),
        Err(rules::QuoteRefusal::UnlockAlreadyOwned)
    );
}

#[test]
fn permanent_prey_slot_catalogue_routes_the_900_coin_entitlement() {
    let catalogue = CATALOGUE.as_ref().expect("production catalogue");
    let key = "store:permanent-prey-slot";
    let offer = catalogue.rules.offer(key).expect("Permanent Prey Slot");
    assert_eq!(offer.price_coins, 900);
    assert_eq!(
        offer.delivery,
        rules::DeliveryKind::Unlock {
            unlock_key: "permanent-prey-slot".into(),
        }
    );
    assert_eq!(catalogue.item_revision(key), None);
    assert_eq!(
        platform_unit_kind(catalogue.rules.revision(), key),
        Some("SERVICE")
    );
    assert!(matches!(
        prey_retry::product(key),
        Some(PreyStoreProduct::PermanentSlot)
    ));
}

#[test]
fn store_platform_currency_refuses_the_removed_transferable_coin_kind() {
    assert_eq!(
        platform_currency(rules::CurrencyKind::TibiaCoin),
        Ok("COINS")
    );
    assert_eq!(
        platform_currency(rules::CurrencyKind::TransferableTibiaCoin),
        Err(wire::StorePurchaseCode::OfferUnavailable)
    );
}

#[test]
fn store_restored_backup_unit_refuses_without_platform_calls() {
    use crate::native_admission_source::{
        descriptor::Operation,
        store::{StoreTransport, TransportFailure},
    };
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct Platform(Arc<AtomicUsize>);
    impl StoreTransport for Platform {
        fn exchange<'a>(
            &'a mut self,
            _: Operation,
            _: &'a str,
        ) -> std::pin::Pin<
            Box<dyn std::future::Future<Output = Result<Vec<u8>, TransportFailure>> + Send + 'a>,
        > {
            self.0.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Err(TransportFailure::Unavailable) })
        }
    }
    let calls = Arc::new(AtomicUsize::new(0));
    let mut client = StoreClient::new(
        Box::new(Platform(calls.clone())),
        "oteryn-game/store-consumer".into(),
    );
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("runtime");
    let result = runtime.block_on(purchase_with_mode(
        StorePurchaseMode::DisabledRestoredBackup,
        async { Some(false) },
        async {
            let _ = client
                .purchase(
                    &PurchaseStoreOffer {
                        purchase_request_id: "018f3a00-0000-7000-8000-000000000007".into(),
                        account_id: "018f3a00-0000-7000-8000-000000000008".into(),
                        character_id: "018f3a00-0000-7000-8000-000000000009".into(),
                        offer_key: "store:exercise-sword".into(),
                        catalog_revision: CATALOGUE
                            .as_ref()
                            .expect("catalogue")
                            .rules
                            .revision()
                            .into(),
                        unit_price: "25".into(),
                        world_id: "018f3a00-0000-7000-8000-000000000010".into(),
                        quantity: 1,
                        currency: "COINS".into(),
                    },
                    "ITEM",
                )
                .await;
            None
        },
    ));
    assert_eq!(
        result.expect("disabled answer").code,
        wire::StorePurchaseCode::PurchaseDisabled
    );
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[test]
fn store_capability_requires_a_composed_platform_client() {
    static BASE:
        &[oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::OfferedCapability] = &[];
    assert!(
        !with_store_offer(BASE, false)
            .iter()
            .any(|row| row.id == wire::CAPABILITY_STORE_V1)
    );
    assert!(
        with_store_offer(BASE, true)
            .iter()
            .any(|row| row.id == wire::CAPABILITY_STORE_V1)
    );
}

#[test]
fn store_extensions_fit_full_bundle_admission_selection() -> Result<(), Box<dyn std::error::Error>>
{
    use oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES;
    use oteryn_gameplay_dispatch_core::gameplay_transport::world_required_capabilities::RequiredCapabilities;

    let offered = with_store_offer(BUNDLE_WORLD_OFFERED_CAPABILITIES, true);
    let supported: Vec<_> = offered.iter().map(|row| row.id).collect();
    let required = RequiredCapabilities::for_boot(&[], &supported, offered, &[])
        .map_err(|error| format!("{error:?}"))?;
    let selected = required
        .select_for_session(&supported, &[])
        .map_err(|error| format!("{error:?}"))?;
    for id in [
        oteryn_protocol_oteryn::player_report::CAPABILITY_RULE_VIOLATION_V1,
        wire::browse::CAPABILITY_HOME_V1,
        wire::CAPABILITY_NAME_INPUT_V1,
    ] {
        assert!(selected.contains(id), "capability {id} was dropped");
    }
    Ok(())
}

#[test]
fn store_catalogue_loads_every_crystal_default_charge_offer() -> Result<(), &'static str> {
    let catalogue = CATALOGUE.as_ref().ok_or("embedded catalogue")?;
    let crystal: serde_json::Value = serde_json::from_slice(include_bytes!(
        "../../../../../../tools/content-schema/store-authoring/crystal-charged-offers.json"
    ))
    .map_err(|_| "Crystal charged offers")?;
    let crystal_kegs = crystal["offers"]
        .as_array()
        .ok_or("Crystal offer list")?
        .iter()
        .filter(|offer| offer["category"] == "consumables.kegs")
        .count();
    for (category, count) in [
        ("consumables.exercise-weapons", 24),
        ("consumables.kegs", crystal_kegs),
        ("useful-things", 2),
    ] {
        let offers = catalogue
            .rules
            .offers_in_category(category, None, 32)
            .map_err(|_| "page")?;
        assert_eq!(offers.len(), count, "{category}");
    }
    let keg = catalogue
        .rules
        .offer("store:ultimate-health-keg")
        .ok_or("Ultimate Health Keg")?;
    assert_eq!(keg.price_coins, 175);
    let offer = catalogue
        .rules
        .offer("store:exercise-wraps")
        .ok_or("Exercise Wraps")?;
    assert_eq!(catalogue.title(&offer.key), "Exercise Wraps");
    assert_eq!(offer.price_coins, 25);
    assert_eq!(
        offer.delivery,
        rules::DeliveryKind::Item {
            item_key: "oteryn:item.tibia.i50293".into(),
            count: 1,
        }
    );
    assert_eq!(catalogue.item_revision(&offer.key), Some("definition-r1"));
    Ok(())
}

#[test]
fn store_packs_split_into_full_stacks() -> Result<(), &'static str> {
    let catalogue = CATALOGUE.as_ref().ok_or("embedded catalogue")?;
    for (offer, stacks) in [
        ("store:health-potion-125", &[100, 25][..]),
        ("store:health-potion-300", &[100, 100, 100][..]),
    ] {
        let units = catalogue.item_units(offer);
        assert_eq!(
            units.iter().map(|unit| unit.count).collect::<Vec<_>>(),
            stacks,
            "{offer}"
        );
        assert!(units.iter().all(|unit| unit.key == units[0].key), "{offer}");
        assert_eq!(platform_unit_kind(&PLATFORM_REVISION, offer), Some("ITEM"));
        assert_eq!(platform_unit_count(&PLATFORM_REVISION, offer), stacks.len());
        assert!(platform_unit(&PLATFORM_REVISION, offer).is_none());
    }
    Ok(())
}

#[test]
fn store_furniture_arrives_in_decoration_kits() -> Result<(), &'static str> {
    let catalogue = CATALOGUE.as_ref().ok_or("embedded catalogue")?;
    let delivered = |offer: &str| {
        catalogue
            .item_units(offer)
            .iter()
            .map(|unit| {
                let (item, furniture) = unit.delivered(offer);
                (item.production_key, furniture)
            })
            .collect::<Vec<_>>()
    };
    let kit = |furniture: u32| {
        (
            "oteryn:item.tibia.i23398".to_owned(),
            Some(format!("oteryn:item.tibia.i{furniture}")),
        )
    };
    assert_eq!(delivered("store:house:artist-chair"), [kit(34036)]);
    // Crystal 201189f8 data/modules/scripts/gamestore/init.lua:1761-1807: a bed is two kits.
    assert_eq!(
        delivered("store:house:flower-bed"),
        [kit(39788), kit(39789)]
    );
    assert_eq!(
        delivered("store:gold-pouch"),
        [("oteryn:item.tibia.i23721".to_owned(), None)]
    );
    Ok(())
}

#[test]
fn store_pack_units_mint_under_their_own_repeatable_command() -> Result<(), String> {
    let session = [1, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 7];
    let command = CommandRef::new(
        crate::foundation::GameSessionId::decode(&session).map_err(|error| format!("{error:?}"))?,
        CommandId::new(5).map_err(|error| format!("{error:?}"))?,
    );
    let first = unit_command(command, &[1; 16]).ok_or("first unit")?;
    assert_eq!(Some(first), unit_command(command, &[1; 16]));
    assert_ne!(Some(first), unit_command(command, &[2; 16]));
    assert_eq!(first.game_session_id(), command.game_session_id());
    assert!(first.command_id().get() >= 1 << 63);
    Ok(())
}

#[test]
fn store_xp_boost_quotes_match_server_save_tiers() -> Result<(), Box<dyn std::error::Error>> {
    use crate::durability::store::StoreService;

    let prices = [30, 45, 90, 180, 360];
    let mut offers = Vec::new();
    for (index, price) in prices.into_iter().enumerate() {
        let tier = index + 1;
        offers.push(serde_json::json!({
            "key": format!("store:xp-boost-{tier}"), "category": "boosts", "title": "XP Boost",
            "price": price, "currency": "TIBIA_COIN", "source_line": 6485,
            "service": {"kind": "xp_boost", "tier": tier}
        }));
    }
    let mut document = serde_json::json!({
        "schema": "OTERYN_STORE_RUNTIME_CATALOGUE/v1", "source": {}, "offers": offers
    });
    let catalogue =
        RuntimeCatalogue::from_json(&serde_json::to_vec(&document)?).ok_or("XP boost catalogue")?;
    let offers = catalogue
        .rules
        .offers_in_category("boosts", None, 10)
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(offers.len(), prices.len());
    for (index, (offer, price)) in offers.into_iter().zip(prices).enumerate() {
        assert_eq!(offer.price_coins, price);
        assert!(matches!(offer.delivery, rules::DeliveryKind::Service));
        assert!(
            matches!(catalogue.service(&offer.key), Some(StoreService::XpBoost { tier })
            if usize::try_from(tier) == Ok(index + 1))
        );
    }
    for (index, price) in prices.into_iter().enumerate() {
        let tier = index + 1;
        document["offers"][index]["price"] = serde_json::json!(price + 1);
        assert!(
            RuntimeCatalogue::from_json(&serde_json::to_vec(&document)?).is_none(),
            "tier {tier} must reject a price mismatch"
        );
        document["offers"][index]["price"] = serde_json::json!(price);
        let key = format!("store:xp-boost-{tier}");
        document["offers"][index]["unlock_key"] = serde_json::json!(key);
        assert!(
            RuntimeCatalogue::from_json(&serde_json::to_vec(&document)?).is_none(),
            "tier {tier} must reject an unlock grant in addition to its typed service"
        );
        document["offers"][index]
            .as_object_mut()
            .ok_or("XP boost offer")?
            .remove("unlock_key");
    }
    Ok(())
}
