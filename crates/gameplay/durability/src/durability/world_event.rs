//! Immutable reset decision and session-fenced durable announcement observations.
use super::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use super::character_progression::{
    CharacterProgressionError, assert_item_only_fence, assert_runtime_scope_fence,
    observe_item_only_fence,
};
use super::db::{
    begin_semantic_transaction, commit_semantic_read, commit_semantic_transaction,
    lock_admission_relations,
};
use super::item_transfer::CurrentCharacterItemFence;
use super::runtime_scope_assignment::NodeIncarnationProof;
use super::{DurabilityError, DurabilityRoot};
use crate::foundation::{RuntimeScopeRefV1, ScopeOwnershipGeneration, WorldId};
use oteryn_gameplay_encounter_rules::raid::RaidCatalogue;
use oteryn_gameplay_world_change::owner::SeasonalWindow;
use oteryn_gameplay_world_change::scheduled::announcement_for_epoch;
use oteryn_protocol_oteryn::world_event::{
    WorldEventState, decode_world_event_state, encode_world_event_state,
};
use sqlx::{Postgres, Row, Transaction};
use std::sync::OnceLock;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Announcements<'a> {
    halloween: &'a str,
    christmas: &'a str,
    piece_of_cake: &'a str,
    autumn_vintage: &'a str,
    flower_month: &'a str,
    fury_gates: &'a str,
    grimvale: &'a str,
    their_masters_voice: &'a str,
    last_shipments: &'a str,
    potions: &'a str,
    lightbearer: &'a str,
    fafnar: &'a str,
}

#[allow(
    clippy::expect_used,
    reason = "invalid embedded text is a build defect"
)]
static ANNOUNCEMENTS: std::sync::LazyLock<Announcements<'static>> =
    std::sync::LazyLock::new(|| {
        let source =
            include_str!("../../../../../content/encounters/world-changes/announcements.json");
        assert!(source.trim_start().starts_with('{'));
        serde_json::from_str(source).expect("invalid announcements text")
    });

#[test]
fn embedded_announcements_loads() {
    std::sync::LazyLock::force(&ANNOUNCEMENTS);
}

mod announcements;
pub mod bank_robbery;
mod board;
pub mod changes;
pub mod production;
pub(crate) mod timed_objects;
pub mod vintage;
pub mod competition;
pub(super) mod minigame;

#[path = "world_event/occurrence.rs"]
mod occurrence;
mod seasonal;

#[path = "world_event/scenario.rs"]
pub(super) mod scenario;

pub(super) fn prepare_catalogue()
-> Result<oteryn_gameplay_world_change::rules::Catalogue, DurabilityError> {
    oteryn_gameplay_world_change::rules::Catalogue::embedded()
        .map_err(|_| DurabilityError::InvalidStoredState)
}

pub mod creature_cycle;
pub(crate) mod rounds;

async fn seasonal_for_epoch(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    epoch: u64,
) -> Result<Vec<String>, DurabilityError> {
    // The reset owner resolves the Europe/Berlin Server Save. Read its immutable
    // activated date rather than the process's clock or a client-supplied month.
    let row = sqlx::query("SELECT extract(month FROM game_server_save_event_day(activated_at,legacy_six_am))::smallint AS month,extract(day FROM game_server_save_event_day(activated_at,legacy_six_am))::smallint AS day FROM game_world_reset_epochs WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=$2::text::numeric")
        .bind(world.as_bytes().as_slice()).bind(epoch.to_string()).fetch_one(&mut **tx).await?;
    let month = u8::try_from(row.try_get::<i16, _>("month")?)
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    let day = u8::try_from(row.try_get::<i16, _>("day")?)
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    Ok(
        oteryn_gameplay_foundation::scheduled_events::content_schedule()
            .seasonal_at(month, day)
            .into_iter()
            .map(str::to_owned)
            .collect(),
    )
}

/// Winterlight runs from the December 22 server save up to the January 10 server save.
pub const WINTERLIGHT_WINDOW: SeasonalWindow = SeasonalWindow {
    start: (12, 22),
    end: (1, 10),
};

/// TibiaWiki's recurring Tibia Anniversary, January 7 to the January 10 server save.
pub const TIBIA_ANNIVERSARY_WINDOW: SeasonalWindow = SeasonalWindow {
    start: (1, 7),
    end: (1, 10),
};

async fn active_server_save_day(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
) -> Result<Option<(u64, i32, (u8, u8))>, DurabilityError> {
    // Lock the pointer before reading its day, so a reset cannot change epochs
    // between the presence/exchange decision and the caller's commit.
    let epoch: Option<String> = sqlx::query_scalar(
        "SELECT reset_epoch::text FROM game_world_reset_active
         WHERE world_id=encode($1,'hex')::uuid FOR SHARE",
    )
    .bind(world.as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
    let Some(epoch) = epoch else {
        return Ok(None);
    };
    let epoch = epoch.parse().map_err(|_| DurabilityError::InvalidStoredState)?;
    let (year, month, day): (i32, i16, i16) = sqlx::query_as(
        "SELECT EXTRACT(YEAR FROM day)::integer,
                EXTRACT(MONTH FROM day)::smallint,EXTRACT(DAY FROM day)::smallint
         FROM (SELECT game_task_board_reset_day(encode($1,'hex')::uuid) AS day) reset",
    )
    .bind(world.as_bytes().as_slice()).fetch_one(&mut **tx).await?;
    Ok(Some((epoch, year, calendar_day(month, day)?)))
}

fn calendar_day(month: i16, day: i16) -> Result<(u8, u8), DurabilityError> {
    Ok((
        u8::try_from(month).map_err(|_| DurabilityError::InvalidStoredState)?,
        u8::try_from(day).map_err(|_| DurabilityError::InvalidStoredState)?,
    ))
}

pub(super) async fn winterlight_season(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
) -> Result<Option<i32>, DurabilityError> {
    // Name the event for its starting December, including the January days.
    Ok(active_server_save_day(tx, world)
        .await?
        .filter(|&(_, _, (month, day))| WINTERLIGHT_WINDOW.contains(month, day))
        .map(|(_, year, (month, _))| year - i32::from(month == 1)))
}

fn announcement(base: String, seasonal: &[String]) -> String {
    let mut parts = Vec::new();
    if !base.is_empty() {
        parts.push(base);
    }
    for key in seasonal {
        let name = match key.as_str() {
            "halloween" => ANNOUNCEMENTS.halloween,
            "christmas" => ANNOUNCEMENTS.christmas,
            "piece_of_cake" => ANNOUNCEMENTS.piece_of_cake,
            "autumn_vintage" => ANNOUNCEMENTS.autumn_vintage,
            _ => continue,
        };
        parts.push(format!("{name}."));
    }
    parts.join(" ")
}

fn flower_month_raid_admitted() -> bool {
    static ADMITTED: OnceLock<bool> = OnceLock::new();
    *ADMITTED.get_or_init(|| {
        RaidCatalogue::embedded().is_ok_and(|catalogue| {
            catalogue
                .active()
                .any(|raid| raid.key == "oteryn:raid.raid.dryad_invasion")
        })
    })
}

/// Called exclusively inside reset finalization, including unknown-commit replay.
pub(super) async fn record_reset(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    epoch: u64,
    is_new: bool,
    catalogue: &oteryn_gameplay_world_change::rules::Catalogue,
) -> Result<(), DurabilityError> {
    if epoch == 0 {
        return Err(DurabilityError::InvalidStoredState);
    }
    let announcement = announcement_for_epoch(epoch).unwrap_or_default();
    if is_new {
        let seasonal = seasonal_for_epoch(tx, world, epoch).await?;
        sqlx::query("INSERT INTO game_world_event_epochs(world_id,reset_epoch,active,announcement,seasonal_calendar_revision,seasonal_event_keys) VALUES(encode($1,'hex')::uuid,$2::text::numeric,$3,$4,1,$5) ON CONFLICT DO NOTHING")
        .bind(world.as_bytes().as_slice()).bind(epoch.to_string())
        .bind(!announcement.is_empty()).bind(announcement).bind(seasonal).execute(&mut **tx).await?;
seasonal::record(tx,world,epoch).await?;
    }
    let stored: (bool, String, i16, Vec<String>) = sqlx::query_as("SELECT active,announcement,seasonal_calendar_revision,seasonal_event_keys FROM game_world_event_epochs WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=$2::text::numeric")
        .bind(world.as_bytes().as_slice()).bind(epoch.to_string()).fetch_one(&mut **tx).await?;
    if (stored.0, stored.1.as_str()) != (!announcement.is_empty(), announcement)
        || stored.2 == 1 && stored.3 != seasonal_for_epoch(tx, world, epoch).await?
        || stored.2 == 0 && !stored.3.is_empty()
        || !matches!(stored.2, 0 | 1)
    {
        return Err(DurabilityError::InvalidStoredState);
    }
    capture_calendar(tx, world, epoch, catalogue).await?;
    changes::record(tx, world, epoch,is_new).await?;
    timed_objects::record_reset(tx, world, epoch).await?;
    super::world_event_outcomes::capture_reset(tx, world, epoch).await?;
    Ok(())
}

/// A pinned world's kill-count rule. Binding is immutable within an occurrence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorldChangeCounter {
    pub key: String,
    pub creature: String,
    pub goal: u32,
}

impl DurabilityRoot {
    /// Bind a source-qualified counter using the reconciled world owner. Reusing
    /// a key with a different rule is rejected rather than resetting progress.
    pub async fn bind_world_change_counter(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        world: WorldId,
        epoch: u64,
        rule: WorldChangeCounter,
    ) -> Result<(), DurabilityError> {
        use oteryn_gameplay_world_change::rules::{Counter, Definition, Schedule};
        self.bind_world_change_definition(
            authority,
            world,
            epoch,
            Definition {
                key: rule.key,
                schedule: Schedule::AtReset {
                    chance_permille: 1000,
                },
                counter: Some(Counter {
                    creature: rule.creature,
                    kills: rule.goal,
                    initial_active: false,
                    active_on_goal: true,
                }),
                sources: vec!["oteryn:production/world_event/bind_world_change_counter".into()],
            },
        )
        .await
    }

    /// Register one immutable rule in the current occurrence. Authored reset
    /// catalogues apply automatically at each save; this entry point also serves
    /// fenced native event producers that discover their rule during bootstrap.
    pub async fn bind_world_change_definition(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        world: WorldId,
        epoch: u64,
        definition: oteryn_gameplay_world_change::rules::Definition,
    ) -> Result<(), DurabilityError> {
        // Cooperative transitions must be registered with the immutable
        // scenario catalogue before the reset captures them.
        if matches!(definition.schedule, oteryn_gameplay_world_change::rules::Schedule::Cooperative { .. }) {
            return Err(DurabilityError::InvalidStoredState);
        }
        // Seasonal rates are owned by the authored catalogue pinned by reset.
        if matches!(
            definition.schedule,
            oteryn_gameplay_world_change::rules::Schedule::SeasonalReward { .. }
        ) {
            return Err(DurabilityError::InvalidStoredState);
        }
        definition
            .validate()
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            lock_admission_relations(&mut tx).await?;
            occurrence::lock(&mut tx, world).await?;
            let current: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_world_reset_active WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=$2::text::numeric)")
                .bind(world.as_bytes().as_slice()).bind(epoch.to_string()).fetch_one(&mut *tx).await?;
            if !current { return Err(DurabilityError::InvalidStoredState); }
            let bound = occurrence::load(&mut tx, world, epoch).await?;
            occurrence::capacity(&mut tx, world, epoch, &definition.key).await?;
            occurrence::insert(&mut tx, world, epoch, &bound, &definition).await?;
            commit_semantic_transaction(tx, deadline).await?;
            Ok(())
        })).await
    }

    /// One occurrence snapshot for NPC, spawn and map projection owners.
    pub async fn world_change_snapshot(
        &self,
        world: WorldId,
        epoch: u64,
    ) -> Result<oteryn_gameplay_world_change::daily::DailyWorldChanges, DurabilityError> {
        self.world_change_projection(world, epoch).await.map(|(daily, _)| daily)
    }

    /// Channel boot consumes the same pinned catalogue and calendar as the daily map.
    pub async fn world_change_projection(
        &self,
        world: WorldId,
        epoch: u64,
    ) -> Result<(
        oteryn_gameplay_world_change::daily::DailyWorldChanges,
        oteryn_gameplay_world_change::rules::SeasonalRewards,
    ), DurabilityError> {
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            lock_admission_relations(&mut tx).await?;
            let (month, day): (i16,i16) = sqlx::query_as("SELECT c.month,c.day FROM game_world_change_calendar c JOIN game_world_reset_active a USING(world_id,reset_epoch) WHERE c.world_id=encode($1,'hex')::uuid AND c.reset_epoch=$2::text::numeric")
                .bind(world.as_bytes().as_slice()).bind(epoch.to_string()).fetch_one(&mut *tx).await?;
            let bound = occurrence::load(&mut tx, world, epoch).await?;
            if i16::from(bound.month) != month || i16::from(bound.day) != day { return Err(DurabilityError::InvalidStoredState); }
            let rewards = bound.catalogue.seasonal_rewards(
                world.as_bytes(), epoch, bound.month, bound.day, &bound.native,
            );
            let mut changes = bound.native;
            let (phase, reward_until) = timed_objects::status(&mut tx, world, oteryn_gameplay_quests::quest::lightbearer::EVENT, None).await?;
            changes.lightbearer_active = phase == oteryn_gameplay_world_change::timed_objects::Phase::Active;
            changes.lightbearer_reward_until_ms = reward_until;
            // Same key order as definition and kill writers.
            changes.fury_gates = change_active(&mut tx, world, "fury_gates").await?.then_some(changes.fury_exit);
            changes.grimvale_full_moon = change_active(&mut tx, world, "grimvale").await?;
            if let Some(day)=changes::load(&mut tx,world,epoch).await? {changes.recipes=day.recipes;}
changes.lumberjack = change_active(&mut tx, world, "lumberjack").await?;
            changes.their_masters_voice = change_active(&mut tx, world, "their_masters_voice").await?;
            commit_semantic_transaction(tx, deadline).await?;
            Ok((changes, rewards))
        })).await
    }

    /// Horse Station boot projection is bound to the admitted reset, including
    /// on restart. Older occurrences without an escape row keep their stables.
    pub async fn horse_station_stabled(
        &self,
        world: WorldId,
        epoch: u64,
    ) -> Result<bool, DurabilityError> {
        if epoch == 0 {
            return Ok(false);
        }
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            lock_admission_relations(&mut tx).await?;
            let current: bool = sqlx::query_scalar("SELECT game_world_reset_map_epoch_current(encode($1,'hex')::uuid,$2::text::numeric)")
                .bind(world.as_bytes().as_slice()).bind(epoch.to_string()).fetch_one(&mut *tx).await?;
            let stabled = if current {
                occurrence::load(&mut tx, world, epoch).await?;
                let escaped: Option<bool> = sqlx::query_scalar("SELECT active FROM game_world_change_states WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=$2::text::numeric AND change_key='horse_station' FOR SHARE")
                    .bind(world.as_bytes().as_slice()).bind(epoch.to_string()).fetch_optional(&mut *tx).await?;
                !escaped.unwrap_or(false)
            } else {
                false
            };
            commit_semantic_transaction(tx, deadline).await?;
            Ok(stabled)
        })).await
    }

    /// Advisory read for dialogue and travel previews; mutation owners recheck in transaction.
    pub async fn world_change_active(
        &self,
        world: WorldId,
        key: &str,
    ) -> Result<bool, DurabilityError> {
        if key.is_empty() || key.len() > 100 {
            return Err(DurabilityError::InvalidStoredState);
        }
        let key = key.to_owned();
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    let active = change_active(&mut tx, world, &key).await?;
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(active)
                })
            })
            .await
    }

    /// The current epoch's committed Berlin server-save day. An initialized epoch
    /// zero has a date; an uninitialized World has no calendar.
    pub async fn active_server_save_day(
        &self,
        world: WorldId,
        expected_epoch: u64,
    ) -> Result<Option<(u8, u8)>, DurabilityError> {
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            let day = match active_server_save_day(&mut tx, world).await? {
                Some((epoch, _, day)) if epoch == expected_epoch => Some(day),
                None if expected_epoch == 0 => None,
                _ => return Err(DurabilityError::InvalidStoredState),
            };
            commit_semantic_read(tx, deadline).await?;
            Ok(day)
        })).await
    }

    /// Read the calendar captured atomically by reset finalization.
    pub async fn world_change_calendar(
        &self,
        world: WorldId,
        epoch: u64,
    ) -> Result<(u8, u8), DurabilityError> {
        let catalogue = prepare_catalogue()?;
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            lock_admission_relations(&mut tx).await?;
            let current: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_world_reset_active WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=$2::text::numeric)")
                .bind(world.as_bytes().as_slice()).bind(epoch.to_string()).fetch_one(&mut *tx).await?;
            if epoch == 0 || !current { return Err(DurabilityError::InvalidStoredState); }
            // Upgrade an already-existing epoch from its immutable activation time.
            capture_calendar(&mut tx, world, epoch, &catalogue).await?;
            let (month, day): (i16, i16) = sqlx::query_as("SELECT c.month,c.day FROM game_world_change_calendar c JOIN game_world_reset_active a USING(world_id,reset_epoch) WHERE c.world_id=encode($1,'hex')::uuid AND c.reset_epoch=$2::text::numeric")
                .bind(world.as_bytes().as_slice()).bind(epoch.to_string()).fetch_one(&mut *tx).await?;
            let calendar = calendar_day(month, day)?;
            commit_semantic_transaction(tx, deadline).await?;
            Ok(calendar)
        })).await
    }

    /// The calendar decisions already committed by the current reset, used by
    /// native seasonal NPC producers. A restart cannot activate a new season.
    pub async fn active_world_seasonal_events(
        &self,
        world: WorldId,
        expected_epoch: u64,
    ) -> Result<Vec<String>, DurabilityError> {
        self.run_unfenced_look(move |tx| Box::pin(async move {
            let row = sqlx::query("SELECT a.reset_epoch::text,e.seasonal_calendar_revision,e.seasonal_event_keys FROM game_world_reset_active a LEFT JOIN game_world_event_epochs e USING(world_id,reset_epoch) WHERE a.world_id=encode($1,'hex')::uuid")
                .bind(world.as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
            let mut events = if let Some(row) = row {
                let epoch: u64 = row.try_get::<String, _>(0)?.parse().map_err(|_| DurabilityError::InvalidStoredState)?;
                if epoch != expected_epoch { return Err(DurabilityError::InvalidStoredState); }
                if epoch == 0 { Vec::new() } else {
                    let revision: i16 = row.try_get(1)?;
                    let events: Vec<String> = row.try_get(2)?;
                    if revision == 1 && events != seasonal_for_epoch(tx, world, epoch).await?
                        || revision == 0 && !events.is_empty()
                        || !matches!(revision, 0 | 1) { return Err(DurabilityError::InvalidStoredState); }
                    events
                }
            } else if expected_epoch == 0 { Vec::new() } else { return Err(DurabilityError::InvalidStoredState); };
            if !events.iter().any(|key| key == vintage::EVENT)
                && vintage::extends_season(tx, world, expected_epoch).await? {
                events.push(vintage::EVENT.into());
            }
            Ok(events)
        })).await
    }
    /// Load the boot epoch only when its event decision exists. Unlike the map
    /// identity reader, this refuses nonzero epochs without an event binding;
    /// startup must never synthesize a missing decision or open admission.
    pub async fn active_world_event_epoch(
        &self,
        world: WorldId,
    ) -> Result<Option<u64>, DurabilityError> {
        self.run_unfenced_look(move |tx| Box::pin(async move {
            let row: Option<(String, bool)> = sqlx::query_as("SELECT a.reset_epoch::text,a.reset_epoch=0 OR EXISTS(SELECT 1 FROM game_world_event_epochs e WHERE (e.world_id,e.reset_epoch)=(a.world_id,a.reset_epoch)) FROM game_world_reset_active a WHERE a.world_id=encode($1,'hex')::uuid")
                .bind(world.as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
            let epoch = row.map(|(epoch, event_bound)| {
                if !event_bound { return Err(DurabilityError::InvalidStoredState); }
                epoch.parse().map_err(|_| DurabilityError::InvalidStoredState)
            }).transpose()?;
            Ok(epoch)
        })).await
    }

    /// Commit the current epoch's announcement observation before returning success.
    /// Replays retain the original bytes; a receipt never grants gameplay authority.
    pub async fn query_world_event(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        command_id: u64,
        expected_epoch: u64,
    ) -> Result<Vec<u8>, CharacterProgressionError> {
        let command = crate::foundation::CommandRef::new(
            fence.game_session_id,
            crate::foundation::CommandId::new(command_id).map_err(|_| CharacterProgressionError::InvalidInput)?,
        );
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            lock_admission_relations(&mut tx).await?;
            let world = fence.runtime_scope.world_id();
            const RECEIPT: &str = "SELECT result,uuid_send(character_id) AS character,uuid_send(world_id) AS world
                FROM game_world_event_query_receipts WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric";
            let mut receipt = super::db::read_command_receipt(&mut tx, RECEIPT, command, fence.character_id).await?;
            if receipt.is_some() {
                if let Err(error) = observe_item_only_fence(&mut tx, &fence, &node).await? {
                    return Ok(Err(error));
                }
            } else {
                if let Err(error) = assert_item_only_fence(&mut tx, &fence, &node).await? {
                    return Ok(Err(error));
                }
                receipt = super::db::read_command_receipt(&mut tx, RECEIPT, command, fence.character_id).await?;
            }
            // The shared save fence also permits reconnectable sessions. Player
            // commands require an active controller, even when replaying a receipt.
            let active: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid AND session_state=2 AND current_transport_ref IS NOT NULL)")
                .bind(fence.game_session_id.as_bytes().as_slice()).fetch_one(&mut *tx).await?;
            if !active {
                return Ok(Err(CharacterProgressionError::AuthorityRejected));
            }
            if let Some((matches_character, receipt)) = receipt {
                if !matches_character || receipt.try_get::<Vec<u8>, _>("world")? != world.as_bytes() {
                    return Err(DurabilityError::InvalidStoredState);
                }
                let bytes: Vec<u8> = receipt.try_get("result")?;
                decode_world_event_state(&bytes).map_err(|_| DurabilityError::InvalidStoredState)?;
                commit_semantic_transaction(tx, deadline).await?;
                return Ok(Ok(bytes));
            }
            // The admission relation lock also fences reset publication/activation.
            let row = sqlx::query("SELECT a.reset_epoch::text,e.active,e.announcement,e.seasonal_calendar_revision,e.seasonal_event_keys FROM game_world_reset_active a LEFT JOIN game_world_event_epochs e USING(world_id,reset_epoch) WHERE a.world_id=encode($1,'hex')::uuid")
                .bind(world.as_bytes().as_slice()).fetch_optional(&mut *tx).await?;
            let mut state = if let Some(row) = row {
                let epoch = row.try_get::<String,_>(0)?.parse::<u64>()
                    .map_err(|_| DurabilityError::InvalidStoredState)?;
                if epoch != expected_epoch {
                    return Ok(Err(CharacterProgressionError::AuthorityRejected));
                }
                if epoch == 0 {
                    WorldEventState { reset_epoch: 0, active: false, announcement: String::new() }
                } else {
                    let revision: i16 = row.try_get(3)?;
                    let seasonal: Vec<String> = row.try_get(4)?;
                    if revision == 1 && seasonal != seasonal_for_epoch(&mut tx, world, epoch).await?
                        || revision == 0 && !seasonal.is_empty()
                        || !matches!(revision, 0 | 1) { return Err(DurabilityError::InvalidStoredState); }
                    let base: String = row.try_get(2)?;
                    if row.try_get::<bool, _>(1)? != !base.is_empty()
                        || base != announcement_for_epoch(epoch).unwrap_or_default() {
                        return Err(DurabilityError::InvalidStoredState);
                    }
                    let announcement = announcement(base, &seasonal);
                    WorldEventState { reset_epoch: epoch, active: !announcement.is_empty(), announcement }
                }
            } else if expected_epoch == 0 {
                WorldEventState { reset_epoch: 0, active: false, announcement: String::new() }
            } else {
                return Ok(Err(CharacterProgressionError::AuthorityRejected));
            };
            if state.reset_epoch != 0 {
                let bound = occurrence::load(&mut tx, world, state.reset_epoch).await?;
                let decisions: Vec<(String, bool)> = sqlx::query_as("SELECT change_key,active FROM game_world_change_states WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=$2::text::numeric AND change_key IN ('fury_gates','grimvale','their_masters_voice') ORDER BY change_key LIMIT 3")
                    .bind(world.as_bytes().as_slice()).bind(state.reset_epoch.to_string()).fetch_all(&mut *tx).await?;
                if decisions.len() != 3 { return Err(DurabilityError::InvalidStoredState); }
                let mut names = Vec::new();
                // Crystal starts the admitted dryad cycle in June (flower_month.lua:49-65).
                if bound.native.flower_month && flower_month_raid_admitted() {
                    names.push(ANNOUNCEMENTS.flower_month);
                }
                for (key, active) in decisions {
                    if active {
                        names.push(match key.as_str() {
                            "fury_gates" => ANNOUNCEMENTS.fury_gates,
                            "grimvale" => ANNOUNCEMENTS.grimvale,
                            "their_masters_voice" => ANNOUNCEMENTS.their_masters_voice,
                            _ => return Err(DurabilityError::InvalidStoredState),
                        });
                    }
                }
                if !names.is_empty() {
                    if !state.announcement.is_empty() { state.announcement.push(' '); }
                    state.announcement.push_str("World changes: ");
                    state.announcement.push_str(&names.join(", "));
                    state.announcement.push('.');
                    state.active = true;
                }
            }
            if vintage::extends_season(&mut tx, world, state.reset_epoch).await? {
                if !state.announcement.is_empty() { state.announcement.push(' '); }
                state.announcement.push_str(ANNOUNCEMENTS.last_shipments);
                state.active = true;
            }
            if vintage::potion_bonus(&mut tx, world).await? {
                if !state.announcement.is_empty() { state.announcement.push(' '); }
                state.announcement.push_str(ANNOUNCEMENTS.potions);
                state.active = true;
            }
            use oteryn_gameplay_world_change::timed_objects::Phase;
            let timed_announcement = match timed_objects::status(&mut tx, world, oteryn_gameplay_quests::quest::lightbearer::EVENT, None).await?.0 {
                Phase::Active => ANNOUNCEMENTS.lightbearer,
                Phase::Reward => ANNOUNCEMENTS.fafnar,
                _ => "",
            };
            if !timed_announcement.is_empty()
                && state.announcement.len() + usize::from(!state.announcement.is_empty()) + timed_announcement.len()
                    <= oteryn_protocol_oteryn::world_event::MAX_ANNOUNCEMENT_BYTES
            {
                if !state.announcement.is_empty() { state.announcement.push(' '); }
                state.announcement.push_str(timed_announcement);
                state.active = true;
            }
            if state.reset_epoch != 0
                && let Some(message) = rounds::announcement(&mut tx, world).await?
            {
                if state.announcement.len() + 1 + message.len() >
                    oteryn_protocol_oteryn::world_event::MAX_ANNOUNCEMENT_BYTES
                {
                    state.announcement.clear();
                }
                if !state.announcement.is_empty() { state.announcement.push(' '); }
                state.announcement.push_str(&message);
                state.active = true;
            }
            if state.reset_epoch != 0
                && let Some(day) = changes::load(&mut tx, world, state.reset_epoch).await?
                && let Some(message) = oteryn_gameplay_world_change::breach::announcement(&day)
            {
                state.announcement = message.to_owned();
                state.active = true;
            }
            let bytes = encode_world_event_state(&state).map_err(|_| DurabilityError::InvalidStoredState)?;
            sqlx::query("INSERT INTO game_world_event_query_receipts(game_session_id,command_id,character_id,world_id,result) VALUES(encode($1,'hex')::uuid,$2::text::numeric,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5)")
                .bind(fence.game_session_id.as_bytes().as_slice()).bind(command_id.to_string())
                .bind(fence.character_id.as_bytes().as_slice()).bind(world.as_bytes().as_slice())
                .bind(&bytes).execute(&mut *tx).await?;
            commit_semantic_transaction(tx, deadline).await?;
            Ok(Ok(bytes))
        })).await?
    }
}

/// Read the active occurrence only; old epochs can never grant current progress.
pub(super) async fn change_active(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    key: &str,
) -> Result<bool, DurabilityError> {
    lock_admission_relations(tx).await?;
if oteryn_gameplay_world_change::seasonal::KEYS.contains(&key) {return seasonal::active(tx,world,key,None).await;}
    if let Some(active) = changes::contributions::gate(tx, world, key).await? {
        return Ok(active);
    }
    if key == creature_cycle::HORSE_STATION.key || key == creature_cycle::HORSE_STATION_STABLED {
        return creature_cycle::station_active(tx, world, key).await;
    }
    if key == "tibia_anniversary" {
        // Quote and settlement use the same committed server-save calendar as
        // seasonal NPCs. The active day stays locked through the transaction.
        return Ok(active_server_save_day(tx, world)
            .await?
            .is_some_and(|(_, _, (month, day))| TIBIA_ANNIVERSARY_WINDOW.contains(month, day)));
    }
    let row: Option<(String,bool)> = sqlx::query_as("SELECT s.reset_epoch::text,s.active FROM game_world_change_states s JOIN game_world_reset_active a USING(world_id,reset_epoch) WHERE s.world_id=encode($1,'hex')::uuid AND s.change_key=$2 FOR SHARE OF s")
        .bind(world.as_bytes().as_slice()).bind(key).fetch_optional(&mut **tx).await?;
    if let Some((epoch, active)) = row {
        let epoch = epoch
            .parse()
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        occurrence::load(tx, world, epoch).await?;
        return Ok(active && changes::load(tx, world, epoch).await?.is_some());
    }
    // The generic quest, callback and travel gates must also consume native
    // daily/counter bindings, rather than requiring a second synthetic state row.
    let epoch: Option<String> = sqlx::query_scalar("SELECT a.reset_epoch::text FROM game_world_reset_active a JOIN game_world_change_days d USING(world_id,reset_epoch) WHERE a.world_id=encode($1,'hex')::uuid")
        .bind(world.as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
    let Some(epoch) = epoch else {
        return Ok(false);
    };
    let epoch = epoch
        .parse()
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    use oteryn_gameplay_world_change::owner::{ContributionBinding, contribution_bindings};
    if let Some((_, binding)) = contribution_bindings().iter().find(|(change, _)| change == key) {
        let Some(funding_epoch) = ContributionBinding::funding_epoch(epoch) else {
            return Ok(false);
        };
        return Ok(changes::load(tx, world, epoch).await?.is_some()
            && binding.funded(changes::tally(tx, world, funding_epoch, binding.resource).await?));
    }
    if epoch == 0 {
        return Ok(false);
    }
    Ok(changes::load(tx, world, epoch)
        .await?
        .is_some_and(|day| oteryn_gameplay_world_change::owner::is_active(&day, key)))
}

/// Composed with the existing sealed lethal-occurrence receipt. Replay returns
/// before this hook; rollback of any award also rolls back the global counter.
pub(super) async fn capture_kill<const N: usize>(
    tx: &mut Transaction<'_, Postgres>,
    input: &super::party_kill_xp::PartyKillXpRequest<N>,
) -> Result<(), DurabilityError> {
    let Some(member) = input.members.first() else {
        return Err(DurabilityError::InvalidStoredState);
    };
    let world = member.fence.runtime_scope.world_id();
    let epoch: Option<String> = sqlx::query_scalar("SELECT a.reset_epoch::text FROM game_world_reset_active a WHERE a.world_id=encode($1,'hex')::uuid AND EXISTS(SELECT 1 FROM game_world_change_states s WHERE (s.world_id,s.reset_epoch)=(a.world_id,a.reset_epoch) AND s.creature_key=$2 AND s.counter<s.kill_goal)")
        .bind(world.as_bytes().as_slice()).bind(&input.creature).fetch_optional(&mut **tx).await?;
    let Some(epoch) = epoch else {
        return Ok(());
    };
    occurrence::load(
        tx,
        world,
        epoch
            .parse()
            .map_err(|_| DurabilityError::InvalidStoredState)?,
    )
    .await?;
    // Lock only unfinished counters in stable key order across Channels. A
    // concurrent completion must also leave the terminal row untouched.
    sqlx::query("WITH locked AS (SELECT s.world_id,s.reset_epoch,s.change_key FROM game_world_change_states s JOIN game_world_reset_active a USING(world_id,reset_epoch) WHERE s.world_id=encode($1,'hex')::uuid AND s.creature_key=$2 AND s.counter<s.kill_goal ORDER BY s.change_key FOR UPDATE OF s) UPDATE game_world_change_states s SET counter=s.counter+1,active=CASE WHEN s.counter=s.kill_goal-1 THEN s.goal_active ELSE s.active END FROM locked l WHERE (s.world_id,s.reset_epoch,s.change_key)=(l.world_id,l.reset_epoch,l.change_key)")
        .bind(world.as_bytes().as_slice()).bind(&input.creature).execute(&mut **tx).await?;
    Ok(())
}

async fn capture_calendar(
    tx: &mut Transaction<'_, Postgres>,
    world: WorldId,
    epoch: u64,
    catalogue: &oteryn_gameplay_world_change::rules::Catalogue,
) -> Result<(), DurabilityError> {
    occurrence::lock(tx, world).await?;
    let (month, day, legacy_month, legacy_day): (i16, i16, i16, i16) = sqlx::query_as(
        "SELECT EXTRACT(MONTH FROM save_day)::smallint,EXTRACT(DAY FROM save_day)::smallint,
                EXTRACT(MONTH FROM utc_day)::smallint,EXTRACT(DAY FROM utc_day)::smallint
         FROM (
             SELECT game_server_save_day(activated_at,legacy_six_am) AS save_day,
                    activated_at AT TIME ZONE 'UTC' AS utc_day
             FROM game_world_reset_epochs
             WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=$2::text::numeric
         ) dates",
    )
    .bind(world.as_bytes().as_slice()).bind(epoch.to_string()).fetch_one(&mut **tx).await?;
    let created = sqlx::query(
        "INSERT INTO game_world_change_calendar(world_id,reset_epoch,month,day,decision_required)
         VALUES(encode($1,'hex')::uuid,$2::text::numeric,$3,$4,true) ON CONFLICT DO NOTHING",
    )
    .bind(world.as_bytes().as_slice()).bind(epoch.to_string()).bind(month).bind(day)
    .execute(&mut **tx).await?.rows_affected() == 1;
    let (stored_month, stored_day, required): (i16,i16,bool) = sqlx::query_as(
        "SELECT month,day,decision_required FROM game_world_change_calendar
         WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=$2::text::numeric",
    )
    .bind(world.as_bytes().as_slice()).bind(epoch.to_string()).fetch_one(&mut **tx).await?;
    let stored = (stored_month, stored_day);
    // Historical occurrences were sealed against their UTC day. Preserve the
    // bound outcomes and validate that day against their immutable activation.
    if stored != (month, day) && stored != (legacy_month, legacy_day) {
        return Err(DurabilityError::InvalidStoredState);
    }
    if required && !created {
        occurrence::load(tx, world, epoch).await?;
    }
    let (month, day) = calendar_day(stored_month, stored_day)?;
    occurrence::capture(tx, world, epoch, month, day, catalogue).await?;
    if !required {
        sqlx::query("UPDATE game_world_change_calendar SET decision_required=true WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=$2::text::numeric AND NOT decision_required")
            .bind(world.as_bytes().as_slice()).bind(epoch.to_string()).execute(&mut **tx).await?;
    }
    Ok(())
}

pub(crate) enum Handover {
    Benevola(changes::counters::benevola::BenevolaHandover),
    Vintage(vintage::Handover),
}

const TOWNCRYER_SOURCE: &str = include_str!("../../../../../content/npcs/towncryer.json");

/// A Thawing clue spoken by the Towncryer on active reset days.
/// Keep the public const for callers. The single unescaped field is checked against serde below.
pub const THAWING_TOWNCRYER_LINE: &str = {
    // Skip the quoted field name and the opening quote of its value.
    let bytes = TOWNCRYER_SOURCE.as_bytes();
    let mut start = 0;
    let mut quotes = 0;
    while quotes < 3 {
        if bytes[start] == b'"' {
            quotes += 1;
        }
        start += 1;
    }
    let mut end = start;
    while bytes[end] != b'"' {
        end += 1;
    }
    TOWNCRYER_SOURCE.split_at(end).0.split_at(start).1
};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Towncryer<'a> {
    /// First in the file: `THAWING_TOWNCRYER_LINE` reads it from there.
    thawing: &'a str,
    /// More changes by key, spoken after the thaw.
    #[serde(default)]
    changes: oteryn_gameplay_world_change::announcements::Texts,
}

#[allow(
    clippy::expect_used,
    reason = "invalid embedded text is a build defect"
)]
static TOWNCRYER: std::sync::LazyLock<Towncryer<'static>> = std::sync::LazyLock::new(|| {
    let lines = parse_towncryer(TOWNCRYER_SOURCE);
    assert_eq!(lines.thawing, THAWING_TOWNCRYER_LINE);
    lines
});

#[allow(
    clippy::expect_used,
    reason = "invalid embedded text is a build defect"
)]
fn parse_towncryer(source: &str) -> Towncryer<'_> {
    assert!(source.trim_start().starts_with('{'));
    let lines: Towncryer = serde_json::from_str(source).expect("invalid towncryer text");
    assert!(oteryn_gameplay_world_change::announcements::valid(
        &lines.changes,
        oteryn_protocol_oteryn::chat::MAX_CHAT_TEXT_BYTES,
    ));
    assert!(!lines.changes.contains_key("thawing"));
    lines
}

#[test]
fn embedded_towncryer_loads() {
    std::sync::LazyLock::force(&TOWNCRYER);
}

#[test]
fn the_towncryer_file_may_add_changes_by_key() {
    let lines = parse_towncryer(
        r#"{"thawing": "Thaw", "changes": {"fury_gates": "Hear ye!", "nightmare_isle/darashia-west": "Beware!"}}"#,
    );
    assert_eq!(lines.thawing, "Thaw");
    assert_eq!(lines.changes.len(), 2);
    assert_eq!(lines.changes["fury_gates"], "Hear ye!");
}

impl DurabilityRoot {
    /// Observe announcements under the live Channel owner and active reset locks.
    pub async fn towncryer_announcements(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        scope: RuntimeScopeRefV1,
        generation: ScopeOwnershipGeneration,
        epoch: u64,
    ) -> Result<Vec<&'static str>, DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    if !assert_runtime_scope_fence(&mut tx, scope, generation, &node).await? {
                        return Ok(Vec::new());
                    }
                    let world = scope.world_id();
                    let current: Option<String> = sqlx::query_scalar(
                "SELECT reset_epoch::text FROM game_world_reset_read_locked(encode($1,'hex')::uuid)"
            ).bind(world.as_bytes().as_slice()).fetch_optional(&mut *tx).await?;
                    if current.as_deref().unwrap_or("0") != epoch.to_string() {
                        return Ok(Vec::new());
                    }
                    let mut lines = Vec::new();
                    if bank_robbery::announced(&mut tx, world, epoch).await? {
                        lines.push(bank_robbery::TOWNCRYER_LINE);
                    }
                    if epoch != 0
                        && let Some(day) = changes::load(&mut tx, world, epoch).await?
                    {
                        if oteryn_gameplay_world_change::owner::is_active(&day, "thawing") {
                            lines.push(TOWNCRYER.thawing);
                        }
                        lines.extend(
                            announcements::active_lines(&mut tx, world, &day, &TOWNCRYER.changes)
                                .await?,
                        );
                    }
                    commit_semantic_read(tx, deadline).await?;
                    Ok(lines)
                })
            })
            .await
    }
}
