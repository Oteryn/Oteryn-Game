//! Independent Crystal and Tibia expectations for the native Radiant spawn and reward owners.
use super::fixture::{debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::{Dependencies, TestResult};
use crate::foundation::{ChannelContentPin, MovementLocalPosition, WorldId};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;

#[test]
fn all_six_radiant_spawns_use_donor_health_and_current_experience() -> TestResult {
    scenario_thread::run("radiant-donor-parity", || {
        tokio::runtime::Builder::new_current_thread()
            .build()?
            .block_on(exercise())
    })
}

async fn exercise() -> TestResult {
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, activated) =
        crate::content::native_gameplay::test_support::activated_loop_monster(world, false);
    let active = controller.active().ok_or("active Radiant content")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let room = activated.qualified_room();
    let pin = ChannelContentPin::from_activation(
        world,
        activated.activation_sequence(),
        active.identity().server_artifact_digest(),
        active.identity().client_artifact_digest(),
        activated.frame_binding().digest(),
        room.map_revision_digest(),
        (2, 11, -7),
    );
    // HP and corpse from Crystal 201189f8
    // data-global/monster/summer_update_2026/radiant_{name}.lua:29–33.
    // Current experience supersedes Crystal line 5 per Tibia news 8935.
    for (name, health, corpse, xp) in [
        ("acolyte", 34_600, 54_678, 37_245),
        ("inquisitor", 34_800, 54_678, 36_680),
        ("paragon", 36_000, 54_407, 39_301),
        ("templar", 37_000, 54_678, 39_008),
        ("warden", 38_500, 54_399, 40_160),
        ("zealot", 36_500, 54_415, 39_799),
    ] {
        let creature = format!("oteryn:creature.radiant_{name}");
        let deps = Dependencies::with_content(
            pin.clone(),
            room.clone(),
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut runtime = deps.runtime.lock().await;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let spawn = runtime
            .realize_native_qualification_spawn(
                pin.clone(),
                &creature,
                MovementLocalPosition {
                    x: 2,
                    y: 12,
                    floor: -7,
                },
            )
            .map_err(debug)?;
        assert_eq!(
            runtime.live_creature_health(spawn.actor),
            Some(health),
            "{creature}"
        );

        let reward = native.reward_table().row(&creature).map_err(debug)?;
        assert_eq!(reward.xp_amount.get(), xp, "{creature}");
        let source_corpse = reward.corpse_item.as_ref().ok_or("Radiant corpse")?;
        assert_eq!(
            source_corpse.production_key,
            format!("oteryn:item.tibia.i{corpse}"),
            "{creature}"
        );

        // Crystal 201189f8 radiant_{name}.lua:76–77, Gilded Bell is one item at 150/100,000.
        let bells = reward
            .loot_table
            .entries
            .iter()
            .filter(|entry| entry.item.production_key == "oteryn:item.tibia.i54362")
            .map(|entry| (entry.min_count, entry.max_count, entry.probability_ppm))
            .collect::<Vec<_>>();
        assert_eq!(bells, [(1, 1, Some(1_500))], "{creature}");
    }
    Ok(())
}
