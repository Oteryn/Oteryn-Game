//! One fresh Premium character per addon order. Elane is placed by the approach, travel between
//! floors is prepared, and only tradeable supplies are provided.
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult,
    classic_quest_native_fixtures::use_object,
    classic_quests_fixtures::install,
    fixture::{Harness, debug, id, run},
    l6_native_signs_fixtures::relocate,
    l6_paradox_native_fixtures::at,
    prepare_current_session,
    qengine_outfit_stories_fixtures::{quantity, select_outfit_capabilities, supply},
    qengine_rewards_fixtures::wire_conversation,
    quest_hunter_hymn_fixtures as hymn,
    quest_world_callbacks_fixtures::{callback, local},
};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1};
use crate::gameplay_transport::{
    connection::{FirstEntryOutcome, FreshAdmissionAuthority},
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
};
use oteryn_gameplay_quests::quest::{
    loader,
    reward_callbacks::{self, RewardCallback},
    world_callbacks::{NativeSelector, Position},
};
use oteryn_protocol_oteryn::{npc_service::NpcIntentDisposition, world_object::UseDisposition};
use std::time::Instant;

#[test]
fn hunter_outfits_journey() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "hunter-outfits",
        256 << 20,
        scenario,
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED hunter-outfits duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn scenario() -> TestResult {
    journey(false)?;
    journey(true)
}

fn journey(gloves_first: bool) -> TestResult {
    let callbacks = reward_callbacks::load()?;

    let chest = callback("hunter-elane-crossbow-chest")?
        .selector
        .native
        .ok_or("crossbow chest")?;
    let piano = callback("/hunter-hymn-piano")?
        .selector
        .native
        .ok_or("hymn piano")?;
    assert_eq!(piano.position, hymn::PIANO);
    let trigger = Position {
        y: chest.position.y + 2,
        ..chest.position
    };
    let catalogue = loader::load_embedded_quest_state("content-1").map_err(debug)?;
    run(async |admin| {
        let h = Harness::create_quest_reward(admin, "hunter_outfits", gloves_first).await?;
        eprintln!("POSTGRES_DATABASE_STARTED hunter-outfits gloves_first={gloves_first}");
        {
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
            let world = super::qc_pinned_world::world_near(
                native,
                &[(trigger.x, trigger.y), (hymn::PIANO.x, hymn::PIANO.y)],
            )?;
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
                (
                    i32::from(trigger.x),
                    i32::from(trigger.y),
                    -i16::from(trigger.floor),
                ),
            );
            let room = activated
                .qualified_room()
                .bundle_view(
                    cells.clone(),
                    activated.frame_binding().digest(),
                    world.map_revision_digest(),
                    crate::content::NativeEntryStart {
                        x: i32::from(trigger.x),
                        y: i32::from(trigger.y),
                        floor: -i16::from(trigger.floor),
                    },
                )
                .ok_or("hunter bundle room")?;
            let mut runtime = ChannelRuntimeV1::from_committed_assignment(
                deps.admitted.world_id,
                deps.admitted.channel_id,
                crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
                1,
                1,
                1,
                "runtime-scope-assignment:1",
                8,
                pin,
            )
            .map_err(debug)?;
            let reservation = runtime
                .reserve_fresh_session(deps.admitted.game_session_id)
                .map_err(debug)?;
            deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
            let origin = local(trigger);
            runtime
                .initialize_pinned_test_position(deps.actor, origin)
                .map_err(debug)?;
            deps.runtime = tokio::sync::Mutex::new(runtime);
            let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
            h.root
                .latch_premium_activation(
                    &activation.activation_id,
                    activation.switch_over_us,
                    activation.switch_over_us + 60_000_000,
                )
                .await
                .map_err(debug)?;
            let premium = SpellPremiumCoordinator::new(
                consumer,
                Some(clock),
                Some(activation),
                Some(h.root.clone()),
            );
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(generation);
            owner.movement_cells = (&cells).into();
            owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&room));
            let mut admitted = deps.admitted;
            admitted.first_entry = FirstEntryOutcome::Positioned;
            owner.premium_coordinator = Some(&premium);
            owner.admit_premium(id(40), admitted.game_session_id);
            owner.quest_catalogue = Some(std::sync::Arc::new(catalogue.catalogue().clone()));
            let fence = owner
                .current_quest_fence(admitted.game_session_id)
                .await
                .map_err(|()| "fence")?
                .ok_or("fence")?;
            admitted.item_fence = Some(fence.item_fence());

            super::tutorial_vitals_fixture::publish_native_activation(&h, &activated).await?;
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
            admitted.continuity.selected_capabilities =
                crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                    owner.offered_capabilities(),
                    &[4, 6, 11, 15, 18],
                )
                .ok_or("world and item capabilities")?;

            Box::pin(play(
                &mut owner,
                &mut admitted,
                &h,
                &callbacks,
                chest,
                gloves_first,
            ))
            .await?;
        }
        h.cleanup().await
    })
}

fn step<'a>(callbacks: &'a [RewardCallback], suffix: &str) -> TestResult<&'a RewardCallback> {
    let key = format!("oteryn:quest-reward/l8-hunter-{suffix}");
    callbacks
        .iter()
        .find(|c| c.key == key)
        .ok_or_else(|| key.into())
}

async fn stage(h: &Harness, reward: &RewardCallback) -> TestResult {
    let state = &reward.storage[0];
    let value: i64 = sqlx::query_scalar(
        "SELECT value FROM game_character_quest_tracks WHERE quest_key=$1 AND track_key=$2",
    )
    .bind(&reward.quest)
    .bind(&state.track)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(value, state.set, "{}", reward.key);
    Ok(())
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    callbacks: &[RewardCallback],
    chest: NativeSelector,
    gloves_first: bool,
) -> TestResult {
    let start = step(callbacks, "start")?;
    let glove_key = if gloves_first {
        "/hunter-outfits/elane-gloves"
    } else {
        "/hunter-outfits/elane-gloves-full-outfit"
    };
    let gloves = callbacks
        .iter()
        .find(|row| row.key.ends_with(glove_key))
        .ok_or("Elane gloves")?;
    let [elane] = install(owner, admitted, [&start.npc]).await?;
    let approach = at(owner, admitted).await?;
    let door = Position {
        y: chest.position.y + 1,
        ..chest.position
    };
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let session = admitted.game_session_id;
    assert_eq!(
        use_object(owner, admitted, door, 2).await?,
        UseDisposition::Locked
    );
    select_outfit_capabilities(owner, admitted)?;
    assert!(owner.session_premium_gate(session).await.premium_current());
    assert_eq!(
        wire_conversation(
            owner,
            admitted,
            elane,
            start,
            false,
            vec!["hi", "outfit", "task", "yes", "yes"]
        )
        .await?
        .0,
        NpcIntentDisposition::Ok
    );
    stage(h, start).await?;

    // This fixture drives four carried sheet uses, refuses premature piano
    // attempts and a duplicate verse, and checks the actual teleport landing.
    relocate(
        owner,
        actor,
        session,
        Position {
            x: hymn::PIANO.x + 1,
            ..hymn::PIANO
        },
    )
    .await?;
    hymn::exercise(owner, admitted, h).await?;
    relocate(owner, actor, session, approach).await?;
    assert_eq!(
        use_object(owner, admitted, door, 2).await?,
        UseDisposition::Committed
    );
    assert_eq!(at(owner, admitted).await?, door);
    let crossbow = step(callbacks, "crossbow")?;
    let item = &crossbow.take[0].item;
    assert_eq!(quantity(h, item).await?, 0);
    for expected in [UseDisposition::Committed, UseDisposition::Rejected] {
        assert_eq!(
            use_object(owner, admitted, chest.position, chest.ordinal).await?,
            expected
        );
        assert_eq!(quantity(h, item).await?, 1);
    }
    relocate(owner, actor, session, approach).await?;
    select_outfit_capabilities(owner, admitted)?;
    let mut bags = Vec::new();
    let mut ordinal = 500;
    let mut exchanges = vec![
        (crossbow, "crossbow"),
        (step(callbacks, "leather")?, "leathers"),
        (step(callbacks, "wings")?, "5 enchanted chicken wings"),
        (
            step(
                callbacks,
                if gloves_first {
                    "hat-full-outfit"
                } else {
                    "hat"
                },
            )?,
            "steel",
        ),
    ];
    let index = if gloves_first { 0 } else { exchanges.len() };
    exchanges.insert(index, (gloves, "sniper gloves"));
    let mut earned_hat = false;
    let mut earned_gloves = false;
    for (reward, phrase) in exchanges {
        for input in &reward.take {
            if reward.key != crossbow.key {
                supply(owner, admitted, h, input, &mut bags, &mut ordinal).await?;
            }
            assert_eq!(
                quantity(h, &input.item).await?,
                i64::from(input.count) + i64::from(input.count > 1)
            );
        }
        let (result, _, _) = wire_conversation(
            owner,
            admitted,
            elane,
            reward,
            !reward.outfits.is_empty(),
            vec!["hi", phrase, "yes"],
        )
        .await?;
        assert_eq!(result, NpcIntentDisposition::Ok, "{phrase}");
        stage(h, reward).await?;
        for input in &reward.take {
            assert_eq!(quantity(h, &input.item).await?, i64::from(input.count > 1));
        }
        earned_hat |= phrase == "steel";
        earned_gloves |= phrase == "sniper gloves";
        let earned: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_account_achievements
             WHERE achievement_key='oteryn:achievement/hunting_with_style'",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(earned, i64::from(earned_hat && earned_gloves), "{phrase}");
        let keys: Vec<String> = sqlx::query_scalar(
            "SELECT unlock_key FROM game_account_appearance_unlocks
             WHERE unlock_key LIKE 'oteryn:outfit.hunter/quest-grant/%' ORDER BY unlock_key LIMIT 7",
        ).fetch_all(&h.pool).await?;
        let bits: &[(&str, u8)] = match (earned_hat, earned_gloves) {
            (true, false) => &[("female", 0), ("female", 2), ("male", 0), ("male", 1)],
            (false, true) => &[("female", 1), ("male", 2)],
            (true, true) => &[
                ("female", 0),
                ("female", 1),
                ("female", 2),
                ("male", 0),
                ("male", 1),
                ("male", 2),
            ],
            (false, false) => &[],
        };
        assert_eq!(
            keys,
            bits.iter()
                .map(|(sex, bit)| format!("oteryn:outfit.hunter/quest-grant/{sex}/{bit}"))
                .collect::<Vec<_>>()
        );
    }
    Ok(())
}
