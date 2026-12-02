//! Resume the shipped smith-cache journey from its completed PostgreSQL state.
use std::sync::Arc;

use oteryn_gameplay_quests::quest::{loader, world_callbacks};
use oteryn_protocol_oteryn::world_object::UseDisposition;

use super::fixture::{Harness, debug, id, run};
use super::quest_world_callbacks_fixtures::local;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::{item_mint::TypedDefinitionRef, starter_grant::StarterTemplate};
use crate::foundation::{ChannelRuntimeV1, CharacterId, CharacterLease};
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::gameplay_transport::{SeamRooms, connection::FirstEntryOutcome};
use crate::map::overlay::TilePos;

const QUEST: &str = "oteryn:quest.giant_smithhammer_quest";
const ENTRY: &str = "oteryn:quest-callback/authored-smith-cache";
const TERMINAL: &str = "oteryn:quest-callback/authored-smith-cache-reward-talon-last";

#[test]
fn r4_d09_giant_smithhammer_quest_reloads_completed_cache() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("r4-d09-smith-cache", || run(journey))
}

async fn journey(admin: String) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, "r4_d09_smith_cache", false, false).await?;
    let request = prepare_current_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let mut admitted = deps.admitted;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            admitted.world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native generation")?;
    let callbacks = world_callbacks::load()?;
    let callback = |key| {
        callbacks
            .iter()
            .find(|row| row.key == key)
            .ok_or("smith callback")
    };
    let entry = callback(ENTRY)?;
    let trigger = entry.selector.position.ok_or("smith cache approach")?;
    let terminal = callback(TERMINAL)?;
    let reward = terminal.selector.position.ok_or("smith cache box")?;
    let start = world_callbacks::Position {
        x: trigger.x - 1,
        ..trigger
    };
    let gold = callback("oteryn:quest-callback/authored-smith-cache-reward-gold")?
        .selector
        .position
        .ok_or("smith cache gold box")?;
    let world = super::source_world_crop::world(
        TilePos {
            x: reward.x,
            y: reward.y,
            floor: reward.floor,
        },
        TilePos {
            x: gold.x,
            y: trigger.y,
            floor: trigger.floor,
        },
        TilePos {
            x: start.x,
            y: start.y,
            floor: start.floor,
        },
        native,
    )?;
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let server_digest = generation.identity().server_artifact_digest();
    let client_digest = generation.identity().client_artifact_digest();
    let frame = world.frame_binding_digest(admitted.world_id);
    let start = local(start);
    let room = activated
        .qualified_room()
        .bundle_view(
            cells.clone(),
            frame,
            world.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: i32::from(start.x),
                y: i32::from(start.y),
                floor: i16::from(start.floor),
            },
        )
        .ok_or("smith cache room")?;
    let pin = ChannelContentPin::from_activation(
        admitted.world_id,
        1,
        server_digest,
        client_digest,
        frame,
        world.map_revision_digest(),
        (
            i32::from(start.x),
            i32::from(start.y),
            i16::from(start.floor),
        ),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        admitted.world_id,
        admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        2,
        pin,
    )
    .map_err(debug)?;
    runtime.use_classic_creature_deaths().map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(deps.actor, start)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.runtime_actor = Some(deps.actor);

    let loaded = loader::load_embedded_quest_state("content-1").map_err(debug)?;
    let catalogue = Arc::new(loaded.catalogue().clone());
    let mut owner = deps.owner(&h, &authority);
    owner.active_generation = Some(generation);
    owner.rooms = SeamRooms::new(None, Some(&room));
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::clone(&catalogue));
    let fence = owner
        .current_quest_fence_durable(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("smith cache fence")?;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(
            deps.actor,
            admitted.game_session_id,
            CharacterLease::new(
                CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    admitted.item_fence = Some(fence.item_fence());
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(server_digest.as_slice()).bind(client_digest.as_slice()).bind(frame.as_slice())
        .execute(&h.pool).await?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            server_digest,
            request.operation(),
        )
        .await
        .map_err(debug)?;
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &NativeItemWeights(native),
            &StarterTemplate {
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;
    super::questpc8_smith_cache_fixtures::exercise(&mut owner, &mut admitted, &h).await?;
    let commands = std::mem::take(
        &mut Arc::get_mut(&mut owner.states)
            .ok_or("isolated command state")?
            .command_ingress,
    );
    drop(owner);

    let mut restarted = deps.owner(&h, &authority);
    restarted.active_generation = Some(generation);
    restarted.rooms = SeamRooms::new(None, Some(&room));
    restarted.movement_cells = (&cells).into();
    restarted.quest_catalogue = Some(catalogue);
    Arc::get_mut(&mut restarted.states)
        .ok_or("isolated restarted state")?
        .command_ingress = commands;
    restarted.admit_progression_session(&mut admitted).await;
    deps.initialize(&restarted).await;
    restarted.admit_quest_session(&admitted).await;
    let restored = h
        .root
        .read_character_quest_state(&authority, fence.character_id)
        .await
        .map_err(debug)?;
    assert!(
        restored
            .states()
            .get(QUEST)
            .is_some_and(|state| state.completed)
    );
    assert!(
        restarted
            .quest_guardian_for_test("oteryn:quest-death/authored-smith-guardian")
            .await
            .is_none()
    );

    let appearance = terminal
        .selector
        .appearance
        .ok_or("smith cache appearance")?;
    let approach = world_callbacks::Position {
        x: reward.x + 1,
        y: trigger.y,
        ..reward
    };
    super::questpc7_ferumbras_fixtures::walk(&restarted, &mut admitted, approach).await?;
    assert_ne!(
        super::questpc7_ferumbras_fixtures::use_at(&restarted, &mut admitted, reward, appearance)
            .await?,
        UseDisposition::Committed,
    );
    let receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts WHERE quest_key = $1 AND transition_key = $2 AND completes",
    ).bind(QUEST).bind(TERMINAL).fetch_one(&h.pool).await?;
    assert_eq!(receipts, 1);
    drop(restarted);
    drop(authority);
    drop(seal);
    h.cleanup().await
}
