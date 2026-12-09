use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::{
    RecoverySource, TRANSFER_TEST_HOUSE, initialize_transfer_source, prepare_owned_session,
    prepare_transfer_scene,
};
use super::item_look_fixtures::seed_main_backpack;
use super::{TestResult, antidup};
use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::gameplay_transport::house_rotation::execute;
use crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities;
use oteryn_protocol_oteryn::house_rotation::{self as rotate, Reply, Request, Target};
use oteryn_protocol_oteryn::world_object::UseDisposition;

#[test]
fn wooden_chair_rotation_follows_the_crystal_cycle() -> TestResult {
    // Crystal 201189f8 data/items/items.xml:4704–4719.
    check_cycle(
        "wooden_chair_rotation_follows_the_crystal_cycle",
        &[2358, 2359, 2360, 2361, 2358],
    )
}

#[test]
fn standing_mirror_rotation_follows_the_crystal_cycle() -> TestResult {
    // Crystal 201189f8 data/items/items.xml:4975–4982.
    check_cycle(
        "standing_mirror_rotation_follows_the_crystal_cycle",
        &[2453, 2454, 2453],
    )
}

#[test]
fn blue_headboard_rotation_follows_the_crystal_cycle() -> TestResult {
    // Crystal 201189f8 data/items/items.xml:60735–60744 and 60932–60941.
    check_cycle(
        "blue_headboard_rotation_follows_the_crystal_cycle",
        &[32473, 32491, 32473],
    )
}

fn check_cycle(name: &'static str, cycle: &'static [u32]) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    antidup::run_case(name, move || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "f_i09_parity", true, false).await?;
            let result = rotate_cycle(&h, cycle).await;
            h.cleanup().await?;
            result?;
            eprintln!("POSTGRES_CASE_COMPLETED {name}");
            Ok(())
        })
    })
}

async fn rotate_cycle(h: &Harness, cycle: &[u32]) -> TestResult {
    super::reset();
    let evidence = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let (controller, cells, deps) = prepare_transfer_scene(h).await?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(controller.active().ok_or("active generation")?);
    owner.movement_cells = (&cells).into();
    owner.evidence = &evidence.evidence;
    const OFFERS: &[OfferedCapability] = &[
        OfferedCapability {
            id: 49,
            requires: &[],
        },
        OfferedCapability {
            id: 86,
            requires: &[],
        },
        OfferedCapability {
            id: rotate::CAPABILITY_HOUSE_FURNITURE_ROTATION_V1,
            requires: &[49],
        },
    ];
    owner.required_capabilities = BoundRequiredCapabilities::for_channel_boot(
        &[],
        crate::foundation::RuntimeScopeRefV1::channel(
            deps.admitted.world_id,
            deps.admitted.channel_id,
        ),
        1,
        "policy-1",
        OFFERS,
    )
    .map_err(debug)?;
    let mut source =
        initialize_transfer_source(h, &owner, &deps, cells.scope().generation_digest).await?;
    source.continuity.selected_capabilities = SelectedCapabilities::select(
        OFFERS,
        &[49, 86, rotate::CAPABILITY_HOUSE_FURNITURE_ROTATION_V1],
    )
    .ok_or("rotation capability")?;
    let mut request = vec![8, 1, 18, u8::try_from(TRANSFER_TEST_HOUSE.len())?];
    request.extend(TRANSFER_TEST_HOUSE.as_bytes());
    let (inside, transfer_reply) = owner
        .transfer_house(source, 1, &request)
        .await
        .ok_or("House transfer")?;
    let admitted = inside.ok_or_else(|| {
        format!(
            "House admission {:?}",
            oteryn_protocol_oteryn::house_transfer::decode_house_transfer_refusal(&transfer_reply)
        )
    })?;
    let position = owner
        .runtime
        .lock()
        .await
        .house_actor_state(
            admitted.runtime_actor.ok_or("House actor")?,
            admitted.game_session_id,
        )
        .map_err(debug)?
        .position;
    let position: Vec<u8> = [position.x, position.y, i32::from(position.floor)]
        .into_iter()
        .flat_map(i32::to_be_bytes)
        .collect();
    let start = format!("oteryn:item.tibia.i{}", cycle[0]);
    seed_main_backpack(h, &[(&start, 1)]).await?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_house_tiles VALUES(encode($1,'hex')::uuid,$2,$3) ON CONFLICT DO NOTHING",
    )
    .bind(id(42).as_slice())
    .bind(TRANSFER_TEST_HOUSE)
    .bind(&position)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(71).as_slice())
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_item_house_interior_locations VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4,1,encode($1,'hex')::uuid)",
    ).bind(id(71).as_slice()).bind(id(42).as_slice()).bind(TRANSFER_TEST_HOUSE).bind(&position).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_item_house_reclaim_provenance(item_instance_id,world_id,house_key,reclaim_subject_character_id,placement_transaction_id,provenance_revision)
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,encode($4,'hex')::uuid,encode($1,'hex')::uuid,1)",
    ).bind(id(71).as_slice()).bind(id(42).as_slice()).bind(TRANSFER_TEST_HOUSE).bind(id(41).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;

    let read = || async {
        sqlx::query_as::<_, (String, String, Vec<u8>)>(
            "SELECT i.definition_production_key,i.state_revision::text,p.spatial_position
             FROM game_item_instances i JOIN game_item_house_interior_locations p USING(item_instance_id)
             WHERE i.item_instance_id=encode($1,'hex')::uuid AND i.quantity=1",
        ).bind(id(71).as_slice()).fetch_one(&h.pool).await
    };
    assert_eq!(read().await?, (start, "1".into(), position.clone()));
    for (revision, pair) in (1..).zip(cycle.windows(2)) {
        let reply = execute(
            &owner,
            admitted,
            revision,
            Request::Rotate(Target::Item {
                item: id(71),
                expected_revision: revision,
            }),
        )
        .await;
        assert_eq!(
            reply,
            Some(Reply::Applied(UseDisposition::Committed)),
            "Crystal edge {} -> {}",
            pair[0],
            pair[1]
        );
        assert_eq!(
            read().await?,
            (
                format!("oteryn:item.tibia.i{}", pair[1]),
                (revision + 1).to_string(),
                position.clone()
            ),
        );
    }
    Ok(())
}
