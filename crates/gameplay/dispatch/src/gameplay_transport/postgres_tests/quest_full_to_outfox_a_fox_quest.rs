//! Budrik is placed in speaking range beside the native tower crop to skip overland travel.
use super::classic_quests_fixtures::{install_with_offsets, talk, talk_expecting};
use super::fixture::{Harness, debug, id, run};
use super::l6_paradox_native_fixtures::at;
use super::l6_world_pickups_fixtures::{NativeCrop, native_scene};
use super::m39_bone_journey_fixtures::{carried, stage, use_at};
use super::quest_world_callbacks_fixtures::local;
use super::{Dependencies, TestResult};
use crate::content::{NativeEntryStart, channel_content_pin::ChannelContentPin};
use crate::foundation::WorldId;
use crate::gameplay_transport::connection::FirstEntryOutcome;
use oteryn_gameplay_quests::quest::{
    loader,
    world_callbacks::{self, Position},
};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::sync::Arc;

const NAME: &str = "outfox_full_journey";

#[test]
fn outfox_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = std::time::Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            run(async |admin| {
                let h = Harness::create_quest_reward(admin, "outfox", true).await?;
                let result = exercise(&h).await;
                h.cleanup().await?;
                result
            })
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn exercise(h: &Harness) -> TestResult {
    let fresh = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;

    let lowered = loader::load_embedded_quest_state("content-1").map_err(debug)?;
    let catalogue = lowered.catalogue();

    let accept = oteryn_gameplay_quests::quest::reward_callbacks::load_for(catalogue)?
        .into_iter()
        .find(|r| r.key.ends_with("/tibia-tales/outfox-accept"))
        .ok_or("acceptance")?;
    let journal = &accept
        .storage
        .iter()
        .find(|s| s.track.ends_with("/default_start"))
        .ok_or("Tibia Tales start")?
        .track;
    let callbacks = world_callbacks::load_for(catalogue)?;
    let chest = callbacks
        .iter()
        .find(|c| c.key == world_callbacks::OUTFOX_CACHE)
        .ok_or("helmet chest")?;
    let doors: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../tools/content-schema/world-authoring/samples/quest-door-bindings.json"
    )))?;
    let door = doors["bindings"]
        .as_array()
        .ok_or("door bindings")?
        .iter()
        .find(|row| {
            row["track"]
                .as_str()
                .is_some_and(|t| t.ends_with("/to_outfox_afox_quest/questline"))
        })
        .ok_or("tower door")?;
    let (x, y, z): (u16, u16, i8) = serde_json::from_value(door["position"].clone())?;
    let gate = Position { x, y, floor: -z };
    let target = chest.selector.position.ok_or("chest position")?;
    let line = door["track"].as_str().ok_or("questline")?;
    let claim = &chest.storage[0].track;
    let track = chest.storage[1].track.as_str();
    let approach = Position {
        y: gate.y - 1,
        ..gate
    };
    let world = native_scene(
        native,
        vec![NativeCrop {
            bytes: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z05-x126-y124.b3"
            )),
            region: (u8::try_from(-gate.floor)?, gate.x / 256, gate.y / 256),
            bounds: (gate.x - 1, approach.y - 1, gate.x + 2, target.y + 1),
            start: (approach.x, approach.y),
            expected: vec![],
        }],
        &[],
    )?;
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = activated.frame_binding().digest();
    let identity = generation.identity();
    let start = local(approach);
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        identity.server_artifact_digest(),
        identity.client_artifact_digest(),
        frame,
        world.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let room = activated
        .qualified_room()
        .bundle_view(
            cells,
            frame,
            world.map_revision_digest(),
            NativeEntryStart {
                x: start.x,
                y: start.y,
                floor: start.floor,
            },
        )
        .ok_or("tower bundle room")?;
    let mut deps = Dependencies::with_content(
        pin,
        room.clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    deps.combat_room = Some(room);
    deps.runtime
        .lock()
        .await
        .initialize_pinned_test_position(deps.actor, start)
        .map_err(debug)?;

    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);

    owner.quest_catalogue = Some(Arc::new(catalogue.clone()));
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let session = admitted.game_session_id;
    let fence = owner
        .current_quest_fence_durable(session)
        .await
        .map_err(debug)?
        .ok_or("current fence")?;

    deps.bind_lease(fence.item_fence()).await?;
    admitted.item_fence = Some(fence.item_fence());
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(admitted.world_id.as_bytes().as_slice()).bind(admitted.channel_id.as_bytes().as_slice())
        .execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
        .bind(admitted.world_id.as_bytes().as_slice()).bind(admitted.channel_id.as_bytes().as_slice())
        .bind(identity.server_artifact_digest().as_slice()).bind(identity.client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            identity.server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(debug)?;
    // Equip the ordinary starter backpack before the chest tries to mint into it.
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
            &crate::durability::starter_grant::StarterTemplate {
                definition: crate::durability::item_mint::TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..crate::durability::starter_grant::StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;

    super::qd_world_fixtures::select_talk_capabilities(
        &owner,
        &mut admitted,
        &[3, 4, 6, 11, 15, 18],
    )?;
    let [npc] = install_with_offsets(&owner, &admitted, [&accept.npc], Some([(-1, 0)])).await?;
    assert_eq!(stage(h, track).await?, None);
    let xp = || {
        sqlx::query_scalar::<_, i64>(
            "SELECT total_experience::bigint FROM game_character_progression_state",
        )
        .fetch_one(&h.pool)
    };
    let before = xp().await?;
    assert_eq!(carried(h, 139).await?, 0);
    assert_eq!(stage(h, journal).await?, None);
    assert_eq!(
        use_at(&mut owner, &mut admitted, gate).await?.0,
        UseDisposition::Locked
    );
    assert_eq!(at(&owner, &admitted).await?, approach);
    assert_eq!(stage(h, line).await?, None);
    talk(&mut owner, &admitted, npc, 1001, "hi").await?;
    let offer = talk(&mut owner, &admitted, npc, 1002, "mission").await?;
    assert!(offer.iter().any(|s| s.contains("600 years old")));
    assert_eq!(stage(h, track).await?, None);
    let accepted = talk(&mut owner, &admitted, npc, 1003, "yes").await?;
    assert!(accepted.iter().any(|s| s.contains("southwest")));
    for key in [track, line, journal.as_str()] {
        assert_eq!(stage(h, key).await?, Some(1));
    }
    let hint = talk_expecting(
        &mut owner,
        &admitted,
        npc,
        1004,
        "mission",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    assert!(hint.iter().any(|s| s.contains("south-west")), "{hint:?}");
    assert_eq!(carried(h, 875).await?, 0);
    assert_eq!(stage(h, claim).await?, None);
    assert_eq!(
        use_at(&mut owner, &mut admitted, gate).await?.0,
        UseDisposition::Committed
    );
    assert_eq!(at(&owner, &admitted).await?, gate);
    assert_eq!(
        use_at(&mut owner, &mut admitted, target).await?.0,
        UseDisposition::Committed
    );
    assert_eq!(stage(h, claim).await?, Some(1));
    assert_eq!(stage(h, track).await?, Some(1));
    assert_eq!(carried(h, 139).await?, 1);
    assert_eq!(
        use_at(&mut owner, &mut admitted, target).await?.0,
        UseDisposition::NothingToUse
    );
    assert_eq!(carried(h, 139).await?, 1);
    talk(&mut owner, &admitted, npc, 1005, "hi").await?;
    let report = talk(&mut owner, &admitted, npc, 1006, "mission").await?;
    assert!(report.iter().any(|s| s.contains("my spare helmet")));
    for key in [track, line] {
        assert_eq!(stage(h, key).await?, Some(2));
    }
    assert_eq!(carried(h, 139).await?, 0);
    assert_eq!(carried(h, 875).await?, 1);
    // Verify access only. The hunt belongs to Killing in the Name of.
    let hunt = talk(&mut owner, &admitted, npc, 1007, "mission").await?;
    assert!(
        hunt.iter().any(|s| s.contains("5000 Minotaurs")),
        "{hunt:?}"
    );
    assert_eq!(carried(h, 875).await?, 1);
    assert_eq!(xp().await?, before);
    Ok(())
}
