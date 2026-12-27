//! Newhaven Legion Helmet Quest/Spoiler requires Protect the Village and Lost Wisdom.
//! The mapped legiondawnport claim is in another cave. Stop before the unbound
//! Newhaven climb instead of moving this character to the Sanctuary reward.
use super::{
    Dependencies, TestResult,
    classic_quests_fixtures::{install_positions, progress, talk},
    fixture::{Harness, debug, id, run},
    prepare_current_session,
    questpc7_outfit_items_fixtures::quantity,
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::time::Instant;

#[test]
fn newhaven_legion_helmet_prerequisites() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let name = "newhaven_legion_helmet_prerequisites";
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(name, 256 << 20, scenario);
    eprintln!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn placement(key: &str) -> TestResult<Position> {
    let npc = super::npc_placement_fixtures::published(key)?.ok_or("Newhaven NPC")?;
    let cell = &npc["cell"];
    Ok(Position {
        x: serde_json::from_value(cell["x"].clone())?,
        y: serde_json::from_value(cell["y"].clone())?,
        floor: -serde_json::from_value::<i8>(cell["floor"].clone())?,
    })
}

async fn experience(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT total_experience FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid")
        .bind(id(41).as_slice()).fetch_one(&h.pool).await?)
}

async fn wisdom_stage(h: &Harness) -> TestResult<i16> {
    Ok(sqlx::query_scalar(
        "SELECT stage FROM game_character_viola WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

fn scenario() -> TestResult {
    const GUARD: &str = "oteryn:npc.gustavo_the_guard";
    const VIOLA: &str = "oteryn:npc.viola";
    const STAGE: &str = "oteryn:quest-progress/newhaven/protect-the-village";
    const KILLS: &str = "oteryn:quest-progress/newhaven/protect-the-village/kills";
    let guard = placement(GUARD)?;
    let teacher = placement(VIOLA)?;
    let start = (
        i32::from(guard.x) - 1,
        i32::from(guard.y),
        -i16::from(guard.floor),
    );
    run(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "helmet_entry", false, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, activated) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        let generation = controller.active().ok_or("generation")?;
        let native = generation.native_gameplay().ok_or("native")?;
        let world = super::viola_book_fixtures::source_world()?;
        let cells = world
            .movement_cells(activated.qualified_room().movement_cells())
            .map_err(debug)?;
        let pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            generation.identity().server_artifact_digest(),
            generation.identity().client_artifact_digest(),
            activated.frame_binding().digest(),
            world.map_revision_digest(),
            start,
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
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(
                deps.actor,
                MovementLocalPosition {
                    x: start.0,
                    y: start.1,
                    floor: start.2,
                },
            )
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&h, &authority);
        owner.movement_cells = (&cells).into();
        owner.active_generation = Some(generation);
        owner.quest_catalogue = Some(super::quest_container_chests_fixtures::embedded_catalogue()?);
        let mut admitted = deps.admitted;
        admitted.first_entry = crate::gameplay_transport::connection::FirstEntryOutcome::Positioned;
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "fence")?
            .ok_or("fence")?;
        admitted.item_fence = Some(fence.item_fence());
        deps.bind_lease(fence.item_fence()).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(generation.identity().server_artifact_digest().as_slice()).bind(generation.identity().client_artifact_digest().as_slice()).bind(activated.frame_binding().digest().as_slice()).execute(&h.pool).await?;
        let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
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
                &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
                &template,
            )
            .await
            .map_err(debug)?;
        owner.admit_progression_session(&mut admitted).await;
        deps.initialize(&owner).await;
        owner.admit_quest_session(&admitted).await;
        let [gustavo, viola] =
            install_positions(&owner, &admitted, [GUARD, VIOLA], [guard, teacher]).await?;
        native
            .install_companion_policies(&mut *owner.runtime.lock().await)
            .map_err(debug)?;

        talk(&mut owner, &admitted, gustavo, 10, "hi").await?;
        talk(&mut owner, &admitted, gustavo, 11, "goblins").await?;
        assert_eq!(progress(&owner, &admitted, &authority, STAGE).await?, 1);
        let rings = quantity(&h, 52732).await?;
        for credit in 1..=20 {
            let creature = if credit % 2 == 0 {
                "oteryn:creature.muglex_clan_assassin"
            } else {
                "oteryn:creature.muglex_clan_footman"
            };
            super::creature_death_fixtures::death(&owner, &admitted, creature, 88100 + credit)
                .await?;
            assert_eq!(
                progress(&owner, &admitted, &authority, KILLS).await?,
                i64::try_from(credit)?
            );
            if credit == 19 {
                talk(&mut owner, &admitted, gustavo, 12, "hi").await?;
                talk(&mut owner, &admitted, gustavo, 13, "mission").await?;
                assert_eq!(progress(&owner, &admitted, &authority, STAGE).await?, 1);
                assert_eq!(quantity(&h, 52732).await?, rings);
            }
        }
        let before = experience(&h).await?;
        talk(&mut owner, &admitted, gustavo, 14, "hi").await?;
        for command in [15, 16] {
            talk(&mut owner, &admitted, gustavo, command, "goblins").await?;
            assert_eq!(progress(&owner, &admitted, &authority, STAGE).await?, 2);
            assert_eq!(quantity(&h, 52732).await?, rings + 1);
            assert_eq!(experience(&h).await?, before + 800);
        }

        // Only travel between distant sites is prepared. Acquire the book via command 2.
        let (x, y) = (i32::from(teacher.x) - 1, i32::from(teacher.y));
        relocate(&owner, deps.actor, x, y).await?;
        talk(&mut owner, &admitted, viola, 20, "hi").await?;
        talk(&mut owner, &admitted, viola, 21, "mission").await?;
        talk(&mut owner, &admitted, viola, 22, "yes").await?;
        assert_eq!(wisdom_stage(&h).await?, 1);
        let book: serde_json::Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../content/quests/viola-book.json"
        )))?;
        let [bx, by, bz]: [i32; 3] = serde_json::from_value(book["position"].clone())?;
        assert_eq!(bz, i32::from(teacher.floor));
        relocate(&owner, deps.actor, bx - 1, by).await?;
        let target = super::viola_book_fixtures::target(&world)?;
        assert_eq!(
            super::quest_callbacks_fixtures::wire_uses(&owner, admitted, &[1, 2], &target).await?,
            [UseDisposition::Committed, UseDisposition::NothingToUse]
        );
        assert_eq!(quantity(&h, 51977).await?, 1);
        relocate(&owner, deps.actor, x, y).await?;
        talk(&mut owner, &admitted, viola, 23, "hi").await?;
        talk(&mut owner, &admitted, viola, 24, "mission").await?;
        talk(&mut owner, &admitted, viola, 25, "yes").await?;
        assert_eq!(wisdom_stage(&h).await?, 2);
        assert!(
            talk(&mut owner, &admitted, viola, 26, "mission")
                .await?
                .join(" ")
                .contains("already")
        );
        assert_eq!(quantity(&h, 51977).await?, 0);
        assert_eq!(quantity(&h, 3572).await?, 1);
        assert_eq!(experience(&h).await?, before + 1600);
        assert_eq!(
            quantity(&h, 3374).await?,
            0,
            "no helmet from either prerequisite"
        );
        Ok(())
    })
}

async fn relocate(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    x: i32,
    y: i32,
) -> TestResult {
    let mut runtime = owner.runtime.lock().await;
    let mut current = runtime.read_actor_position(actor).map_err(debug)?;
    assert_eq!(current.position().floor, 7);
    // Travel between the published NPCs and book; initialization is admission-only.
    // Keep the actor, active pin and exact position revision through each step.
    while current.position().x != x || current.position().y != y {
        let mut next = current.position();
        if next.x != x {
            next.x += (x - next.x).signum();
        } else {
            next.y += (y - next.y).signum();
        }
        current = runtime
            .borrow_movement_position()
            .commit_cardinal(current, next)
            .map_err(debug)?;
    }
    assert_eq!(current.position(), MovementLocalPosition { x, y, floor: 7 });
    Ok(())
}
