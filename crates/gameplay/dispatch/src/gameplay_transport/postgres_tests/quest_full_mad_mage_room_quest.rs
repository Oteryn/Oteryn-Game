//! Prepare a backpack, seven purchased apples, level and travel between sites.
//! Both keys, the room access and all three rewards use the same character.
use super::classic_quest_native_fixtures::{
    expect_step, p, reload_reward, reward, use_carried_key, use_object, walk_to,
};
use super::classic_quests_fixtures::{install_positions, talk};
use super::fixture::{Harness, debug, id};
use super::full_world_support::{
    ChannelContentPin, FreshAdmissionAuthority, NativeItemWeights, SelectedCapabilities,
};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::l6_native_signs_fixtures::relocate;
use super::l6_paradox_native_fixtures::at;
use super::mintwallin_cyclops_quest_journey_fixtures::cell;
use super::quest_catalogue_chests_fixtures::{CatalogueChest, cases};
use super::quest_world_callbacks_fixtures::{callback, local};
use super::questpc6_fibula_route_fixtures::level;
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, FirstEntryOutcome, TestResult,
    prepare_current_session,
};
use crate::content::ReferenceItemField::Known;
use oteryn_gameplay_quests::quest::{loader::load_embedded_quest_state, world_callbacks::Position};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1, StepDirection, StepDisposition,
};
use std::{sync::Arc, time::Instant};

const NAME: &str = "mad_mage_room_quest_full_journey";

#[test]
fn mad_mage_room_quest_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    let result = scenario_thread::run_async_with_stack(256 << 20, async |admin| {
        let h = Harness::create_with_admission_seed(admin, NAME, false, false).await?;
        scenario_thread::with_fixture(h, exercise).await
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

async fn exercise(h: &Harness) -> TestResult {
    let fresh = prepare_current_session(h).await?;
    let loaded = load_embedded_quest_state("content-1").map_err(debug)?;
    let catalogue = Arc::new(loaded.catalogue().clone());
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, active_pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("active production content")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let hall = callback("m01b/mad-mage-room/s1/entry")?
        .selector
        .position
        .ok_or("hall")?;
    let chests = cases()?;
    let chest = |uid| {
        chests
            .iter()
            .find(|row| row.unique == uid && row.servable)
            .ok_or("source chest")
    };
    let drawer = chest(5009)?;
    let first = chest(6080)?;
    let start_at = Position {
        y: drawer.position.1 + 1,
        ..position(drawer)
    };
    let prison = door(6251, 3620)?;
    let gate = door(5102, 1040)?;
    let lock = door(1631, 3666)?;
    let world = super::source_world_crop::node_regions(
        cell(prison.x - 3, prison.y - 3, lock.floor),
        cell(first.position.0 + 4, lock.y + 4, hall.floor),
        cell(start_at.x, start_at.y, start_at.floor),
        native,
    )?;
    let cells = world
        .movement_cells(active_pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = world.frame_binding_digest(world_id);
    let server = generation.identity().server_artifact_digest();
    let client = generation.identity().client_artifact_digest();
    let start = local(start_at);
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        server,
        client,
        frame,
        world.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let deps = Dependencies::with_content(
        pin,
        active_pin.qualified_room().clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.quest_catalogue = Some(catalogue);
    owner.movement_cells = (&cells).into();
    let mut admitted = deps.admitted;
    deps.runtime
        .lock()
        .await
        .initialize_pinned_test_position(deps.actor, start)
        .map_err(debug)?;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("journey character fence")?;
    deps.bind_lease(fence.item_fence()).await?;
    admitted.item_fence = Some(fence.item_fence());
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(server.as_slice()).bind(client.as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            server,
            fresh.operation(),
        )
        .await
        .map_err(debug)?;
    let template = crate::durability::starter_grant::StarterTemplate {
        definition: super::viola_book_fixtures::definition(2854),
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
    .ok_or("classic quest capabilities")?;
    deps.initialize(&owner).await;
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;
    level(&owner, &mut admitted, 40).await?;
    super::qengine_voucher_stories_fixtures::mint(&owner, &admitted, 3585, 7, &mut 900).await?;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let session = admitted.game_session_id;
    assert_eq!(drawer.key_number, Some(3620));
    reward(&mut owner, &mut admitted, position(drawer), 1).await?;
    relocate(
        &owner,
        actor,
        session,
        Position {
            y: prison.y - 1,
            ..prison
        },
    )
    .await?;
    unlock(&mut owner, &mut admitted, h, prison, 3620).await?;
    walk_to(
        &mut owner,
        &mut admitted,
        Position {
            y: prison.y + 1,
            ..prison
        },
        0,
    )
    .await?;

    relocate(
        &owner,
        actor,
        session,
        Position {
            x: hall.x + 1,
            ..hall
        },
    )
    .await?;
    expect_step(
        &mut owner,
        &mut admitted,
        StepDirection::West,
        StepDisposition::Moved,
    )
    .await?;
    let counts = super::m01b_explore_fixtures::prison_entry::counts;
    assert_eq!(counts(h).await?, (1, 1, 0));
    prisoner(&mut owner, &admitted, h).await?;

    relocate(
        &owner,
        actor,
        session,
        Position {
            y: gate.y + 1,
            ..gate
        },
    )
    .await?;
    assert_eq!(
        use_object(&mut owner, &mut admitted, gate, 1).await?,
        UseDisposition::Committed
    );
    assert_eq!(at(&owner, &admitted).await?, gate);
    // Descend the Ancient Temple stairs and approach the lock from the north.
    walk_to(
        &mut owner,
        &mut admitted,
        Position {
            y: lock.y - 1,
            ..lock
        },
        0,
    )
    .await?;
    unlock(&mut owner, &mut admitted, h, lock, 3666).await?;
    let ladder = Position {
        x: lock.x - 2,
        y: lock.y + 1,
        ..lock
    };
    walk_to(&mut owner, &mut admitted, ladder, 1).await?;
    assert_eq!(
        use_object(&mut owner, &mut admitted, ladder, 1).await?,
        UseDisposition::Committed
    );
    assert_eq!(at(&owner, &admitted).await?.floor, first.position.2);

    for (row, item, complete) in [
        (first, "oteryn:item.tibia.i3014", 0),
        (chest(6081)?, "oteryn:item.tibia.i3210", 0),
        (chest(6082)?, "oteryn:item.tibia.i3081", 1),
    ] {
        let pos = position(row);
        walk_to(&mut owner, &mut admitted, pos, 1).await?;
        reward(&mut owner, &mut admitted, pos, 1).await?;
        reload_reward(&owner, &admitted, h, &row.claim, item).await?;
        assert_eq!(counts(h).await?, (1, 1, complete));
    }
    // Crystal chest.lua:1211 encodes five charges on a single Stone Skin Amulet.
    let stone = chest(6082)?;
    let policy = native
        .item_policy(&stone.root, "definition-r1")
        .ok_or("stone skin amulet")?;
    assert!(matches!(
        &policy.record().semantics.charges,
        Known(charges) if charges.count == Known(5)
    ));
    let overrides: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_item_timed_states
         JOIN game_reward_claim_mint_receipts USING (item_instance_id)
         WHERE claim_production_key = $1",
    )
    .bind(&stone.claim)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(overrides, 0);
    Ok(())
}

fn position(row: &CatalogueChest) -> Position {
    let (x, y, floor) = row.position;
    Position { x, y, floor }
}

fn door(item: u16, action: u16) -> TestResult<Position> {
    let data: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../tools/world-bundle-compiler/data/crystal-startup-bindings.json"
    )))?;
    let mut rows = data["bindings"]
        .as_array()
        .ok_or("door bindings")?
        .iter()
        .filter(|r| r["item"] == item && r["value"] == action);
    let (x, y, z) = serde_json::from_value(rows.next().ok_or("door")?["position"].clone())?;
    assert!(rows.next().is_none());
    Ok(p(x, y, z))
}

async fn unlock(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
    door: Position,
    number: u16,
) -> TestResult {
    assert_eq!(use_object(owner, a, door, 1).await?, UseDisposition::Locked);
    use_carried_key(owner, a, h, door, number).await
}

async fn prisoner(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    h: &Harness,
) -> TestResult {
    const NPC: &str = "oteryn:npc.a_prisoner";
    let placement = super::npc_placement_fixtures::published(NPC)?.ok_or("prisoner placement")?;
    let mut pos: Position = serde_json::from_value(placement["cell"].clone())?;
    pos.floor = -pos.floor;
    let [npc] = install_positions(owner, a, [NPC], [pos]).await?;
    // Fandom Mad Mage Room Quest/Spoiler and Crystal a_prisoner.lua:61-101.
    for (i, (word, topic, apples, keys)) in [
        ("hi", 0, 7, 0),
        ("riddle", 1, 7, 0),
        ("PD-D-KS-P-PD", 2, 7, 0),
        ("yes", 3, 0, 0),
        ("yes", 4, 0, 0),
        ("yes", 5, 0, 0),
        ("yes", 0, 0, 1),
        ("bye", 0, 0, 1),
    ]
    .into_iter()
    .enumerate()
    {
        talk(owner, a, npc, 9000 + u64::try_from(i)?, word).await?;
        assert_eq!(
            owner
                .states
                .npc_conversations
                .fixture_quest_topic(a.game_session_id)?,
            topic,
            "{word}"
        );
        let inventory: (i64, i64) = sqlx::query_as(
            "SELECT coalesce(sum(i.quantity) FILTER (WHERE i.definition_production_key =
                'oteryn:item.tibia.i3585'), 0)::bigint,
                count(*) FILTER (WHERE k.key_number = 3666 AND
                i.definition_production_key = 'oteryn:item.tibia.i2969')
             FROM game_item_instances i LEFT JOIN game_item_keys k USING (item_instance_id)
             WHERE i.lifecycle = 1",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(inventory, (apples, keys), "{word} at topic {topic}");
    }
    Ok(())
}
