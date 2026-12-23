//! A node refuses a World whose epoch or RETIRING job names other content than it serves, with
//! one registered error, and serves the World whose content is its own.
use crate::bestiary_postgres_harness::{
    Harness, TestResult, configured_admin, debug, runtime, scope,
};
use crate::durability::world_reset::{WorldContentTuple, WorldCutover, WorldCutoverOutcome};
use crate::map::boot::{self, BootPins, CheckedBundle};
use crate::map::overlay::{TilePos, internal_map_revision};
use crate::node::config::{NodeConfig, WorldBundleConfig};
use crate::node::serve::BootError;

#[test]
fn a_node_refuses_the_world_of_another_release_and_serves_its_own() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            runtime()
                .map_err(debug)?
                .block_on(async {
                    let h = Harness::create_with_admission_seed(
                        admin,
                        "world_cutover_boot",
                        false,
                        false,
                    )
                    .await?;
                    let result = scenario(&h).await;
                    h.cleanup().await?;
                    result
                })
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "World cutover boot thread failed")?
        .map_err(Into::into)
}

/// The small test bundle under the content revision `revision`.
fn release(revision: &str) -> TestResult<(NodeConfig, CheckedBundle)> {
    use oteryn_world_bundle::{bundle, writer};
    let (bytes, mut pins) = crate::map::boot::tests::bundle();
    let mut data = bundle::read(&bytes)?;
    data.manifest.identity.content_revision = revision.into();
    let bytes = writer::write(&data.manifest, &data.sectors, &Default::default())?;
    pins.digest = bundle::read(&bytes)?.digest;
    pins.content_revision = revision.into();
    let start = TilePos {
        x: 2,
        y: 0,
        floor: -7,
    };
    let mut config = NodeConfig::parse(crate::node::config::tests::NODE.as_bytes())?;
    config.world_bundle = Some(WorldBundleConfig {
        path: "/unused/test-world.otwb".into(),
        digest: hex(&pins.digest),
        project_format_version: pins.project_format_version.clone(),
        world_schema_version: pins.world_schema_version.clone(),
        content_revision: revision.into(),
        production: pins.production,
        start_x: start.x,
        start_y: start.y,
        start_floor: 7,
    });
    let map_revision = internal_map_revision(&hex(&pins.digest));
    let checked = boot::check(
        bytes,
        BootPins {
            bundle: pins,
            map_revision,
            start,
        },
    )?;
    Ok((config, checked))
}

async fn scenario(h: &Harness) -> TestResult {
    let scope = scope()?;
    let world = scope.world_id();
    let channel = scope.channel_id().ok_or("Channel scope")?;
    let (config_a, a) = release("release-a")?;
    let (config_b, b) = release("release-b")?;
    let mut config_native = NodeConfig::parse(crate::node::config::tests::NODE.as_bytes())?;
    config_native.world_bundle = None;
    let room = crate::content::qualify_native_entry_room(world).map_err(debug)?;
    let server = room.compiled().server_digest();
    let client = room.compiled().client_digest();
    let frame = room.frame_binding().digest();
    let content = |release: &CheckedBundle| {
        let (_, target) = release.encoded_bundle();
        WorldContentTuple {
            target,
            map_revision: internal_map_revision(&hex(&target)),
            server,
            client,
            frame,
        }
    };
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let boot = async |config: &NodeConfig, bundle: Option<&CheckedBundle>| {
        h.root.await_ready().await?;
        TestResult::Ok(
            crate::node::serve::recover_retiring(
                &h.root, config, world, &authority, &h.node, bundle,
            )
            .await,
        )
    };
    let refused = |outcome: Result<u64, BootError>| -> TestResult<(&'static str, &'static str, String, String)> {
        let error = outcome.err().ok_or("the node served another World")?;
        assert_eq!((error.code().number, error.exit_code()), (2018, 24));
        let BootError::WorldEpochMismatch {
            epoch: 0,
            phase,
            field,
            expected,
            configured,
        } = error
        else {
            return Err(format!("unexpected refusal {error:?}").into());
        };
        Ok((phase, field, expected, configured))
    };

    // A World without an epoch is epoch zero of every release.
    assert_eq!(boot(&config_b, Some(&b)).await?.map_err(debug)?, 0);

    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(world.as_bytes().as_slice())
        .bind(channel.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(world.as_bytes().as_slice())
        .bind(channel.as_bytes().as_slice())
        .bind(server.as_slice())
        .bind(client.as_slice())
        .bind(frame.as_slice())
        .execute(&h.pool)
        .await?;
    h.root.await_ready().await?;
    assert_eq!(
        h.root.initialize_world_epoch(world, content(&a)).await?,
        Ok(true)
    );
    assert_eq!(boot(&config_a, Some(&a)).await?.map_err(debug)?, 0);
    let (digest_a, digest_b) = (hex(&content(&a).target), hex(&content(&b).target));
    assert_eq!(
        refused(boot(&config_b, Some(&b)).await?)?,
        ("active", "world_bundle", digest_a.clone(), digest_b)
    );
    assert_eq!(
        refused(boot(&config_native, None).await?)?,
        ("active", "world_bundle", digest_a, hex(&server))
    );

    // The same map with other native content is another release too, already while it retires.
    sqlx::query("INSERT INTO game_world_reset_bundle_house_catalogues(bundle_digest,house_tiles) VALUES($1,'[]')")
        .bind(content(&a).target.as_slice())
        .execute(&h.pool)
        .await?;
    h.root.await_ready().await?;
    let mut target = content(&a);
    target.server = [9; 32];
    assert_eq!(
        h.root
            .publish_world_cutover(
                world,
                WorldCutover {
                    epoch: 0,
                    content: target,
                    house_tiles: Vec::new(),
                    house_keys: Default::default(),
                    house_kinds: Default::default(),
                    base_entries: Default::default(),
                },
            )
            .await?,
        WorldCutoverOutcome::Published
    );
    assert_eq!(
        refused(boot(&config_a, Some(&a)).await?)?,
        ("retiring", "server_content", hex(&[9; 32]), hex(&server))
    );
    let phase: String = sqlx::query_scalar("SELECT phase FROM game_world_reset_jobs")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(phase, "RETIRING", "a refused node retires nothing");
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
