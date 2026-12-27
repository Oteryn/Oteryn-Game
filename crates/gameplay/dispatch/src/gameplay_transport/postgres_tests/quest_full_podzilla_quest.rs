//! The current deck action skips the sailing challenge and goes straight to landfall.
use super::fixture::{Harness, debug, id, run};
use super::l6_world_pickups_fixtures::{NativeCrop, native_scene};
use super::stealth_ring_quest_journey_fixtures::{local, position, tile, use_placement};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::ChannelContentPin;
use crate::foundation::WorldId;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_quests::quest::{loader::load_embedded_quest_state, podzilla};
use oteryn_gameplay_quests::quest::{reward_callbacks, world_callbacks};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::sync::Arc;
use std::time::Instant;

#[test]
fn expedition_to_landfall() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "podzilla-landfall",
        256 << 20,
        || {
            run(async |admin| {
                let h =
                    Harness::create_with_admission_seed(admin, "podzilla_landfall", true, false)
                        .await?;
                let result = journey(&h).await;
                h.cleanup().await?;
                result
            })
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED {} duration={:?} success={}",
        podzilla::QUEST,
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn journey(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    let catalogue = load_embedded_quest_state("content-1")
        .map_err(debug)?
        .catalogue()
        .clone();
    let minimum_level = catalogue
        .authored_bindings()
        .and_then(|bindings| {
            bindings
                .quests
                .iter()
                .find(|quest| quest.quest == podzilla::QUEST)
        })
        .and_then(|quest| quest.admission.as_ref())
        .ok_or("Podzilla admission")?
        .minimum_level;

    let generation = controller.active().ok_or("active generation")?;
    let landfall = world_callbacks::load_for(&catalogue)?
        .into_iter()
        .find(|c| c.quest == podzilla::QUEST && c.key.ends_with("/landfall"))
        .ok_or("landfall")?;
    let deck = landfall.selector.native.ok_or("native planks")?;
    let p = deck.position;
    let dest = landfall.teleport.ok_or("landing")?;
    let start = tile(p.x - 1, p.y, p.floor);
    let arrival = tile(dest.x, dest.y, dest.floor);
    let crop = |at: crate::map::overlay::TilePos, bytes: &'static [u8]| NativeCrop {
        bytes,
        region: (at.floor.unsigned_abs(), at.x / 256, at.y / 256),
        bounds: (at.x - 2, at.y - 2, at.x + 3, at.y + 3),
        start: (at.x, at.y),
        expected: vec![],
    };
    let scene = native_scene(
        generation.native_gameplay().ok_or("native gameplay")?,
        vec![
            crop(
                start,
                include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../../content/world/placements/region-z06-x129-y124.b3"
                )),
            ),
            crop(
                arrival,
                include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../../content/world/placements/region-z07-x132-y125.b3"
                )),
            ),
        ],
        &[],
    )?;
    let cells = scene
        .movement_cells(pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let at = local(start);
    let channel_pin = ChannelContentPin::from_activation(
        world,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        scene.map_revision_digest(),
        (at.x, at.y, at.floor),
    );
    super::e2e_mkt_rows::record_activation(h, &channel_pin).await?;
    let rows = reward_callbacks::offered_for(&catalogue)?;
    let npc = |suffix: &str| {
        rows.iter()
            .find(|row| row.quest == podzilla::QUEST && row.key.ends_with(suffix))
            .map(|row| row.npc.as_str())
            .ok_or("Podzilla NPC")
    };
    let deps = Dependencies::with_content_and_capacity(
        channel_pin,
        pin.qualified_room().clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        7,
    )?;
    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.premium_coordinator = Some(&premium);
    owner.quest_catalogue = Some(Arc::new(catalogue));
    let mut admitted = deps.admitted;
    admitted.first_entry = crate::gameplay_transport::connection::FirstEntryOutcome::Positioned;
    admitted.runtime_actor = Some(deps.actor);
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "initial quest fence")?
        .ok_or("initial quest fence")?;
    admitted.item_fence = Some(fence.item_fence());
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime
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
    }
    owner.admit_premium(id(40), admitted.game_session_id);
    // An offer reads Premium from memory, so settle its activation as admission does.
    assert!(owner.premium_gate(id(40)).await.premium_current());
    // The harness row carries fixture revisions, which a progression binding refuses.
    super::qengine_outfit_stories_fixtures::seed_production_progression_context(
        h,
        &owner,
        admitted.game_session_id,
    )
    .await?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    super::qengine_outfit_stories_fixtures::earn_level(
        &owner,
        &admitted,
        &authority,
        minimum_level,
    )
    .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, true)
        .await;
    let [gunther, seahorse] = super::classic_quests_fixtures::install(
        &owner,
        &admitted,
        [npc("/accept")?, npc("/passage")?],
    )
    .await?;
    super::qd_world_fixtures::select_talk_capabilities(
        &owner,
        &mut admitted,
        &[3, 4, 6, 11, 18, 25],
    )?;

    let talk = super::classic_quests_fixtures::talk;
    talk(&mut owner, &admitted, gunther, 601, "hi").await?;
    talk(&mut owner, &admitted, gunther, 602, "yes").await?;
    assert_eq!(progress(h).await?, None);

    let offer = talk(&mut owner, &admitted, gunther, 603, "mission").await?;
    assert!(offer.iter().any(|line| line.contains("giant plant")));
    let refusal = talk(&mut owner, &admitted, gunther, 604, "no").await?;
    assert_eq!(refusal, ["Very well."]);
    talk(&mut owner, &admitted, gunther, 605, "yes").await?;
    assert_eq!(progress(h).await?, None);

    let offer = talk(&mut owner, &admitted, gunther, 606, "adventurer").await?;
    assert!(offer.iter().any(|line| line.contains("giant plant")));
    let acceptance = talk(&mut owner, &admitted, gunther, 607, "yes").await?;
    assert_eq!(
        acceptance,
        ["Speak to Captain Seahorse about Gunther at the Edron ship."]
    );
    assert_eq!(progress(h).await?, Some(1));
    talk(&mut owner, &admitted, gunther, 608, "yes").await?;
    assert_eq!(progress(h).await?, Some(1));

    talk(&mut owner, &admitted, gunther, 609, "bye").await?;
    talk(&mut owner, &admitted, seahorse, 610, "hi").await?;
    let passage = talk(&mut owner, &admitted, seahorse, 611, "gunther").await?;
    assert_eq!(
        passage,
        ["Use the deck planks beside me to board the expedition."]
    );
    assert_eq!(progress(h).await?, Some(2));
    talk(&mut owner, &admitted, seahorse, 612, "gunther").await?;
    assert_eq!(progress(h).await?, Some(2));
    talk(&mut owner, &admitted, seahorse, 613, "bye").await?;
    use_placement(
        &mut owner,
        &mut admitted,
        tile(p.x, p.y, p.floor),
        deck.ordinal,
        UseDisposition::Committed,
    )
    .await?;
    assert_eq!(position(&owner, admitted).await?, local(arrival));
    assert_eq!(progress(h).await?, Some(3));
    let receipts:Vec<String>=sqlx::query_scalar("SELECT transition_key FROM game_character_quest_receipts WHERE quest_key=$1 ORDER BY transition_key").bind(podzilla::QUEST).fetch_all(&h.pool).await?;
    assert_eq!(
        receipts,
        [
            landfall.key.as_str(),
            "oteryn:quest-reward/podzilla/accept",
            "oteryn:quest-reward/podzilla/passage"
        ]
    );
    Ok(())
}

async fn progress(h: &Harness) -> TestResult<Option<i64>> {
    Ok(
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
            .bind(podzilla::TRACK)
            .fetch_optional(&h.pool)
            .await?,
    )
}
