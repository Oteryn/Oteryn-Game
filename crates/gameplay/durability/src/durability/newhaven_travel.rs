//! Free tutorial departures retain their command receipt and pending arrival atomically.
//! Progress clears only in the actual placement consume transaction.
use super::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use super::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence, assert_gameplay_fence,
};
use super::character_tutorial::{TutorialProgressOutcome, tutorial_progress_in_transaction};
use super::db::{
    begin_semantic_transaction, commit_semantic_transaction, lock_admission_relations,
};
use super::npc_travel::{PendingArrival, read_fenced};
use super::runtime_scope_assignment::NodeIncarnationProof;
use super::{DurabilityError, DurabilityRoot};
use crate::foundation::CommandRef;
use oteryn_gameplay_content::content::newhaven_travel::NewhavenRoute;
use oteryn_gameplay_quests::tutorial::{TutorialEvent, tutorial_transition};
use sqlx::Row;

impl DurabilityRoot {
    /// `None` is a previously consumed or
    /// death-cancelled command, never permission to move again.
    pub async fn commit_newhaven_travel(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        command: CommandRef,
        arrival: PendingArrival,
        route: NewhavenRoute,
    ) -> Result<Option<PendingArrival>, CharacterProgressionError> {
        if !matches!(
            fence.runtime_scope,
            crate::foundation::RuntimeScopeRefV1::Channel { .. }
        ) || command.game_session_id() != fence.game_session_id
            || arrival.world_id != fence.runtime_scope.world_id()
            || (
                arrival.destination.x,
                arrival.destination.y,
                arrival.destination.floor,
            ) != route.destination()
        {
            return Err(CharacterProgressionError::InvalidInput);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn().await?.run(move |holder,deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder,deadline).await?;
            assert_recovery_fence(&mut tx,&recovery).await?;
            lock_admission_relations(&mut tx).await?;
            let receipt_query = || sqlx::query("SELECT route,occurrence_id::text,arrived_at IS NOT NULL AS settled FROM game_newhaven_travel_receipts WHERE character_id=encode($1,'hex')::uuid AND game_session_id=encode($2,'hex')::uuid AND command_id=$3::text::numeric(20,0)")
                .bind(fence.character_id.as_bytes().as_slice()).bind(fence.game_session_id.as_bytes().as_slice())
                .bind(command.command_id().get().to_string());
            let mut previous = receipt_query().fetch_optional(&mut *tx).await?;
            if let Some(row) = &previous && row.try_get::<bool, _>("settled")? {
                if let Err(error) = super::character_progression::observe_gameplay_fence(&mut tx, &fence, &node).await? {
                    return Ok(Err(error));
                }
                let occurrence = super::character_progression::uuid_text(row.try_get("occurrence_id")?)?;
                if row.try_get::<String, _>("route")? != route.key() || occurrence != arrival.occurrence.as_bytes() {
                    return Ok(Err(CharacterProgressionError::ConflictingOccurrence));
                }
                super::db::commit_semantic_read(tx, deadline).await?;
                return Ok(Ok(None));
            }
            if let Err(error) = assert_gameplay_fence(&mut tx,&fence,&node).await? {return Ok(Err(error));}
            if previous.is_none() {
                previous = receipt_query().fetch_optional(&mut *tx).await?;
            }
            if let Some(previous) = previous {
                let occurrence = super::character_progression::uuid_text(previous.try_get("occurrence_id")?)?;
                if previous.try_get::<String,_>("route")? != route.key() || occurrence != arrival.occurrence.as_bytes() {
                    return Ok(Err(CharacterProgressionError::ConflictingOccurrence));
                }
                let pending = read_fenced(&mut tx,&recovery,&node,fence).await.map_err(|_|DurabilityError::InvalidStoredState)?;
                commit_semantic_transaction(tx,deadline).await?;
                return Ok(Ok(pending.filter(|row| row.occurrence == arrival.occurrence)));
            }
            let level: Option<i64> = sqlx::query_scalar("SELECT level FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid")
                .bind(fence.character_id.as_bytes().as_slice()).fetch_optional(&mut *tx).await?;
            let blocked = super::pvp_state::load_pvp_state(&mut tx,fence.character_id).await?
                .is_some_and(|row| row.pz_block_remaining_ms.is_some() || row.kill_block_remaining_ms.is_some());
            let obligation: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_pending_respawns WHERE character_id=encode($1,'hex')::uuid) OR EXISTS(SELECT 1 FROM game_character_pending_arrivals WHERE character_id=encode($1,'hex')::uuid)")
                .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&mut *tx).await?;
            let cooldown: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_newhaven_travel_receipts WHERE character_id=encode($1,'hex')::uuid AND arrived_at > clock_timestamp()-interval '3 seconds')")
                .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&mut *tx).await?;
            if level.and_then(|level|u32::try_from(level).ok()).unwrap_or(0) < route.min_level() || obligation || (route == NewhavenRoute::Seagull && (blocked || cooldown)) {
                return Ok(Err(CharacterProgressionError::InvalidInput));
            }
            sqlx::query("INSERT INTO game_newhaven_travel_receipts(character_id,game_session_id,command_id,occurrence_id,route) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric(20,0),encode($4,'hex')::uuid,$5)")
                .bind(fence.character_id.as_bytes().as_slice()).bind(fence.game_session_id.as_bytes().as_slice())
                .bind(command.command_id().get().to_string()).bind(arrival.occurrence.as_bytes().as_slice()).bind(route.key()).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_character_pending_arrivals(character_id,occurrence_id,world_id,tile_x,tile_y,tile_floor) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4,$5,$6)")
                .bind(fence.character_id.as_bytes().as_slice()).bind(arrival.occurrence.as_bytes().as_slice())
                .bind(arrival.world_id.as_bytes().as_slice()).bind(arrival.destination.x).bind(arrival.destination.y).bind(arrival.destination.floor).execute(&mut *tx).await?;
            commit_semantic_transaction(tx,deadline).await?;
            Ok(Ok(Some(arrival)))
        })).await?
    }
}

/// Called after an actual placement, under the same root lock as arrival consumption.
pub(super) async fn complete_in_transaction(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    node: &NodeIncarnationProof,
    fence: CurrentCharacterGameplayFence,
    occurrence: super::npc_travel::TravelOccurrence,
) -> Result<(), DurabilityError> {
    let character = fence.character_id;
    let completed = sqlx::query("UPDATE game_newhaven_travel_receipts SET arrived_at=clock_timestamp() WHERE character_id=encode($1,'hex')::uuid AND occurrence_id=encode($2,'hex')::uuid AND arrived_at IS NULL RETURNING route,request_binding IS NOT NULL AS donor_route")
        .bind(character.as_bytes().as_slice()).bind(occurrence.as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
    if completed.as_ref().is_some_and(|row| {
        row.try_get::<String, _>("route")
            .is_ok_and(|route| route == "targuna")
            && row
                .try_get::<bool, _>("donor_route")
                .is_ok_and(|paid| !paid)
    }) {
        // Crystal anna.lua:103-107 and lib/tables/town.lua:29-30: Targuna town 34
        // only after placement. Both remain in this arrival-consumption transaction.
        let root = assert_gameplay_fence(tx, &fence, node)
            .await?
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        let before: Option<i32> = sqlx::query_scalar(
            "SELECT town_id FROM game_character_home_towns WHERE character_id=encode($1,'hex')::uuid"
        ).bind(character.as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
        super::character_home_town::write_in_transaction(
            tx,
            fence,
            &root,
            before.unwrap_or(33),
            34,
        )
        .await?;
    }
    if let Some(row) = &completed
        && row.try_get::<bool, _>("donor_route")?
    {
        // Crystal counts after teleport, not after payment. Only the existing paid
        // donor-route receipt has a request binding; tutorial departures do not.
        use oteryn_gameplay_progression::achievement_granters::{
            HIGH_FLYER, SHIPS_KOBOLD, STEAMPUNKED, TRAVEL_SOURCE_KIND,
        };
        let route: &str = row.try_get("route")?;
        // These two authored expedition transfers retain travel receipts without granting ship progress.
        if !matches!(
            route,
            "oteryn:service.travel.arden_cole/radiant_expedition"
                | "oteryn:service.travel.mira_sedge/mainland_quay"
        ) {
            super::account_achievement::add_progress(
                tx,
                character,
                SHIPS_KOBOLD.key,
                SHIPS_KOBOLD.total,
                TRAVEL_SOURCE_KIND,
                &occurrence.as_bytes(),
            )
            .await?;
        }
        let travel =
            if oteryn_gameplay_content::content::npc_catalogue::travel::is_carpet_route(route) {
                // TibiaWiki page 62852, revision 844207: actual magic carpet arrivals.
                Some(HIGH_FLYER)
            } else if route.split_once('/').is_some_and(|(service, _)| {
                matches!(
                    service.strip_prefix("oteryn:service.travel."),
                    Some(
                        "brodrosch"
                            | "gurbasch"
                            | "junkar"
                            | "junkar_mines"
                            | "junkar_robsons"
                            | "junkar_thais"
                            | "thorgrin"
                    )
                )
            }) {
                // TibiaWiki page 62789, revision 844371 and Steamship's operator list.
                Some(STEAMPUNKED)
            } else {
                None
            };
        if let Some(travel) = travel {
            super::account_achievement::add_progress(
                tx,
                character,
                travel.key,
                travel.total,
                TRAVEL_SOURCE_KIND,
                &occurrence.as_bytes(),
            )
            .await?;
        }
    }
    // Native Departed/false/false represents the donor resets to -1 of
    // newhavenCitizen/Hunting/NewLootTheCorruptor (storages.lua:3125-3127, 48031..48033).
    if completed.as_ref().is_some_and(|row| {
        row.try_get::<String, _>("route")
            .is_ok_and(|route| matches!(route.as_str(), "rookgaard" | "targuna"))
    }) && let TutorialProgressOutcome::Read(Some(stored)) =
        tutorial_progress_in_transaction(tx, character, None).await?
        && let Some(next) = tutorial_transition(
            true,
            Some(stored.progress),
            TutorialEvent::Departure,
            "none",
            false,
        )
    {
        tutorial_progress_in_transaction(tx, character, Some((stored.version, next.progress)))
            .await?;
    }
    Ok(())
}
