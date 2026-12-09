use super::recovery_locator_postgres::{assert_row, bind_assignment, run};
use super::recovery_locator_reconnect::{platform, tls, token};
use crate::bestiary_postgres_harness::{self as fixture, Harness, TestResult, debug};
use crate::foundation::admission_authority_publication::{
    AdmissionAuthorityGuardKeyV1, AdmissionAuthorityPublicationV1,
};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1};
use oteryn_foundation::CancellationToken;
use oteryn_gameplay_dispatch::gameplay_transport::{
    FreshEvidenceSource, ListenerLimits, SecureIdentifiers,
    composed_test_owner::{self, ComposedTestOwner, fresh_fixture::fresh::Source},
    serve_listener,
};
use std::process::{Child, Command};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::{net::TcpListener, sync::Mutex};

/// Build the client_directory_game test executable separately and set CLIDIR_CLIENT_TEST
/// to its absolute path when running this PostgreSQL case.
#[test]
fn client_directory_live_session_in_selected_channel() -> TestResult {
    run("client_directory", async |h| {
        let executable =
            std::env::var_os("CLIDIR_CLIENT_TEST").ok_or("CLIDIR_CLIENT_TEST missing")?;
        bind_assignment(h).await?;
        let (evidence, peer) = platform(h, 1).await?;
        let result = exercise(h, &evidence, &executable).await;
        peer.abort();
        result
    })
}

async fn exercise(
    h: &Harness,
    evidence: &FreshEvidenceSource,
    executable: &std::ffi::OsStr,
) -> TestResult {
    let scope = fixture::scope()?;
    let world = scope.world_id();
    let channel = scope.channel_id().ok_or("Channel")?;
    let (content, pin) =
        oteryn_gameplay_content::content::native_gameplay::test_support::activated_with_loot_tables(
            world, None,
        );
    let room = pin.qualified_room();
    let start = room.entry_start();
    let assignment = h
        .root
        .read_runtime_scope_assignment(scope)
        .await
        .map_err(debug)?
        .ok_or("assignment")?;
    let node = h.node.fact();
    let runtime = Mutex::new(
        ChannelRuntimeV1::from_committed_assignment(
            world,
            channel,
            node.node_id(),
            node.registration_revision(),
            assignment.ownership_generation,
            assignment.source_revision,
            &assignment.decision_identity,
            12,
            ChannelContentPin::from_activation(
                world,
                pin.activation_sequence(),
                pin.identity().server_artifact_digest(),
                pin.identity().client_artifact_digest(),
                pin.frame_binding().digest(),
                room.map_revision_digest(),
                (start.x, start.y, start.floor),
            ),
        )
        .map_err(debug)?,
    );
    let generation = fixture::fence(1)?.scope_ownership_generation;
    let fence = oteryn_gameplay_world::world_runtime::ScopeContentGenerationFence::for_test(
        scope,
        generation,
        oteryn_gameplay_world::world_runtime::ReferenceContentGeneration::from_content(room.door())
            .map_err(debug)?,
    );
    let door = Mutex::new(
        oteryn_gameplay_world::world_runtime::bind_native_entry_door(
            room.door(),
            &fence,
            scope,
            generation,
        )
        .map_err(debug)?,
    );
    let spells = oteryn_gameplay_spell::spell::cast::v1_spell_book().map_err(debug)?;
    let achievements =
        oteryn_gameplay_social::achievement_catalogue::AchievementCatalogue::embedded()
            .map_err(debug)?;
    let charms =
        oteryn_gameplay_content::content::charm_source::CanonicalCharmCatalogue::embedded()
            .map_err(debug)?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut owner = ComposedTestOwner {
        root: &h.root,
        character: &authority,
        holder: &h.node,
        evidence,
        world_id: world,
        channel_id: channel,
        required_capabilities: composed_test_owner::empty_capabilities(world, channel)?,
        runtime: &runtime,
        room,
        door: &door,
        spells: &spells,
        achievements: &achievements,
        imported_charms: &charms,
    }
    .build();
    let active = content.active().ok_or("activated entry content")?;
    let native = active.native_gameplay().ok_or("native entry content")?;
    // First entry initializes equipment under the durable activation of this Channel.
    sqlx::query(
        "INSERT INTO game_control_scope_grants
         VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)",
    )
    .bind(world.as_bytes().as_slice())
    .bind(channel.as_bytes().as_slice())
    .execute(&h.pool)
    .await?;
    sqlx::query(
        "SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,
         $3::text::numeric,NULL,$4,$5,$6)",
    )
    .bind(world.as_bytes().as_slice())
    .bind(channel.as_bytes().as_slice())
    .bind(pin.activation_sequence().to_string())
    .bind(native.source_digest().as_slice())
    .bind(pin.identity().client_artifact_digest().as_slice())
    .bind(pin.frame_binding().digest().as_slice())
    .execute(&h.pool)
    .await?;
    // Fresh entry initializes Prey against the reset owner's committed daily window.
    let initialized: bool = sqlx::query_scalar(
        "SELECT game_world_reset_initialize(encode($1,'hex')::uuid,$2,$3,$2,$4,$5,
         'TIBIA_SERVER_SAVE_BERLIN_06',1)",
    )
    .bind(world.as_bytes().as_slice())
    .bind(native.source_digest().as_slice())
    .bind(room.movement_cells().scope().map_revision.as_str())
    .bind(pin.identity().client_artifact_digest().as_slice())
    .bind(pin.frame_binding().digest().as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert!(initialized);
    owner.active_generation = Some(active);

    // Warm the static title catalogues before the production join deadline starts,
    // as the busy-holder join fixture does. No session exists to refresh yet.
    h.root.await_ready().await?;
    let titles = h
        .root
        .refresh_character_titles(
            &authority,
            &h.node,
            fixture::item_fence()?,
            i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis())?,
            None,
            None,
        )
        .await;
    assert!(matches!(
        titles,
        Err(crate::durability::character_authority::CharacterAuthorityError::Rejected)
    ));

    let now = i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())?;
    let mut readiness = Source::new(now)?;
    readiness
        .rows
        .retain(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
    h.root
        .publish_runtime_readiness(
            &h.node,
            &AdmissionAuthorityPublicationV1::prepare(&readiness, now).map_err(debug)?,
        )
        .await
        .map_err(debug)?;

    let (server, certificate) = tls(b"oteryn-game/1")?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let stop = CancellationToken::new();
    let limits = ListenerLimits::new(4, 2, Duration::from_secs(5)).ok_or("listener limits")?;
    let serving = serve_listener(
        &listener,
        &server,
        limits,
        &owner,
        &SecureIdentifiers,
        &(),
        &stop,
    );
    let scenario = async {
        assert_row(h, None).await?;
        let (world_id, channel_id, character_id): (String, String, String) = sqlx::query_as(
            "SELECT world_id::text, $1::text, character_id::text FROM game_character_roots",
        )
        .bind(uuid_text(channel.as_bytes()))
        .fetch_one(&h.pool)
        .await?;
        let scratch = tempfile::tempdir()?;
        std::fs::write(scratch.path().join("game.der"), certificate.as_ref())?;
        std::fs::write(
            scratch.path().join("input.json"),
            serde_json::to_vec(&serde_json::json!({
                "port": listener.local_addr()?.port(), "world_id": world_id, "channel_id": channel_id,
                "character_id": character_id, "grant": token(false, false)?, "floor": start.floor,
            }))?,
        )?;
        let mut child = ClientProcess(
            Command::new(executable)
                .args([
                    "--ignored",
                    "--exact",
                    "client_directory_enters_selected_game_channel",
                ])
                .env_remove("OTERYN_TEST_POSTGRES_ADMIN_URL")
                .env("CLIDIR_HANDOFF", scratch.path())
                .spawn()?,
        );
        while !scratch.path().join("playing").exists() {
            if let Some(status) = child.0.try_wait()? {
                return Err(format!("client exited before entering the world: {status}").into());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_row(h, Some((true, 1))).await?;
        let live: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_durability_reconnect_sessions
             WHERE runtime_scope_world_id=$1::text::uuid AND runtime_scope_channel_id=$2::text::uuid
               AND character_id=$3::text::uuid AND current_generation=1
               AND session_state=2 AND current_transport_ref IS NOT NULL",
        )
        .bind(world_id)
        .bind(channel_id)
        .bind(character_id)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(live, 1, "live admission in the selected World and Channel");
        std::fs::write(scratch.path().join("verified"), [])?;
        loop {
            if let Some(status) = child.0.try_wait()? {
                assert!(status.success());
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    let checked = async {
        let result = tokio::time::timeout(Duration::from_secs(40), Box::pin(scenario)).await;
        stop.cancel();
        result?
    };
    let ((), result) = tokio::join!(Box::pin(serving), checked);
    result
}

fn uuid_text(bytes: &[u8; 16]) -> String {
    let hex = bytes
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

struct ClientProcess(Child);

impl Drop for ClientProcess {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
