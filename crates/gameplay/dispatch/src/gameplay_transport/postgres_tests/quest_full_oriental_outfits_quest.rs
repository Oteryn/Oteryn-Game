//! One continuous Calassa trip and both Darashia addons for each creation sex.
use super::classic_quests_fixtures::talk;
use super::fixture::{Harness, debug, id, run};
use super::qengine_outfit_stories_fixtures::{quantity, supply};
use super::questpc7_ferumbras_fixtures::walk;
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::durability::{item_mint::TypedDefinitionRef, starter_grant::StarterTemplate};
use crate::foundation::ChannelContentPin;
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{FirstEntryOutcome, FreshAdmissionAuthority},
    item_ref_admission::NativeItemWeights,
    last_position::AdmissionPosition,
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
};
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state, reward_callbacks::offered_for, world_callbacks::Position,
};
use oteryn_protocol_oteryn::{npc_service::NpcIntentDisposition, world_object::UseDisposition};
use std::sync::Arc;

const NAME: &str = "oriental_outfits_full_journey";
const CLAIM: &str = "oteryn:reward-claim.quest.u7_8.oriental_outfits.coral_comb";

#[test]
fn oriental_outfits_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            for sex in ["female", "male"] {
                run(async |admin| {
                    let h = Harness::create_quest_reward(admin, NAME, sex == "female").await?;
                    let result = play(&h, sex).await;
                    h.cleanup().await?;
                    result
                })?;
            }
            Ok(())
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

async fn play(h: &Harness, sex: &str) -> TestResult {
    let request = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = super::fence(1)?.runtime_scope.world_id();
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let callback = super::quest_world_callbacks_fixtures::callback("calassa-comb-door")?;
    let door = callback.selector.position.ok_or("Calassa door")?;
    let start = Position {
        y: door.y - 1,
        ..door
    };
    let world = super::calassa_comb_door_fixtures::world(native, &callback, start)?;
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        world.frame_binding_digest(world_id),
        world.map_revision_digest(),
        (
            i32::from(start.x),
            i32::from(start.y),
            -i16::from(start.floor),
        ),
    );
    let deps = Dependencies::with_content_and_capacity(
        pin,
        activation.qualified_room().clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        4,
    )?;
    let (consumer, clock, premium_activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &premium_activation.activation_id,
            premium_activation.switch_over_us,
            premium_activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(premium_activation),
        Some(h.root.clone()),
    );
    let loaded = load_embedded_quest_state("content-1").map_err(debug)?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(loaded.catalogue().clone()));
    owner.premium_coordinator = Some(&premium);
    let mut admitted = deps.admitted;
    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        owner.appearance_available(),
    );
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(&offered, &[3, 4, 6, 13, 15, 16, 25])
            .ok_or("journey capabilities")?;
    let session = admitted.game_session_id;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("first login fence")?;
    owner
        .runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence.item_fence());
    assert!(owner.track_restored(session, deps.actor, &AdmissionPosition::FirstLogin, fence));
    // Publish the frame used by the crop before the inventory owners admit it.
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(world.frame_binding_digest(world_id).as_slice()).execute(&h.pool).await?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            request.operation(),
        )
        .await
        .map_err(debug)?;
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &NativeItemWeights(native),
            &StarterTemplate {
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;
    owner.admit_premium(id(40), session);
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;
    assert!(owner.session_premium_gate(session).await.premium_current());

    let rewards = offered_for(loaded.catalogue())?;
    let reward = |suffix: &str| {
        let key = format!("oteryn:quest-reward/l5-oriental-{sex}-{suffix}");
        rewards
            .iter()
            .find(|r| r.key == key)
            .ok_or("Oriental reward")
    };
    let intro = reward("first-start")?;
    let task = reward("second-start")?;
    // Only the earlier Explorer Society rank is prepared. Restore the unmodified
    // production catalogue before the first player command.
    let [gate] = intro.requires.as_slice() else {
        return Err("Explorer Society gate".into());
    };
    let prerequisite = loaded
        .catalogue()
        .track(&gate.track)
        .ok_or("Explorer track")?;
    assert_eq!(
        gate.track,
        "oteryn:quest-progress/quest/u7_6/explorer_society/the_orc_powder"
    );
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h,
        &owner,
        &admitted,
        &[(gate.track.clone(), gate.minimum)],
        93,
    )
    .await?;
    owner.refresh_quest_session(session, false).await;

    // Stage the three distant NPC contacts next to the native Calassa crop.
    let [first, second, marina] = super::classic_quests_fixtures::install_positions(
        &owner,
        &admitted,
        [&intro.npc, &task.npc, "oteryn:npc.marina"],
        [
            Position {
                x: start.x - 1,
                ..start
            },
            Position {
                x: start.x + 1,
                ..start
            },
            Position {
                y: start.y - 1,
                ..start
            },
        ],
    )
    .await?;
    let closed = callback.selector.appearance.ok_or("closed door")?;
    assert_eq!(
        use_at(&mut owner, &mut admitted, door, closed).await?,
        UseDisposition::Rejected
    );
    assert_eq!(
        super::qengine_rewards_fixtures::wire_reward(
            &mut owner,
            &mut admitted,
            first,
            intro,
            false
        )
        .await?
        .0,
        NpcIntentDisposition::Ok
    );
    talk(&mut owner, &admitted, marina, 9301, "hi").await?;
    let hint = talk(&mut owner, &admitted, marina, 9302, "comb").await?;
    assert!(
        hint.iter()
            .any(|line| line.contains("diving around in Calassa"))
    );
    state(h, 1, None).await?;
    assert_eq!(
        use_at(&mut owner, &mut admitted, door, closed).await?,
        UseDisposition::Committed
    );
    super::questpc7_hoist_story_fixtures::target(
        &owner,
        door,
        callback.effects.transform.ok_or("open door")?,
    )?;
    let chest = super::quest_catalogue_chests_fixtures::cases_including(|key| key == CLAIM)?
        .into_iter()
        .find(|c| c.claim == CLAIM)
        .ok_or("Coral Comb chest")?;
    let (x, y, floor) = chest.position;
    let at = Position { x, y, floor };
    walk(&owner, &mut admitted, Position { y: y - 1, ..door }).await?;
    walk(&owner, &mut admitted, Position { y: y - 1, ..at }).await?;
    assert_eq!(
        use_at(&mut owner, &mut admitted, at, chest.appearance).await?,
        UseDisposition::Committed
    );
    assert_eq!(quantity(h, "oteryn:item.tibia.i5945").await?, 1);
    assert_eq!(
        use_at(&mut owner, &mut admitted, at, chest.appearance).await?,
        UseDisposition::NothingToUse
    );
    assert_eq!(quantity(h, "oteryn:item.tibia.i5945").await?, 1);
    super::l6_native_signs_fixtures::relocate(&owner, deps.actor, session, start).await?;
    assert_eq!(
        super::qengine_rewards_fixtures::wire_reward(
            &mut owner,
            &mut admitted,
            first,
            reward("comb")?,
            true
        )
        .await?
        .0,
        NpcIntentDisposition::Ok
    );
    assert_eq!(quantity(h, "oteryn:item.tibia.i5945").await?, 0);
    state(h, 2, None).await?;

    // supply includes a spare for multi-item costs. Only the recipe quantity may be taken.
    let spare = |count: u16| i64::from(count > 1);
    let mut bags = Vec::new();
    let mut occurrence = 500;
    for (suffix, words, stage) in [
        (
            "second-start",
            vec!["hi", "outfit", "task", "yes", "yes"],
            1,
        ),
        ("ape-fur", vec!["hi", "ape fur", "yes"], 2),
        ("fish-fins", vec!["hi", "fish fins", "yes"], 3),
        ("wings", vec!["hi", "enchanted chicken wings", "yes"], 4),
        ("blue-cloth-full-outfit", vec!["hi", "blue cloth", "yes"], 5),
    ] {
        let step = reward(suffix)?;
        for item in &step.take {
            supply(&owner, &admitted, h, item, &mut bags, &mut occurrence).await?;
            assert_eq!(
                quantity(h, &item.item).await?,
                i64::from(item.count) + spare(item.count)
            );
        }
        let result = super::qengine_rewards_fixtures::wire_conversation(
            &mut owner,
            &mut admitted,
            second,
            step,
            stage == 5,
            words,
        )
        .await?;
        assert_eq!(result.0, NpcIntentDisposition::Ok, "{suffix}");
        for item in &step.take {
            assert_eq!(quantity(h, &item.item).await?, spare(item.count));
        }
        state(h, 2, Some(stage)).await?;
    }
    let final_step = reward("blue-cloth-full-outfit")?;
    let [cloth] = final_step.take.as_slice() else {
        return Err("blue cloth requirement".into());
    };
    supply(&owner, &admitted, h, cloth, &mut bags, &mut occurrence).await?;
    let replay_stock = i64::from(cloth.count) + 2 * spare(cloth.count);
    assert_eq!(quantity(h, &cloth.item).await?, replay_stock);
    let replay = super::qengine_rewards_fixtures::wire_conversation(
        &mut owner,
        &mut admitted,
        second,
        final_step,
        false,
        vec!["hi", "blue cloth", "yes"],
    )
    .await?;
    assert_eq!(replay.0, NpcIntentDisposition::Rejected);
    assert_eq!(quantity(h, &cloth.item).await?, replay_stock);
    state(h, 2, Some(5)).await?;
    eprintln!("POSTGRES_ORIENTAL {sex} collected the comb and earned both addons");
    Ok(())
}

async fn state(h: &Harness, first: i64, second: Option<i64>) -> TestResult {
    let tracks: Vec<(String, i64)> = sqlx::query_as(
        "SELECT track_key, value FROM game_character_quest_tracks
         WHERE track_key LIKE 'oteryn:quest-progress/quest/u7_8/oriental_outfits/%' ORDER BY track_key",
    ).fetch_all(&h.pool).await?;
    let mut expected = vec![("first_oriental_addon", first), ("oriental_door", 1)];
    if let Some(stage) = second {
        expected.push(("second_oriental_addon", stage));
    }
    for (suffix, value) in expected {
        assert!(
            tracks.contains(&(
                format!("oteryn:quest-progress/quest/u7_8/oriental_outfits/{suffix}"),
                value
            )),
            "{tracks:?}"
        );
    }
    let unlocks: Vec<String> = sqlx::query_scalar(
        "SELECT unlock_key FROM game_account_appearance_unlock_receipts ORDER BY unlock_key",
    )
    .fetch_all(&h.pool)
    .await?;
    let complete = second == Some(5);
    let grants = if complete {
        3
    } else if first == 2 {
        2
    } else {
        0
    };
    assert_eq!(
        unlocks,
        (0..grants)
            .map(|bit| format!("oteryn:outfit.oriental/quest-grant/{bit}"))
            .collect::<Vec<_>>()
    );
    let achievements: Vec<String> =
        sqlx::query_scalar("SELECT achievement_key FROM game_account_achievement_grant_requests")
            .fetch_all(&h.pool)
            .await?;
    assert_eq!(
        achievements,
        if complete {
            vec!["oteryn:achievement/one_thousand_and_one"]
        } else {
            vec![]
        }
    );
    Ok(())
}
async fn use_at(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    position: Position,
    appearance: u16,
) -> TestResult<UseDisposition> {
    owner.clock_origin -= std::time::Duration::from_secs(1);
    let target = super::questpc7_hoist_story_fixtures::target(owner, position, appearance)?;
    let command = admitted.continuity.next_command_id;
    let response = super::quest_world_callbacks_fixtures::wire(
        owner,
        admitted,
        command,
        oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
        target,
    )
    .await?;
    oteryn_protocol_oteryn::world_object::decode_use_result(&response).map_err(debug)
}
