//! A transaction-borrowing entry point for an authorized operator's explicit
//! raid selection. The caller owns authorization, the ADM ledger and commit.
use super::{FEROXA_KEY, RaidSchedule, RaidStoreError, RaidTransition, WorldId, storage};
use crate::content::ProductionKey;
use crate::durability::DurabilityRoot;
use crate::durability::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use crate::durability::db::try_lock_admission_relations;
use crate::durability::runtime_scope_assignment::{
    NodeIncarnationProof, prove_current_incarnation,
};
use crate::foundation::{ChannelId, ScopeOwnershipGeneration};
use oteryn_gameplay_encounter_rules::raid::{CatalogueSchedule, Firing, RaidAction, RaidCatalogue};
use sqlx::{Postgres, Transaction};

const MAX_TARGETS: usize = 32;

#[derive(Debug)]
pub enum OperatorRaidTriggerError {
    UnknownRaid,
    Ineligible,
    Busy,
    StaleBinding,
    ChannelUnavailable,
    TooManyChannels,
    Store(RaidStoreError),
}

impl std::fmt::Display for OperatorRaidTriggerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "raid trigger: {self:?}")
    }
}

impl std::error::Error for OperatorRaidTriggerError {}

impl<E: Into<RaidStoreError>> From<E> for OperatorRaidTriggerError {
    fn from(error: E) -> Self {
        Self::Store(error.into())
    }
}

#[derive(Debug)]
pub struct OperatorRaidTrigger<'a> {
    pub world: WorldId,
    pub channel: ChannelId,
    pub generation: ScopeOwnershipGeneration,
    pub reset_epoch: u64,
    pub bundle_digest: [u8; 32],
    pub key: &'a ProductionKey,
    pub firing_id: [u8; 16],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OperatorRaidTarget {
    pub channel: ChannelId,
    pub generation: ScopeOwnershipGeneration,
}

/// An uncommitted plan holding the native owner fences on its own transaction.
pub struct PreparedOperatorRaid<'a, 'conn> {
    tx: &'a mut Transaction<'conn, Postgres>,
    transition: RaidTransition,
    targets: Vec<OperatorRaidTarget>,
}

impl PreparedOperatorRaid<'_, '_> {
    pub fn before(&self) -> &RaidSchedule {
        self.transition.before()
    }

    /// The schedule that [`Self::apply`] stores.
    pub fn after(&self) -> &RaidSchedule {
        self.transition.after()
    }

    /// Apply the operator authorization on the same connection as the fenced plan.
    pub fn connection(&mut self) -> &mut sqlx::PgConnection {
        self.tx
    }

    pub fn targets(&self) -> &[OperatorRaidTarget] {
        &self.targets
    }

    pub fn firing(&self) -> Result<&Firing, RaidStoreError> {
        self.transition
            .after()
            .latest_firing
            .as_ref()
            .ok_or(RaidStoreError::InvalidStoredState)
    }

    /// The native firing and frozen channel set enter the caller's transaction.
    /// The caller must roll back on any error and commit with the ADM receipt.
    pub async fn apply(self) -> Result<(), RaidStoreError> {
        let firing_id = self.firing()?.firing_id;
        let world = self.transition.world();
        let key = self.transition.key();
        // `prepare` admits only interval raids with a random draw.
        storage::write_transition(
            self.tx,
            world,
            key,
            &self.transition,
            storage::PublicRaidClass::Private,
        )
        .await?;
        let (channels, generations): (Vec<_>, Vec<_>) = self
            .targets
            .iter()
            .map(|target| {
                (
                    target.channel.as_bytes().to_vec(),
                    target.generation.get().to_string(),
                )
            })
            .unzip();
        sqlx::query(
            "INSERT INTO game_world_raid_targets(firing_id,channel_id,owner_generation)
             SELECT encode($1,'hex')::uuid,encode(channel,'hex')::uuid,generation::numeric
             FROM unnest($2::bytea[],$3::text[]) AS target(channel,generation)",
        )
        .bind(firing_id.as_slice())
        .bind(&channels)
        .bind(&generations)
        .execute(&mut **self.tx)
        .await?;
        Ok(())
    }
}

impl DurabilityRoot {
    /// Plan against the live pinned catalogue and current World/Channel
    /// custody. Dropping the plan leaves the transaction unchanged.
    pub async fn prepare_operator_raid_trigger<'a, 'conn>(
        &self,
        tx: &'a mut Transaction<'conn, Postgres>,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        catalogue: &RaidCatalogue,
        request: OperatorRaidTrigger<'_>,
    ) -> Result<PreparedOperatorRaid<'a, 'conn>, OperatorRaidTriggerError> {
        self.prepare_operator_raid(tx, authority, node, catalogue, request, None)
            .await
    }

    /// Consume a reservation under the same World lock used to admit it.
    pub async fn prepare_reserved_operator_raid<'a, 'conn>(
        &self,
        tx: &'a mut Transaction<'conn, Postgres>,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        catalogue: &RaidCatalogue,
        request: OperatorRaidTrigger<'_>,
        schedule_id: &str,
    ) -> Result<PreparedOperatorRaid<'a, 'conn>, OperatorRaidTriggerError> {
        self.prepare_operator_raid(tx, authority, node, catalogue, request, Some(schedule_id))
            .await
    }

    async fn prepare_operator_raid<'a, 'conn>(
        &self,
        tx: &'a mut Transaction<'conn, Postgres>,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        catalogue: &RaidCatalogue,
        request: OperatorRaidTrigger<'_>,
        schedule_id: Option<&str>,
    ) -> Result<PreparedOperatorRaid<'a, 'conn>, OperatorRaidTriggerError> {
        use OperatorRaidTriggerError as E;

        let raid = catalogue.get(request.key).ok_or(E::UnknownRaid)?;
        let CatalogueSchedule::LegacyXml {
            margin_ms, repeat, ..
        } = raid.schedule
        else {
            return Err(E::Ineligible);
        };
        if !raid.active
            || raid.requires_world_change.is_some()
            || request.key.as_str() == FEROXA_KEY
        {
            return Err(E::Ineligible);
        }
        let selected = raid.select(request.bundle_digest, request.firing_id)?;
        let recovery = authority.record_for(self).map_err(|_| E::StaleBinding)?;
        assert_recovery_fence(tx, &recovery).await?;
        try_lock_admission_relations(tx).await?;
        if !prove_current_incarnation(tx, node).await? {
            return Err(E::StaleBinding);
        }
        let current: bool = sqlx::query_scalar(
            "SELECT game_world_reset_map_epoch_current(encode($1,'hex')::uuid,$2::text::numeric)
             AND EXISTS (SELECT 1 FROM game_world_reset_active a
                         JOIN game_world_reset_epochs e USING (world_id,reset_epoch)
                         WHERE a.world_id=encode($1,'hex')::uuid
                           AND a.reset_epoch=$2::text::numeric AND e.target_digest=$3)",
        )
        .bind(request.world.as_bytes().as_slice())
        .bind(request.reset_epoch.to_string())
        .bind(request.bundle_digest.as_slice())
        .fetch_one(&mut **tx)
        .await?;
        if !current {
            return Err(E::StaleBinding);
        }

        // Share the automatic scheduler's lock order and legacy exclusion.
        let locked: bool = sqlx::query_scalar(
            "SELECT pg_try_advisory_xact_lock(hashtextextended('oteryn:raid-world:' || encode($1,'hex'),0))",
        )
        .bind(request.world.as_bytes().as_slice())
        .fetch_one(&mut **tx)
        .await?;
        if !locked {
            return Err(E::Busy);
        }
        let reservation =
            super::operator_reservation::pending(tx, request.world, request.reset_epoch).await?;
        match (reservation.as_deref(), schedule_id) {
            (Some(active), Some(selected)) if active == selected => {}
            (None, None) => {}
            (_, None) => return Err(E::Busy),
            (_, Some(_)) => return Err(E::StaleBinding),
        }
        let last_end: Option<i64> = sqlx::query_scalar(
            "SELECT last_end_at_ms FROM game_world_raid_scheduler_clocks
             WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=$2::text::numeric FOR UPDATE",
        )
        .bind(request.world.as_bytes().as_slice())
        .bind(request.reset_epoch.to_string())
        .fetch_optional(&mut **tx)
        .await?;
        let last_end = last_end.ok_or(E::Ineligible)?;
        super::lock(tx, &recovery, request.world, request.key).await?;
        let before = storage::load(tx, request.world, request.key)
            .await?
            .filter(|schedule| schedule.reset_epoch == request.reset_epoch)
            .ok_or(E::Ineligible)?;
        let source: Option<i16> = sqlx::query_scalar(
            "SELECT source_kind FROM game_world_raid_schedule_sources
             WHERE world_id=encode($1,'hex')::uuid AND raid_key=$2",
        )
        .bind(request.world.as_bytes().as_slice())
        .bind(request.key.as_str())
        .fetch_optional(&mut **tx)
        .await?;
        if source != Some(1)
            || (!repeat
                && before
                    .latest_firing
                    .as_ref()
                    .is_some_and(|firing| firing.reset_epoch == request.reset_epoch))
        {
            return Err(E::Ineligible);
        }
        let (running, now_ms): (bool, i64) = sqlx::query_as(
            "SELECT EXISTS (
                SELECT 1 FROM game_world_raid_firings f
                WHERE f.world_id=encode($1,'hex')::uuid AND f.state=1 AND f.raid_key<>$2
                  AND NOT EXISTS (SELECT 1 FROM game_world_raid_schedule_sources s
                      WHERE s.world_id=f.world_id AND s.raid_key=f.raid_key AND s.source_kind<>1)
             ), floor(extract(epoch FROM clock_timestamp()) * 1000)::bigint",
        )
        .bind(request.world.as_bytes().as_slice())
        .bind(FEROXA_KEY)
        .fetch_one(&mut **tx)
        .await?;
        let earliest = last_end
            .checked_add_unsigned(margin_ms)
            .ok_or(RaidStoreError::InvalidStoredState)?;
        if running || now_ms < earliest {
            return Err(E::Busy);
        }
        let transition = before.plan_with_advance_warning(
            request.world,
            request.key,
            &selected.definition,
            RaidAction::Trigger {
                now_ms,
                firing_id: request.firing_id,
                bundle_digest: request.bundle_digest,
            },
        )?;
        if transition.before() == transition.after() {
            return Err(E::Ineligible);
        }
        let targets = targets(tx, node, &request).await?;
        Ok(PreparedOperatorRaid {
            tx,
            transition,
            targets,
        })
    }
}

async fn targets(
    tx: &mut Transaction<'_, Postgres>,
    node: &NodeIncarnationProof,
    request: &OperatorRaidTrigger<'_>,
) -> Result<Vec<OperatorRaidTarget>, OperatorRaidTriggerError> {
    use OperatorRaidTriggerError as E;
    // A newly assigned Channel cannot appear between the target cut and
    // commit. Admission guard mutations already share the admission fence.
    sqlx::query("SELECT game_raid_lock_operator_trigger_topology()")
        .execute(&mut **tx)
        .await?;
    let fact = node.fact();
    let rows: Vec<(Vec<u8>, String, bool, bool)> = sqlx::query_as(
        "SELECT uuid_send(a.channel_id),a.ownership_generation::text,
                COALESCE(g.ready AND g.ownership_generation=a.ownership_generation
                  AND game_node_lock_current_registration(a.holder_node_id,a.holder_registration_revision),false),
                a.holder_node_id=encode($2,'hex')::uuid AND a.holder_registration_revision=$3::text::numeric
         FROM game_runtime_scope_assignments a
         LEFT JOIN game_durability_admission_runtime_guards g USING (scope_key)
         WHERE a.world_id=encode($1,'hex')::uuid AND a.scope_kind=1 AND a.state=1
         ORDER BY a.channel_id LIMIT $4",
    )
    .bind(request.world.as_bytes().as_slice())
    .bind(fact.node_id().as_bytes().as_slice())
    .bind(fact.registration_revision().to_string())
    .bind(i64::try_from(MAX_TARGETS + 1).map_err(|_| RaidStoreError::InvalidStoredState)?)
    .fetch_all(&mut **tx)
    .await?;
    if rows.len() > MAX_TARGETS {
        return Err(E::TooManyChannels);
    }
    let mut targets = Vec::with_capacity(rows.len());
    let mut caller_current = false;
    for (channel, generation, ready, held_here) in rows {
        if !ready {
            return Err(E::ChannelUnavailable);
        }
        let channel =
            ChannelId::decode(&channel).map_err(|_| RaidStoreError::InvalidStoredState)?;
        let generation = generation
            .parse()
            .ok()
            .and_then(|n| ScopeOwnershipGeneration::new(n).ok())
            .ok_or(RaidStoreError::InvalidStoredState)?;
        caller_current |=
            held_here && channel == request.channel && generation == request.generation;
        targets.push(OperatorRaidTarget {
            channel,
            generation,
        });
    }
    if !caller_current {
        return Err(E::StaleBinding);
    }
    Ok(targets)
}
