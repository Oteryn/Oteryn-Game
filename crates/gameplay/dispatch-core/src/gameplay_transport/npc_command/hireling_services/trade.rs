//! Core part of `gameplay_transport::npc_command::hireling_services::trade`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

use super::Digest;
use super::*;

#[derive(Clone)]
pub struct Window {
    pub category: u8,
    pub page: u32,
    pub revision: u64,
    pub rows: Vec<catalogue::Offer>,
    pub shown: Vec<NpcOffer>,
}

pub fn render(
    category: u8,
    page: u32,
    catalogue_revision: u64,
    items: &ItemDefinitionIndex,
) -> Option<Window> {
    let rows = catalogue::page(category, page, MAX_OFFERS)?;
    let mut hash = Sha256::new();
    hash.update(b"oteryn:hireling-window:v1\0");
    hash.update(catalogue::SOURCE_SHA256.as_bytes());
    hash.update(catalogue_revision.to_be_bytes());
    hash.update([category]);
    hash.update(page.to_be_bytes());
    let shown = rows
        .iter()
        .map(|offer| {
            let source = &catalogue::ROWS[offer.row];
            let key = format!("oteryn:item.tibia.i{}", source.item_id);
            let revision = items.revision(&key)?;
            let definition = items.definition_ref("Item", &key, revision)?.get();
            hash.update((offer.row as u64).to_be_bytes());
            hash.update(revision.as_bytes());
            hash.update(definition.to_be_bytes());
            Some(NpcOffer {
                item_definition_ref: definition,
                side: match offer.side {
                    catalogue::Side::Buy => NpcTradeSide::Buy,
                    catalogue::Side::Sell => NpcTradeSide::Sell,
                },
                count: 1,
                unit_price: u32::try_from(offer.price).ok()?,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let digest = hash.finalize();
    let revision = u64::from_be_bytes(digest[..8].try_into().ok()?).max(1);
    Some(Window {
        category,
        page,
        revision,
        rows,
        shown,
    })
}

pub fn resolve_trade(
    owner: &NpcConversations,
    session: GameSessionId,
    key: &str,
    intent: &NpcTradeIntent,
    items: &ItemDefinitionIndex,
    maximum: u32,
) -> Result<NpcTradeOffer, Box<NpcTradeRefusal>> {
    let rejected = || Box::new(NpcTradeRefusal::only(NpcIntentDisposition::Rejected));
    let Ok(sessions) = owner.sessions.lock() else {
        return Err(rejected());
    };
    let Some(hireling) = sessions
        .get(&session)
        .and_then(|state| state.hireling.as_ref())
    else {
        return Err(rejected());
    };
    let Some(window) = hireling.trade.as_ref() else {
        return Err(rejected());
    };
    if hireling.context.2 != key
        || hireling.npc != intent.npc_actor
        || !catalogue::allowed(window.category, hireling.snapshot.skills)
        || !(1..=maximum).contains(&intent.quantity)
    {
        return Err(rejected());
    }
    let fresh =
        render(window.category, window.page, hireling.context.0, items).ok_or_else(rejected)?;
    let stale = || {
        Box::new(NpcTradeRefusal {
            disposition: NpcIntentDisposition::Stale,
            update: NpcUpdate {
                conversation: None,
                window: Some(NpcTradeWindow {
                    details: Vec::new(),
                    open: Some((intent.npc_actor, fresh.revision)),
                    offers: fresh.shown.clone(),
                }),
            },
        })
    };
    if intent.catalogue_revision != window.revision || fresh.revision != window.revision {
        return Err(stale());
    }
    let position = usize::try_from(intent.offer_index).map_err(|_| stale())?;
    let shown = window.shown.get(position).ok_or_else(stale)?;
    if shown.side != intent.side || shown.unit_price != intent.expected_unit_price {
        return Err(stale());
    }
    let row = &catalogue::ROWS[window.rows[position].row];
    let item_key = format!("oteryn:item.tibia.i{}", row.item_id);
    let item_revision = items.revision(&item_key).ok_or_else(stale)?.to_owned();
    Ok(NpcTradeOffer {
        sub_type: None,
        npc_key: key.into(),
        catalogue_revision: window.revision,
        offer_index: intent.offer_index,
        side: shown.side,
        quantity: intent.quantity,
        count: 1,
        unit_price: shown.unit_price,
        item_key,
        item_revision,
    })
}
