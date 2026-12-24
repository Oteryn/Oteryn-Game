//! The operator and node steps of a complete World cutover, for cases that log a Character in
//! on the next release. Every step runs its real owner; no row of the cutover is written here
//! except the House evidence of the first release, which Boot imports in production.
use super::TestResult;
use super::fixture::{Harness, debug};
use super::planned_world_reset_fixtures::reset_fixture;
use crate::durability::DurabilityRoot;
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::world_reset::{
    BundleHouseCatalogue, WorldContentTuple, WorldCutover, WorldEpochRecord,
};
use crate::foundation::{ChannelId, WorldId};

/// One World Bundle as the operator sees it.
pub(super) struct Release {
    digest: [u8; 32],
    houses: BundleHouseCatalogue,
}

impl Release {
    pub(super) fn new(bytes: &[u8], digest: [u8; 32]) -> TestResult<Self> {
        Ok(Self {
            digest,
            houses: BundleHouseCatalogue::decode(bytes, digest).map_err(debug)?,
        })
    }

    pub(super) fn content(
        &self,
        server: [u8; 32],
        client: [u8; 32],
        frame: [u8; 32],
    ) -> WorldContentTuple {
        let digest: String = self
            .digest
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        WorldContentTuple {
            target: self.digest,
            map_revision: format!("sha256:{digest}"),
            server,
            client,
            frame,
        }
    }

    /// The first cutover of a World without Houses to this release.
    pub(super) fn cutover(&self, content: &WorldContentTuple) -> WorldCutover {
        WorldCutover {
            epoch: 0,
            content: content.clone(),
            house_tiles: self.houses.tiles().to_vec(),
            house_keys: Default::default(),
            house_kinds: Default::default(),
            base_entries: Default::default(),
        }
    }
}

/// Write epoch zero from the content that the World's Channel already serves.
pub(super) async fn open_epoch(
    h: &Harness,
    world: WorldId,
    release: &Release,
    content: WorldContentTuple,
) -> TestResult {
    assert!(release.houses.tiles().is_empty());
    sqlx::query("INSERT INTO game_world_reset_bundle_house_catalogues(bundle_digest,house_tiles) VALUES($1,'[]')")
        .bind(release.digest.as_slice())
        .execute(&h.pool)
        .await?;
    super::maintain_ready(&h.root).await?;
    assert_eq!(
        h.root.initialize_world_epoch(world, content).await?,
        Ok(true)
    );
    Ok(())
}

/// The readiness that the current node publishes when it stops and when it starts again.
pub(super) async fn publish_channel_readiness(h: &Harness, ready: bool) -> TestResult {
    use crate::durability::admission_authority_guards::{
        AdmissionGuardStore, GuardPublicationDisposition,
    };
    use crate::foundation::admission_authority_publication::{
        AdmissionAuthorityGuardKeyV1 as Key, AdmissionAuthorityGuardStateV1 as State,
        AdmissionAuthorityPublicationV1, AdmissionPublicationPreconditionV1,
    };
    super::maintain_ready(&h.root).await?;
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&h.pool)
            .await?;
    let mut source = super::fresh_fixture::fresh::Source::new(now)?;
    source.rows.retain(|row| matches!(row.key, Key::Runtime(_)));
    let row = source.rows.first_mut().ok_or("Channel publication")?;
    let current = AdmissionGuardStore::from_root(h.root.clone())
        .load(std::slice::from_ref(&row.key))
        .await?
        .into_iter()
        .next()
        .flatten()
        .ok_or("current Channel publication")?;
    *row = current;
    row.precondition = AdmissionPublicationPreconditionV1::CompareAndSet {
        expected_publication_revision: row.publication_revision,
    };
    row.publication_revision += 1;
    row.source.source_revision += 1;
    row.source.decision_identity = format!("cutover-readiness:{}", row.source.source_revision);
    row.source.source_observed_at = now;
    let State::Runtime { ready: state, .. } = &mut row.state else {
        return Err("Channel publication holds no Runtime state".into());
    };
    assert_ne!(*state, ready, "the publication changes the readiness");
    *state = ready;
    let publication = AdmissionAuthorityPublicationV1::prepare(&source, now).map_err(debug)?;
    assert_eq!(
        h.root
            .publish_runtime_readiness(&h.node, &publication)
            .await
            .map_err(debug)?,
        GuardPublicationDisposition::Applied
    );
    Ok(())
}

pub(super) async fn jobs(h: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM game_world_reset_jobs")
            .fetch_one(&h.pool)
            .await?,
    )
}

/// A second root on the case database whose every connection has the runtime role.
pub(super) async fn runtime_root(h: &Harness, admin: &str) -> TestResult<DurabilityRoot> {
    let database: String = sqlx::query_scalar("SELECT current_database()")
        .fetch_one(&h.pool)
        .await?;
    let prefix = admin.strip_suffix("/postgres").ok_or("admin route")?;
    let url = format!("{prefix}/{database}?options=-c%20role%3Doteryn_game_runtime");
    let probe = sqlx::PgPool::connect(&url).await?;
    let role: String = sqlx::query_scalar("SELECT current_user::text")
        .fetch_one(&probe)
        .await?;
    probe.close().await;
    assert_eq!(role, "oteryn_game_runtime");
    let root = DurabilityRoot::connect_test_runtime(&url)?;
    assert!(root.maintain_ready_once().await?);
    Ok(root)
}

/// The start of the node of the next release: it owns Channel generation two, activates the
/// published epoch with its qualified content and only then opens the Channel.
pub(super) async fn activate(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    channel: ChannelId,
    room: &crate::content::QualifiedNativeEntryRoom,
    release: &Release,
    content: &WorldContentTuple,
) -> TestResult {
    let world = room.movement_cells().scope().world_id;
    super::maintain_ready(&h.root).await?;
    let reset = h
        .root
        .retiring_world_reset(world)
        .await?
        .ok_or("the published cutover")?;
    assert_eq!(
        h.root
            .finish_bundle_world_reset(authority, &h.node, &reset, room, &release.houses)
            .await
            .map_err(debug)?,
        Some(1)
    );
    assert_eq!(
        h.root.world_epoch_record(world).await?,
        Some(WorldEpochRecord {
            epoch: 1,
            retiring: false,
            content: content.clone(),
        })
    );
    let issued: (String, Vec<u8>, Vec<u8>, Vec<u8>) = sqlx::query_as(
        "SELECT activation_sequence::text,server_artifact_digest,client_artifact_digest,
           frame_binding_digest FROM game_content_activations
         WHERE world_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid
         ORDER BY activation_sequence DESC LIMIT 1",
    )
    .bind(world.as_bytes().as_slice())
    .bind(channel.as_bytes().as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        issued,
        (
            "2".to_owned(),
            content.server.to_vec(),
            content.client.to_vec(),
            content.frame.to_vec()
        )
    );
    let generation: String = sqlx::query_scalar(
        "SELECT ownership_generation::text FROM game_runtime_scope_assignments
         WHERE scope_kind=1 AND world_id=encode($1,'hex')::uuid
           AND channel_id=encode($2,'hex')::uuid",
    )
    .bind(world.as_bytes().as_slice())
    .bind(channel.as_bytes().as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(generation, "2");
    reset_fixture::publish_ready(h, 2).await?;
    let ready: bool = sqlx::query_scalar(
        "SELECT g.ready FROM game_durability_admission_runtime_guards g
         JOIN game_runtime_scope_assignments a USING(scope_key)
         WHERE a.scope_kind=1 AND a.world_id=encode($1,'hex')::uuid
           AND a.channel_id=encode($2,'hex')::uuid",
    )
    .bind(world.as_bytes().as_slice())
    .bind(channel.as_bytes().as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert!(ready, "the Channel of the new release admits players");
    Ok(())
}
