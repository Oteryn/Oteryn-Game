use super::super::fixture::{Harness, debug, fence};
use super::super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::super::{Dependencies, TestResult, prepare_current_session};
use crate::domain::forge_creature::ForgeCreature;
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_protocol_oteryn::attack::{
    AttackIntentDisposition, COMMAND_TYPE_ATTACK_TARGET_INTENT, decode_attack_intent_result,
    encode_attack_target_intent,
};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::time::Duration;

#[test]
fn replaced_fiendish_generation_is_refused_and_awards_no_xp_dust_or_slivers() -> TestResult {
    run_async(async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "p19_stale_generation", true, false).await?;
        let result = verify_stale_generation(&h).await;
        h.cleanup().await?;
        result?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED replaced_fiendish_generation_is_refused_and_awards_no_xp_dust_or_slivers"
        );
        Ok(())
    })
}

async fn verify_stale_generation(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let world = fence(1)?.runtime_scope.world_id();
    let (controller, pin) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(
            world,
            Some(include_bytes!(
                "../../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
            )),
        );
    let native = controller
        .active()
        .and_then(|active| active.native_gameplay())
        .ok_or("active creature policies")?;
    let room = pin.qualified_room().clone();
    let deps = Dependencies::with_content_and_capacity(
        ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            room.map_revision_digest(),
            (2, 11, -7),
        ),
        room.clone(),
        native.spell_book().clone(),
        4,
    )?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut owner = deps.owner(h, &authority);
    owner.rooms = crate::gameplay_transport::composed_test_owner::test_rooms(None, Some(&room));
    deps.initialize(&owner).await;
    let before = rewards(h).await?;
    let (old, replacement) = {
        let mut runtime = owner.runtime.lock().await;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let key = "oteryn:creature.rat";
        let hp = u64::try_from(runtime.companion_policy(key).map_err(debug)?.maximum_health)?;
        runtime
            .realize_activation_spawns(vec![(vec![(1, 11, -7)], 60_000, 5_000, key.into(), hp)])
            .map_err(debug)?;
        let target = |runtime: &crate::foundation::ChannelRuntimeV1| -> TestResult<_> {
            let visible = runtime.visible_entities();
            let row = visible.creatures.first().ok_or("visible rat")?;
            Ok((
                row.actor,
                EntityRef {
                    identity: row.actor.placement_identity(),
                    generation: row.generation,
                },
            ))
        };
        runtime
            .drive_spawn_respawns(10_000_000, |_, _| false)
            .map_err(debug)?;
        let (first, old) = target(&runtime)?;
        assert_eq!(
            runtime.companion_snapshot(first).map_err(debug)?.forge,
            Some(ForgeCreature::Fiendish)
        );
        assert!(runtime.kill_creature_for_test(first));
        let (point, _, _) = runtime.spawn_point_creatures()[0];
        runtime
            .drive_spawn_respawns(11_000_000, |_, _| true)
            .map_err(debug)?;
        for _ in 0..2 {
            let due = runtime
                .pending_respawn(point)
                .ok_or("scheduled respawn")?
                .due_micros;
            runtime
                .drive_spawn_respawns(due, |_, _| true)
                .map_err(debug)?;
        }
        let (next, replacement) = target(&runtime)?;
        assert_eq!(first.actor_local_id(), next.actor_local_id());
        assert_ne!(old.generation, replacement.generation);
        assert!(runtime.companion_snapshot(first).is_err());
        (old, replacement)
    };
    let mut admitted = deps.admitted;
    admitted.first_entry = crate::gameplay_transport::connection::FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            crate::gameplay_transport::capabilities::PRODUCTION_OFFERED_CAPABILITIES,
            &[6, 7, 17],
        )
        .ok_or("attack capability negotiation")?;
    let wire = super::super::admitted_wire_fixtures::drive(&owner, &mut admitted, async |peer| {
        for target in [
            old,
            EntityRef {
                generation: old.generation,
                ..replacement
            },
        ] {
            let payload = encode_attack_target_intent(Some(&target)).map_err(debug)?;
            let reply = peer
                .send(peer.next, COMMAND_TYPE_ATTACK_TARGET_INTENT, &payload)
                .await?;
            assert_eq!(
                decode_attack_intent_result(&reply).map_err(debug)?,
                AttackIntentDisposition::TargetNotVisible
            );
        }
        Ok(())
    });
    tokio::time::timeout(Duration::from_secs(15), wire).await??;
    assert_eq!(rewards(h).await?, before);
    Ok(())
}

async fn rewards(h: &Harness) -> TestResult<(i64, i64, i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_character_xp_receipts)
              + (SELECT count(*) FROM game_party_kill_xp_receipts),
                (SELECT coalesce(sum(total_experience),0)::bigint FROM game_character_progression_state),
                (SELECT count(*) FROM game_character_forge_dust_entries),
                (SELECT coalesce(sum(balance),0)::bigint FROM game_character_forge_dust),
                (SELECT count(*) FROM game_item_mint_receipts
                  WHERE loot_purpose_key='oteryn:item.tibia.i37109')",
    )
    .fetch_one(&h.pool)
    .await?)
}
