//! Characterize the gap between the Formorgar entry callback and the independent chest.
//! Start beside the native marker with Current Premium and an empty starter backpack.
//! No Ice Islands or Lion Trophy progress is arranged.
use super::{
    Dependencies, TestResult,
    classic_quest_native_fixtures::{use_object, walk_to},
    fixture::{Harness, debug, id},
    stealth_ring_quest_journey_fixtures::tile,
};
use crate::durability::{
    fresh_admission::FreshAdmissionStore, item_mint::TypedDefinitionRef,
    starter_grant::StarterTemplate,
};
use crate::foundation::ChannelContentPin;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    item_ref_admission::NativeItemWeights,
    last_position::AdmissionPosition,
    quest_log::QuestLogLines,
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state, log::loader::load_embedded_quest_log,
};
use oteryn_protocol_oteryn::{
    world_object::UseDisposition,
    world_spatial::{CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1},
};
use std::{sync::Arc, time::Instant};
const NAME: &str = "lion_trophy_quest";

#[test]
fn lion_trophy_entry_and_chest_slice() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            super::fixture::run(async |admin| {
                let h = Harness::create_with_admission_seed(admin, NAME, false, false).await?;
                let result = play(&h).await;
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

async fn play(h: &Harness) -> TestResult {
    let callback = super::quest_world_callbacks_fixtures::callback("m01b/lion-trophy/s1/entry")?;
    let entry = callback.selector.position.ok_or("mine marker")?;
    let chest = super::quest_catalogue_chests_fixtures::cases()?
        .into_iter()
        .find(|c| {
            c.servable
                && c.claim
                    == "oteryn:reward-claim.quest.u8_0.shardsof_ancient_winters.formorgar_mines"
        })
        .ok_or("Formorgar chest")?;
    let (x, y, floor) = chest.position;
    let cache = Position { x, y, floor };
    assert_eq!(entry.floor, floor);
    let start = tile(entry.x + 1, entry.y, floor);
    let minimum = tile(entry.x.min(x) - 3, entry.y.min(y) - 3, floor);
    let maximum = tile(entry.x.max(x) + 3, entry.y.max(y) + 3, floor);
    let world_id = super::fence(1)?.runtime_scope.world_id();
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("production content generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let world = super::source_world_crop::compiled_region(minimum, maximum, start, native)?;
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = activation.frame_binding().digest();
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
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
        2,
    )?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &activation).await?;
    let fresh = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let source = load_embedded_quest_state("content-1").map_err(debug)?;
    let journal = load_embedded_quest_log(&source)?.content;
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
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(source.catalogue().clone()));
    owner.quest_log_content = Some(QuestLogLines::new(journal).ok_or("quest log bounds")?);
    owner.premium_coordinator = Some(&premium);
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[
            4,
            6,
            11,
            13,
            15,
            16,
            18,
            CAPABILITY_DIAGONAL_MOVEMENT_V1,
            CAPABILITY_PACED_MOVEMENT_V1,
        ],
    )
    .ok_or("journey capabilities")?;
    let session = admitted.game_session_id;
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("fresh character fence")?;
    admitted.item_fence = Some(fence.item_fence());
    {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(deps.actor, session, current.current_character_lease())
            .map_err(debug)?;
    }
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
    assert!(owner.track_restored(session, deps.actor, &AdmissionPosition::FirstLogin, fence));
    owner.admit_premium(id(40), session);
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;
    deps.initialize(&owner).await;
    assert!(owner.session_premium_gate(session).await.premium_current());
    walk_to(&mut owner, &mut admitted, entry, 0).await?;
    assert!(!owner.has_pending_quest_callback(session));
    let check_refusal = async || -> TestResult {
        let state = h
            .root
            .read_character_quest_state(&authority, fence.character_id)
            .await
            .map_err(debug)?;
        for update in &callback.storage {
            assert!(
                !state.tracks().contains_key(&update.track),
                "missing Ice Islands prerequisite must refuse {}",
                update.track
            );
        }
        Ok(())
    };
    check_refusal().await?;
    walk_to(&mut owner, &mut admitted, cache, 1).await?;
    let ordinal = super::qc_pinned_world::ordinal(
        world.base().tile(x, y, floor).ok_or("native chest tile")?,
        chest.appearance,
        Some(chest.unique),
    )?;
    let mut original = None;
    // The chest currently pays even after entry credit was denied. A fresh USE
    // must leave exactly the same bag and contents, with one durable claim.
    for expected in [UseDisposition::Committed, UseDisposition::NothingToUse] {
        assert_eq!(
            use_object(&mut owner, &mut admitted, cache, ordinal).await?,
            expected
        );
        let bag = h
            .root
            .read_character_backpack(&authority, fence.character_id)
            .await
            .map_err(debug)?
            .ok_or("backpack")?;
        assert_eq!(bag.entries.len(), 1);
        let root = &bag.entries[0].item;
        assert_eq!(root.definition.production_key, chest.root);
        assert_eq!(root.quantity, chest.quantity);
        assert_eq!(
            *original.get_or_insert(root.item_instance_id),
            root.item_instance_id
        );
        let children:Vec<(String,i64)>=sqlx::query_as("SELECT i.definition_production_key,i.quantity FROM game_item_nested_entries e JOIN game_item_instances i USING(item_instance_id) WHERE e.parent_item_instance_id=encode($1,'hex')::uuid ORDER BY e.placement_ordinal")
.bind(root.item_instance_id.as_slice()).fetch_all(&h.pool).await?;
        assert_eq!(children.len(), chest.contents.len());
        for ((key, count), (item, quantity, _)) in children.iter().zip(&chest.contents) {
            assert_eq!((key, count), (item, quantity));
        }
        let claims: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_reward_claims WHERE claim_production_key=$1",
        )
        .bind(&chest.claim)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(claims, 1);
        check_refusal().await?;
    }
    Ok(())
}
