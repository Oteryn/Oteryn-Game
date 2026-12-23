//! Final reset composition; one commit owns epoch, calendar and Channel issuance.
use super::*;
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::item_decay_retire::DecayRetireError;
use crate::durability::runtime_scope_assignment::NodeIncarnationProof;
use crate::domain::cyclopedia::BasicArea;
use oteryn_gameplay_content::content::QualifiedNativeEntryRoom;

pub(super) struct ResetContent<'a> {
    pub(super) map: &'a str,
    pub(super) server: [u8; 32],
    pub(super) client: [u8; 32],
    pub(super) frame: [u8; 32],
}

impl<'a> ResetContent<'a> {
    fn new(room: &QualifiedNativeEntryRoom, map: &'a str) -> Self {
        Self {
            map,
            server: room.compiled().server_digest(),
            client: room.compiled().client_digest(),
            frame: room.frame_binding().digest(),
        }
    }
}

impl DurabilityRoot {
    /// Complete a sealed reset only with the exact qualified old/new content and
    /// qualified House custody. None means the fresh-generation drain must wait.
    /// An unknown commit is retried with this same binding; historical replay
    /// returns the epoch without acquiring new runtime authority.
    pub async fn finish_world_reset(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        reset: &RetiringWorldReset,
        source: &QualifiedNativeEntryRoom,
        target: &QualifiedNativeEntryRoom,
    ) -> std::result::Result<Option<u64>, DecayRetireError> {
        if reset.target != target.compiled().server_digest()
            || [source, target]
                .iter()
                .any(|room| room.movement_cells().scope().world_id != reset.world)
        {
            return Err(DurabilityError::InvalidStoredState.into());
        }
        let known_empty = [source, target]
            .iter()
            .all(|room| room.movement_cells().house_tiles().is_known_empty());
        let source = ResetContent::new(
            source,
            source.movement_cells().scope().map_revision.as_str(),
        );
        let target = ResetContent::new(
            target,
            target.movement_cells().scope().map_revision.as_str(),
        );
        self.finish_qualified_reset(
            authority,
            node,
            reset,
            (Some(source), target),
            None,
            known_empty,
        )
        .await
    }

    /// Finish a Server Save or a cutover to the checked bundle `catalogue`.
    /// The artifact owns the map and House tiles. The separately qualified native
    /// content owns the issued server, client and frame identities. The replaced
    /// content is the epoch row itself: publication proved every Channel equal to
    /// it, and content issuance is closed while the job is RETIRING.
    pub async fn finish_bundle_world_reset(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        reset: &RetiringWorldReset,
        target: &QualifiedNativeEntryRoom,
        catalogue: &BundleHouseCatalogue,
    ) -> std::result::Result<Option<u64>, DecayRetireError> {
        if reset.target != catalogue.digest
            || reset.target == target.compiled().server_digest()
            || target.movement_cells().scope().world_id != reset.world
        {
            return Err(DurabilityError::InvalidStoredState.into());
        }
        let target = ResetContent::new(target, &catalogue.map_revision);
        self.finish_qualified_reset(
            authority,
            node,
            reset,
            (None, target),
            Some(catalogue.tiles()),
            false,
        )
        .await
    }

    async fn finish_qualified_reset(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        reset: &RetiringWorldReset,
        (source, target): (Option<ResetContent<'_>>, ResetContent<'_>),
        house_tiles: Option<&[bundle_houses::HouseTile]>,
        known_empty: bool,
    ) -> std::result::Result<Option<u64>, DecayRetireError> {
        content_preflight::check(
            self,
            *reset,
            source.as_ref(),
            &target,
            house_tiles,
            known_empty,
        )
        .await?;
        // Reconcile a completed commit first; historical evidence grants no
        // current authority. Empty resets can finish in this same transaction.
        if let Some(epoch) = activate(self, node, *reset, &target).await? {
            return Ok(Some(epoch));
        }
        if !self
            .retire_world_reset_ground(authority, node, reset)
            .await?
        {
            return Ok(None);
        }
        Ok(activate(self, node, *reset, &target).await?)
    }
}

async fn activate(
    root: &DurabilityRoot,
    node: &NodeIncarnationProof,
    reset: RetiringWorldReset,
    target: &ResetContent<'_>,
) -> Result<Option<u64>> {
    let world_changes = crate::durability::world_event::prepare_catalogue()?;
    let owner = root.clone();
    let node = node.clone();
    let map = target.map.to_owned();
    let server = target.server;
    let client = target.client;
    let frame = target.frame;
    root.try_issue_semantic_pass()?.run(move |holder, deadline| Box::pin(async move {
        let mut tx = begin_semantic_transaction(holder, deadline).await?;
        crate::durability::db::lock_admission_relations(&mut tx).await?;
        // The admission relation locks hold off every other writer of the job, and
        // game_world_reset_activate locks its row; the runtime role itself cannot.
        let phase: Option<String> = sqlx::query_scalar("SELECT phase FROM game_world_reset_jobs WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=$2::text::numeric")
            .bind(reset.world.as_bytes().as_slice()).bind(reset.epoch.to_string()).fetch_optional(&mut *tx).await?;
        if phase.as_deref() != Some("ACTIVATED") {
            match census::drained_channels(&owner, &mut tx, &node, reset).await? {
                census::WorldResetDrain::Drained(_) => {},
                census::WorldResetDrain::NotCurrent => return Ok(None),
                census::WorldResetDrain::CapacityExceeded => return Err(DurabilityError::InvalidStoredState),
            }
        }
        if phase.as_deref()!=Some("ACTIVATED") {
            crate::durability::cake_event::before_reset(&mut tx,reset.world).await?;
        }
        let fact = node.fact();
        let outcome: Option<String> = sqlx::query_scalar("SELECT game_world_reset_activate(encode($1,'hex')::uuid,$2::text::numeric,$3,$4,$5,$6,$7,$8,encode($9,'hex')::uuid,$10::text::numeric)")
            .bind(reset.world.as_bytes().as_slice()).bind(reset.epoch.to_string())
            .bind(reset.binding.as_slice()).bind(reset.target.as_slice()).bind(map)
            .bind(server.as_slice()).bind(client.as_slice()).bind(frame.as_slice())
            .bind(fact.node_id().as_bytes().as_slice()).bind(fact.registration_revision().to_string())
            .fetch_one(&mut *tx).await?;
        let epoch = match outcome.as_deref() {
            Some("NEW_EPOCH" | "HISTORICAL") => Some(reset.epoch.checked_add(1).ok_or(DurabilityError::InvalidStoredState)?),
            None => None,
            _ => return Err(DurabilityError::InvalidStoredState),
        };
        if let Some(epoch) = epoch {
            // Same transaction as epoch, calendar and content issuance. Historical
            // replay verifies the immutable decision; it never redraws at channel boot.
            crate::durability::world_event::record_reset(&mut tx, reset.world, epoch, outcome.as_deref() == Some("NEW_EPOCH"), &world_changes).await?;
            crate::durability::cake_event::after_reset(&mut tx,reset.world,epoch).await?;
            // A bundle World keys its Cyclopedia areas by the bundle; the pools move
            // with the epoch. Only this binary knows its area catalogue digest.
            if outcome.as_deref() == Some("NEW_EPOCH") && reset.target != server {
                sqlx::query("UPDATE game_world_cyclopedia SET bundle_digest=$2,catalogue_digest=$3 WHERE world_id=encode($1,'hex')::uuid AND area_id>0")
                    .bind(reset.world.as_bytes().as_slice()).bind(reset.target.as_slice())
                    .bind(BasicArea::content_digest().as_slice()).execute(&mut *tx).await?;
            }
        }
        commit_semantic_transaction(tx, deadline).await?;
        Ok(epoch)
    })).await
}
