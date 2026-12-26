use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use super::{ComposedFreshAdmission, TestResult};


#[path = "qn1_elemental_world_pin/arrival.rs"]
mod arrival;

#[path = "qn1_elemental_world_pin/energy.rs"]
mod energy;

#[path = "qn1_elemental_world_pin/handoff.rs"]
mod handoff;

#[path = "qn1_elemental_world_pin/reset.rs"]
mod reset;

#[path = "qn1_elemental_world_pin/soil.rs"]
mod soil;

pub(super) fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
    energy: bool,
) -> TestResult<crate::map::boot::BundleWorld> {
    use super::l6_world_pickups_fixtures::{ExpectedTile, NativeCrop, native_scene_with_appearances};
    native_scene_with_appearances(
        native,
        vec![NativeCrop {
            bytes: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z13-x129-y125.b3"
            )),
            region: (13, 129, 125),
            bounds: if energy {
                (33090, 32187, 33101, 32199)
            } else {
                (33195, 32101, 33205, 32111)
            },
            start: if energy {
                (33093, 32189)
            } else {
                (33198, 32103)
            },
            expected: vec![ExpectedTile {
                position: if energy {
                    (33095, 32194)
                } else {
                    (33199, 32103)
                },
                ids: vec![if energy { 7738 } else { 7739 }],
                counted_entry: None,
            }],
        }],
        &[],
        &[7745],
    )
}

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &super::fixture::Harness,
    name: &str,
    actor: crate::foundation::ExactActorRef,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
) -> TestResult {
    let version: String = sqlx::query_scalar("SELECT current_setting('server_version')")
        .fetch_one(&harness.pool)
        .await?;
    eprintln!("QN1_ELEMENTAL_WORLD_PIN_PG_READY PostgreSQL {version}");
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native generation")?;
    assert!(
        native
            .item_policy("oteryn:item.tibia.i8141", "definition-r1")
            .is_some()
    );
    let map = owner.bundle_map().ok_or("fire-area map")?;
    let pin = owner.runtime.lock().await.content_pin().clone();
    let activation_frame: Vec<u8> = sqlx::query_scalar(
        "SELECT frame_binding_digest FROM game_content_activations \
         WHERE world_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid \
         ORDER BY activation_sequence DESC LIMIT 1",
    )
    .bind(owner.world_id.as_bytes().as_slice())
    .bind(owner.channel_id.as_bytes().as_slice())
    .fetch_one(&harness.pool)
    .await?;
    assert_ne!(
        pin.frame_binding_digest().as_slice(),
        activation_frame.as_slice(),
        "the real node keeps entry activation and bundle placement frames distinct"
    );
    if name == "qn1-elemental-world-pin" {
        let revision = crate::map::overlay::map_revision(map.overlay.base());
        let sql_frame: Vec<u8> =
            sqlx::query_scalar("SELECT game_elemental_bundle_frame(encode($1,'hex')::uuid,$2)")
                .bind(owner.world_id.as_bytes().as_slice())
                .bind(&revision)
                .fetch_one(&harness.pool)
                .await?;
        assert_eq!(sql_frame.as_slice(), pin.frame_binding_digest().as_slice());
        let mut other_world = *owner.world_id.as_bytes();
        other_world[15] ^= 1;
        for (world, map, frame, expected) in [
            (
                *owner.world_id.as_bytes(),
                revision.clone(),
                sql_frame.clone(),
                true,
            ),
            (
                *owner.world_id.as_bytes(),
                revision.clone(),
                activation_frame.clone(),
                true,
            ),
            (other_world, revision.clone(), sql_frame.clone(), false),
            (
                *owner.world_id.as_bytes(),
                format!("sha256:{}", "00".repeat(32)),
                sql_frame.clone(),
                false,
            ),
            (
                *owner.world_id.as_bytes(),
                revision.clone(),
                vec![4; 32],
                false,
            ),
            (
                *owner.world_id.as_bytes(),
                "map:unqualified".into(),
                sql_frame,
                false,
            ),
        ] {
            let matches: bool = sqlx::query_scalar(
                "SELECT game_elemental_placement_frame_matches(encode($1,'hex')::uuid,$2,$3,$4)",
            )
            .bind(world.as_slice())
            .bind(map)
            .bind(frame)
            .bind(activation_frame.as_slice())
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!(matches, expected, "exact world/map/frame compatibility");
        }
    }
    use sha2::{Digest, Sha256};
    let digest: [u8; 32] =
        Sha256::digest(crate::map::overlay::map_revision(map.overlay.base()).as_bytes()).into();
    assert_eq!(pin.map_revision_digest(), digest);
    assert_ne!(pin.map_revision_digest(), map.overlay.base().digest());
    assert!(
        owner
            .boss_spawn_pass(&mut Default::default())
            .await
            .map_err(|_| "elemental World pass refused native pin")?
    );
    // This metadata is a projector fixture, not a durable lease. The real Root
    // claim/retirement cases separately prove the clock and receipt boundary.
    let mut runtime = owner.runtime.lock().await;
    // Channel boot installs these same artifact-qualified creature policies.
    native
        .install_companion_policies(&mut runtime)
        .map_err(super::fixture::debug)?;
    if name == "qn1-elemental-energy-cap" {
        drop(runtime);
        return energy::tile_cap(owner, harness, actor, fence).await;
    }
    if name.starts_with("qn1-elemental-energy-") {
        drop(runtime);
        return energy::exercise(
            owner,
            harness,
            actor,
            fence,
            admitted,
            name.ends_with("-reset"),
        )
        .await;
    }
    if name == "qn1-elemental-soil" {
        drop(runtime);
        return soil::exercise(owner, harness, actor, fence).await;
    }
    if name == "qn1-elemental-arrival" {
        drop(runtime);
        return arrival::exercise(owner, harness, actor, fence).await;
    }
    let binding = runtime.binding();
    let recipe = &oteryn_gameplay_quests::quest::elemental_arrival::recipes()[1];
    let clock = crate::durability::item_loop_move::ElementalSummonClock {
        intent: crate::durability::item_loop_move::ElementalSummonIntent {
            transaction_id: [9; 16],
            altar: recipe.altar,
            creature_key: recipe.creature.into(),
            position: recipe.summon,
        },
        spawn_key: format!("qn1.elemental:{}", "09".repeat(16)),
        cycle: 0,
        owner_generation: binding.scope_generation(),
    };
    let cells = owner.movement_cells();
    crate::gameplay_transport::world_respawns::elemental::project(
        &mut runtime,
        binding,
        &pin,
        &[clock],
        |at| {
            cells.index().lookup(
                cells.scope(),
                crate::content::LogicalCell {
                    x: at.x,
                    y: at.y,
                    z: i32::from(at.floor),
                },
            ) == Ok(crate::content::CollisionClass::Walkable)
        },
    )
    .map_err(super::fixture::debug)?;
    let spawn = runtime
        .boss_spawns()
        .first()
        .ok_or("fire overlord must project on the native floor")?;
    assert_eq!(spawn.position.floor, 13);
    let actor = spawn.actor.ok_or("fire overlord native actor")?;
    assert!(runtime.contains_live_creature(actor));
    Ok(())
}
