//! WPKG-CONTRACT-NOTES, Spring into Life. Prepare a free character beside a
//! public nest, Rosemarie nearby and the seasonal clock. Earn the nest in play.
use super::fixture::{Harness, debug, id};
use super::quest_world_callbacks_fixtures::{callback, local, wire, world};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority as _,
};
use oteryn_gameplay_items::reward_bag::{reward_bag_conversion, reward_bag_draw};
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Position};
use oteryn_gameplay_world_change::{owner::timed_hatch, seasonal::SPRING};
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
use std::time::Instant;

#[test]
fn spring_hatch_claim_and_open_earned_nest() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    super::kill_reward_e2e_fixtures::scenario_thread::run_async_with_stack(
        256 << 20,
        async move |admin| {
            let h = Harness::create_quest_reward(admin, "spring_nest", true).await?;
            let result = journey::play(&h).await;
            h.cleanup().await?;
            result?;
            eprintln!(
                "POSTGRES_CASE_COMPLETED spring_hatch_claim_and_open_earned_nest duration={:?}",
                started.elapsed()
            );
            Ok(())
        },
    )
}

mod journey {
    use super::*;
    // Reuse the existing USE, scheduler, early refusal, raid placement, claim,
    // replay refusal and completion assertions without ending this session.
    mod hatch {
        include!("support/quest_world_callbacks/seasonal_hatch.rs");
    }

    pub(super) async fn play(h: &Harness) -> TestResult {
        let event = timed_hatch::events()
            .iter()
            .find(|event| event.key == SPRING)
            .ok_or("spring")?;
        let entry = callback(&event.start_callback(0))?;
        assert_eq!(entry.quest, event.quest);
        let trigger = entry.selector.position.ok_or("public nest")?;
        let world = world(&entry, trigger)?;
        let origin = local(Position {
            x: trigger.x - 1,
            ..trigger
        });
        prepare_current_session(h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let wid = deps.admitted.world_id;
        let (controller, activated) =
            super::super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                wid,
                "content-1",
            )?;
        let generation = controller.active().ok_or("generation")?;
        let native = generation.native_gameplay().ok_or("native")?;

        let cells = world
            .movement_cells(activated.qualified_room().movement_cells())
            .map_err(debug)?;
        let room = super::super::rust_lottery_fixtures::bundle_action_room(
            activated.qualified_room(),
            &world,
            deps.admitted.world_id,
            &cells,
        )?;
        let bundle_frame = room.frame_binding().digest();
        let pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            generation.identity().server_artifact_digest(),
            generation.identity().client_artifact_digest(),
            bundle_frame,
            room.map_revision_digest(),
            (origin.x, origin.y, origin.floor),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            4,
            pin,
        )
        .map_err(debug)?;
        // This generic bundle view has no qualified native onDeath source room.
        runtime.use_classic_creature_deaths().map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(deps.actor, origin)
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        deps.combat_room = Some(room);
        let mut owner = deps.owner(h, &authority);
        owner.active_generation = Some(generation);
        owner.movement_cells = (&cells).into();
        let lowered = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
            .map_err(debug)?;
        owner.quest_catalogue = Some(std::sync::Arc::new(lowered.catalogue().clone()));
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "fence")?
            .ok_or("fence")?;
        admitted.item_fence = Some(fence.item_fence());
        deps.bind_lease(fence.item_fence()).await?;
        admitted.runtime_actor = Some(deps.actor);
        // Admission and carried starter bag as in engworldchg_journals.rs:242-287.
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice())
            .bind(bundle_frame.as_slice()).execute(&h.pool).await?;
        let fresh = super::super::fresh_fixture::fresh::Source::new(0)?.request()?;
        h.root
            .initialize_admission_equipment(
                &authority,
                &h.node,
                &fence.item_fence(),
                generation.identity().server_artifact_digest(),
                fresh.operation(),
            )
            .await
            .map_err(debug)?;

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
        hatch::exercise(&mut owner, &mut admitted, h, &entry, trigger, false).await?;
        // The world-object wire starts with no inventory capabilities. Reopen
        // the same session with the event-container wire and its current fence.
        admitted.continuity.selected_capabilities =
            crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                owner.offered_capabilities(),
                &[4, 6, 11, 15, 18],
            )
            .ok_or("item use capabilities")?;
        admitted.item_fence = Some(
            owner
                .current_quest_fence(admitted.game_session_id)
                .await
                .map_err(|()| "post-claim fence")?
                .ok_or("post-claim fence")?
                .item_fence(),
        );
        let nest = &event.hatch.reward_item;
        let source: Vec<u8> = sqlx::query_scalar(
            "SELECT uuid_send(item_instance_id) FROM game_item_instances
             JOIN game_item_container_entries USING(item_instance_id)
             WHERE definition_production_key=$1 AND lifecycle=1 AND quantity=1",
        )
        .bind(nest)
        .fetch_one(&h.pool)
        .await?;
        let index = native.item_index().ok_or("native item index")?;
        let reference = index
            .definition_ref("Item", nest, "definition-r1")
            .ok_or("nest reference")?;
        let definition = crate::gameplay_transport::item_look::typed_definition(index, reference)
            .ok_or("nest definition")?;
        let draw = reward_bag_draw(
            *admitted.game_session_id.as_bytes(),
            admitted.continuity.next_command_id,
            source.try_into().map_err(|_| "nest UUID")?,
        );
        let plan = reward_bag_conversion(native, &definition, draw).ok_or("nest draw")?;
        let [(prize, quantity)] = plan.outputs.as_slice() else {
            return Err("expected one surprise".into());
        };
        let item = nest
            .strip_prefix("oteryn:item.tibia.i")
            .ok_or("nest item ID")?
            .parse()?;
        super::super::qengine_voucher_stories_fixtures::use_native(
            &owner,
            &mut admitted,
            item,
            UseDisposition::Committed,
        )
        .await?;
        let actual: Vec<(String, i64)> = sqlx::query_as(
            "SELECT definition_production_key,quantity::bigint FROM game_item_instances
             JOIN game_item_container_entries USING(item_instance_id) WHERE lifecycle=1",
        )
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(
            actual,
            [(prize.production_key.clone(), i64::from(*quantity))]
        );
        eprintln!("Spring nest yielded {quantity} x {}", prize.production_key);
        Ok(())
    }
}
