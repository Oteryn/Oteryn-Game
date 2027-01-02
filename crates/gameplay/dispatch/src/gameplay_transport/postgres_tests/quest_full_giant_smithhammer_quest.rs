//! One free character uses the untagged camp lever and clears the southern cache.
use std::sync::Arc;

use oteryn_gameplay_quests::quest::{loader, world_callbacks};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::StepDirection;

use super::fixture::{Harness, debug, id, run};
use super::quest_world_callbacks_fixtures::{callback, local};
use super::questpc7_ferumbras_fixtures::use_at;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::{item_mint::TypedDefinitionRef, starter_grant::StarterTemplate};
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::map::overlay::TilePos;

#[test]
fn giant_smithhammer_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = std::time::Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "giant-smithhammer",
        256 << 20,
        || run(journey),
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED giant_smithhammer_full_journey duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn journey(admin: String) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, "giant_smithhammer", false, false).await?;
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

    let lever = callback("giant-smithhammer")?;
    let entry = callback("authored-smith-cache")?;
    assert_eq!(lever.quest, entry.quest);
    let trigger = entry.selector.position.ok_or("cache approach")?;
    let switch = lever
        .selector
        .native
        .as_ref()
        .ok_or("native camp lever")?
        .position;
    let rock = lever.passages.first().ok_or("rock")?.position;
    let passage = TilePos {
        x: rock.x,
        y: rock.y,
        floor: rock.floor,
    };
    let [off, on] = lever.lever.ok_or("lever forms")?;
    // Fandom's north building. Stand west of the down stair (414) above
    // the return stair (1947) in region-z08-x128-y125.
    let start = world_callbacks::Position {
        x: rock.x - 1,
        y: switch.y + 2,
        floor: switch.floor + 1,
    };
    let world = super::questpc8_native_slice::world_with_production_items(
        native,
        &[
            (
                start.x - 1,
                start.y - 1,
                start.x + 2,
                start.y + 1,
                start.floor,
            ),
            (
                switch.x - 1,
                rock.y - 1,
                rock.x + 1,
                start.y + 2,
                switch.floor,
            ),
            (
                trigger.x - 3,
                trigger.y - 2,
                trigger.x + 3,
                trigger.y + 2,
                trigger.floor,
            ),
        ],
        &[on],
        TilePos {
            x: start.x,
            y: start.y,
            floor: start.floor,
        },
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
                x: start.x,
                y: start.y,
                floor: start.floor,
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
        (start.x, start.y, start.floor),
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
    deps.combat_room = Some(room);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.runtime_actor = Some(deps.actor);

    let loaded = loader::load_embedded_quest_state("content-1").map_err(debug)?;
    let catalogue = Arc::new(loaded.catalogue().clone());
    let mut owner = deps.owner(&h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(catalogue);
    let fence = owner
        .current_quest_fence_durable(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("smith cache fence")?;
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
    // The production admission binds this lease before the first step.
    let lease = crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
        .current_session(admitted.game_session_id)
        .await?
        .current_character_lease();
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(deps.actor, admitted.game_session_id, lease)
        .map_err(debug)?;

    owner.premium_coordinator = None;
    for direction in [
        StepDirection::East,
        StepDirection::West,
        StepDirection::North,
        StepDirection::North,
    ] {
        let command = admitted.continuity.next_command_id;
        super::questpc8_authored_programmes_fixtures::step(
            &mut owner,
            &mut admitted,
            command,
            direction,
        )
        .await?;
    }
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(deps.actor)
            .map_err(debug)?
            .position(),
        local(world_callbacks::Position {
            x: switch.x + 1,
            y: switch.y + 1,
            ..switch
        })
    );
    assert!(!world.enterable(passage));
    assert_eq!(
        use_at(&owner, &mut admitted, switch, off).await?,
        UseDisposition::Committed
    );
    assert!(world.enterable(passage));
    assert_eq!(
        use_at(&owner, &mut admitted, switch, on).await?,
        UseDisposition::Committed
    );
    assert!(!world.enterable(passage));

    // Only travel between the two map crops is arranged. The next eastward
    // STEP arms the guardian, then the player fights and opens the three boxes.
    super::explorer_society_journey_fixtures::relocate(
        &owner,
        &admitted,
        world_callbacks::Position {
            x: trigger.x - 1,
            ..trigger
        },
    )
    .await?;
    super::questpc7_smith_fixtures::exercise(&mut owner, &mut admitted, &h).await?;
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await
}

// The UID-bound chest and the untagged cache are alternative routes to the same hammer.
#[test]
fn shared_chest_grants_the_same_giant_smithhammer() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let hammer = callback("authored-smith-cache-reward-hammer")?;
    let site = hammer.selector.position.ok_or("hammer box")?;
    let reward = hammer.item_reward().as_ref().ok_or("hammer reward")?;
    let cases: Vec<_> = super::quest_catalogue_chests_fixtures::cases()?
        .into_iter()
        .filter(|case| case.unique == 6078)
        .collect();
    let [chest] = cases.as_slice() else {
        return Err("expected exactly one Giant Smithhammer claim".into());
    };
    assert_eq!(chest.position, (site.x, site.y, site.floor));
    assert_eq!(chest.root, reward.item);
    assert_eq!(chest.quantity, u32::from(reward.count));
    assert!(chest.contents.is_empty() && chest.servable);
    super::quest_catalogue_chests_fixtures::execute(cases)
}
