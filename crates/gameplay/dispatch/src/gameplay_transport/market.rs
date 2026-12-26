//! MARKET_V1 with depot-admitted trading and location-independent price statistics.
use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
use crate::durability::market::{
    MARKET_REQUEST_BUDGET, MarketMutation, Offer, OfferState, Side, StoredItemDefinition,
    market_retryable,
};
use crate::foundation::{CommandId, CommandRef, RuntimeScopeRefV1};
use oteryn_protocol_oteryn::market::{self as wire, MarketReply, MarketRow};
use oteryn_protocol_oteryn::market_details::{Query, Statistics};
use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::sync::Arc;
use tokio::time::{Instant, timeout_at};

// The existing retryable Market code. A personal page with its original
// action and this code also carries the rows available while expiry continues.
const BUSY: u8 = 15;
#[path = "market/details.rs"]
mod details;
#[path = "market/memory.rs"]
pub(super) mod memory;

/// One offer as a look shows it, from the memory or from a read.
struct Shown {
    id: [u8; 16],
    definition: Arc<StoredItemDefinition>,
    side: Side,
    amount: u32,
    price: u64,
    state: u8,
    anonymous: bool,
}

impl Shown {
    /// `filled` is the amount of one execution in the history of a Character.
    fn stored((offer, filled): (Offer, Option<u32>)) -> Self {
        Self {
            id: *offer.id.as_bytes(),
            side: offer.side,
            amount: filled.unwrap_or(offer.remaining),
            price: offer.piece_price,
            state: match offer.state {
                OfferState::Open => 1,
                OfferState::Ended(_) => 2,
                OfferState::CreditHeld(_) => 5,
            },
            anonymous: offer.anonymous,
            definition: Arc::new(offer.definition),
        }
    }

    fn row(&self, definition: u32) -> MarketRow {
        MarketRow {
            offer: self.id,
            definition,
            side: match self.side {
                Side::Buy => 1,
                Side::Sell => 2,
            },
            amount: self.amount,
            price: self.price,
            state: self.state,
            anonymous: self.anonymous,
        }
    }
}

/// What the Market window shows beside the catalogue of the content.
#[derive(Default)]
struct View {
    statistics: Statistics,
    depot: Arc<BTreeMap<String, u64>>,
    book: Vec<Shown>,
    has_next: bool,
}

macro_rules! authority_methods {
    () => {
        fn market_command(
            &self,
            _admitted: AdmittedSession,
            _id: u64,
            _payload: &[u8],
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { None }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn market_command(
            &self,
            admitted: AdmittedSession,
            id: u64,
            payload: &[u8],
        ) -> Option<Vec<u8>> {
            crate::gameplay_transport::market::execute(self, admitted, id, payload).await
        }
    };
}
pub(super) use composed_methods;

fn refused(code: u8) -> Option<Vec<u8>> {
    wire::encode_reply(&MarketReply {
        action: 0,
        code,
        offer: [0; 16],
        rows: Vec::new(),
    })
    .ok()
}
fn marketable(
    native: &crate::content::native_gameplay::NativeGameplayState,
    key: &str,
    revision: &str,
) -> bool {
    native.marketable_definition(key, revision)
}
struct Admission<'g> {
    native: &'g crate::content::native_gameplay::NativeGameplayState,
    town: Option<u16>,
    artwork_digest: Option<[u8; 32]>,
}

fn prove<'g>(
    owner: &ComposedFreshAdmission<'g, '_, '_>,
    admitted: AdmittedSession,
    statistics: bool,
    premium_account: Option<[u8; 16]>,
) -> Result<Admission<'g>, u8> {
    let actor = admitted.runtime_actor.ok_or(9_u8)?;
    let session = admitted.game_session_id;
    let fence = admitted.item_fence.ok_or(9_u8)?;
    let mut runtime = owner.runtime.try_lock().map_err(|_| BUSY)?;
    // Never wait on a second lock while borrowing the Channel runtime.
    let states = owner.states.spell_states.try_lock().map_err(|_| BUSY)?;
    let binding = runtime.binding();
    if runtime.owner_fence().is_err()
        || binding.runtime_scope() != fence.runtime_scope
        || binding.scope_generation() != fence.scope_ownership_generation
        || !runtime.bound_attacker_lease(actor, session).is_ok_and(|lease| {
            lease.character_id().as_bytes() == fence.character_id.as_bytes()
                && lease.generation() == fence.character_lease_generation
        })
        || runtime.player_control_facts(actor, session).map_or(true, |facts| facts.control_loss.is_some())
        || !states.current_cooldown_transport(actor, session, admitted.continuity.connection_generation)
        || !matches!(owner.activity_runtimes.pending_switch(admitted), Ok(None))
        || owner.states.player_trades.open(session)
    {
        return Err(9);
    }
    if let Some(account) = premium_account
        && (owner.session_account(session) != Some(account)
            || !owner.premium_coordinator.is_some_and(|coordinator|
                coordinator.market_premium_current(account)))
    {
        return Err(12);
    }
    if states.has_pending_spell_commit(actor, session)
        || runtime.assert_actor_spell_unreserved(actor).is_err()
    {
        return Err(BUSY);
    }
    let native = super::equipment_move::native_for_move(
        &runtime, owner.active_generation, states.is_dead(actor), false,
    ).ok_or(9_u8)?;
    let town = if statistics {
        None
    } else {
        Some(super::bundle_map_position(&mut runtime, owner.movement_cells(), actor)
            .as_ref()
            .and_then(super::depot::locker)
            .ok_or(11_u8)?)
    };
    let digest = runtime.content_pin().client_artifact_digest();
    let artwork_digest = owner.active_generation
        .filter(|generation| generation.identity().client_artifact_digest() == digest)
        .map(|_| digest);
    Ok(Admission { native, town, artwork_digest })
}

pub(super) fn encode_mutation_reply(
    selected: super::capabilities::SelectedCapabilities,
    reply: &MarketReply,
) -> Option<Vec<u8>> {
    // All mutation codes belong to MARKET_V1. Catalogue presentation is
    // separately negotiated and does not change the mutation reply format.
    if !selected.contains(wire::CAPABILITY_MARKET_V1)
        || !selected.contains(oteryn_protocol_oteryn::depot::CAPABILITY_DEPOT_V1)
    {
        return None;
    }
    wire::encode_reply(reply).ok()
}

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    id: u64,
    payload: &[u8],
) -> Option<Vec<u8>> {
    let end = Instant::now() + MARKET_REQUEST_BUDGET;
    let presentation = admitted.continuity.selected_capabilities.contains(
        oteryn_protocol_oteryn::market_details::CAPABILITY_MARKET_CATALOGUE_PRESENTATION_V1,
    );
    let query = if oteryn_protocol_oteryn::market_details::is_query(payload) {
        match oteryn_protocol_oteryn::market_details::decode_query(payload) {
            Ok(query)
                if presentation || !matches!(&query,
                    oteryn_protocol_oteryn::market_details::Query::Catalogue { filter, .. }
                        if filter.forge_tier.is_some()) => Some(query),
            Ok(_) | Err(_) => {
                return oteryn_protocol_oteryn::market_details::encode_reply(
                    &oteryn_protocol_oteryn::market_details::Reply::Refused { code: 9 },
                )
                .ok();
            }
        }
    } else {
        None
    };
    let details = query.is_some();
    let refusal = |code| {
        if details {
            oteryn_protocol_oteryn::market_details::encode_reply(
                &oteryn_protocol_oteryn::market_details::Reply::Refused { code },
            )
            .ok()
        } else {
            refused(code)
        }
    };
    let request = if let Some(query) = &query {
        wire::MarketRequest {
            action: if matches!(
                query,
                Query::Statistics { .. }
                    | Query::Book { .. }
            ) {
                2
            } else {
                1
            },
            definition: match query {
                Query::Statistics { definition }
                | Query::Book { definition, .. } => {
                    *definition
                }
                _ => 0,
            },
            offer: [0; 16],
            amount: 0,
            price: 0,
            anonymous: false,
            page: 0,
        }
    } else {
        match wire::decode_request(payload) {
            Ok(request) => request,
            Err(_) => return refusal(9),
        }
    };
    let Some(fence) = admitted.item_fence else {
        return refusal(9);
    };
    if !admitted
        .continuity
        .selected_capabilities
        .contains(wire::CAPABILITY_MARKET_V1)
        || !admitted
            .continuity
            .selected_capabilities
            .contains(oteryn_protocol_oteryn::depot::CAPABILITY_DEPOT_V1)
        || fence.game_session_id != admitted.game_session_id
        || fence.connection_generation.get() != admitted.continuity.connection_generation
        || fence.runtime_scope != RuntimeScopeRefV1::channel(admitted.world_id, admitted.channel_id)
    {
        return refusal(9);
    }
    let statistics = matches!(query, Some(Query::Statistics { .. }));
    let Admission { native, town, artwork_digest } = match prove(owner, admitted, statistics, None) {
        Ok(proof) => proof,
        Err(code) => return refusal(code),
    };
    let reprove = |premium_account| {
        let current = prove(owner, admitted, statistics, premium_account)?;
        if town != current.town {
            return Err(11);
        }
        Ok(current)
    };
    let index = native.item_index()?;
    let mut definition = NonZeroU32::new(request.definition)
        .and_then(|reference| super::item_look::typed_definition(index, reference));
    if matches!(request.action, 2 | 5 | 6)
        && !definition.as_ref().is_some_and(|d| marketable(native, &d.production_key, &d.revision_ref))
    {
        return refusal(14);
    }
    let memory = &owner.states.market;
    let copies = &owner.states.owner_copies;
    if request.action <= 4 {
        // A look writes nothing that a copy of the session holds.
        copies.keep_after_command(admitted.game_session_id);
    }
    let read_failure = |error| refusal(if market_retryable(&error) { BUSY } else { 9 });
    if let Some(query) = query {
        let known = match &query {
            Query::Statistics { .. } => {
                memory.statistics(&definition.as_ref()?.production_key).map(|statistics| View {
                    statistics,
                    ..View::default()
                })
            }
            Query::Book { page, .. } => {
                memory.book(&definition.as_ref()?.production_key, *page).map(
                    |(book, has_next, statistics)| View {
                        statistics,
                        book,
                        has_next,
                        ..View::default()
                    },
                )
            }
            Query::Catalogue { .. } => {
                copies.market_stock(admitted.game_session_id, town?).map(|depot| View {
                    depot,
                    ..View::default()
                })
            }
        };
        if let Some(view) = known {
            return details::project(native, query, view, artwork_digest.filter(|_| presentation));
        }
        let (key, page, catalogue) = match &query {
            Query::Statistics { .. } => (Some(definition?.production_key), None, Vec::new()),
            Query::Book { page, .. } => (Some(definition?.production_key), Some(*page), Vec::new()),
            Query::Catalogue { .. } => (
                None,
                None,
                native.market_references().into_iter()
                    .filter_map(|reference| index.definition_at(reference))
                    .filter(|(key, revision)| marketable(native, key, revision))
                    .map(|(key, revision)| (key.to_owned(), revision.to_owned()))
                    .collect(),
            ),
        };
        let projection = match owner.root.market_projection_by(
            owner.character, owner.holder, fence, key, (town, page, catalogue), end,
        ).await {
            Ok(projection) => projection,
            Err(error) => return read_failure(error),
        };
        let current = match reprove(None) {
            Ok(current) => current,
            Err(code) => return refusal(code),
        };
        let depot = Arc::new(projection.depot);
        if let (Query::Catalogue { .. }, Some(town)) = (&query, town) {
            copies.keep_market_stock(admitted.game_session_id, town, Arc::clone(&depot));
        }
        let view = View {
            statistics: projection.statistics,
            depot,
            book: projection.book.into_iter().map(|offer| Shown::stored((offer, None))).collect(),
            has_next: projection.has_next,
        };
        let artwork_digest = current.artwork_digest.filter(|_| presentation);
        return details::project(current.native, query, view, artwork_digest);
    }
    if request.action >= 5 && crate::durability::bank::fee_payer_is_junior(fence.character_id) {
        return refusal(13);
    }
    if matches!(request.action, 5..=8) {
        // This is world maintenance. The character mutation re-proves its
        // admission inside its own transaction after waiting for SQL locks.
        match owner.root.advance_market_by(
            owner.character, owner.holder, admitted.world_id, end,
        ).await {
            Ok((_, changes)) => memory.learn(changes),
            Err(error) => return read_failure(error),
        }
        let premium_account = if matches!(request.action, 5 | 6) {
            let Some(account) = owner.session_account(admitted.game_session_id) else {
                return refusal(12);
            };
            let Some(coordinator) = owner.premium_coordinator else {
                return refusal(12);
            };
            match timeout_at(end, coordinator.market_premium_gate(account)).await {
                Ok(Ok(true)) => {}
                Ok(Ok(false)) => return refusal(12),
                Ok(Err(error)) => return read_failure(error),
                Err(_) => return refusal(BUSY),
            }
            Some(account)
        } else {
            None
        };
        if request.action == 8 {
            // The memory only names the ware, which never changes. Whether the offer still
            // stands is decided by the transaction that locks it.
            let ware = match memory.ware_of(request.offer) {
                Some(ware) => ware,
                None => {
                    let offers = match owner.root.query_market_by(
                        owner.character, owner.holder, fence, request, String::new(), end,
                    ).await {
                        Ok(page) => page.offers,
                        Err(error) => return read_failure(error),
                    };
                    let Some((offer, _)) = offers.into_iter().next() else {
                        return refusal(6);
                    };
                    Arc::new(offer.definition)
                }
            };
            let Some(reference) =
                index.definition_ref(ware.family(), ware.key(), ware.revision())
            else {
                return refusal(14);
            };
            if !marketable(native, ware.key(), ware.revision()) {
                return refusal(14);
            }
            definition = super::item_look::typed_definition(index, reference);
        }
        let command = CommandRef::new(admitted.game_session_id, CommandId::new(id).ok()?);
        let mutation = MarketMutation {
            command,
            request,
            definition,
            town: town?,
        };
        owner
            .states
            .command_ingress
            .retain_committed_receipt(&admitted, mutation.receipt_key(fence).ok()?);
        // The entitlement is now in memory. Check it together with
        // the account binding while re-proving the runtime admission.
        let current = || reprove(premium_account).err();
        let mut committed = owner
            .root
            .commit_market_checked(
                owner.character, owner.holder, fence, mutation.clone(), end, &current,
            ).await;
        let unknown = matches!(
            &committed,
            Err(crate::durability::DurabilityError::CommitOutcomeUnknown)
        );
        if unknown {
            // The first commit may have landed. The same command reads its receipt, or
            // writes once when nothing was stored.
            committed = owner
                .root
                .commit_market_checked(
                    owner.character, owner.holder, fence, mutation, end, &current,
                ).await;
        }
        let (reply, changes) = match committed {
            // A refusal without a stored outcome (action 0) cannot settle an unknown commit.
            Ok((reply, changes)) if !unknown || reply.action != 0 => (reply, changes),
            Err(error) if !unknown && market_retryable(&error) => return refusal(BUSY),
            // Preserve command replay when the mutation cannot supply a receipt.
            unresolved => {
                let error = unresolved.err().map_or("commit_outcome_unknown", |error| {
                    super::durability_error_token(&error)
                });
                super::operator_event(&format!(
                    "event=market_command_unresolved action={} error={error} command_id={id}",
                    request.action,
                ));
                return None;
            }
        };
        memory.learn(changes);
        if reply.code == 1 && matches!(request.action, 5 | 6) {
            // Placement has committed. Matching can also resume on the World
            // scheduler, so its availability cannot invalidate this receipt.
            if let Ok((_, changes)) = owner.root.advance_market_by(
                owner.character, owner.holder, admitted.world_id, end,
            ).await {
                memory.learn(changes);
            }
            memory.ask_for_jobs();
        }
        return encode_mutation_reply(admitted.continuity.selected_capabilities, &reply);
    }
    let key = definition.map(|d| d.production_key).unwrap_or_default();
    let known = match request.action {
        1 => Some((Vec::new(), false)),
        2 => memory.offers_of(&key, request.page).map(|offers| (offers, false)),
        3 => memory.own_offers(*fence.character_id.as_bytes(), request.page),
        // The history of a Character has no bound and is asked for seldom, so it is read.
        _ => None,
    };
    let (offers, settlement_pending) = match known {
        Some(known) => known,
        None => {
            let page = match owner.root.query_market_by(
                owner.character, owner.holder, fence, request, key, end,
            ).await {
                Ok(page) => page,
                Err(error) => return read_failure(error),
            };
            if let Err(code) = reprove(None) {
                return refusal(code);
            }
            if page.settlement_pending {
                memory.ask_for_jobs();
            }
            (page.offers.into_iter().map(Shown::stored).collect(), page.settlement_pending)
        }
    };
    let mut rows = Vec::new();
    if request.action == 1 {
        let mut seen = 0_u32;
        for number in 1..=u32::MAX {
            let reference = NonZeroU32::new(number)?;
            let Some((key, revision)) = index.definition_at(reference) else {
                break;
            };
            if !marketable(native, key, revision) {
                continue;
            }
            if seen >= request.page * 32 {
                rows.push(MarketRow {
                    offer: [0; 16],
                    definition: number,
                    side: 0,
                    amount: 0,
                    price: 0,
                    state: 0,
                    anonymous: false,
                });
            }
            seen += 1;
            if rows.len() == 32 {
                break;
            }
        }
    } else {
        for offer in offers {
            let definition = &offer.definition;
            let Some(reference) =
                index.definition_ref(definition.family(), definition.key(), definition.revision())
            else {
                continue;
            };
            rows.push(offer.row(reference.get()));
        }
    }
    wire::encode_reply(&MarketReply {
        action: request.action,
        code: if settlement_pending { BUSY } else { 1 },
        offer: [0; 16],
        rows,
    })
    .ok()
}
