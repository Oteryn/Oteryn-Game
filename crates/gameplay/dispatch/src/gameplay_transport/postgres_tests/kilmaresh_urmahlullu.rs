//! Crystal's Urmahlullu lever publishes the terminal creature as the room's defeat identity.
use super::fixture::{self, Harness, debug, run};
use super::TestResult;
use crate::content::{NativeEntryStart, bosses::activity_template::captured_boss_levers};
use crate::durability::activity_handoff::ActivityHandoffOwner;
use crate::foundation::RuntimeScopeRefV1;

#[test]
fn kilmaresh_urmahlullu_publishes_terminal_form_and_spawns_opening_form_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "Urmahlullu case panicked")??;
    Ok(())
}

fn scenario() -> TestResult {
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "kilmaresh_urmahlullu", true, false).await?;
        let RuntimeScopeRefV1::Channel { world_id, channel_id } = fixture::fence(1)?.runtime_scope
        else {
            return Err("source Channel".into());
        };
        let (controller, activation) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(world_id, "content-1")?;
        let active = controller.active().ok_or("active content")?;
        let native = active.native_gameplay().ok_or("native content")?;
        let parent = activation.qualified_room();
        let candidate = captured_boss_levers().map_err(debug)?.into_iter()
            .find(|candidate| candidate.required_callbacks.iter().any(|hook| hook == "UrmahlulluChanges"))
            .ok_or("captured lever")?;
        let bundle = super::srvenc_source_boss_fixtures::source_bundle(world_id, channel_id, native, &candidate)?;
        let [x, y, z] = *candidate.lever_positions.first().ok_or("source queue")?;
        let room = parent.bundle_view(
            bundle.movement_cells(parent.movement_cells()).map_err(debug)?,
            bundle.frame_binding_digest(world_id),
            bundle.map_revision_digest(),
            NativeEntryStart { x, y, floor: i16::try_from(z)? },
        ).ok_or("bundle room")?;
        let template = controller.qualify_activity_template(parent, &room, "content-1", &candidate).map_err(debug)?;
        let forms = &template.boss_forms().ok_or("qualified forms")?.forms;
        let opening = forms.first().ok_or("opening form")?;
        let terminal = forms.last().ok_or("terminal form")?;
        assert_eq!(template.creature_key(), opening.creature);
        let rewards = native.reward_table().row(&terminal.creature).map_err(debug)?;
        assert!(rewards.loot_table.entries.iter().any(|drop| drop.item.production_key == "oteryn:item.tibia.i31263"));

        let owner = ActivityHandoffOwner::new(h.root.clone());
        owner.publish_qualified_boss_rooms(&h.node, std::slice::from_ref(&template)).await?;
        let published: String = sqlx::query_scalar(
            "SELECT boss_creature_key FROM game_boss_room_publications WHERE boss_key=$1",
        ).bind(template.boss_key()).fetch_one(&h.pool).await?;
        assert_eq!(published, terminal.creature);

        let instance = super::activity_runtime_fixtures::allocate_ready_instance(&h, 88).await?;
        let assignment = h.root.read_runtime_scope_assignment(instance).await.map_err(debug)?
            .ok_or("Instance assignment")?;
        let mut runtime = crate::foundation::ChannelRuntimeV1::from_committed_scope_assignment(
            instance, h.node.fact().node_id(), h.node.fact().registration_revision(),
            assignment.ownership_generation, assignment.source_revision, &assignment.decision_identity,
            16, template.issue_runtime_pin(active).map_err(debug)?,
        ).map_err(debug)?;
        runtime.install_companion_policies(native.policies().clone()).map_err(debug)?;
        let boss = runtime.realize_activity_boss(&template, active).map_err(debug)?;
        let snapshot = runtime.companion_snapshot(boss).map_err(debug)?;
        assert!(runtime.activity_boss_ready(&snapshot, &terminal.creature));
        for (index, form) in forms.iter().enumerate() {
            let snapshot = runtime.companion_snapshot(boss).map_err(debug)?;
            assert_eq!(snapshot.state.policy.definition_key, form.creature);
            assert_eq!(snapshot.health, form.maximum_health);
            assert_eq!(runtime.activity_boss_ready(&snapshot, &terminal.creature), index == 0);
            let stamp = u64::try_from(index + 1)? * 1_000_000;
            let occurrence = format!("kilmaresh-phase/{index}");
            let binding = format!("{occurrence}\0instance");
            let hit = runtime.borrow_exact_actor_commit_at_us(stamp).commit_damage(
                boss, crate::foundation::OwnerDamageCommand {
                    target: form.creature.as_bytes(), occurrence: occurrence.as_bytes(),
                    binding: binding.as_bytes(), damage: snapshot.health,
                },
            ).map_err(debug)?;
            assert_eq!(hit.health_after == 0, form.advance_at_health.is_none());
            if form.advance_at_health.is_some() {
                let due = runtime.activity_boss_form_due_us().ok_or("phase deadline")?;
                assert_eq!(runtime.tick_activity_boss_form(due).map_err(debug)?, Some(boss));
            }
        }
        assert_eq!(runtime.activity_boss_form_due_us(), None);
        Ok(())
    })
}
