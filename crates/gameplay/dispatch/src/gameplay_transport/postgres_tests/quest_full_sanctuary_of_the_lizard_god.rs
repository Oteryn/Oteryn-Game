//! Dawnport slice. The beach pick route needs a shared carried-tool registration.
use super::classic_quest_native_fixtures::{expect_step, p, use_object, use_tool, walk_to};
use super::explorer_society_journey_fixtures::relocate;
use super::fixture::{Harness, debug, id, run};
use super::l6_paradox_native_fixtures::at;
use super::quest_world_callbacks_fixtures::callback;
use super::questpc7_ferumbras_fixtures::value;
use super::questpc7_outfit_items_fixtures::quantity;
use super::questpc8_venore_fixtures::carry;
use super::{ComposedFreshAdmission, Dependencies, TestResult};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::gameplay_transport::last_position::AdmissionPosition;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1, StepDirection, StepDisposition,
};
use std::time::Instant;

const NAME: &str = "sanctuary_of_the_lizard_god_slice";
// Crystal 201189f8 register_actions.lua:599-609 and the native beach tile.
const CRACK: Position = p(32099, 31930, 7);
fn ordinal(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    pos: Position,
    id: u16,
    uid: Option<u16>,
) -> TestResult<u8> {
    let tile = owner
        .bundle_map()
        .ok_or("map")?
        .overlay
        .base()
        .tile(pos.x, pos.y, pos.floor)
        .ok_or("source tile")?;
    super::qc_pinned_world::ordinal(tile, id, uid)
}

#[test]
fn sanctuary_of_the_lizard_god_slice() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, journey);
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}
fn journey() -> TestResult {
    run(async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "lizard_sanctuary", false, false).await?;
        super::kill_reward_e2e_fixtures::scenario_thread::with_fixture(h, play).await
    })
}

async fn play(h: &Harness) -> TestResult {
    let catalogue = super::quest_container_chests_fixtures::embedded_catalogue()?;
    let altar = callback("qc-lizard-sanctuary-altar-1")?;
    let portal = callback("qc-lizard-sanctuary-portal")?;
    let gate = portal
        .selector
        .native
        .as_ref()
        .ok_or("native portal")?
        .position;
    let chest = super::quest_catalogue_chests_fixtures::cases()?
        .into_iter()
        .find(|c| c.claim == "oteryn:reward-claim.kv.legiondawnport")
        .ok_or("Dawnport claim")?;
    let (x, y, floor) = chest.position;
    let corpse = Position { x, y, floor };
    super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            deps.admitted.world_id,
            "content-1",
        )?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &activation).await?;
    let generation = controller.active().ok_or("production generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;

    let world = super::qc_pinned_world::world_near(native, &[(CRACK.x, CRACK.y), (x, y)])?;
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        activation.frame_binding().digest(),
        world.map_revision_digest(),
        (
            i32::from(CRACK.x),
            i32::from(CRACK.y),
            -i16::from(CRACK.floor),
        ),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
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
    let reserved = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
    runtime
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(catalogue);
    let mut admitted = deps.admitted;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[
            4,
            6,
            11,
            CAPABILITY_PACED_MOVEMENT_V1,
            15,
            18,
            CAPABILITY_DIAGONAL_MOVEMENT_V1,
        ],
    )
    .ok_or("sanctuary capabilities")?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "gameplay fence")?
        .ok_or("session")?;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(
            deps.actor,
            admitted.game_session_id,
            crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                    .map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    admitted.item_fence = Some(fence.item_fence());
    let admission = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            admission.operation(),
        )
        .await
        .map_err(debug)?;
    let template = crate::durability::starter_grant::StarterTemplate {
        definition: crate::durability::item_mint::TypedDefinitionRef {
            family: "Item".into(),
            production_key: "oteryn:item.tibia.i2854".into(),
            revision_ref: "definition-r1".into(),
        },
        ..crate::durability::starter_grant::StarterTemplate::main()
    };
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &NativeItemWeights(native),
            &template,
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;
    deps.initialize(&owner).await;
    assert!(owner.track_restored(
        admitted.game_session_id,
        deps.actor,
        &AdmissionPosition::FirstLogin,
        fence
    ));

    super::questpc6_fibula_route_fixtures::level(&owner, &mut admitted, 4).await?;
    for (tool, occurrence) in [(3456, 60001), (3308, 60002)] {
        carry(&owner, &admitted, tool, occurrence).await?;
    }
    let crack = ordinal(&owner, CRACK, 6298, None)?;
    let entry = use_tool(&mut owner, &mut admitted, 3456, CRACK, crack, 0).await?;
    let landing = Position {
        floor: gate.floor,
        ..CRACK
    };
    if entry == UseDisposition::Committed {
        assert_eq!(at(&owner, &admitted).await?, landing);
    } else {
        assert_eq!(entry, UseDisposition::NothingToUse);
        assert_eq!(at(&owner, &admitted).await?, CRACK);
        eprintln!("Beach pick returned {entry:?}. Preparing cave landing for the remaining slice.");
        relocate(&owner, &admitted, landing).await?;
    }
    assert_eq!(quantity(h, 3456).await?, 1);
    // region-z08-x125-y124.b3: the eastern tuft sits on solid rock.
    // Cut the southeast passage one tile at a time from the landing.
    for grass in [
        p(32101, 31932, 8),
        p(32102, 31933, 8),
        p(32102, 31934, 8),
        p(32103, 31935, 8),
    ] {
        walk_to(&mut owner, &mut admitted, grass, 1).await?;
        let blade = ordinal(&owner, grass, 3702, None)?;
        assert_eq!(
            use_tool(&mut owner, &mut admitted, 3308, grass, blade, 0).await?,
            UseDisposition::Committed,
            "cut grass at {grass:?}"
        );
    }
    let altar_pos = altar.selector.position.ok_or("altar position")?;
    let approach = Position {
        y: altar_pos.y + 1,
        ..altar_pos
    };
    walk_to(&mut owner, &mut admitted, approach, 0).await?;
    let eggs = altar.item_on_target.as_ref().ok_or("altar offering")?;
    assert_eq!(eggs.count, 1);
    let egg_id = eggs
        .item
        .strip_prefix("oteryn:item.tibia.i")
        .ok_or("egg id")?
        .parse::<u16>()?;
    assert_eq!(quantity(h, egg_id.into()).await?, 0);
    super::l6_tomb_native_fixtures::hunt_loot(
        &owner,
        &admitted,
        h,
        "sacred_snake",
        &eggs.item,
        eggs.count,
        70000,
    )
    .await?;
    let held = quantity(h, egg_id.into()).await?;
    assert!(held >= i64::from(eggs.count));
    let track = &altar.storage[0].track;
    let before = Position {
        x: gate.x - 1,
        ..gate
    };
    walk_to(&mut owner, &mut admitted, before, 0).await?;
    expect_step(
        &mut owner,
        &mut admitted,
        StepDirection::East,
        StepDisposition::Moved,
    )
    .await?;
    assert_eq!(at(&owner, &admitted).await?, before);
    assert_eq!(value(&owner, &admitted, track).await?, -1);
    walk_to(&mut owner, &mut admitted, approach, 0).await?;
    let target = ordinal(
        &owner,
        altar_pos,
        altar.selector.appearance.ok_or("altar")?,
        None,
    )?;
    assert_eq!(
        use_tool(&mut owner, &mut admitted, egg_id, altar_pos, target, 0).await?,
        UseDisposition::Committed
    );
    assert_eq!(
        quantity(h, egg_id.into()).await?,
        held - i64::from(eggs.count)
    );
    assert_eq!(value(&owner, &admitted, track).await?, altar.storage[0].set);
    walk_to(&mut owner, &mut admitted, before, 0).await?;
    expect_step(
        &mut owner,
        &mut admitted,
        StepDirection::East,
        StepDisposition::Moved,
    )
    .await?;
    assert_eq!(
        at(&owner, &admitted).await?,
        portal.teleport.ok_or("destination")?
    );
    // Walk the gas corridor on the published map, with no move past the portal supplied.
    // Jungle grass closes the corridor halfway; the machete opens it.
    let bush = p(32140, 31918, 8);
    walk_to(
        &mut owner,
        &mut admitted,
        Position {
            y: bush.y + 1,
            ..bush
        },
        0,
    )
    .await?;
    let blade = ordinal(&owner, bush, 3702, None)?;
    assert_eq!(
        use_tool(&mut owner, &mut admitted, 3308, bush, blade, 0).await?,
        UseDisposition::Committed
    );
    walk_to(&mut owner, &mut admitted, corpse, 1).await?;
    let body = ordinal(&owner, corpse, chest.appearance, Some(chest.unique))?;
    assert_eq!(chest.root, "oteryn:item.tibia.i3374");
    assert_eq!(chest.quantity, 1);
    let complete = async || -> TestResult<bool> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM game_character_quest_states WHERE
             character_id=encode($1,'hex')::uuid AND quest_key=$2
             AND completed_character_revision IS NOT NULL)",
        )
        .bind(id(41).as_slice())
        .bind(&altar.quest)
        .fetch_one(&h.pool)
        .await?)
    };
    assert!(!complete().await?);
    assert_eq!(quantity(h, 3374).await?, 0);
    assert_eq!(
        use_object(&mut owner, &mut admitted, corpse, body).await?,
        UseDisposition::Committed
    );
    assert!(complete().await?);
    assert_eq!(quantity(h, 3374).await?, i64::from(chest.quantity));

    assert_eq!(
        use_object(&mut owner, &mut admitted, corpse, body).await?,
        UseDisposition::NothingToUse
    );
    assert_eq!(quantity(h, 3374).await?, i64::from(chest.quantity));
    assert!(complete().await?);
    Ok(())
}
