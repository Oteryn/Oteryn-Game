//! Paid routes participate in the existing item fee, travel receipt and arrival transaction.
use super::*;
use crate::durability::quest_world_callback::transport;
use crate::durability::character_progression::assert_gameplay_fence;
use crate::durability::db::begin_type2_transaction;
use crate::durability::item_fee_burn::{FeeBurnError, FeeBurnRequest, burn_fee_in_transaction};
use crate::durability::item_mint_audit::Type2Transaction;
use crate::durability::quest_state::credit_postman_passage;
use oteryn_gameplay_content::content::npc_catalogue::travel::{POSTMAN_TOUR_TRACK, TravelRoute};
use sha2::{Digest, Sha256};

#[path = "clear_gate.rs"]
mod clear_gate;
#[path = "diversion.rs"]
mod diversion;
#[path = "item_fare.rs"]
mod item_fare;
#[path = "sail_pass.rs"]
mod sail_pass;
#[path = "ticket.rs"]
mod ticket;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TravelRefusal {
    UnavailableRoute,
    HoneymoonIneligible,
    SinbeardCheese,
    PremiumRequired,
    ScarabCheese { carpet: bool },
    CombatBlocked,
    Exhausted,
    ArrivalPending,
    StaleQuote,
    InsufficientFunds,
    TransferRestricted,
}

pub trait NpcTravelGate: Sync {
    fn travel_permitted(
        &self,
        tx: &mut Type2Transaction<'_>,
        account: [u8; 16],
    ) -> impl Future<Output = Result<bool, DurabilityError>> + Send;
}

impl<G: NpcTravelGate> NpcTravelGate for Option<&G> {
    async fn travel_permitted(
        &self,
        tx: &mut Type2Transaction<'_>,
        account: [u8; 16],
    ) -> Result<bool, DurabilityError> {
        match self {
            Some(gate) => gate.travel_permitted(tx, account).await,
            None => Ok(false),
        }
    }
}

#[derive(Debug, Clone)]
pub struct PaidTravelRequest {
    pub command: crate::foundation::CommandRef,
    pub arrival: PendingArrival,
    pub route: TravelRoute,
    pub postman_catalogue: Option<std::sync::Arc<oteryn_gameplay_quests::quest::QuestStateCatalogue>>,
    /// The active native Item generation for crossings that may consume a carried item.
    pub sail_pass_content_digest: Option<[u8; 32]>,
    pub fee: FeeBurnRequest,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TravelRules {
    pub(in crate::durability) non_ship_routes: [&'static str; 2],
    pub harlow_return: &'static str,
    pub rascalio_cell: (i32, i32, i16),
    pub ticket_cell: (u16, u16, i8),
    pub treasure_cell: (u16, u16, i8),
    pub jack_fate: &'static str,
    pub storm_route: &'static str,
    pub storm_one_in: u8,
    pub wreck_level: u32,
    pub wreck_cell: (i32, i32, i16),

    cheese: &'static str,
    yalahar_default: &'static str,
    yalahar_prefix: &'static str,
    yalahar_counter: &'static str,
    yalahar_minimum: i64,
    sail_pass: &'static str,
    fearless: &'static str,
    pelagia: &'static str,
    haunted_route: &'static str,
    honeymoon_service: &'static str,
    honeymoon_route: &'static str,
    sinbeard: &'static str,
    chemar: &'static str,
    tiberius: &'static str,
    waverider: &'static str,
    pub ticket_route: &'static str,
    pub treasure_route: &'static str,
    ticket_track: &'static str,
    ticket_seconds: u32,
    ticket_fare: u64,
    carpet_track: &'static str,
    ship_track: &'static str,
    carpet_stage: i64,
    ship_rank: i64,
    discount: u64,
    pub harlow: &'static str,
    pub introduction_route: &'static str,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static TRAVEL_RULES: std::sync::LazyLock<TravelRules> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/services/travel/paid-route-rules.json"
    ))
    .expect("invalid services/travel/paid-route-rules.json")
});

#[test]
fn loads_travel_rules() {
    assert!(TRAVEL_RULES.ticket_seconds > 0 && TRAVEL_RULES.ticket_fare > TRAVEL_RULES.discount);
}

oteryn_gameplay_domain::content_profile!(include_str!("../../../../../../content/services/travel/ghostship.json"),
    destination: (i32,i32,i16),
);

impl PaidTravelRequest {
    // Crystal 201189f8, data-global/npc/captain_fearless.lua:85–98.
    pub const GHOSTSHIP_DESTINATION: LastPositionCell = LastPositionCell {
        x: PROFILE.destination.0,
        y: PROFILE.destination.1,
        floor: PROFILE.destination.2,
    };

    pub fn is_haunted_darashia(route: &TravelRoute) -> bool {
        [TRAVEL_RULES.fearless, TRAVEL_RULES.pelagia].contains(&route.service.as_str())
            && route.route.key == TRAVEL_RULES.haunted_route
    }

    fn matches_destination(&self) -> bool {
        let destination = &self.route.route.destination;
        let arrival = self.arrival.destination;
        (arrival.x, arrival.y, arrival.floor) == (destination.x, destination.y, destination.floor)
            || (Self::is_haunted_darashia(&self.route) && arrival == Self::GHOSTSHIP_DESTINATION)
    }
}

async fn quote(
    tx: &mut Type2Transaction<'_>,
    fence: CurrentCharacterGameplayFence,
    route: &TravelRoute,
    confirming: bool,
) -> Result<Result<u64, TravelRefusal>, DurabilityError> {
    if route.held
        || route.route.price > 1_000_000
        || !matches!(fence.runtime_scope, RuntimeScopeRefV1::Channel { .. })
    {
        return Ok(Err(TravelRefusal::UnavailableRoute));
    }
    if route.service == TRAVEL_RULES.honeymoon_service
        && route.route.key == TRAVEL_RULES.honeymoon_route
        && !crate::durability::npc_marriage::eligible_for_honeymoon(tx, fence).await?
    {
        return Ok(Err(TravelRefusal::HoneymoonIneligible));
    }
    if transport::blocked(
        tx, fence.character_id.as_bytes(), fence.runtime_scope.world_id().as_bytes(),
        transport::Route::Service(&route.service),
    ).await? {
        return Ok(Err(TravelRefusal::UnavailableRoute));
    }
    let sinbeard = route.service == TRAVEL_RULES.sinbeard;
    // The quote and settlement both run under the fenced Character root lock.
    // Global Travelling Trader Wednesday bars boats. Crystal chemar.lua:62-64
    // supplies the carpet restriction where Global is silent. The carried
    // projection includes nested bags.
    if (route.boat && (!sinbeard || confirming))
        || (route.carpet && route.service == TRAVEL_RULES.chemar)
    {
        let has_cheese: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1
                FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) carried
                JOIN game_item_instances item ON item.item_instance_id = carried.item
                WHERE item.definition_family = 'Item'
                  AND item.definition_production_key = $3
                  AND item.lifecycle = 1)",
        )
        .bind(fence.character_id.as_bytes().as_slice())
        .bind(fence.runtime_scope.world_id().as_bytes().as_slice())
        .bind(TRAVEL_RULES.cheese)
        .fetch_one(&mut ***tx)
        .await?;
        if has_cheese && sinbeard { return Ok(Err(TravelRefusal::SinbeardCheese)); }
        if has_cheese {
            return Ok(Err(TravelRefusal::ScarabCheese { carpet: route.carpet }));
        }
    }
    if route.is_transfer_platform() {
        // Game-owned checks run both when Sharon offers the platform and when the
        // player accepts. Platform separately owns purchase, destination and cooldown.
        let blocked: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM game_character_pvp_state WHERE character_id=encode($1,'hex')::uuid AND skull IN (1,2) AND skull_until>clock_timestamp())
                 OR EXISTS(SELECT 1 FROM game_guild_members WHERE character_id=encode($1,'hex')::uuid AND rank_level=1)
                 OR EXISTS(SELECT 1 FROM game_coin_market_offers WHERE character_id=encode($1,'hex')::uuid AND state IN (0,1,2) AND remaining>0)",
        ).bind(fence.character_id.as_bytes().as_slice()).fetch_one(&mut ***tx).await?;
        if blocked {
            return Ok(Err(TravelRefusal::TransferRestricted));
        }
    }
    if let Some(requirement) = &route.return_origin {
        let last =
            super::return_port::latest(tx, *fence.character_id.as_bytes(), requirement).await?;
        if !requirement.permits_latest_completed(last.as_deref()) {
            return Ok(Err(TravelRefusal::UnavailableRoute));
        }
    }
    for change in &route.world_changes {
        if !crate::durability::world_event::change_active(tx, fence.runtime_scope.world_id(), change)
            .await?
        {
            return Ok(Err(TravelRefusal::UnavailableRoute));
        }
    }
    if let Some(callback) = &route.partial_quest_callback
        && (callback.track != POSTMAN_TOUR_TRACK
            || route.postman_tour_passage() != Some((callback.stage, callback.next_stage)))
    {
        // Keep unfinished donor callbacks held. The settled Postman passage still
        // carries legacy callback metadata in the receipt binding.
        let needs_settlement: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM game_character_quest_tracks
              WHERE character_id=encode($1,'hex')::uuid AND track_key=$2 AND value=$3)",
        )
        .bind(fence.character_id.as_bytes().as_slice())
        .bind(&callback.track)
        .bind(callback.stage)
        .fetch_one(&mut ***tx)
        .await?;
        if needs_settlement {
            return Ok(Err(TravelRefusal::UnavailableRoute));
        }
    }
    if route.yalahar_gate || route.yalahar_town_gate.is_some() {
        let town = route
            .yalahar_town_gate
            .as_deref()
            .unwrap_or(TRAVEL_RULES.yalahar_default);
        let track = format!("{}{town}", TRAVEL_RULES.yalahar_prefix);
        let permitted: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND ((track_key=$2 AND value=1) OR (track_key=$3 AND value>=$4)))")
            .bind(fence.character_id.as_bytes().as_slice())
            .bind(track)
            .bind(format!("{}{}", TRAVEL_RULES.yalahar_prefix, TRAVEL_RULES.yalahar_counter))
            .bind(TRAVEL_RULES.yalahar_minimum)
            .fetch_one(&mut ***tx).await?;
        if !permitted {
            return Ok(Err(TravelRefusal::UnavailableRoute));
        }
    }
    if let Some(track) = &route.quest_gate {
        let permitted: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2 AND value>=1)")
            .bind(fence.character_id.as_bytes().as_slice()).bind(track).fetch_one(&mut ***tx).await?;
        if !permitted {
            return Ok(Err(TravelRefusal::UnavailableRoute));
        }
    }
    for requirement in &route.route.required_quest_tracks {
        let permitted: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM game_character_quest_tracks
              WHERE character_id=encode($1,'hex')::uuid AND track_key=$2
                AND value >= $3 AND ($4::bigint IS NULL OR value <= $4))",
        )
        .bind(fence.character_id.as_bytes().as_slice())
        .bind(&requirement.track)
        .bind(requirement.minimum)
        .bind(requirement.maximum)
        .fetch_one(&mut ***tx)
        .await?;
        if !permitted {
            return Ok(Err(TravelRefusal::UnavailableRoute));
        }
    }
    if let Some(track) = &route.quest_clear_gate
        && !clear_gate::permitted(tx, fence.character_id, track).await?
    {
        return Ok(Err(TravelRefusal::UnavailableRoute));
    }
    let mut base_fare = if route.accepts_sail_pass()
        && sail_pass::carried(tx, fence, TRAVEL_RULES.sail_pass).await?
    {
        0
    } else {
        route.route.price
    };
    if let Some(requirement) = &route.ticket
        && !(route.service == TRAVEL_RULES.tiberius
            && route.return_origin.is_some())
        && !ticket::permitted(tx, fence.character_id, requirement).await?
    {
        if (route.route.key != TRAVEL_RULES.ticket_route
            && !(route.service == TRAVEL_RULES.waverider
                && route.route.key == TRAVEL_RULES.treasure_route))
            || base_fare != 0
            || requirement.track != TRAVEL_RULES.ticket_track
            || requirement.valid_for_seconds != TRAVEL_RULES.ticket_seconds
        {
            return Ok(Err(TravelRefusal::UnavailableRoute));
        }
        base_fare = TRAVEL_RULES.ticket_fare;
    }
    let level: Option<i64> = sqlx::query_scalar("SELECT level FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid")
        .bind(fence.character_id.as_bytes().as_slice()).fetch_optional(&mut ***tx).await?;
    if level.is_none_or(|level| level < i64::from(route.route.min_level.unwrap_or(0))) {
        return Ok(Err(TravelRefusal::UnavailableRoute));
    }
    let blocked = crate::durability::pvp_state::load_pvp_state(tx, fence.character_id)
        .await?
        .is_some_and(|row| {
            row.pz_block_remaining_ms.is_some() || row.kill_block_remaining_ms.is_some()
        });
    if blocked {
        return Ok(Err(TravelRefusal::CombatBlocked));
    }
    let cooldown: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_newhaven_travel_receipts WHERE character_id=encode($1,'hex')::uuid AND arrived_at>clock_timestamp()-interval '3 seconds')")
        .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&mut ***tx).await?;
    if cooldown {
        return Ok(Err(TravelRefusal::Exhausted));
    }
    let pending: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_pending_arrivals WHERE character_id=encode($1,'hex')::uuid) OR EXISTS(SELECT 1 FROM game_character_pending_respawns WHERE character_id=encode($1,'hex')::uuid)")
        .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&mut ***tx).await?;
    if pending {
        return Ok(Err(TravelRefusal::ArrivalPending));
    }
    // Carpets: completed mission 6. Ships: Grand Postman rank, never ExampleQuest.
    let discount: bool = if route.postman {
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2 AND value>=$3)")
            .bind(fence.character_id.as_bytes().as_slice()).bind(if route.carpet {TRAVEL_RULES.carpet_track} else {TRAVEL_RULES.ship_track}).bind(if route.carpet {TRAVEL_RULES.carpet_stage} else {TRAVEL_RULES.ship_rank}).fetch_one(&mut ***tx).await?
    } else {
        false
    };
    Ok(Ok(base_fare.saturating_sub(if discount {
        TRAVEL_RULES.discount
    } else {
        0
    })))
}

impl DurabilityRoot {
    pub async fn quote_npc_travel<G: NpcTravelGate>(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        route: TravelRoute,
        gate: &G,
    ) -> Result<Result<u64, TravelRefusal>, CharacterProgressionError> {
        Ok(self
            .quote_npc_passage(authority, node, fence, route, gate)
            .await?
            .map(|(fare, _)| fare))
    }

    pub async fn quote_npc_passage<G: NpcTravelGate>(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        route: TravelRoute,
        gate: &G,
    ) -> Result<Result<(u64, bool), TravelRefusal>, CharacterProgressionError> {
        Ok(self
            .quote_npc_choices(authority, node, fence, route, gate)
            .await?
            .map(|(fare, introduction, _)| (fare, introduction)))
    }

    /// Keep the cash price when offering a carried item so declining never pays.
    pub async fn quote_npc_choices<G: NpcTravelGate>(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        route: TravelRoute,
        gate: &G,
    ) -> Result<Result<(u64, bool, bool), TravelRefusal>, CharacterProgressionError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        let node = node.clone();
        let mut gate = gate;
        self.issue_semantic_pass_in_turn()
            .await?
            .run_with_context(&mut gate, move |holder, deadline, gate| {
                Box::pin(async move {
                    let mut tx = begin_type2_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    let permitted = premium(&mut tx, fence, &route, *gate).await?;
                    if let Err(error) = assert_gameplay_fence(&mut tx, &fence, &node).await? {
                        return Ok(Err(error));
                    }
                    if !permitted {
                        return Ok(Ok(Err(TravelRefusal::PremiumRequired)));
                    }
                    let result = quote(&mut tx, fence, &route,false).await?;
                    let introduction = if result.is_ok()
                        && route.service == TRAVEL_RULES.harlow
                        && route.route.key == TRAVEL_RULES.introduction_route
                    {
                        sqlx::query_scalar("SELECT NOT EXISTS(SELECT 1 FROM game_newhaven_travel_receipts WHERE character_id=encode($1,'hex')::uuid AND route=$2 AND arrived_at IS NOT NULL)")
                            .bind(fence.character_id.as_bytes().as_slice())
                            .bind(format!("{}/{}", TRAVEL_RULES.harlow, TRAVEL_RULES.introduction_route))
                            .fetch_one(&mut **tx).await?
                    } else {
                        false
                    };
                    let offer = if let Some((item, _)) = item_fare::payment(&route)
                        && matches!(result, Ok(fare) if fare > 0)
                    {
                        sail_pass::carried(&mut tx, fence, item).await?
                    } else { false };
                    tx.commit(deadline).await?;
                    Ok(Ok(result.map(|fare| (fare, introduction, offer))))
                })
            })
            .await?
    }

    pub(in crate::durability) async fn commit_npc_travel<G: NpcTravelGate>(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        request: PaidTravelRequest,
        gate: &G,
    ) -> Result<Result<Option<PendingArrival>, TravelRefusal>, CharacterProgressionError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        let node = node.clone();
        let mut gate = gate;
        self.issue_payment_pass().await?.run_with_context(&mut gate, move |holder, deadline, gate| Box::pin(async move {
            let mut tx = begin_type2_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            lock_admission_relations(&mut tx).await?;
            let arrival = request.arrival;
            let route = &request.route;
            let key = format!("{}/{}", route.service, route.route.key);
            let optional_payment = item_fare::payment(route).filter(|_| request.fee.fee_gold_units == 0);
            if request.command.game_session_id()!=fence.game_session_id
                || arrival.world_id!=fence.runtime_scope.world_id()
                || route.return_origin.as_ref().is_some_and(|requirement| !requirement.is_valid())
                || (route.accepts_sail_pass() || optional_payment.is_some()) != request.sail_pass_content_digest.is_some()
                || !request.matches_destination()
                || request.fee.cause != (crate::durability::item_fee_burn::FeeBurnCause::NpcTravel { service: route.service.clone(), occurrence: arrival.occurrence.as_bytes() })
            {return Ok(Err(CharacterProgressionError::InvalidInput));}
            let mut hash = Sha256::new();
            hash.update(b"oteryn:paid-travel-binding:v1");
            for change in &route.world_changes {
                hash.update(b"world-change");
                hash.update((change.len() as u64).to_be_bytes());
                hash.update(change.as_bytes());
            }
            if let Some(callback) = &route.partial_quest_callback {
                hash.update(b"partial-quest-callback:v1");
                hash.update((callback.track.len() as u64).to_be_bytes());
                hash.update(callback.track.as_bytes());
                hash.update(callback.stage.to_be_bytes());
                hash.update(callback.next_stage.to_be_bytes());
            }
            for text in [&route.service, &route.route.key, &route.keyword, &route.route.destination.coordinate_frame] {
                hash.update((text.len() as u64).to_be_bytes());
                hash.update(text.as_bytes());
            }
            hash.update(route.route.price.to_be_bytes());
            hash.update(route.route.min_level.unwrap_or(0).to_be_bytes());
            hash.update([u8::from(route.route.premium), u8::from(route.postman), u8::from(route.carpet), u8::from(route.held)]);
            // Preserve v1 bindings for receipts issued before this new route existed.
            if route.yalahar_gate { hash.update(b"yalahar-searoutes-gate:v1"); }
            if let Some(town) = &route.yalahar_town_gate { hash.update(town.as_bytes()); }
            if let Some(track) = &route.quest_gate { hash.update(track.as_bytes()); }
            if !route.route.required_quest_tracks.is_empty() {
                hash.update(b"quest-access:v1");
                hash.update((route.route.required_quest_tracks.len() as u64).to_be_bytes());
                for requirement in &route.route.required_quest_tracks {
                    hash.update((requirement.track.len() as u64).to_be_bytes());
                    hash.update(requirement.track.as_bytes());
                    hash.update(requirement.minimum.to_be_bytes());
                    hash.update([u8::from(requirement.maximum.is_some())]);
                    if let Some(maximum) = requirement.maximum {
                        hash.update(maximum.to_be_bytes());
                    }
                }
            }
            if let Some(track) = &route.quest_clear_gate { clear_gate::bind(&mut hash, track); }
            if let Some(requirement) = &route.ticket { ticket::bind(&mut hash, requirement); }
            if let Some(content_digest) = request.sail_pass_content_digest {
                if let Some((item, recipe)) = optional_payment {
                    hash.update(recipe.as_bytes());
                    hash.update(item.as_bytes());
                } else {
                    hash.update(b"targuna-sail-pass:v1");
                }
                hash.update(content_digest);
            }
            // None preserves existing v1 receipts; Some binds both port and selection group.
            if let Some(requirement) = &route.return_origin {
                hash.update(b"return-origin:v1");
                hash.update((requirement.inbound_routes.len() as u64).to_be_bytes());
                for text in std::iter::once(&requirement.return_from).chain(requirement.inbound_routes.iter()) {
                    hash.update((text.len() as u64).to_be_bytes());
                    hash.update(text.as_bytes());
                }
            }
            // Bind the exact selected arrival, including the Ghostship diversion, on replay.
            hash.update(arrival.destination.x.to_be_bytes());
            hash.update(arrival.destination.y.to_be_bytes());
            hash.update(arrival.destination.floor.to_be_bytes());
            hash.update(request.fee.fee_gold_units.to_be_bytes());
            hash.update(arrival.occurrence.as_bytes());
            hash.update(arrival.world_id.as_bytes());
            let binding = hash.finalize().to_vec();
            let receipt_query = || sqlx::query("SELECT request_binding,arrived_at IS NOT NULL AS settled FROM game_newhaven_travel_receipts WHERE character_id=encode($1,'hex')::uuid AND game_session_id=encode($2,'hex')::uuid AND command_id=$3::text::numeric(20,0)")
                .bind(fence.character_id.as_bytes().as_slice()).bind(fence.game_session_id.as_bytes().as_slice())
                .bind(request.command.command_id().get().to_string());
            let mut previous = receipt_query().fetch_optional(&mut **tx).await?;
            if let Some(row) = &previous && row.try_get::<bool, _>("settled")? {
                if let Err(error) = super::super::character_progression::observe_gameplay_fence(&mut tx, &fence, &node).await? {
                    return Ok(Err(error));
                }
                if row.try_get::<Option<Vec<u8>>, _>("request_binding")? != Some(binding) {
                    return Ok(Err(CharacterProgressionError::ConflictingOccurrence));
                }
                super::super::db::commit_semantic_read(tx.into_inner(), deadline).await?;
                return Ok(Ok(Ok(None)));
            }
            let permitted = premium(&mut tx, fence, &request.route, *gate).await?;
            if let Err(error) = assert_gameplay_fence(&mut tx, &fence, &node).await? {return Ok(Err(error));}
            if previous.is_none() {
                previous = receipt_query().fetch_optional(&mut **tx).await?;
            }
            if let Some(previous)=previous {
                if previous.try_get::<Option<Vec<u8>>,_>("request_binding")? != Some(binding) {return Ok(Err(CharacterProgressionError::ConflictingOccurrence));}
                let pending = read_fenced(&mut tx,&recovery,&node,fence).await.map_err(|_| DurabilityError::InvalidStoredState)?;
                tx.commit(deadline).await?;
                return Ok(Ok(Ok(pending.filter(|row| row.occurrence==arrival.occurrence))));
            }
            if !permitted {return Ok(Ok(Err(TravelRefusal::PremiumRequired)));}
            if !super::detour::valid(&mut tx, fence.character_id, &request).await? {return Ok(Ok(Err(TravelRefusal::StaleQuote)));}
            let fare = match quote(&mut tx, fence, route,true).await? {Ok(fare)=>fare,Err(refusal)=>return Ok(Ok(Err(refusal)))};
            let fare = if optional_payment.is_some() { 0 } else { fare };
            if fare!=request.fee.fee_gold_units {return Ok(Ok(Err(TravelRefusal::StaleQuote)));}
            // The quest writer owns the next Character revision. The item-only fare
            // binds to that revision and commits with the quest receipt and arrival.
            let mut fee_fence = fence;
            if let (Some(passage), Some(catalogue)) =
                (route.postman_tour_passage(), request.postman_catalogue.as_deref())
            {
                fee_fence.expected_character_revision =
                    credit_postman_passage(&mut tx, fence, request.command, passage, catalogue).await?;
            }
            if route.ticket.is_some() && fare > route.route.price {
                let Some(catalogue) = request.postman_catalogue.as_deref() else {
                    return Ok(Ok(Err(TravelRefusal::UnavailableRoute)));
                };
                let Some(revision) = crate::durability::quest_state::travora::purchase(
                    &mut tx, fence, request.command, &route.service, catalogue,
                ).await? else { return Ok(Ok(Err(TravelRefusal::UnavailableRoute))); };
                fee_fence.expected_character_revision = revision;
            }
            if fare>0 {
                match burn_fee_in_transaction(&mut tx,&fee_fence,&request.fee).await {
                    Ok(_) => (),
                    Err(FeeBurnError::InsufficientFunds | FeeBurnError::ChangeDoesNotFit | FeeBurnError::CapacityExceeded) => return Ok(Ok(Err(TravelRefusal::InsufficientFunds))),
                    Err(FeeBurnError::Unavailable(error)) => return Err(error),
                    Err(_) => return Ok(Err(CharacterProgressionError::InvalidInput)),
                }
            }
            let payment = optional_payment.or_else(|| (fare == 0 && route.accepts_sail_pass())
                .then_some((TRAVEL_RULES.sail_pass, sail_pass::REDEEM)));
            if let Some((content_digest, payment)) = request.sail_pass_content_digest.zip(payment) {
                match crate::durability::character_equipment::assert_current_equipment_in_transaction(
                    &mut tx, &recovery, &node, &fence.item_fence(), Some(request.command), content_digest,
                ).await {
                    Ok(_) => {},
                    Err(crate::durability::character_equipment::EquipmentError::Rejected(_)) => return Ok(Err(CharacterProgressionError::AuthorityRejected)),
                    Err(crate::durability::character_equipment::EquipmentError::Durability(error)) => return Err(error),
                    Err(crate::durability::character_equipment::EquipmentError::Database(error)) => return Err(error.into()),
                }
                if !sail_pass::redeem(&mut tx, fence, request.command, content_digest, &binding, payment).await? {
                    return Ok(Ok(Err(TravelRefusal::StaleQuote)));
                }
            }
            let base_fare = if payment.is_some() { 0 } else { route.route.price.max(fare) };
            sqlx::query("INSERT INTO game_newhaven_travel_receipts(character_id,game_session_id,command_id,occurrence_id,route,request_binding,fee_transaction_id,fare_gold_units,base_fare_gold_units,postman_discount_applied) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric(20,0),encode($4,'hex')::uuid,$5,$6,CASE WHEN $7 THEN encode($8,'hex')::uuid END,$9,$10,$11)")
                .bind(fence.character_id.as_bytes().as_slice()).bind(fence.game_session_id.as_bytes().as_slice()).bind(request.command.command_id().get().to_string()).bind(arrival.occurrence.as_bytes().as_slice()).bind(key).bind(binding).bind(fare>0).bind(request.fee.transaction_id.as_slice()).bind(i64::try_from(fare).map_err(|_| DurabilityError::InvalidStoredState)?).bind(i64::try_from(base_fare).map_err(|_| DurabilityError::InvalidStoredState)?).bind(fare<base_fare).execute(&mut **tx).await?;
            sqlx::query("INSERT INTO game_character_pending_arrivals(character_id,occurrence_id,world_id,tile_x,tile_y,tile_floor) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4,$5,$6)")
                .bind(fence.character_id.as_bytes().as_slice()).bind(arrival.occurrence.as_bytes().as_slice()).bind(arrival.world_id.as_bytes().as_slice()).bind(arrival.destination.x).bind(arrival.destination.y).bind(arrival.destination.floor).execute(&mut **tx).await?;
            tx.commit(deadline).await?;
            Ok(Ok(Ok(Some(arrival))))
        })).await?
    }
}

async fn premium<G: NpcTravelGate>(
    tx: &mut Type2Transaction<'_>,
    fence: CurrentCharacterGameplayFence,
    route: &TravelRoute,
    gate: &G,
) -> Result<bool, DurabilityError> {
    if !route.route.premium {
        return Ok(true);
    }
    let account: String = sqlx::query_scalar("SELECT account_id::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
        .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&mut ***tx).await?;
    gate.travel_permitted(tx, uuid_text(&account)?).await
}
