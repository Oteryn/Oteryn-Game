//! Replay actual E05 replies against the server's content and outgoing command inputs.
use super::*;
use crate::depot_search as inbox_panel;
use oteryn_client_runtime::cui3::depot_search;
use oteryn_client_runtime::server_mechanic::ServerMechanicResponse;
use serde_json::Value;
use std::path::Path;

mod contract {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../apps/game-server/src/qualification/client_phases/e05_market_evidence.rs"
    ));
}
use contract::{AMOUNT, PRICE, ROPE, offer_id};

type Error = Box<dyn std::error::Error>;

pub(super) struct Capture<'a>(pub(super) &'a Path);

impl Capture<'_> {
    fn payload(&self, step: &str) -> Result<Vec<u8>, Error> {
        let path = self.0.join(format!("e05-{step}.bin"));
        std::fs::read(&path).map_err(|error| format!("{}: {error}", path.display()).into())
    }

    fn response(&self, step: &str) -> Result<MarketResponse, Error> {
        let reply = market::decode_reply(&self.payload(step)?)
            .map_err(|error| format!("{step}: {error:?}"))?;
        Ok(MarketResponse {
            status: CommandStatus::Accepted,
            reply: Some(reply),
        })
    }

    fn apply(&self, panel: &mut MarketPanel, step: &str) -> Result<market::MarketReply, Error> {
        let response = self.response(step)?;
        assert!(
            apply_result(panel, &response),
            "Market rejected {step}: {:?}",
            panel.feedback
        );
        response
            .reply
            .ok_or_else(|| format!("{step}: no Market reply").into())
    }

    fn inbox(&self, step: &str, units: u32) -> Result<(), Error> {
        let mut panel = inbox_panel::DepotSearchPanel {
            selected: true,
            item_id: ROPE,
            ..Default::default()
        };
        let command = inbox_panel::search(&mut panel).ok_or("Inbox search command")?;
        assert_eq!(
            (command.capability, command.command_type),
            (
                depot_search::CAPABILITY_DEPOT_SEARCH_V1,
                depot_search::COMMAND_TYPE_DEPOT_SEARCH
            )
        );
        assert_eq!(
            depot_search::decode_request(&command.payload).map_err(|error| format!("{error:?}"))?,
            depot_search::Request::Search { client_id: ROPE }
        );
        inbox_panel::apply_result(
            &mut panel,
            &ServerMechanicResponse {
                command_id: 1,
                status: CommandStatus::Accepted,
                server_sequence: 1,
                payload: self.payload(step)?,
            },
        );
        assert!(!panel.pending);
        assert_eq!(panel.feedback, None);
        let outcome = if units == 0 {
            depot_search::Outcome::NotFound
        } else {
            depot_search::Outcome::Found
        };
        let results = if units == 0 {
            vec![]
        } else {
            vec![depot_search::SearchResult {
                client_id: ROPE,
                depot: 0,
                stash: 0,
                inbox: units,
                locations: Vec::new(),
                locations_truncated: false,
                tiers: vec![depot_search::TierCount {
                    tier: 0,
                    count: units,
                }],
            }]
        };
        assert_eq!(
            panel.reply,
            Some(depot_search::Reply {
                outcome,
                retrieved: 0,
                results
            })
        );
        Ok(())
    }
}

fn field<T>(
    oracle: &Value,
    key: &str,
    decode: impl FnOnce(Value) -> Result<T, serde_json::Error>,
) -> Result<T, Error> {
    let value = oracle
        .get(key)
        .ok_or_else(|| format!("E05 server oracle is missing {key}"))?;
    Ok(decode(value.clone())?)
}

fn open_panel(definition: u32) -> MarketPanel {
    MarketPanel {
        selected: true,
        open: true,
        sell: false,
        definition,
        amount: AMOUNT,
        price: PRICE,
        ..Default::default()
    }
}

fn row(offer: [u8; 16], definition: u32, state: u8) -> market::MarketRow {
    market::MarketRow {
        offer,
        definition,
        side: 1,
        amount: AMOUNT,
        price: PRICE,
        state,
        expires_at_us: None,
        occurred_at_us: None,
        holder_name: None,
        anonymous: false,
    }
}

fn read<'a>(
    data: &Capture<'_>,
    panel: &'a mut MarketPanel,
    intent: Intent,
    step: &str,
    action: u8,
) -> Result<&'a [market::MarketRow], Error> {
    let definition = if action == 2 { panel.definition } else { 0 };
    let command = request(panel, intent)
        .ok_or_else(|| format!("{step} request"))?
        .0;
    assert_eq!(
        (command.action, command.definition, command.page),
        (action, definition, 0)
    );
    data.apply(panel, step)?;
    Ok(&panel.rows)
}

fn create(
    data: &Capture<'_>,
    panel: &mut MarketPanel,
    step: &str,
    definition: u32,
    offer: [u8; 16],
) -> Result<(), Error> {
    let command = request(panel, Intent::CreateOffer)
        .ok_or("create offer request")?
        .0;
    assert_eq!(
        (
            command.action,
            command.definition,
            command.amount,
            command.price
        ),
        (5, definition, AMOUNT, PRICE)
    );
    assert_eq!(data.apply(panel, step)?.offer, offer);
    Ok(())
}

pub(super) fn replay(data: &Capture<'_>) -> Result<(), Error> {
    let oracle: Value = serde_json::from_slice(&std::fs::read(data.0.join("e05-oracle.json"))?)?;
    let wares: Vec<u32> = field(&oracle, "wares", serde_json::from_value)?;
    let definition: u32 = field(&oracle, "definition", serde_json::from_value)?;
    let buyer: [u8; 16] = field(&oracle, "buyer_session", serde_json::from_value)?;
    let successor: [u8; 16] = field(&oracle, "successor_session", serde_json::from_value)?;
    let cancel_command: u64 = field(&oracle, "cancel_command", serde_json::from_value)?;
    let settle_command: u64 = field(&oracle, "settle_command", serde_json::from_value)?;
    let first = *wares
        .first()
        .ok_or("server oracle has an empty Market catalogue")?;
    assert!(
        first > 0
            && wares.len() <= 32
            && wares.windows(2).all(|adjacent| adjacent[0] < adjacent[1])
    );
    assert!(definition > 0 && buyer != [0; 16] && successor != [0; 16] && buyer != successor);
    assert!(cancel_command > 0 && settle_command > cancel_command);
    let cancelled = offer_id(&buyer, cancel_command);
    let settled = offer_id(&buyer, settle_command);
    assert_ne!(cancelled, settled);

    let mut panel = open_panel(definition);
    let expected_wares: Vec<_> = wares
        .into_iter()
        .map(|definition| market::MarketRow {
            offer: [0; 16],
            definition,
            side: 0,
            amount: 0,
            price: 0,
            state: 0,
            expires_at_us: None,
            occurred_at_us: None,
            holder_name: None,
            anonymous: false,
        })
        .collect();
    assert_eq!(
        read(data, &mut panel, Intent::Wares, "wares", 1)?,
        expected_wares
    );
    assert_eq!(panel.view, MarketView::Browse);
    assert_eq!(
        row_text(&panel.rows[0]),
        format!("Item {first} · select and Browse to see offers")
    );
    panel.definition = first;
    assert!(read(data, &mut panel, Intent::Browse, "empty-book", 2)?.is_empty());

    panel.definition = definition;
    create(data, &mut panel, "create", definition, cancelled)?;
    assert_eq!(
        read(data, &mut panel, Intent::OwnOffers, "own", 3)?,
        [row(cancelled, definition, 1)]
    );
    assert_eq!(panel.view, MarketView::Own);
    assert_eq!(
        row_text(&panel.rows[0]),
        format!("Item {definition} · buy · amount 1 · price 100 · total 100")
    );
    panel.selected_offer = Some(cancelled);
    let command = request(&mut panel, Intent::CancelOffer).ok_or("cancel")?.0;
    assert_eq!((command.action, command.offer), (7, cancelled));
    assert_eq!(data.apply(&mut panel, "cancel")?.offer, cancelled);
    assert_eq!(panel.selected_offer, None);
    assert!(read(data, &mut panel, Intent::OwnOffers, "own-after", 3)?.is_empty());
    let cancelled_row = row(cancelled, definition, 2);
    assert_eq!(
        read(data, &mut panel, Intent::History, "history", 4)?.first(),
        Some(&cancelled_row)
    );
    assert_eq!(panel.view, MarketView::History);

    // Deliberately wrong-action and refused inputs exercise the reducer's guards.
    let shown = panel.rows.clone();
    request(&mut panel, Intent::Browse).ok_or("browse")?;
    assert!(!apply_result(&mut panel, &data.response("own-after")?));
    assert_eq!(panel.rows, shown);
    assert_eq!(
        panel.feedback,
        Some("The market response did not match the request")
    );
    request(&mut panel, Intent::History).ok_or("history again")?;
    let refused = MarketResponse {
        status: CommandStatus::Accepted,
        reply: Some(market::MarketReply {
            action: 4,
            code: 14,
            offer: [0; 16],
            rows: vec![],
        }),
    };
    assert!(!apply_result(&mut panel, &refused));
    assert_eq!(panel.rows, shown);
    assert_eq!(
        panel.feedback,
        Some("Market refused: item is not marketable")
    );

    data.inbox("inbox-before", 0)?;
    create(data, &mut panel, "create-settle", definition, settled)?;
    let mut seller = open_panel(definition);
    assert_eq!(
        read(data, &mut seller, Intent::Browse, "book-live", 2)?,
        [row(settled, definition, 1)]
    );
    let stock = details::request(
        &mut seller,
        details::Query::Catalogue {
            filter: details::Filter {
                depot_only: true,
                ..Default::default()
            },
            page: 0,
        },
    )
    .ok_or("seller stock query")?;
    assert!(details::apply(
        &mut seller,
        &stock,
        CommandStatus::Accepted,
        &data.payload("seller-stock")?
    ));
    assert_eq!(seller.sale_limit(definition, u32::MAX), AMOUNT);
    seller.selected_offer = Some(settled);
    let command = request(&mut seller, Intent::AcceptOffer)
        .ok_or("accept offer")?
        .0;
    assert_eq!(
        (command.action, command.offer, command.amount),
        (8, settled, AMOUNT)
    );
    assert_eq!(data.apply(&mut seller, "accept")?.offer, settled);
    assert!(read(data, &mut seller, Intent::Browse, "book-after", 2)?.is_empty());
    assert!(read(data, &mut panel, Intent::OwnOffers, "own-after-settle", 3)?.is_empty());
    let settled_row = row(settled, definition, 2);
    let history = [settled_row.clone(), cancelled_row];
    assert!(read(data, &mut panel, Intent::History, "history-settled", 4)?.starts_with(&history));
    assert_eq!(
        read(data, &mut seller, Intent::History, "seller-history", 4)?.first(),
        Some(&settled_row)
    );
    data.inbox("inbox-settled", AMOUNT)?;

    // The capture producer required a terminal logout and a distinct fresh
    // admission before collecting these replies. Replay into a new panel.
    let mut fresh = open_panel(definition);
    assert!(fresh.rows.is_empty());
    assert!(read(data, &mut fresh, Intent::History, "history-relog", 4)?.starts_with(&history));
    data.inbox("inbox-relog", AMOUNT)
}

#[test]
fn e05_requires_typed_server_evidence() {
    let missing = Value::Null;
    assert!(field(&missing, "definition", serde_json::from_value::<u32>).is_err());
    assert!(
        field(
            &serde_json::json!({"definition": "rope"}),
            "definition",
            serde_json::from_value::<u32>
        )
        .is_err()
    );
}
