//! The Cook campaign pays the base outfit. The separate accessory recipe has no binding.
use super::{
    Dependencies, TestResult, cook_journey_fixtures as cook,
    fixture::{Harness, debug, id},
    m39_bone_journey_fixtures::carried,
    prepare_current_session,
    quest_world_callbacks_fixtures::{input_item, local, scenario::install_rooms, wire},
    scenario_thread,
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_quests::quest::{loader, world_callbacks::Offering};
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, UseDisposition, UseIntent, UseTarget, decode_use_result,
    encode_item_use_intent,
};
use std::time::{Duration, Instant};

const QUEST: &str = "oteryn:quest.authored.draccoon_herald_outfits_quest";

#[test]
fn cook_grants_only_the_base_and_herald_accessories_remain_unused() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    let result =
        scenario_thread::run_async_with_stack(scenario_thread::LARGE_STACK_BYTES, async |admin| {
            let h =
                Harness::create_with_admission_seed(admin, "draccoon_herald", false, false).await?;
            scenario_thread::with_fixture(h, play).await
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {QUEST} duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

// Keep the Cook crop and session alive after its replay check to exercise both inventory uses.
async fn play(h: &Harness) -> TestResult {
    let start = cook::START;
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(|e| format!("callback authority: {e:?}"))?;
    let mut deps = Dependencies::new()?;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            deps.admitted.world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let world = cook::world(native)?;
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame_binding = world.frame_binding_digest(deps.admitted.world_id);
    let bundle_room = activated
        .qualified_room()
        .bundle_view(
            cells.clone(),
            frame_binding,
            world.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: i32::from(start.x),
                y: i32::from(start.y),
                floor: -i16::from(start.floor),
            },
        )
        .ok_or("qualified native Bundle room")?;
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame_binding,
        world.map_revision_digest(),
        (
            i32::from(start.x),
            i32::from(start.y),
            -i16::from(start.floor),
        ),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        16,
        pin,
    )
    .map_err(debug)?;
    // This generic bundle view has no qualified native onDeath source room.
    runtime.use_classic_creature_deaths().map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    let origin = local(start);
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
    let mut owner = deps.owner(h, &authority);
    owner.premium_coordinator = Some(&premium);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    install_rooms(&mut owner, &bundle_room, true);
    let lowered = loader::load_embedded_quest_state("content-1").map_err(debug)?;
    owner.quest_catalogue = Some(std::sync::Arc::new(lowered.catalogue().clone()));
    let journal = oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&lowered)?;
    owner.quest_log_content = Some(
        crate::gameplay_transport::quest_log::QuestLogLines::new(journal.content)
            .ok_or("journey journal line bounds")?,
    );
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let fence = owner
        .current_quest_fence_durable(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("quest fence")?;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(
            deps.actor,
            admitted.game_session_id,
            crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                    .map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    admitted.item_fence = Some(fence.item_fence());
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice()).bind(frame_binding.as_slice()).execute(&h.pool).await?;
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
        .map_err(|e| format!("callback admission equipment: {e:?}"))?;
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
        .map_err(|e| format!("callback starter items: {e:?}"))?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;
    owner.admit_premium(id(40), admitted.game_session_id);
    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );

    // Real Cheaty and Draccoon dialogue, refused early entry, Ratha, Fryclops,
    // Bulltaur controller, base grant and refused second "mission". Travel is staged.
    Box::pin(cook::exercise(&mut owner, &mut admitted, h)).await?;
    let cook_key = "oteryn:quest.authored.20_years_a_cook_quest";
    let completed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts WHERE quest_key=$1 AND completes",
    )
    .bind(cook_key)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(completed, 1);
    let position = super::l6_paradox_native_fixtures::at(&owner, &admitted).await?;
    // Purchased separately. Crystal 201189f8 dragon_hoard.lua:104-105 and
    // Fandom Draccoon Herald Outfits Quest/Spoiler (wings then insignia).
    for (ordinal, item) in [(80, 44754), (81, 44753)] {
        let key = format!("oteryn:item.tibia.i{item}");
        let definition = native
            .item_index()
            .and_then(|index| index.definition_ref("Item", &key, "definition-r1"))
            .ok_or("Herald accessory")?;
        input_item(
            &owner,
            fence.item_fence(),
            &Offering {
                position,
                item: key,
                count: 1,
            },
            ordinal,
            true,
        )
        .await?;
        assert_eq!(carried(h, item).await?, 1);
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(Duration::from_secs(2))
            .ok_or("use clock")?;
        let command = admitted.continuity.next_command_id;
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::ItemByDefinition(definition),
            use_with: None,
            use_with_map_item: None,
            use_with_position: None,
        })
        .map_err(debug)?;
        let result = wire(
            &mut owner,
            &mut admitted,
            command,
            COMMAND_TYPE_USE_INTENT,
            payload,
        )
        .await?;
        assert_eq!(
            decode_use_result(&result).map_err(debug)?,
            UseDisposition::NothingToUse
        );
        assert_eq!(carried(h, item).await?, 1);
    }
    let grants: Vec<String> = sqlx::query_scalar("SELECT unlock_key FROM game_account_appearance_unlock_receipts WHERE unlock_key LIKE 'oteryn:outfit.draccoon_herald/%' LIMIT 2").fetch_all(&h.pool).await?;
    assert_eq!(grants, ["oteryn:outfit.draccoon_herald/quest-grant/0"]);
    let started: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM game_character_quest_receipts WHERE quest_key=$1)",
    )
    .bind(QUEST)
    .fetch_one(&h.pool)
    .await?;
    assert!(
        !started,
        "Cook completion must not impersonate the accessory quest"
    );
    eprintln!("POSTGRES_HERALD_SLICE one Cook completion, base only, both accessories retained");
    Ok(())
}
