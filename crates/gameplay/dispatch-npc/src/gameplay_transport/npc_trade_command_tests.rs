use super::*;
use crate::durability::DurabilityError;
use oteryn_gameplay_dispatch_core::gameplay_transport::npc_trade_command::uuid_v7_shaped;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

fn session(byte: u8) -> GameSessionId {
    let mut bytes = [byte; 16];
    bytes[6] = 0x70 | (byte & 0x0f);
    bytes[8] = 0x80 | (byte & 0x3f);
    GameSessionId::decode(&bytes).expect("UUIDv7 session")
}

fn intent() -> NpcTradeIntent {
    NpcTradeIntent {
        npc_actor: EntityRef {
            identity: [7; 16],
            generation: 1,
        },
        catalogue_revision: 9,
        offer_index: 2,
        side: NpcTradeSide::Buy,
        quantity: 3,
        expected_unit_price: 40,
    }
}

fn receipt() -> NpcTradeReceipt {
    NpcTradeReceipt {
        item_currency: false,
        packed: false,
        include_equipped: false,
        npc_key: "npc.alesar".to_owned(),
        catalogue_revision: 9,
        offer_index: 2,
        side: npc_trade::NpcTradeSide::Buy,
        quantity: 3,
        unit_price: 40,
        sell_all: false,
    }
}

#[test]
fn identities_are_uuid_v7_fixed_per_command_and_distinct_per_tag() {
    let (first, second) = (session(1), session(2));
    let npc = intent().npc_actor;
    let occurrence_of = occurrence(first, 5, npc);
    assert_eq!(
        occurrence_of,
        occurrence(first, 5, npc),
        "a retry reuses it"
    );
    assert_ne!(occurrence_of, occurrence(first, 6, npc));
    assert_ne!(occurrence_of, occurrence(second, 5, npc));
    let other_npc = EntityRef {
        identity: [9; 16],
        ..npc
    };
    let next_generation = EntityRef {
        generation: npc.generation + 1,
        ..npc
    };
    assert_ne!(
        occurrence_of,
        occurrence(first, 5, other_npc),
        "bound to the NPC"
    );
    assert_ne!(
        occurrence_of,
        occurrence(first, 5, next_generation),
        "and to its generation"
    );
    let ids = [
        occurrence_of,
        derived(b"oteryn:npc-trade-transaction:v1", first, 5),
        derived(b"oteryn:npc-trade-event:v1", first, 5),
        derived(b"oteryn:npc-trade-output-1:v1", first, 5),
        derived(b"oteryn:npc-trade-output-2:v1", first, 5),
        derived(b"oteryn:npc-trade-output-3:v1", first, 5),
    ];
    for (index, id) in ids.iter().enumerate() {
        assert_eq!(id[6] >> 4, 7, "version 7");
        assert_eq!(id[8] >> 6, 0b10, "RFC 4122 variant");
        assert!(!ids[..index].contains(id), "distinct per tag");
    }
}

#[test]
fn replay_answers_only_the_intent_it_committed() {
    assert!(answers(&receipt(), &intent(), Mode::Direct));
    // NPC-TRADE-SELLALL-1: a trade answers only its own kind; a sell-all's stored quantity is the
    // units it sold, never the intent's.
    assert!(!answers(
        &receipt(),
        &intent(),
        Mode::SellAll {
            include_equipped: false
        }
    ));
    let sold = NpcTradeReceipt {
        sell_all: true,
        quantity: 37,
        ..receipt()
    };
    assert!(answers(
        &sold,
        &intent(),
        Mode::SellAll {
            include_equipped: false
        }
    ));
    assert!(!answers(&sold, &intent(), Mode::Direct));
    let changed = [
        NpcTradeIntent {
            catalogue_revision: 10,
            ..intent()
        },
        NpcTradeIntent {
            offer_index: 1,
            ..intent()
        },
        NpcTradeIntent {
            side: NpcTradeSide::Sell,
            ..intent()
        },
        NpcTradeIntent {
            quantity: 4,
            ..intent()
        },
        NpcTradeIntent {
            expected_unit_price: 41,
            ..intent()
        },
    ];
    for intent in changed {
        assert!(!answers(&receipt(), &intent, Mode::Direct), "{intent:?}");
        if intent.quantity == 3 {
            assert!(
                !answers(
                    &sold,
                    &intent,
                    Mode::SellAll {
                        include_equipped: false
                    }
                ),
                "{intent:?}"
            );
        }
    }
}

#[test]
fn only_a_storage_failure_leaves_the_outcome_unknown() {
    assert!(matches!(
        step_of(Err(NpcTradeError::Unavailable(
            DurabilityError::Unavailable
        )))
        .map_err(|step| *step),
        Err(NpcTradeStep::Unknown)
    ));
    for refusal in [
        NpcTradeError::InvalidInput,
        NpcTradeError::AuthorityRejected,
        NpcTradeError::NoBackpack,
        NpcTradeError::InsufficientFunds,
        NpcTradeError::CapacityExceeded,
        NpcTradeError::DoesNotFit,
        NpcTradeError::ItemNotFound,
        NpcTradeError::ConflictingOccurrence,
        NpcTradeError::ConflictingCandidate,
    ] {
        let Err(NpcTradeStep::Refused(refusal)) = step_of(Err(refusal)).map_err(|step| *step)
        else {
            panic!("a refusal wrote nothing");
        };
        assert_eq!(refusal.disposition, NpcIntentDisposition::Rejected);
        assert!(refusal.update.conversation.is_none() && refusal.update.window.is_none());
    }
}

#[test]
fn an_invalid_stored_backpack_refuses_the_trade_and_keeps_the_connection() {
    for mode in [Mode::Direct, Mode::Packed] {
        let NpcTradeStep::Refused(refusal) = backpack_unread(
            ItemTransferError::Unavailable(DurabilityError::InvalidStoredState),
            mode,
        ) else {
            panic!("a permanent refusal keeps the connection open");
        };
        assert_eq!(refusal.disposition, NpcIntentDisposition::Rejected);
    }
    // A failure that can pass, or whose cause is unknown, keeps its path.
    for error in [
        DurabilityError::Unavailable,
        DurabilityError::RootNotReady,
        DurabilityError::RootPassDeadlineExceeded,
    ] {
        assert!(matches!(
            backpack_unread(ItemTransferError::Unavailable(error), Mode::Direct),
            NpcTradeStep::Unknown
        ));
    }
    assert!(matches!(
        backpack_unread(
            ItemTransferError::Unavailable(DurabilityError::RootNotReady),
            Mode::Packed
        ),
        NpcTradeStep::Retryable
    ));
}

#[test]
fn a_committed_sell_all_reports_the_units_its_item_burns_sold() {
    let line = |kind, quantity_before, quantity_after| npc_trade::NpcTradeLine {
        kind,
        item_instance_id: [1; 16],
        placement_ordinal: 1,
        coin: None,
        quantity_before,
        quantity_after,
    };
    let committed = npc_trade::CommittedNpcTrade {
        transaction_id: [2; 16],
        event_id: [3; 16],
        character_id: crate::domain::CharacterId::from_bytes(uuid_v7_shaped(&[4; 32]))
            .expect("UUIDv7 Character"),
        side: npc_trade::NpcTradeSide::Sell,
        total_gold_units: 1_110,
        burned_gold_units: 0,
        minted_gold_units: 1_110,
        lines: vec![
            line(npc_trade::NpcTradeLineKind::ItemBurn, 100, 0),
            line(npc_trade::NpcTradeLineKind::ItemBurn, 11, 0),
            line(npc_trade::NpcTradeLineKind::CoinMint, 0, 11),
            line(npc_trade::NpcTradeLineKind::CoinMint, 0, 10),
        ],
    };
    for outcome in [
        npc_trade::NpcTradeOutcome::Committed(committed.clone()),
        npc_trade::NpcTradeOutcome::AlreadyCommitted(committed),
    ] {
        assert_eq!(
            step_of(Ok(outcome)).ok(),
            Some(SoldUnits {
                units: 111,
                gold: 1_110
            })
        );
    }
}

#[test]
fn the_amulet_of_loss_offer_mints_no_charge_counter_while_charged_offers_keep_theirs()
-> Result<(), Box<dyn std::error::Error>> {
    const AMULET_OF_LOSS: &str = "oteryn:item.tibia.i3057";
    let catalogue = crate::content::NpcDataCatalogue::load(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content"),
        std::ffi::OsStr::new("world"),
        crate::content::npc_catalogue_preproduction_limits(),
    )?;
    let model = catalogue.service_model_for_project()?;
    let (mut amulets, mut charged) = (0_usize, 0_usize);
    for (service, definition) in model.services() {
        for offer in &definition.offers {
            let fluid =
                crate::content::npc_catalogue::subtype_trades::fluid_container(&offer.item.key);
            let trade = super::super::npc_command::NpcTradeOffer {
                sub_type: offer.sub_type,
                npc_key: service.key.clone(),
                catalogue_revision: 1,
                offer_index: 0,
                side: NpcTradeSide::Buy,
                quantity: 1,
                count: offer.count.unwrap_or(1).max(1),
                unit_price: 1,
                item_key: offer.item.key.clone(),
                item_revision: offer.item.revision.clone(),
            };
            let charges = offer_full_charges(&trade, fluid);
            if offer.item.key == AMULET_OF_LOSS {
                // The catalogue counts the single use as a charge; the native
                // Item has none, so the shop must not initialize or match one.
                amulets += 1;
                assert_eq!(charges, None, "{} offers {offer:?}", service.key);
            } else if !fluid && offer.sub_type.is_some() {
                charged += 1;
                assert_eq!(charges, offer.sub_type, "{} offers {offer:?}", service.key);
            }
        }
    }
    assert!(amulets > 0, "the catalogue offers the Amulet of Loss");
    assert!(charged > 0, "the catalogue offers charged Items");
    Ok(())
}

/// Crystal `201189f8` `src/game/game.cpp:2761-2767` hands over every wrappable item as one kit
/// for each unit. A bundle or a subtype on such an offer would have no kit to carry it.
#[test]
fn a_shop_hands_over_wrappable_furniture_as_kits_and_everything_else_as_itself()
-> Result<(), Box<dyn std::error::Error>> {
    const KIT: &str = "oteryn:item.tibia.i23398";
    let item = |id: u32| TypedDefinitionRef {
        family: ITEM_FAMILY.to_owned(),
        production_key: format!("oteryn:item.tibia.i{id}"),
        revision_ref: "definition-r1".to_owned(),
    };
    // Ground-only furniture, and the pieces that a backpack may also hold.
    for furniture in [2352, 9046, 36951, 52589] {
        let kit = shop_kit(NpcTradeSide::Buy, &item(furniture)).ok_or("a furniture kit")?;
        assert_eq!(kit, item(23398), "{furniture}");
        assert_eq!(shop_kit(NpcTradeSide::Sell, &item(furniture)), None);
    }
    // The kit itself, a sword and a rope are sold as they are.
    for other in [23398, 3264, 3003] {
        assert_eq!(shop_kit(NpcTradeSide::Buy, &item(other)), None, "{other}");
    }

    let catalogue = crate::content::NpcDataCatalogue::load(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content"),
        std::ffi::OsStr::new("world"),
        crate::content::npc_catalogue_preproduction_limits(),
    )?;
    let model = catalogue.service_model_for_project()?;
    let mut wrapped = 0_usize;
    for (service, definition) in model.services() {
        for offer in &definition.offers {
            if offer.direction != crate::content::ProjectV2ServiceOfferDirection::SellToPlayer {
                continue;
            }
            assert_ne!(offer.item.key, KIT, "{} sells an empty kit", service.key);
            let offered = TypedDefinitionRef {
                family: ITEM_FAMILY.to_owned(),
                production_key: offer.item.key.clone(),
                revision_ref: offer.item.revision.clone(),
            };
            if shop_kit(NpcTradeSide::Buy, &offered).is_some() {
                wrapped += 1;
                assert_eq!(offer.item.revision, "definition-r1", "{}", service.key);
                assert_eq!(offer.count.unwrap_or(1), 1, "{} {offer:?}", service.key);
                assert_eq!(offer.sub_type, None, "{} {offer:?}", service.key);
            }
        }
    }
    assert!(wrapped > 800, "the shops sell {wrapped} kinds of furniture");
    Ok(())
}

#[test]
fn an_item_currency_receipt_cannot_answer_a_gold_intent() {
    let item_currency = NpcTradeReceipt {
        item_currency: true,
        ..receipt()
    };
    assert!(!answers(&item_currency, &intent(), Mode::Direct));
}
